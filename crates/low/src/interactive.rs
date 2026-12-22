//! Interactive sessions: the terminal interface on one engine, and `/app`, which hands
//! the session to the LOW app.
//!
//! The hand-off: the engine shuts down and flushes its log, its lock is released, the app
//! is asked to open the session (the running app, or one started for it), and the
//! terminal interface ends. A local server this process started is left running and
//! passed along (`owned_server`), so the app adopts it and the model is not loaded again.
//! `low` itself never draws a window.

use crate::agent_print::engine_config;
use crate::app_cmd::{self, Request};
use crate::cli::{Cli, Cmd};
use crate::settings_host::{TerminalHost, TerminalRequests};
use low_core::config::{self, Frontend, Paths};
use low_core::engine::{self, EngineHandle};
use low_tui::{PlanAccount, RunExtras, TuiExit, TuiOptions};
use low_types::Op;
use low_view::UiPrefs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// How long the engine may take to save and let go of the session.
const FLUSH_WAIT: Duration = Duration::from_secs(10);

pub fn prefs_file(paths: &Paths) -> std::path::PathBuf {
    paths.state.join("ui.toml")
}

/// Whether the terminal's launch animation is due (ui-spec.md 6.14): `[ui] intro` and
/// `ui.toml`'s `intro_seen`; never with `LOW_INTRO=0` or `TERM=dumb`; on a resumed session
/// only with `"always"`; never with reduce motion (`[app] reduce_motion`, or `[app] motion =
/// "reduced"`). The interface checks the terminal's size itself.
fn intro_due(cfg: &config::Config, prefs: &UiPrefs, resumed: bool) -> bool {
    let off = std::env::var("LOW_INTRO").is_ok_and(|v| v.trim() == "0")
        || std::env::var("TERM").is_ok_and(|t| t == "dumb")
        // Reduce motion: the terminal has no system setting, so the user's own.
        || cfg.app.reduce_motion
        || cfg.app.motion == low_types::MotionSetting::Reduced;
    let setting = cfg.ui.intro;
    !off && (!resumed || setting == low_types::IntroSetting::Always)
        && prefs.intro_due(setting, env!("CARGO_PKG_VERSION"))
}

