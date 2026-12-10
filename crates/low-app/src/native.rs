//! The window: eframe, the renderer, the folder picker, and the `low-app` program.

use crate::effects::Picker;
use crate::fx_ipc::{self, Raise, Started};
use crate::persist;
use crate::selftest::{Verdict, Watch, stalled_line};
use crate::setup::Setup;
use crate::shell::{Shell, ShellOptions, ShellParts};
use anyhow::Context as _;
use eframe::egui;
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::Keys;
use low_core::wiring::{ModelRequest, Target};
use low_types::SessionId;
use low_view::app::{AppAction, AppModel, Outcome, SavedState, UiAction, WindowSize};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which renderer to use (`low_view::app::settings::choose_renderer`): `LOW_RENDERER`
/// (`glow` or `wgpu`), else `[app] renderer`, else Metal (wgpu) on macOS and OpenGL (glow)
/// elsewhere, since GL 2.0 runs on the oldest GPUs. The Linux build has no wgpu.
pub fn renderer(configured: config::Renderer) -> (eframe::Renderer, &'static str) {
    // The Linux build has no wgpu, so no `Backend::Wgpu` arm to name.
    #[cfg(any(target_os = "macos", windows))]
    use low_view::app::settings::Backend;
    use low_view::app::settings::{RenderPlatform, choose_renderer};
    let key = match configured {
        config::Renderer::Auto => "auto",
        config::Renderer::Opengl => "opengl",
        config::Renderer::Wgpu => "wgpu",
    };
    let env = std::env::var("LOW_RENDERER").ok();
    match choose_renderer(env.as_deref(), key, RenderPlatform::current()) {
        #[cfg(any(target_os = "macos", windows))]
        Backend::Wgpu => (eframe::Renderer::Wgpu, "wgpu"),
        _ => (eframe::Renderer::Glow, "glow"),
    }
}

fn native_options(
    title: &str,
    size: [f32; 2],
    renderer: eframe::Renderer,
) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(title)
            .with_app_id("low")
            // The placeholder `cargo xtask icon` draws, until there is a real one.
            .with_icon(Arc::new(crate::icon::icon_data()))
            .with_inner_size(size)
            // ui-spec.md 4.4: 480 x 360; below it the panes are drawers.
            .with_min_inner_size(low_view::tokens::Tokens::get().layout.window_min_egui),
        renderer,
        // In the middle of the screen, not where the system's cascade puts it (on Windows,
        // towards the bottom right, partly off the screen); `crate::placement` then makes
        // sure it fits.
        centered: true,
        ..Default::default()
    }
}

const DEFAULT_SIZE: [f32; 2] = [1120.0, 760.0];

/// The operating system's file dialogs.
pub struct NativePicker;

impl Picker for NativePicker {
    fn pick_folder(&self) -> Option<PathBuf> {
        let mut d = rfd::FileDialog::new().set_title("Choose a project folder");
        if let Some(home) = std::env::home_dir() {
            d = d.set_directory(home);
        }
        d.pick_folder()
    }

    fn pick_model_file(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Choose a model file")
            .add_filter("GGUF model", &["gguf"])
            .pick_file()
    }

    fn pick_program(&self) -> Option<PathBuf> {
        rfd::FileDialog::new()
            .set_title("Locate llama-server")
            .pick_file()
    }
}

/// A small window that shows a message, for errors before the app can start.
fn show_message(title: &str, text: String) -> anyhow::Result<()> {
    let title = title.to_string();
    eframe::run_ui_native(
        &title.clone(),
        // Before the settings are read: as LOW_RENDERER or the platform says.
        native_options(&title, [560.0, 380.0], renderer(config::Renderer::Auto).0),
        move |ui, _frame| {
            egui::CentralPanel::default().show(ui, |ui| {
                ui.add_space(12.0);
                ui.heading(&title);
                ui.add_space(8.0);
                ui.label(&text);
                ui.add_space(12.0);
                if ui.button("Quit").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        },
    )
    .map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))
}

// ---------------------------------------------------------------------------------------
// The app.

fn shell_options(paths: &Paths, cfg: &config::Config) -> ShellOptions {
    let prefs_file = paths.state.join("ui.toml");
    let prefs = low_view::UiPrefs::load_or(&prefs_file, cfg.ui.show_thinking);
    let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
    let theme = low_view::theme::load(&paths.themes_dir(), &name)
        .unwrap_or_else(|_| low_view::theme::low_dark());
    ShellOptions {
        theme,
        themes_dir: paths.themes_dir(),
        intro: crate::ui::intro::due(&cfg.app, &prefs),
        prefs,
        prefs_file,
        auto_allowed: false,
    }
}