pub fn run(rt: &tokio::runtime::Runtime, mut cli: Cli, paths: Paths) -> anyhow::Result<ExitCode> {
    let mut cfg = config::load_user(&paths)?;
    // `[ui] frontend = "app"` (or `"gui"`): `low` acts as `low app`.
    if cli.command.is_none() && cfg.ui.frontend == Frontend::Gui {
        return app_cmd::run(rt, &cli, &paths, None, false);
    }
    debug_assert!(matches!(cli.command, None | Some(Cmd::Tui)));
    // The sessions it opens are open in a terminal, as the app sees it; an update it gets
    // ready goes in place when this process ends (`finish_update`).
    low_core::session::lock::set_program("terminal");
    low_core::update::set_frontend(low_core::update::Frontend::Terminal);
    // `LOW_MOCK_SCRIPT=<file>` (hidden, for `scripts/repro-t1.sh`): a scripted model that
    // streams the file line by line, paced, with no network and no setup.
    let mock = paced::from_env().or_else(|| paced::replies_from_env(&paths));
    let first_run = mock.is_none()
        && !paths.config_file().exists()
        && cli.model.is_none()
        && cli.base_url.is_none()
        && cli.resume.is_none()
        && !cli.continue_last;
    if first_run && std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        println!("Welcome to LOW. No model is set up yet.");
        if crate::setup::yes("Set one up now?", true)? {
            let _ = rt.block_on(crate::setup::run(&paths))?;
            cfg = config::load_user(&paths)?;
            if cfg.default_model.is_none() {
                return Ok(ExitCode::SUCCESS);
            }
            println!();
        }
    }
    let resume = crate::sessions_cmd::resume_target(&cli, &paths)?;
    let resumed = resume.is_some();
    let mut opening_note = None;
    if let Some(r) = &resume
        && cli.model.is_none()
        && cli.base_url.is_none()
        && r.model.contains('/')
    {
        // Its local model may not be configured any more: the session opens on another.
        let stand_in = low_core::host_models::stand_in(&cfg, &r.model);
        let model = stand_in.as_ref().map_or(&r.model, |s| &s.model);
        cli.model = Some(model.clone());
        opening_note = stand_in.map(|s| s.note);
    }
    let terminal = std::io::stdout().is_terminal() && std::io::stdin().is_terminal();
    if !terminal {
        anyhow::bail!(
            "the terminal interface needs an interactive terminal; use `low app`, or `low -p \"...\"` in scripts"
        );
    }
    // Before the interface starts: a very broad folder (the home folder) asks where to
    // work, unless the session resumed already lives there.
    let mut cwd = std::env::current_dir()?;
    if !resumed {
        use crate::trust_prompt::BroadChoice;
        match crate::trust_prompt::ask_broad(&paths, &cwd)? {
            BroadChoice::Scratch(dir) => {
                // The session, its tools and its settings all work in the new folder.
                std::env::set_current_dir(&dir)?;
                cwd = dir;
            }
            BroadChoice::Cancel => return Ok(ExitCode::SUCCESS),
            BroadChoice::NotAsked | BroadChoice::WorkHere => {}
        }
    }
    // Then a folder with its own settings or commands asks first.
    crate::trust_prompt::ask(&paths, &cwd)?;
    // A trusted folder may name its own default model.
    if cli.model.is_none() && cli.base_url.is_none() {
        cli.model = project_default_model(&cfg, &paths, &cwd);
    }

    // `/model` moves the session to another model; a local model, the one it opens on
    // included, loads through a hub of its own when a message needs it (never on open).
    let (models, hub) = {
        let _rt = rt.enter();
        low_core::host_models::standalone(cfg.clone(), paths.clone())
    };
    let mocked = mock.is_some();
    let target = match mock {
        Some(target) => target,
        None => rt.block_on(models.open(&cli.model_request(), &crate::local_cmd::progress))?,
    };
    let mut owned = target.owned_server.clone();
    let plans = plan_accounts(&cfg, &paths, &target);
    // With `[sandbox]` on and no cached answer, its check runs now (about a second, once),
    // so the first session already knows whether auto mode is offered.
    rt.block_on(low_core::sandbox::ensure(&cfg, &paths));
    let ec = engine_config(&cli, &cfg, &paths, &target, false, resume)?;
    // `/mode allow-all`'s confirmation sets the engine's own flag (plan 3.1.3).
    let allow_all = TerminalAllowAll {
        cfg: cfg.clone(),
        paths: paths.clone(),
        cwd: cwd.clone(),
        acked: ec.allow_all_acked.clone(),
    };
    let shared = low_core::wiring::Shared::new(&paths, low_core::secrets::Keys::new(&paths));
    // One store of attached files, for the engine and `/attach` (plan-attachments 4.3).
    let files = low_core::attach::Store::open(&paths, &cfg.attachments);
    if mocked {
        // Ready as made.
        models.started_on(ec.model_ref.clone());
    }
    let handle = {
        let _rt = rt.enter();
        let extras = engine::Extras {
            models: Some(models.clone()),
            local_events: Some(hub.subscribe()),
            files: Some(files.clone()),
            opening_note,
            ..low_core::wiring::extras(&ec, &shared)
        };
        engine::spawn_with(ec, extras)
    };
    // The hub hears when a turn uses the local model: an idle server stops between turns,
    // never during one.
    if let Some((snap, events)) = rt.block_on(handle.attach()) {
        let _rt = rt.enter();
        models.follow(snap.session.id, events);
    }
    // The settings area's host (plan-tui-settings 5.6): `low`'s own, sharing the session's
    // hub, MCP servers and file store, started the first time Settings opens. What it
    // reads again reaches this session (`Op::Reconfigure`) and `/model`'s list.
    let embedded = std::sync::Arc::new(low_core::host::Embedded::new(
        paths.clone(),
        models.clone(),
        hub.clone(),
        shared.clone(),
        files.clone(),
        handle.clone(),
    ));
    let flags: Vec<(String, String)> = cli
        .model
        .is_some()
        .then(|| ("default_model".to_string(), "--model".to_string()))
        .into_iter()
        .collect();
    let (settings_host, settings_events) = {
        let embedded = embedded.clone();
        TerminalHost::new(
            move || (embedded.host(), embedded.take_events()),
            rt.handle().clone(),
            Some(cwd.clone()),
            flags,
        )
    };
    let settings_host = std::sync::Arc::new(settings_host);
    let mut settings_events = Some(settings_events);

    let prefs_path = prefs_file(&paths);
    let load_theme = |prefs: &UiPrefs| {
        let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
        low_view::theme::load(&paths.themes_dir(), &name)
            .unwrap_or_else(|_| low_view::theme::low_dark())
    };

    // The launch animation plays at most once a run, on the first interface.
    let mut intro = intro_due(&cfg, &UiPrefs::load(&prefs_path), resumed);
    // Set when the interface ended to restart into a ready update: the session to resume.
    let mut restart: Option<Option<String>> = None;
    let outcome: anyhow::Result<()> = loop {
        let prefs = UiPrefs::load_or(&prefs_path, cfg.ui.show_thinking);
        let app = rt.block_on(app_cmd::plan(&paths));
        let opts = TuiOptions {
            theme: load_theme(&prefs),
            themes_dir: paths.themes_dir(),
            prefs,
            prefs_file: prefs_path.clone(),
            auto_allowed: cli.dangerously_auto || cli.dangerously_allow_all,
            gui_available: !app.is_nothing(),
            intro: std::mem::take(&mut intro),
        };
        let extras = RunExtras {
            plans: plans.clone(),
            mouse: Some(cfg.ui.mouse),
            allow_all: Some(Box::new(allow_all.clone())),
            files: Some(std::sync::Arc::new(low_tui::StoreFiles::new(
                files.clone(),
                rt.handle().clone(),
                "cli",
            ))),
            app_host: Some(settings_host.clone()),
            // The first interface takes the first receiver; one after `/app` found no app,
            // a new one.
            app_events: Some(
                settings_events
                    .take()
                    .unwrap_or_else(|| settings_host.receiver()),
            ),
            requests: Some(Box::new(TerminalRequests {
                paths: paths.clone(),
                host: settings_host.clone(),
            })),
            // A sign-in in Settings changes them: read again when Settings closes.
            plans_again: Some(Box::new({
                let (paths, label, kind) = (paths.clone(), target.label.clone(), target.kind);
                let plans = plans.clone();
                move || match config::load_user(&paths) {
                    Ok(cfg) => plan_accounts_on(&cfg, &paths, &label, kind),
                    Err(_) => plans.clone(),
                }
            })),
        };
        match rt.block_on(low_tui::run_with(handle.clone(), opts, extras)) {
            Ok(TuiExit::Quit) => break Ok(()),
            // "Restart now", or an update that got ready with nothing working: the session
            // to open again in the new `low`, when it was saved.
            Ok(TuiExit::Restart) => {
                restart = Some(
                    rt.block_on(handle.attach())
                        .filter(|(snap, _)| saved(&paths, &snap.session))
                        .map(|(snap, _)| snap.session.id.0),
                );
                break Ok(());
            }
            Ok(TuiExit::SwitchToGui | TuiExit::HandOffToApp) => {
                if app.is_nothing() {
                    // Nothing to hand over to: back to the terminal interface.
                    eprintln!("low: found no LOW app; install low-app next to low, or on PATH");
                    continue;
                }
                // The server the session's model loaded on, when this process started it,
                // goes with the session: the app adopts it and does not load it again.
                if owned.is_none() {
                    owned = models.hand_over();
                }
                break hand_off(rt, &handle, &paths, owned.clone(), app, &app_cmd::Detached).map(
                    |handed| {
                        if handed {
                            // The app adopted it: it stops it.
                            owned = None;
                        }
                    },
                );
            }
            Err(e) => break Err(e),
        }
    };

    // What the settings area's host started (its jobs); the hub and MCP servers below.
    rt.block_on(embedded.shutdown());
    handle.send(Op::Shutdown);
    if let Some(id) = owned {
        let _ = rt.block_on(low_core::local::manager(&paths).stop(&id));
    }
    // The servers of the models `/model` moved to, and the MCP servers.
    rt.block_on(hub.shutdown());
    rt.block_on(shared.mcp.shutdown());
    outcome?;
    let resume = restart.clone().flatten();
    Ok(finish_update(restart.is_some(), resume.as_deref()).unwrap_or(ExitCode::SUCCESS))
}

/// The session's log was written (a new one with nothing said has none): `--resume` can
/// open it.
fn saved(paths: &Paths, session: &low_types::SessionInfo) -> bool {
    paths
        .sessions_dir()
        .join(engine::project_key(Path::new(&session.cwd)))
        .join(format!("{}.jsonl", session.id.0))
        .is_file()
}

/// `low`'s last step, after the interface ended and everything shut down: a ready update
/// goes in place (`low_core::update::at_exit`), which is said. With `restart` (the
/// interface ended with [`TuiExit::Restart`]) and the update asking for it, the new `low`
/// runs on with this run's arguments, resuming `session` when there is one: on Unix it
/// takes this process's place; on Windows it runs on the same console and this process
/// exits with its code once it ends. `None`: nothing ran after.
pub(crate) fn finish_update(restart: bool, session: Option<&str>) -> Option<ExitCode> {
    let finished = low_core::update::at_exit(low_core::update::AtExit { after_pid: None })?;
    let r = &finished.result;
    match &r.error {
        None => println!(
            "{}",
            low_view::words::fill(low_view::words::UPDATE_INSTALLED, &[("version", &r.to)])
        ),
        Some(_) => eprintln!("low: {}", low_view::app::settings::updated_words(r).1),
    }
    if !(restart && finished.relaunch) {
        return None;
    }
    let args = relaunch_args(std::env::args_os().skip(1), session);
    match relaunch(&finished.exe, &args) {
        Ok(code) => Some(code),
        Err(e) => {
            eprintln!("low: could not start {} again: {e}", finished.exe.display());
            None
        }
    }
}