struct ShellWindow {
    shell: Shell,
    host: Host,
    rt: tokio::runtime::Handle,
    /// Set once the host has been shut down.
    stopped: Arc<AtomicBool>,
    self_test: Option<SelfTest>,
    /// Another process asked for the window (`low app`, `/app`).
    raise: Raise,
    /// The system clipboard, which Mod+V reads (`crate::paste`).
    clipboard: Option<Box<dyn low_tui::clipboard::Clipboard>>,
    /// Frames left in which to check that the window is whole on the screen
    /// (`crate::placement`): until the monitor's size is known.
    placing: u8,
    /// Put a ready update in place on the way out (not in the self-test).
    update_at_exit: bool,
}

impl ShellWindow {
    /// Shrink and centre the window when it does not fit the screen, once the monitor's
    /// size is known (`crate::placement::place`).
    fn place(&mut self, ctx: &egui::Context) {
        if self.placing == 0 {
            return;
        }
        self.placing -= 1;
        let (outer, inner, monitor) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.monitor_size)
        });
        let (Some(outer), Some(inner), Some(monitor)) = (outer, inner, monitor) else {
            return;
        };
        self.placing = 0;
        if let Some(p) = crate::placement::place(outer, inner.size(), monitor) {
            if let Some(size) = p.size {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(p.position));
        }
    }
}

/// Shut the host down, then put a ready update in place (`low_core::update::at_exit`),
/// which opens LOW again when "Restart now" asked for it. Once: from `on_exit` or after
/// `run_native` returns, whichever comes first.
fn stop(stopped: &AtomicBool, rt: &tokio::runtime::Handle, host: &Host, update: bool) {
    if stopped.swap(true, Ordering::SeqCst) {
        return;
    }
    rt.block_on(host.shutdown());
    if update {
        // How it went is kept for the next start, which shows it.
        let _ = low_core::update::at_exit(low_core::update::AtExit { after_pid: None });
    }
}

impl eframe::App for ShellWindow {
    // egui-winit's clipboard keys are off: Cut, Copy and the paste of an image, copied
    // files or text are made here from the keys.
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        let board = self
            .clipboard
            .as_mut()
            .map(|b| &mut **b as &mut dyn low_tui::clipboard::Clipboard);
        crate::paste::clipboard_keys(&mut raw.events, board);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let started = Instant::now();
        if self.raise.take() {
            let ctx = ui.ctx();
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        // The self-test sizes its window itself.
        if self.self_test.is_none() {
            self.place(ui.ctx());
        }
        self.shell.show(ui);
        if let Some(st) = &mut self.self_test {
            st.after_frame(&mut self.shell, ui.ctx(), started.elapsed());
        }
    }

    // On macOS, Cmd-Q ends the process from inside the event loop, so the work of closing
    // happens here rather than after `run_native` returns.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shell.finish();
        stop(&self.stopped, &self.rt, &self.host, self.update_at_exit);
    }
}

/// Open the shell's window and run it until it closes; the host is shut down at the end
/// (sessions closed, local servers this process started stopped).
fn run_shell(
    shell: Shell,
    window: Option<WindowSize>,
    renderer: eframe::Renderer,
    rt: &tokio::runtime::Runtime,
    host: Host,
    self_test: Option<SelfTest>,
    raise: Raise,
) -> anyhow::Result<()> {
    let size = window
        .filter(|w| w.width >= 400.0 && w.height >= 300.0)
        .map(|w| [w.width, w.height])
        .unwrap_or(DEFAULT_SIZE);
    let stopped = Arc::new(AtomicBool::new(false));
    let update_at_exit = self_test.is_none();
    let app = ShellWindow {
        shell,
        host: host.clone(),
        rt: rt.handle().clone(),
        stopped: stopped.clone(),
        self_test,
        raise,
        clipboard: low_tui::clipboard::system(),
        // A few frames: the first may come before the system says which monitor it is on.
        placing: 30,
        update_at_exit,
    };
    let mut options = eframe::NativeOptions {
        // The app makes Cut, Copy and Paste from the keys itself (`crate::paste`).
        clipboard_shortcuts: false,
        ..native_options("LOW", size, renderer)
    };
    if app.self_test.is_some() {
        // A window the system stops drawing (covered by another, say) stops the self-test,
        // which counts frames: its window stays in front, and only its window.
        options.viewport = options
            .viewport
            .with_window_level(egui::WindowLevel::AlwaysOnTop)
            .with_active(true);
    }
    let result = eframe::run_native("LOW", options, Box::new(move |_cc| Ok(Box::new(app))));
    stop(&stopped, rt.handle(), &host, update_at_exit);
    result.map_err(|e| anyhow::anyhow!("cannot open the window: {e}"))
}