/// This run's arguments for the new `low`: the session to resume in place of `-c` and
/// `--resume`, when there is one.
fn relaunch_args(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    session: Option<&str>,
) -> Vec<std::ffi::OsString> {
    let mut out = Vec::new();
    while let Some(a) = args.next() {
        let s = a.to_string_lossy();
        if s == "--" {
            out.push(a);
            out.extend(args.by_ref());
            break;
        }
        match s.as_ref() {
            "-c" | "--continue" => {}
            "-r" | "--resume" => {
                args.next();
            }
            s if s.starts_with("--resume=") || (s.starts_with("-r") && !s.starts_with("--")) => {}
            _ => out.push(a),
        }
    }
    if let Some(id) = session {
        out.push("--resume".into());
        out.push(id.into());
    }
    out
}

/// Run `exe` with `args` in this process's place (Unix), or on the same console until it
/// ends, then exit with its code (Windows).
fn relaunch(exe: &Path, args: &[std::ffi::OsString]) -> std::io::Result<ExitCode> {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Only returns when it failed.
        Err(cmd.exec())
    }
    #[cfg(not(unix))]
    {
        let status = cmd.status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
}

/// Allow everything for `low` in a terminal: the dialog's facts from the configuration
/// and the sandbox's last check, and the confirmation kept in `acks.toml` and on the
/// engine's shared flag, so the engine takes the mode at once.
#[derive(Clone)]
struct TerminalAllowAll {
    cfg: config::Config,
    paths: Paths,
    cwd: PathBuf,
    acked: low_core::acks::Acked,
}

impl low_tui::AllowAll for TerminalAllowAll {
    fn info(&self) -> Result<low_types::AllowAllInfo, String> {
        let sandbox = low_core::sandbox::status(&self.cfg, &self.paths);
        let (layered, _) =
            low_core::wiring::session_config(&self.cfg, &self.paths, &self.cwd, None)
                .map_err(|e| format!("{e:#}"))?;
        Ok(low_types::AllowAllInfo {
            acked: self.acked.get(),
            sandbox: sandbox.enabled && sandbox.state == low_types::SandboxState::Verified,
            network: sandbox.network,
            ask_rules: layered.permissions.ask,
            deny_rules: layered.permissions.deny,
        })
    }

    fn confirm(&self) -> Result<(), String> {
        low_core::acks::Acks::load(&self.paths)
            .ack(&self.cwd)
            .map_err(|e| format!("cannot keep the confirmation: {e}"))?;
        self.acked.set(true);
        Ok(())
    }
}

/// The default model a trusted folder's own settings name, when other than config.toml's.
fn project_default_model(cfg: &config::Config, paths: &Paths, cwd: &Path) -> Option<String> {
    match low_core::wiring::session_config(cfg, paths, cwd, None) {
        Ok((layered, true)) => layered
            .default_model
            .filter(|m| cfg.default_model.as_ref() != Some(m)),
        _ => None,
    }
}

/// `/app`: shut the engine down, wait until the session is saved and free, and hand it to
/// the app `found` names (asking a running one again first). `Ok(false)`: it could not be
/// handed over, which is said, with how to resume it.
fn hand_off(
    rt: &tokio::runtime::Runtime,
    handle: &EngineHandle,
    paths: &Paths,
    owned_server: Option<String>,
    found: app_cmd::Plan,
    starter: &dyn app_cmd::Starter,
) -> anyhow::Result<bool> {
    let Some((snapshot, _)) = rt.block_on(handle.attach()) else {
        anyhow::bail!("the engine stopped");
    };
    let id = snapshot.session.id.clone();
    let cwd = PathBuf::from(&snapshot.session.cwd);
    handle.send(Op::Shutdown);
    let log = paths
        .sessions_dir()
        .join(engine::project_key(&cwd))
        .join(format!("{}.jsonl", id.0));
    if !rt.block_on(wait_released(handle, &log, FLUSH_WAIT)) {
        eprintln!("low: the session took long to save; opening it in the app anyway");
    }
    let req = Request {
        folder: low_types::fs::canonicalize(&cwd).ok(),
        session: Some(id.clone()),
        owned_server,
        // The session keeps its own model; the app resumes it on that.
        model: None,
    };
    let reached = rt.block_on(async {
        // An app that runs takes it; else the one found before.
        match app_cmd::reach_running(paths, &req).await {
            Some(r) => r,
            // The app that ran when the interface started has quit since.
            None if matches!(found, app_cmd::Plan::Running { .. }) => {
                app_cmd::start(paths, &req, app_cmd::installed_app(), starter).await
            }
            None => app_cmd::start(paths, &req, found, starter).await,
        }
    });
    match reached {
        Ok(_) => {
            eprintln!("low: session {} continues in the LOW app", id.0);
            Ok(true)
        }
        Err(e) => {
            eprintln!("low: cannot open the app: {e:#}");
            eprintln!("low: resume the session with `low --resume {}`", id.0);
            Ok(false)
        }
    }
}