// ---------------------------------------------------------------------------------------
// `--self-test`

fn rss_mb() -> Option<f64> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut sys = System::new().ok()?;
    let pid = Pid::from_u32(std::process::id());
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    sys.process(pid)
        .map(|p| p.memory() as f64 / (1024.0 * 1024.0))
}

/// `low-app --self-test`: the app's shell in a real window, with a host whose sessions
/// talk to a scripted model on 127.0.0.1 (`crate::selftest`). It opens a session, sends a
/// message, counts the redraws while the reply is read and streamed, holds the workspace
/// and each case asked for still, counts shadows in low-memory mode, then prints one line
/// of JSON (`low_view::selftest::Report` and egui's own fields). It fails when the report
/// does.
fn self_test(
    rt: &tokio::runtime::Runtime,
    process_start: Instant,
    cases: Vec<low_view::selftest::Case>,
) -> anyhow::Result<ExitCode> {
    let home = std::env::temp_dir().join(format!("low-app-self-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project = home.join("project");
    std::fs::create_dir_all(&project)?;
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    // A default model, so the app opens on the workspace rather than onboarding.
    config::edit::set_string(&paths, None, "default_model", "mock/self-test")?;
    let cfg = config::load_user(&paths)?;
    let url = rt.block_on(crate::selftest::serve())?;
    let mut hc = HostConfig::new(paths.clone());
    hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
        Ok::<Target, anyhow::Error>(crate::selftest::target(&url))
    }));
    let (host, events) = {
        let _guard = rt.enter();
        Host::start(hc)
    };
    let project = host.add_project(&project)?;
    let mut shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            // No keychain and no hardware probe: nothing outside the test folder is read.
            setup: Arc::new(
                Setup::new(paths.clone(), Keys::with_store(&paths, None)).with_machine(Machine {
                    free_mib: 0,
                    about: "self-test".into(),
                }),
            ),
            picker: Arc::new(crate::effects::NoPicker),
            // The self-test plays the launch animation only in its `launch` case.
            options: ShellOptions {
                intro: false,
                ..shell_options(&paths, &cfg)
            },
            state_file: Some(persist::path(&paths)),
        },
    );
    // What "+ New session" does.
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(
        project.id.clone(),
    ))));
    let report = Arc::new(Mutex::new(None));
    let (render, render_name) = renderer(cfg.app.renderer);
    let watch = Arc::new(Mutex::new(Watch::new(Instant::now())));
    let ctx = Arc::new(Mutex::new(None));
    watchdog(watch.clone(), ctx.clone(), report.clone(), home.clone())?;
    let st = SelfTest {
        driver: crate::selftest::Driver::new(
            process_start,
            render_name,
            cases,
            project.id,
            Box::new(rss_mb),
        ),
        report: report.clone(),
        watch,
        ctx,
    };
    let result = run_shell(shell, None, render, rt, host, Some(st), Raise::default());
    let _ = std::fs::remove_dir_all(&home);
    result?;
    match report.lock().unwrap().take() {
        Some((line, ok)) => {
            println!("{line}");
            Ok(if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            })
        }
        None => {
            eprintln!("low-app: the self-test window closed before the test finished");
            Ok(ExitCode::from(1))
        }
    }
}

/// The self-test in the window: the driver, and where its line goes once it is done.
struct SelfTest {
    driver: crate::selftest::Driver,
    /// The report's line and whether it passed.
    report: Arc<Mutex<Option<(String, bool)>>>,
    /// When a frame last reached the driver, for the watchdog.
    watch: Arc<Mutex<Watch>>,
    /// The window's context, once it has drawn, for the watchdog's nudge.
    ctx: Arc<Mutex<Option<egui::Context>>>,
}

impl SelfTest {
    fn after_frame(&mut self, shell: &mut Shell, ctx: &egui::Context, took: Duration) {
        if self.driver.done() {
            return;
        }
        {
            let mut slot = self.ctx.lock().unwrap();
            if slot.is_none() {
                *slot = Some(ctx.clone());
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            }
        }
        self.driver.after_frame(shell, ctx, took);
        self.watch
            .lock()
            .unwrap()
            .progress(Instant::now(), self.driver.at());
        if let Some(line) = self.driver.finished() {
            let ok = self.driver.report().ok;
            *self.report.lock().unwrap() = Some((line.to_string(), ok));
        }
    }
}

/// Watch the self-test's window from a thread of its own: a window that draws nothing for
/// a while is brought to the front and asked for a frame, and one that still draws nothing
/// ends the run with a stalled line (`selftest::stalled_line`) and exit code 1, never a
/// silent hang.
fn watchdog(
    watch: Arc<Mutex<Watch>>,
    ctx: Arc<Mutex<Option<egui::Context>>>,
    report: Arc<Mutex<Option<(String, bool)>>>,
    home: PathBuf,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("self-test watchdog".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(500));
                if report.lock().unwrap().is_some() {
                    return;
                }
                let verdict = watch.lock().unwrap().check(Instant::now());
                match verdict {
                    Verdict::Fine => {}
                    Verdict::Nudge => {
                        if let Some(ctx) = ctx.lock().unwrap().as_ref() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                            ctx.request_repaint();
                        }
                    }
                    Verdict::Stalled { at, seconds } => {
                        println!("{}", stalled_line(&at, seconds));
                        eprintln!(
                            "low-app: the self-test window drew nothing for {seconds} s at {at}"
                        );
                        let _ = std::fs::remove_dir_all(&home);
                        std::process::exit(1);
                    }
                }
            }
        })
        .map(|_| ())
}

const HELP: &str = "LOW: an AI agent harness that runs well on low-end machines.