/// Wait until the engine has stopped and its session lock is gone; `false` after `limit`.
async fn wait_released(handle: &EngineHandle, log: &Path, limit: Duration) -> bool {
    let lock = low_core::session::lock::lock_path(log);
    let since = Instant::now();
    while since.elapsed() < limit {
        if handle.attach().await.is_none() && !lock.exists() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// The providers whose requests use the user's ChatGPT plan: every signed-in ChatGPT slot
/// with plan use, and the session's own provider when it is on the Responses route.
pub fn plan_accounts(
    cfg: &config::Config,
    paths: &Paths,
    target: &low_core::wiring::Target,
) -> Vec<PlanAccount> {
    plan_accounts_on(cfg, paths, &target.label, target.kind)
}

/// [`plan_accounts`], for the session's model `label` (`provider/model`) of `kind`.
fn plan_accounts_on(
    cfg: &config::Config,
    paths: &Paths,
    label: &str,
    kind: low_types::ProviderKind,
) -> Vec<PlanAccount> {
    let keys = low_core::secrets::Keys::new(paths);
    let mut plans: Vec<PlanAccount> = low_core::settings::account_status(cfg, &keys)
        .into_iter()
        .filter(|(_, a, _)| a.plan_usage)
        .map(|(provider, a, _)| PlanAccount {
            provider,
            account: a.label.or(a.email),
        })
        .collect();
    let provider = label.split('/').next().unwrap_or("").to_string();
    if kind == low_types::ProviderKind::OpenAiResponses
        && !plans.iter().any(|p| p.provider == provider)
    {
        plans.push(PlanAccount {
            provider,
            account: None,
        });
    }
    plans
}

/// The paced scripted model of `LOW_MOCK_SCRIPT` (plan 4.1, the real-terminal layer of
/// T1's repro): every request is answered with the file's text, one line every
/// `LOW_MOCK_PACE_MS` (40 by default), after a short reasoning block. With
/// `LOW_MOCK_VISION=1` it reads pictures and PDFs, as Claude does (attached files end to
/// end without a network).
pub mod paced {
    use low_providers::mock::{MockProvider, MockReply};
    use low_providers::{
        CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
    };
    use low_types::{ModelInfo, ProviderKind, StreamEvent};
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use std::time::Duration;

    type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    pub struct Paced {
        inner: MockProvider,
        text: String,
        pace: Duration,
        /// It reads pictures and PDFs (`LOW_MOCK_VISION=1`).
        vision: bool,
    }

    /// `LOW_MOCK_REPLIES=<file>` (hidden): the scripted model of `low host --mock`'s format
    /// (`low_bridge::mock`), whose replies may call tools and answer sub-agents by their
    /// prompt (`for`), for running a batch of sub-agents end to end without a network.
    pub fn replies_from_env(paths: &low_core::config::Paths) -> Option<low_core::wiring::Target> {
        let file = std::env::var_os("LOW_MOCK_REPLIES")?;
        match low_bridge::MockScript::load(std::path::Path::new(&file))
            .and_then(|s| s.target(paths.clone()))
        {
            Ok(t) => Some(t),
            Err(e) => {
                eprintln!("low: LOW_MOCK_REPLIES: {e:#}");
                None
            }
        }
    }

    /// The target `LOW_MOCK_SCRIPT` names, if it is set and readable.
    pub fn from_env() -> Option<low_core::wiring::Target> {
        let file = std::env::var_os("LOW_MOCK_SCRIPT")?;
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("low: LOW_MOCK_SCRIPT: {e}");
                return None;
            }
        };
        let pace = std::env::var("LOW_MOCK_PACE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(40);
        let vision = std::env::var("LOW_MOCK_VISION").is_ok_and(|v| v == "1");
        let provider = Paced {
            inner: if vision {
                MockProvider::new([]).with_files()
            } else {
                MockProvider::new([])
            },
            text,
            pace: Duration::from_millis(pace),
            vision,
        };
        Some(low_core::wiring::Target {
            provider: Arc::new(provider),
            model: "paced".into(),
            kind: ProviderKind::Mock,
            label: "mock/paced".into(),
            thinking: None,
            sampling: Default::default(),
            window: 131_072,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        })
    }

    /// A text delta as one event a line, so the answer arrives the way a model streams.
    fn by_line(ev: StreamEvent) -> Vec<StreamEvent> {
        match ev {
            StreamEvent::TextDelta { index, text } => text
                .split_inclusive('\n')
                .map(|l| StreamEvent::TextDelta {
                    index,
                    text: l.to_string(),
                })
                .collect(),
            other => vec![other],
        }
    }

    impl Provider for Paced {
        fn id(&self) -> &str {
            "mock"
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }

        fn list_models<'a, 'b>(&'a self) -> Boxed<'b, Result<Vec<ModelInfo>, ProviderError>>
        where
            'a: 'b,
            Self: 'b,
        {
            let mut m = ModelInfo::simple("paced", 131_072);
            m.caps.vision = self.vision;
            m.caps.pdf = self.vision;
            Box::pin(async move { Ok(vec![m]) })
        }

        fn stream<'a, 'b>(
            &'a self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Boxed<'b, Result<EventStream, ProviderError>>
        where
            'a: 'b,
            Self: 'b,
        {
            Box::pin(async move {
                use futures_util::StreamExt;
                self.inner.push(
                    MockReply::text(self.text.clone())
                        .with_thinking("Reading the script, then streaming it line by line."),
                );
                let events = self.inner.stream(req, cancel.clone()).await?;
                let pace = self.pace;
                let paced = events
                    .flat_map(|ev| {
                        futures_util::stream::iter(match ev {
                            Ok(ev) => by_line(ev).into_iter().map(Ok).collect(),
                            Err(e) => vec![Err(e)],
                        })
                    })
                    .then(move |ev| async move {
                        if matches!(ev, Ok(StreamEvent::TextDelta { .. })) {
                            tokio::time::sleep(pace).await;
                        }
                        ev
                    })
                    .take_until(async move { cancel.cancelled().await });
                Ok(Box::pin(paced) as EventStream)
            })
        }

        fn cache_profile(&self) -> CacheProfile {
            self.inner.cache_profile()
        }

        fn input_limits(
            &self,
            model: &str,
            caps: Option<&low_types::Capabilities>,
        ) -> low_types::InputLimits {
            self.inner.input_limits(model, caps)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use futures_util::StreamExt;

        #[tokio::test]
        async fn streams_the_script_a_line_at_a_time() {
            let p = Paced {
                inner: MockProvider::new([]),
                text: "one\ntwo\nthree".into(),
                pace: Duration::from_millis(1),
                vision: false,
            };
            for _ in 0..2 {
                let s = p
                    .stream(
                        ChatRequest::simple("paced", vec![low_types::Message::user_text("go")]),
                        CancellationToken::new(),
                    )
                    .await
                    .unwrap();
                let lines: Vec<String> = s
                    .filter_map(|e| async move {
                        match e {
                            Ok(StreamEvent::TextDelta { text, .. }) => Some(text),
                            _ => None,
                        }
                    })
                    .collect()
                    .await;
                assert_eq!(lines, ["one\n", "two\n", "three"]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_cmd::Plan;
    use clap::Parser;
    use low_core::ipc::{self, IpcMsg, IpcReply};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Fake {
        spawned: Mutex<Vec<Vec<String>>>,
    }

    impl app_cmd::Starter for Fake {
        fn spawn(&self, _: &Path, args: &[String], _: Option<&Path>) -> std::io::Result<()> {
            self.spawned.lock().unwrap().push(args.to_vec());
            Ok(())
        }
        fn open_bundle(&self, _: &Path) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn target() -> low_core::wiring::Target {
        let mock = low_providers::mock::MockProvider::new([]);
        low_core::wiring::Target {
            provider: Arc::new(mock),
            model: "demo".into(),
            kind: low_types::ProviderKind::Mock,
            label: "mock/demo".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: None,
            server: None,
            owned_server: Some("tiny".into()),
            pricing: None,
        }
    }

    fn engine(
        rt: &tokio::runtime::Runtime,
        paths: &Paths,
    ) -> (EngineHandle, low_types::SessionId, PathBuf) {
        let cli = Cli::parse_from(["low"]);
        let cfg = config::Config::default();
        let ec = engine_config(&cli, &cfg, paths, &target(), false, None).unwrap();
        let handle = {
            let _rt = rt.enter();
            engine::spawn(ec)
        };
        let (snap, _) = rt.block_on(handle.attach()).unwrap();
        let cwd = PathBuf::from(&snap.session.cwd);
        let log = paths
            .sessions_dir()
            .join(engine::project_key(&cwd))
            .join(format!("{}.jsonl", snap.session.id.0));
        (handle, snap.session.id, log)
    }

    #[test]
    fn a_restart_runs_the_same_arguments_on_the_session() {
        let args = |v: &[&str]| v.iter().map(std::ffi::OsString::from).collect::<Vec<_>>();
        let again = |v: &[&str], s| relaunch_args(args(v).into_iter(), s);
        assert_eq!(
            again(&["--model", "local/x", "-c"], Some("s1")),
            args(&["--model", "local/x", "--resume", "s1"])
        );
        assert_eq!(
            again(
                &["-r", "old", "--resume=older", "-rold", "--dangerously-auto"],
                Some("s1")
            ),
            args(&["--dangerously-auto", "--resume", "s1"])
        );
        assert_eq!(again(&["--resume", "old"], None), args(&[]));
        assert_eq!(again(&["tui"], None), args(&["tui"]));
    }

    #[test]
    fn a_restart_resumes_only_a_saved_session() {
        let home = std::env::temp_dir().join(format!("low-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let session = low_types::SessionInfo {
            id: low_types::SessionId("s1".into()),
            cwd: home.join("proj").display().to_string(),
            title: None,
            created: String::new(),
        };
        assert!(!saved(&paths, &session));
        let log = paths
            .sessions_dir()
            .join(engine::project_key(&home.join("proj")))
            .join("s1.jsonl");
        std::fs::create_dir_all(log.parent().unwrap()).unwrap();
        std::fs::write(&log, "{}\n").unwrap();
        assert!(saved(&paths, &session));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_trusted_folder_names_its_own_default_model() {
        let home = std::env::temp_dir().join(format!("low-pdm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(
            dir.join(".low/settings.toml"),
            "default_model = \"mock/b\"\n",
        )
        .unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = config::Config {
            default_model: Some("mock/a".into()),
            ..Default::default()
        };
        assert_eq!(
            project_default_model(&cfg, &paths, &dir),
            None,
            "not trusted"
        );
        low_core::trust::Trust::load(&paths)
            .set(&dir, true)
            .unwrap();
        assert_eq!(
            project_default_model(&cfg, &paths, &dir).as_deref(),
            Some("mock/b")
        );
        cfg.default_model = Some("mock/b".into());
        assert_eq!(project_default_model(&cfg, &paths, &dir), None, "the same");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// `/app`: the engine lets go of the session, and the app that runs is asked to open
    /// it and to adopt the server this process started; with none running, `low-app` is
    /// started with the same request.
    #[test]
    fn the_hand_off_frees_the_session_and_passes_the_server_along() {
        let home = std::env::temp_dir().join(format!("low-ho-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let cwd = low_types::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();

        let (handle, id, log) = engine(&rt, &paths);
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hd = heard.clone();
        let listener = rt
            .block_on(ipc::listen(&paths, move |m| {
                hd.lock().unwrap().push(m);
                IpcReply::ok("low-app")
            }))
            .unwrap();
        let fake = Fake::default();
        let running = Plan::Running {
            app: "low-app".into(),
            pid: 1,
        };
        let handed = hand_off(&rt, &handle, &paths, Some("tiny".into()), running, &fake);
        assert!(handed.unwrap());
        assert!(rt.block_on(handle.attach()).is_none(), "the engine stopped");
        assert!(
            !low_core::session::lock::lock_path(&log).exists(),
            "the lock is gone"
        );
        assert_eq!(
            *heard.lock().unwrap(),
            [IpcMsg::Open {
                project: Some(cwd.clone()),
                session: Some(id.clone()),
                owned_server: Some("tiny".into()),
            }]
        );
        assert!(fake.spawned.lock().unwrap().is_empty());
        drop(listener);

        // No app runs: the one found is started with the request.
        let (handle, id, _) = engine(&rt, &paths);
        let program = Plan::Program(home.join("low-app"));
        assert!(hand_off(&rt, &handle, &paths, Some("tiny".into()), program, &fake).unwrap());
        assert_eq!(
            *fake.spawned.lock().unwrap(),
            [vec![
                cwd.display().to_string(),
                "--resume".into(),
                id.0.clone(),
                "--owned-server".into(),
                "tiny".into(),
            ]]
        );

        // Nothing to start: said, and the caller keeps (and stops) its server.
        let (handle, _, _) = engine(&rt, &paths);
        assert!(!hand_off(&rt, &handle, &paths, None, Plan::Nothing, &fake).unwrap());
        rt.shutdown_background();
        let _ = std::fs::remove_dir_all(&home);
    }
}