Usage: low-app [OPTIONS] [FOLDER | low://LINK]

  FOLDER              a project folder to open and start a session in
  low://LINK          what a link opens: low://session/ID, low://project/PATH or
                      low://open?project=PATH&session=ID; other links bring LOW forward
  -m, --model MODEL   provider/model for new sessions (default: default_model in config.toml)
  -r, --resume ID     open a saved session (of FOLDER's project, when FOLDER is given)
      --owned-server MODEL
                      adopt the running server of a local model, as if this app started it
      --self-test     open a scripted session, print timings and memory as JSON, exit
      --case NAME     with --self-test: also hold a screen still and count its frames
                      (workspace, terminal, models, settings, usage, background,
                      settle, review, launch, attach, attach_drop, agents, or all;
                      repeatable)
  -V, --version       print the version
  -h, --help          print this help

LOW_RENDERER=glow|wgpu picks the renderer; otherwise [app] renderer in config.toml does.";

/// Low-memory mode for the host: `[app] low_memory`, or on at 8 GB or less when it is
/// `auto` (ui-spec.md 10.3).
fn low_memory(app: &config::AppConfig, total_ram_mib: Option<u64>) -> bool {
    match app.low_memory {
        config::LowMemory::On => true,
        config::LowMemory::Off => false,
        config::LowMemory::Auto => total_ram_mib.is_some_and(|m| m > 0 && m <= 8 * 1024),
    }
}

/// The current folder, when it looks like a project: not `/` from the Dock, not home, nor
/// any other very broad folder (`low_core::project::is_broad`).
fn useful_cwd() -> Option<PathBuf> {
    let d = std::env::current_dir().ok()?;
    (!low_core::project::is_broad(&d)).then_some(d)
}

/// The `low-app` program.
pub fn main(args: Vec<String>, process_start: Instant) -> anyhow::Result<ExitCode> {
    let mut model_arg = None;
    let mut folder: Option<PathBuf> = None;
    let mut resume = None;
    let mut owned_server = None;
    let mut at = None;
    let mut test = false;
    let mut case_names = Vec::new();
    // A `low://` link the system opened LOW with (the desktop entry's `%u`).
    let mut link: Option<Started> = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-V" | "--version" => {
                println!("low-app {}", env!("CARGO_PKG_VERSION"));
                return Ok(ExitCode::SUCCESS);
            }
            "-h" | "--help" => {
                println!("{HELP}");
                return Ok(ExitCode::SUCCESS);
            }
            "--self-test" => test = true,
            "--case" => case_names.push(it.next().context("--case needs a case name")?),
            "-m" | "--model" => model_arg = Some(it.next().context("--model needs a value")?),
            "-r" | "--resume" => {
                resume = Some(SessionId(it.next().context("--resume needs a session id")?));
            }
            "--owned-server" => {
                owned_server = Some(it.next().context("--owned-server needs a model id")?);
            }
            s if s.starts_with('-') => anyhow::bail!("unknown option `{s}` (see --help)"),
            s => match fx_ipc::link(s) {
                Some(l) => link = Some(l),
                None => folder = Some(PathBuf::from(s)),
            },
        }
    }
    // What a link names, unless the arguments named it already. A folder it names that is
    // not there is left out: a link never stops the app from opening.
    if let Some(l) = link {
        if resume.is_none() {
            at = l.at;
        }
        resume = resume.or(l.resume);
        if folder.is_none() {
            folder = l.folder.filter(|f| {
                let there = f.is_dir();
                if !there {
                    eprintln!(
                        "low-app: the link names {}, which is not there",
                        f.display()
                    );
                }
                there
            });
        }
    }
    // Opened again after an update: the old app finishes exiting first, so that it is not
    // the one `fx_ipc::forward` hands this start to. Before any thread starts.
    low_core::update::wait_for_restart();
    low_core::update::set_frontend(low_core::update::Frontend::App);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let cases = low_view::selftest::cases_from(&case_names).map_err(anyhow::Error::msg)?;
    if !cases.is_empty() && !test {
        anyhow::bail!("--case goes with --self-test");
    }
    if test {
        return self_test(&rt, process_start, cases);
    }

    let paths = Paths::resolve();
    let cfg = match config::load_user(&paths) {
        Ok(c) => c,
        Err(e) => {
            show_message("LOW cannot read its settings", e.to_string())?;
            return Ok(ExitCode::from(1));
        }
    };
    let folder = folder
        .map(|f| {
            low_types::fs::canonicalize(&f).with_context(|| format!("cannot open {}", f.display()))
        })
        .transpose()?;
    let started = Started {
        folder: folder.clone(),
        resume,
        owned_server,
        at,
    };
    // Another app runs already: it takes what this one was started with.
    if fx_ipc::forward(&rt, &paths, &started) {
        return Ok(ExitCode::SUCCESS);
    }
    // Onboarding when there is no config.toml or no default model in it.
    let has_model = paths.config_file().exists() && cfg.default_model.is_some();
    // Keys live in the OS keychain (unless `[secrets] store = "file"` or LOW_KEYCHAIN=off);
    // it is not touched until a key is needed.
    low_core::secrets::use_os_keychain(&paths);
    let mut hc = HostConfig::new(paths.clone());
    hc.low_memory = low_memory(&cfg.app, crate::effects::total_ram_mib());
    let (host, events) = {
        let _guard = rt.enter();
        Host::start(hc)
    };
    let state_file = persist::path(&paths);
    let saved = persist::load(&state_file);
    let mut model = AppModel::new(has_model);
    model.new_session_model = model_arg;
    if !has_model {
        model.onboarding.project.path = folder.clone().or_else(useful_cwd);
    }
    let mut shell = Shell::new(
        model,
        &saved,
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), Keys::new(&paths))),
            picker: Arc::new(NativePicker),
            options: shell_options(&paths, &cfg),
            state_file: Some(state_file),
        },
    );
    // The first terminal view of the run plays the terminal's launch when it is due.
    shell.allow_terminal_intro(true);
    // "Updated to LOW X.", once, after the update this start finished.
    if let Some(r) = host.take_update_result() {
        shell.dispatch(AppAction::Ui(UiAction::Settings(
            low_view::app::settings::SettingsAction::Updated(r),
        )));
    }
    let raise = Raise::default();
    if started.resume.is_some() || started.owned_server.is_some() {
        // As a running app takes it: the server adopted, the session opened.
        if let Some(request) = started.request() {
            fx_ipc::serve_request(&host, &shell.bus(), &raise, request);
        }
    } else if has_model && let Some(f) = folder {
        // As if picked with "Open folder…": add it and start a session there.
        shell.dispatch(AppAction::Done(Outcome::FolderPicked(Some(f))));
    }
    // `low app` and `/app` reach this app while it runs.
    let _listener = fx_ipc::listen(
        rt.handle(),
        &paths,
        host.clone(),
        shell.bus(),
        raise.clone(),
    );
    let render = renderer(cfg.app.renderer).0;
    run_shell(shell, saved.window, render, &rt, host, None, raise)?;
    Ok(ExitCode::SUCCESS)
}
