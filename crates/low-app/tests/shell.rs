//! The app shell, driven headlessly through its accessibility tree against a real host
//! whose sessions talk to scripted models, whose key checks go to a small local server
//! standing in for the providers, and whose keychain is in memory. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::effects::Picker;
use low_app::setup::Setup;
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::{Keys, MemoryKeyStore};
use low_core::setup::Endpoints;
use low_core::wiring::{ModelRequest, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{ProjectId, ProviderKind, SessionStatus};
use low_view::app::{AppAction, AppModel, PaletteAction, SavedState, UiAction};
use low_view::palette::Target as Run;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Picks the same folder every time.
struct FakePicker(PathBuf);

impl Picker for FakePicker {
    fn pick_folder(&self) -> Option<PathBuf> {
        Some(self.0.clone())
    }
    fn pick_model_file(&self) -> Option<PathBuf> {
        None
    }
}

/// The key the fake Anthropic API accepts.
const GOOD_KEY: &str = "sk-ant-test";

/// A stand-in for the providers' APIs: Anthropic's model list, which answers only to
/// [`GOOD_KEY`]. It records `path key` for every request.
async fn fake_providers(seen: Arc<Mutex<Vec<String>>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&req).into_owned();
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                let key = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim().eq_ignore_ascii_case("x-api-key").then(|| v.trim())
                    })
                    .unwrap_or("")
                    .to_string();
                seen.lock().unwrap().push(format!("{path} {key}"));
                let (status, body) = if path.starts_with("/v1/models") && key == GOOD_KEY {
                    (
                        "200 OK",
                        r#"{"data":[{"id":"claude-haiku-5-5"},{"id":"claude-opus-5-5"}]}"#,
                    )
                } else {
                    ("401 Unauthorized", r#"{"error":"bad key"}"#)
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    url
}

fn mock_target(replies: Vec<MockReply>) -> Target {
    Target {
        provider: Arc::new(MockProvider::new(replies)),
        model: "demo".into(),
        kind: ProviderKind::Mock,
        label: "mock/demo".into(),
        thinking: None,
        sampling: Default::default(),
        window: 32_768,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    }
}

fn test_machine() -> Machine {
    Machine {
        free_mib: 8_000,
        about: "a test machine".into(),
    }
}

/// A temporary LOW_HOME, a runtime, the fake providers, an in-memory keychain and a host.
/// Sessions get the scripts in order.
struct Env {
    home: PathBuf,
    paths: Paths,
    host: Host,
    events: Option<tokio::sync::mpsc::UnboundedReceiver<low_types::AppEvent>>,
    keychain: Arc<MemoryKeyStore>,
    rt: tokio::runtime::Runtime,
}

impl Env {
    fn new(tag: &str, scripts: Vec<Vec<MockReply>>) -> Self {
        let home = std::env::temp_dir().join(format!("low-app-shell-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let providers = rt.block_on(fake_providers(seen.clone()));
        let keychain = Arc::new(MemoryKeyStore::new());
        let scripts = Arc::new(Mutex::new(scripts));
        let n = Arc::new(AtomicUsize::new(0));
        let mut hc = HostConfig::new(paths.clone());
        hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
            let i = n.fetch_add(1, Ordering::SeqCst);
            let script = scripts.lock().unwrap().get(i).cloned().unwrap_or_default();
            Ok(mock_target(script))
        }));
        hc.endpoints = Endpoints::all_at(&providers);
        hc.key_store = Some(keychain.clone());
        hc.machine = Some(test_machine());
        let (host, events) = {
            let _g = rt.enter();
            Host::start(hc)
        };
        Self {
            home,
            paths,
            host,
            events: Some(events),
            keychain,
            rt,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let p = self.home.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn shell(&mut self, model: AppModel, picked: PathBuf, state_file: Option<PathBuf>) -> Shell {
        self.shell_with(model, picked, state_file, false)
    }

    /// [`Env::shell`], with `intro` as a cold launch decides it.
    fn shell_with(
        &mut self,
        model: AppModel,
        picked: PathBuf,
        state_file: Option<PathBuf>,
        intro: bool,
    ) -> Shell {
        // The same keychain as the host's, and no environment variables.
        let keys = Keys::with_store(&self.paths, Some(self.keychain.clone())).with_env(|_| None);
        Shell::new(
            model,
            &SavedState::default(),
            ShellParts {
                host: self.host.clone(),
                host_events: self.events.take().expect("one shell per host"),
                rt: self.rt.handle().clone(),
                setup: Arc::new(Setup::new(self.paths.clone(), keys).with_machine(test_machine())),
                picker: Arc::new(FakePicker(picked)),
                options: ShellOptions {
                    theme: low_view::theme::low_dark(),
                    themes_dir: self.home.join("themes"),
                    prefs: Default::default(),
                    prefs_file: self.home.join("ui.toml"),
                    auto_allowed: false,
                    intro,
                },
                state_file,
            },
        )
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.rt.block_on(self.host.shutdown());
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn harness(shell: Shell) -> Harness<'static, Shell> {
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        // A theme's fade can take a slow runner 14 frames to settle (Windows, once).
        .with_max_steps(32)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell)
}

/// Draw frames until `ready` holds (the host and the sessions answer on other threads).
/// It returns as soon as `ready` holds; the bound is for a loaded CI runner, where the
/// host's answer took longer than ten seconds once (a rewind's toasts on macOS).
fn wait(h: &mut Harness<'_, Shell>, what: &str, ready: impl Fn(&Harness<'_, Shell>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        h.run();
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn root_repaint_delay(h: &Harness<'_, Shell>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

fn has_text(h: &Harness<'_, Shell>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// A session row in the sidebar says it waits for the user's approval.
fn row_needs_approval<S>(h: &Harness<'_, S>) -> bool {
    h.query_all_by(|n| {
        n.role() == Role::Row && n.value().is_some_and(|v| v.starts_with("Needs approval"))
    })
    .next()
    .is_some()
}

/// The sidebar's row of a session, by its title.
fn row<'h, S>(h: &'h Harness<'_, S>, title: &'h str) -> Option<egui_kittest::Node<'h>> {
    h.query_all_by_role_and_label(Role::Row, title).next()
}

/// Shown as text (the transcript and the header), not as a button (the sidebar).
fn shown_as_text(h: &Harness<'_, Shell>, text: &str) -> bool {
    let text = text.to_string();
    h.query_all_by(move |n| n.role() == Role::Label && n.value().is_some_and(|v| v.contains(&text)))
        .next()
        .is_some()
}

fn project_id(host: &Host, path: &Path) -> ProjectId {
    let path = low_types::fs::canonicalize(path).unwrap();
    host.projects()
        .into_iter()
        .find(|p| p.path == path)
        .expect("project added")
        .id
}

/// Send a message in the session on screen, as typing it and pressing Send does.
fn send(h: &mut Harness<'_, Shell>, text: &str) {
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput).type_text(text);
    h.run();
    h.get_by_label("Send").click();
    h.run();
}

#[test]
fn sidebar_shows_needs_approval_and_switching_shows_the_right_session() {
    let write = MockReply::tool(
        "call-1",
        "write",
        serde_json::json!({"path": "notes.txt", "content": "hello"}),
    );
    let mut env = Env::new(
        "switch",
        vec![
            vec![write, MockReply::text("written")],
            vec![MockReply::text("hello from beta")],
        ],
    );
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let alpha = env.folder("alpha");
    let beta = env.folder("beta");
    env.host.add_project(&alpha).unwrap();
    env.host.add_project(&beta).unwrap();
    let (pa, pb) = (project_id(&env.host, &alpha), project_id(&env.host, &beta));
    let mut shell = env.shell(AppModel::new(true), alpha.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pa.clone()))));
    let mut h = harness(shell);
    wait(&mut h, "the alpha session", |h| {
        h.query_by_label("Send").is_some()
    });
    let a = h.state().model().active.clone().unwrap();
    send(&mut h, "make a notes file");
    wait(&mut h, "the approval", row_needs_approval);
    assert_eq!(h.state().model().status(&a), SessionStatus::NeedsApproval);

    // A second session in the other project; the first keeps waiting in the background.
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pb.clone()))));
    wait(&mut h, "the beta session", |h| {
        h.state().model().active.as_ref().is_some_and(|x| *x != a)
            && h.query_by_label("Send").is_some()
    });
    let b = h.state().model().active.clone().unwrap();
    send(&mut h, "say hello");
    wait(&mut h, "beta's reply", |h| has_text(h, "hello from beta"));
    assert!(
        row_needs_approval(&h),
        "the sidebar still shows the waiting session"
    );
    assert!(
        !shown_as_text(&h, "make a notes file"),
        "alpha is not on screen"
    );
    // A draft typed in beta (not sent) stays with beta.
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("a draft for beta");
    h.run();

    // Ctrl+Tab goes back to alpha, with its own transcript and its approval. The key goes
    // to the shell, not into the focused composer.
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Tab);
    wait(&mut h, "alpha on screen", |h| {
        h.state().model().active.as_ref() == Some(&a)
    });
    assert!(shown_as_text(&h, "make a notes file"));
    assert!(!shown_as_text(&h, "hello from beta"));
    assert!(
        h.query_by_label("Allow once").is_some(),
        "its approval is shown"
    );
    let header = h.state().model().heading().unwrap();
    assert_eq!(header, ("alpha".into(), "make a notes file".into()));
    // Waiting for the user, nothing moves: no timer, no spinner, no frames.
    std::thread::sleep(Duration::from_millis(300));
    h.run();
    h.run();
    assert_eq!(root_repaint_delay(&h), Duration::MAX);

    // Clicking beta's row in the sidebar switches back.
    wait(&mut h, "beta's title", |h| row(h, "say hello").is_some());
    row(&h, "say hello").unwrap().click();
    wait(&mut h, "beta on screen", |h| {
        h.state().model().active.as_ref() == Some(&b)
    });
    assert!(shown_as_text(&h, "hello from beta"));
    assert!(!shown_as_text(&h, "make a notes file"));
    assert_eq!(
        h.get_by_role(Role::MultilineTextInput)
            .accesskit_node()
            .value()
            .as_deref(),
        Some("a draft for beta"),
        "the draft survived the switch"
    );
}

/// The app starts on the user's `[keys]` of config.toml, and a user command
/// (`<config>/commands/*.md`) typed in the composer sends its text.
#[test]
fn the_shell_starts_on_the_users_keys_and_sends_a_user_command_expanded() {
    use low_view::keymap::{Action, Chord};
    let mut env = Env::new("keys", vec![vec![MockReply::text("looked")]]);
    std::fs::create_dir_all(&env.paths.config).unwrap();
    std::fs::write(
        env.paths.config_file(),
        "default_model = \"mock/demo\"\n\n[app]\ntool_steps = \"each\"\nwrap_code = true\n\n\
         [keys]\n# The sidebar on Ctrl+Alt+Y.\n\"view.sidebar\" = \"ctrl+alt+y\"\n",
    )
    .unwrap();
    std::fs::create_dir_all(env.paths.commands_dir()).unwrap();
    std::fs::write(
        env.paths.commands_dir().join("review.md"),
        "---\ndescription: review a file\nargument-hint: <file>\n---\nReview $ARGUMENTS for bugs.\n",
    )
    .unwrap();
    env.host.reload_config().unwrap();
    let alpha = env.folder("alpha");
    env.host.add_project(&alpha).unwrap();
    let pa = project_id(&env.host, &alpha);
    let mut shell = env.shell(AppModel::new(true), alpha.clone(), None);
    let keymap = &shell.model().keymap;
    let ctrl_alt_y = Chord::parse("ctrl+alt+y").unwrap();
    assert_eq!(keymap.action(ctrl_alt_y), Some(Action::ViewSidebar));
    assert_eq!(keymap.chords(Action::ViewSidebar), [ctrl_alt_y]);

    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pa))));
    let mut h = harness(shell);
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    // The transcript takes Settings › Appearance from `[app]`.
    let settings = h.state_mut().active_view().unwrap().transcript_settings();
    assert_eq!(settings.tool_steps, config::ToolSteps::Each);
    assert!(settings.wrap_code);
    send(&mut h, "/review src/lib.rs");
    wait(&mut h, "the reply", |h| has_text(h, "looked"));
    assert!(shown_as_text(&h, "Review src/lib.rs for bugs."));
    assert!(!shown_as_text(&h, "/review src/lib.rs"));

    // The palette lists it; it takes an argument, so it waits in the composer for one.
    let id = h.state().model().active.clone().unwrap();
    assert_eq!(
        h.state().model().user_commands.get(&id).cloned(),
        Some(vec![("/review".to_string(), "review a file".to_string())])
    );
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Run(
            Run::UserCommand("/review".into()),
        ))));
    h.run();
    h.run();
    assert_eq!(
        h.get_by_role(Role::MultilineTextInput)
            .accesskit_node()
            .value()
            .as_deref(),
        Some("/review ")
    );
}

/// "Open logs" and a project's "Show in the file manager" go to the system's file manager,
/// never to the web browser (which egui opens even a `file:` address in). The file manager
/// is a recorder here, so nothing is launched.
#[test]
fn folders_are_shown_in_the_file_manager_not_the_browser() {
    let mut env = Env::new("reveal", vec![]);
    let dir = env.folder("proj");
    env.host.add_project(&dir).unwrap();
    let id = project_id(&env.host, &dir);
    let mut shell = env.shell(AppModel::new(true), dir.clone(), None);
    let shown: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let log = shown.clone();
    let record: low_app::effects::PathFn = Arc::new(move |p: &Path| {
        log.lock().unwrap().push(p.to_path_buf());
        Ok(())
    });
    shell.set_files(low_app::effects::Files {
        open: record.clone(),
        reveal: record,
    });
    let mut h = harness(shell);
    wait(&mut h, "the project", |h| {
        h.state().model().project(&id).is_some()
    });
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::RevealProject(id.clone())));
    h.state_mut().dispatch(AppAction::Ui(UiAction::OpenLogs));
    h.run();
    let browsed: Vec<String> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    assert!(browsed.is_empty(), "not through the browser: {browsed:?}");
    let shown = shown.lock().unwrap().clone();
    let project = low_types::fs::canonicalize(&dir).unwrap();
    assert_eq!(
        shown,
        [project, env.paths.logs_dir()],
        "the project's folder, then the logs folder"
    );
}

#[test]
fn an_idle_shell_requests_no_repaint() {
    let mut env = Env::new("idle", vec![vec![MockReply::text("done")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("idle-project");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let mut shell = env.shell(AppModel::new(true), p.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    let mut h = harness(shell);
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    send(&mut h, "hello");
    wait(&mut h, "the reply", |h| {
        has_text(h, "done") && h.query_by_label("Stop").is_none()
    });
    // Let the last status changes (drawn at most 4 times a second) arrive.
    std::thread::sleep(Duration::from_millis(400));
    h.run();
    let frames = h.run();
    assert!(frames <= 2, "settled after {frames} frames");
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "no repaint scheduled while idle"
    );

    // The inspector shows the session's own state in its pane.
    assert!(
        h.query_all_by_role_and_label(Role::TabList, "Inspector")
            .next()
            .is_none(),
        "closed until the session changes a file"
    );
    h.key_press_modifiers(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::B,
    );
    h.run();
    assert!(
        h.query_all_by_role_and_label(Role::TabList, "Inspector")
            .next()
            .is_some()
    );
    assert!(
        h.query_all_by(|n| n.value().as_deref() == Some("No changes yet"))
            .next()
            .is_some(),
        "the Changes tab of this session"
    );
}

/// The shell in a harness drawing 60 frames a second, as a display does.
fn sixty(shell: Shell) -> Harness<'static, Shell> {
    Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_step_dt(1.0 / 60.0)
        .with_max_steps(1)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell)
}

/// The launch (ui-spec.md 6.14): the shell starts with the launch animation when told to,
/// draws it over its first frames at the display's rate, and drops it when it ends, within
/// `intro_max_ms`, leaving nothing live.
#[test]
fn the_launch_animation_runs_from_the_first_frame_and_ends() {
    let mut env = Env::new("intro", Vec::new());
    let p = env.folder("intro-project");
    let mut shell = env.shell(AppModel::new(true), p, None);
    assert!(!shell.intro_live());
    shell.start_intro();
    assert!(shell.intro_live(), "it runs before the first frame");
    let mut h = sixty(shell);
    // 60 frames a second (the harness's clock): it ends by the launch's budget.
    let budget = (low_view::selftest::LAUNCH_MAX_MS / 1000.0 * 60.0) as usize;
    let mut frames = 0;
    while h.state().intro_live() {
        h.step();
        frames += 1;
        assert!(frames <= budget, "still running after {frames} frames");
    }
    assert!(
        frames > 60,
        "it plays for more than a second ({frames} frames)"
    );
    h.step();
    assert_eq!(low_app::ui::motion::Motion::last_live(&h.ctx).count(), 0);
    assert!(
        h.query_all_by_role_and_label(Role::Status, "LOW")
            .next()
            .is_some(),
        "the brand row it docked into"
    );
}

/// A cold launch's intro, with `[app] intro = "once"`, records the minor version it
/// played in `ui.toml`, so the next launch skips it; the self-test's replay records nothing.
#[test]
fn a_cold_launch_records_that_the_once_intro_played() {
    for cold in [true, false] {
        let mut env = Env::new("intro-once", Vec::new());
        config::edit::set_string(&env.paths, Some("app"), "intro", "once").unwrap();
        env.host.reload_config().unwrap();
        let p = env.folder("intro-once-project");
        let prefs_file = env.home.join("ui.toml");
        let mut shell = env.shell_with(AppModel::new(true), p, None, cold);
        if !cold {
            shell.start_intro();
        }
        let mut h = sixty(shell);
        h.step();
        h.key_press(egui::Key::A);
        let mut frames = 0;
        while h.state().intro_live() {
            h.step();
            frames += 1;
            assert!(frames <= 9, "{cold}: still running");
        }
        let prefs = low_view::UiPrefs::load(&prefs_file);
        let seen = prefs.intro_seen.as_deref();
        if cold {
            let minor = low_view::prefs::minor_version(env!("CARGO_PKG_VERSION"));
            assert_eq!(seen, Some(minor));
            assert!(!low_app::ui::intro::due(&env.host.config().app, &prefs));
        } else {
            assert_eq!(seen, None, "the self-test's replay");
        }
    }
}

/// A key during the launch ends it within 120 ms (8 frames at 60 a second).
#[test]
fn a_key_ends_the_launch_animation_early() {
    let mut env = Env::new("intro-key", Vec::new());
    let p = env.folder("intro-key-project");
    let mut shell = env.shell(AppModel::new(true), p, None);
    shell.start_intro();
    let mut h = sixty(shell);
    for _ in 0..10 {
        h.step();
    }
    h.key_press(egui::Key::A);
    let mut frames = 0;
    while h.state().intro_live() {
        h.step();
        frames += 1;
        assert!(frames <= 9, "still running {frames} frames after the key");
    }
}

/// "Rewind to here" opens the one rewind dialog, the inspector's; rewinding over a draft
/// keeps the draft and offers the old message in a toast, whose button inserts it; a toast
/// says it was rewound (ui-spec.md 6.10).
#[test]
fn a_rewind_over_a_draft_offers_the_old_message() {
    let mut env = Env::new("rewind", vec![vec![MockReply::text("added")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("rewound");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let mut shell = env.shell(AppModel::new(true), p.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    let mut h = harness(shell);
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    send(&mut h, "Now add a test");
    wait(&mut h, "the reply", |h| {
        has_text(h, "added") && h.query_by_label("Stop").is_none()
    });
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("half typed");
    h.run();
    let bubble = h
        .query_all_by_value("Now add a test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .expect("the bubble")
        .rect();
    h.hover_at(bubble.center());
    h.run();
    h.get_by_label("Rewind to here").click();
    wait(&mut h, "the rewind dialog", |h| {
        h.query_by_label("Rewind to this message?").is_some()
    });
    h.get_by_role_and_label(Role::Button, "Rewind").click();
    wait(&mut h, "the toasts", |h| {
        h.query_by_label("Insert the old message").is_some()
    });
    assert!(has_text(&h, "Rewound"), "a toast says it was rewound");
    assert!(has_text(&h, "Your draft was kept"));
    let draft = |h: &Harness<'_, Shell>| {
        h.get_by_role(Role::MultilineTextInput)
            .accesskit_node()
            .value()
            .unwrap_or_default()
    };
    assert_eq!(draft(&h), "half typed", "the draft stays");
    h.get_by_label("Insert the old message").click();
    h.run();
    h.run();
    assert_eq!(draft(&h), "half typed Now add a test ");
}

/// A session's problem shows as its banner, whose buttons do what they say; config.toml
/// that does not read shows as the error app banner (ui-spec.md 6.11).
#[test]
fn problems_show_their_banners_and_buttons() {
    use low_types::{Event, SessionProblem};
    use low_view::app::{Route, SettingsSection};
    let mut env = Env::new("problems", vec![vec![MockReply::text("hi")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("troubled");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let mut shell = env.shell(AppModel::new(true), p.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    let mut h = harness(shell);
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    let problem = |h: &mut Harness<'_, Shell>, p: Option<SessionProblem>| {
        h.state_mut()
            .active_view()
            .unwrap()
            .apply(&Event::Problem(p));
        h.run();
        h.run();
    };
    problem(
        &mut h,
        Some(SessionProblem::KeyRejected {
            provider: "anthropic".into(),
            status: Some(401),
        }),
    );
    assert!(has_text(&h, "Anthropic rejected the key (401)."));
    h.get_by_role_and_label(Role::Button, "Open Providers")
        .click();
    h.run();
    assert_eq!(
        h.state().model().route,
        Route::Settings(SettingsSection::Providers)
    );
    h.state_mut().dispatch(AppAction::Ui(UiAction::LeaveRoute));
    h.run();

    // The folder is gone: the composer cannot send, and the project can be removed.
    problem(
        &mut h,
        Some(SessionProblem::FolderMissing {
            path: "/nowhere/api".into(),
        }),
    );
    assert!(has_text(&h, "The folder /nowhere/api was not found."));
    assert!(
        h.get_by_role(Role::MultilineTextInput)
            .accesskit_node()
            .is_disabled()
    );
    h.get_by_role_and_label(Role::Button, "Remove the project")
        .click();
    h.run();
    assert!(has_text(&h, "from LOW?"), "asked first");
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    problem(&mut h, None);
    assert!(!has_text(&h, "was not found"));

    // config.toml does not read: the host says so after a reload.
    let good = std::fs::read_to_string(env.paths.config_file()).unwrap();
    std::fs::write(env.paths.config_file(), format!("{good}\nwrap_code = [\n")).unwrap();
    assert!(env.host.reload_config().is_err());
    wait(&mut h, "the config banner", |h| {
        has_text(h, "config.toml has an error")
    });
    assert!(
        h.query_by_role_and_label(Role::Button, "Open config.toml")
            .is_some()
    );
    // Fixed, "Reload" reads it again and the banner goes.
    std::fs::write(env.paths.config_file(), good).unwrap();
    h.get_by_role_and_label(Role::Button, "Reload").click();
    wait(&mut h, "the banner to go", |h| {
        h.state().model().config_problem.is_none()
    });
}

#[test]
fn open_sessions_and_the_layout_survive_a_restart() {
    let mut env = Env::new(
        "restart",
        vec![vec![MockReply::text("one")], vec![MockReply::text("two")]],
    );
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("kept");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let state_file = low_app::persist::path(&env.paths);
    let mut shell = env.shell(AppModel::new(true), p.clone(), Some(state_file.clone()));
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid.clone()))));
    let mut h = harness(shell);
    wait(&mut h, "the first session", |h| h.state().view_count() == 1);
    // Something said in it, so it is a session and not a draft New session discards.
    let said = |h: &mut Harness<'_, Shell>, text: &str| {
        h.state_mut().active_view().unwrap().send_user_text(text);
        wait(h, "the reply", |h| {
            let id = h.state().model().active.clone().unwrap();
            !h.state().model().is_draft(&id)
        });
    };
    said(&mut h, "first");
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pid.clone()))));
    wait(&mut h, "the second session", |h| {
        h.state().view_count() == 2
    });
    said(&mut h, "second");
    h.get_by_role_and_label(Role::Button, "Sidebar").click();
    h.run();
    let model = h.state().model();
    let (open, active) = (
        model.open.iter().map(|o| o.id.clone()).collect::<Vec<_>>(),
        model.active.clone(),
    );
    h.state_mut().finish();
    drop(h);

    let saved = low_app::persist::load(&state_file);
    assert_eq!(
        saved.open.iter().map(|o| o.id.clone()).collect::<Vec<_>>(),
        open
    );
    assert_eq!(saved.active, active);
    assert!(!saved.sidebar.visible);
    // The next start lists both and resumes only the one on screen.
    let mut next = AppModel::new(true);
    let fx = next.start(&saved);
    assert_eq!(next.open.len(), 2);
    assert_eq!(
        fx.len(),
        3,
        "load the projects and the models to choose, resume the active session: {fx:?}"
    );
    assert!(!next.layout.sidebar.visible);
}

/// New session opens a draft: New session again shows it, leaving it discards it, and
/// nothing of it is written or listed.
#[test]
fn a_new_session_is_a_draft_until_something_is_said() {
    let mut env = Env::new("draft", vec![vec![MockReply::text("hi")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let a = env.folder("alpha");
    let b = env.folder("beta");
    env.host.add_project(&a).unwrap();
    env.host.add_project(&b).unwrap();
    let (pa, pb) = (project_id(&env.host, &a), project_id(&env.host, &b));
    let host = env.host.clone();
    let shell = env.shell(AppModel::new(true), a.clone(), None);
    let mut h = harness(shell);
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pa.clone()))));
    wait(&mut h, "the draft", |h| h.state().view_count() == 1);
    let first = h.state().model().active.clone().unwrap();
    assert!(h.state().model().is_draft(&first));
    // Again: the same draft.
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pa.clone()))));
    h.run();
    assert_eq!(h.state().model().active, Some(first.clone()));
    assert_eq!(h.state().view_count(), 1);
    // Elsewhere: the draft goes, and a new one opens there.
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pb.clone()))));
    wait(&mut h, "the other draft", |h| {
        h.state()
            .model()
            .active
            .as_ref()
            .is_some_and(|a| *a != first)
            && h.state().view_count() == 1
    });
    assert!(h.state().model().open_row(&first).is_none());
    assert!(host.sessions(&pa).is_empty(), "nothing listed");
    // Said something: a session, listed with its row.
    let second = h.state().model().active.clone().unwrap();
    h.state_mut()
        .active_view()
        .unwrap()
        .send_user_text("fix the parser");
    wait(&mut h, "the session to be listed", |h| {
        !h.state().model().is_draft(&second) && !host.sessions(&pb).is_empty()
    });
    assert_eq!(host.sessions(&pb)[0].id, second);
    h.state_mut().finish();
}

/// Low-memory mode on: a neutral toast says so once, ever (ui-spec.md 10.3); streamed text
/// is then drawn 20 times a second.
#[test]
fn low_memory_mode_is_told_once() {
    let mut env = Env::new("lowmem", Vec::new());
    std::fs::create_dir_all(&env.paths.config).unwrap();
    std::fs::write(env.paths.config_file(), "[app]\nlow_memory = \"on\"\n").unwrap();
    env.host.reload_config().unwrap();
    let p = env.folder("small");
    let state_file = low_app::persist::path(&env.paths);
    let shell = env.shell(AppModel::new(true), p, Some(state_file.clone()));
    let mut h = harness(shell);
    h.run();
    assert!(has_text(
        &h,
        "Low-memory mode is on to leave room for the model."
    ));
    h.state_mut().finish();
    drop(h);
    let saved = low_app::persist::load(&state_file);
    assert!(saved.low_memory_told);
    let mut next = AppModel::new(true);
    next.start(&saved);
    assert!(next.tell_low_memory().is_empty(), "not again");
}

/// A theme chosen in Settings is the one sessions opened afterwards show.
#[test]
fn a_theme_chosen_in_settings_reaches_new_sessions() {
    use low_view::app::{Route, SettingsSection};
    let mut env = Env::new("theme", vec![vec![MockReply::text("hi")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("lit");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let mut shell = env.shell(AppModel::new(true), p.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::OpenSettings(
        SettingsSection::Appearance,
    )));
    let mut h = harness(shell);
    wait(&mut h, "Settings", |h| h.state().model().settings.loaded);
    h.get_by_role_and_label(Role::RadioButton, "low-light")
        .click();
    wait(&mut h, "the theme", |h| {
        h.state().model().settings.theme == "low-light"
    });
    h.state_mut().dispatch(AppAction::Ui(UiAction::LeaveRoute));
    h.run();
    assert_eq!(h.state().model().route, Route::Workspace);
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    assert_eq!(
        h.state_mut().active_view().unwrap().theme().name,
        "low-light"
    );
}

/// A theme change cross-fades the whole window over `base_ms` (plan-frontier 1.7 #19):
/// every colour on screen moves from the old palette to the new one, then frames stop.
#[test]
fn a_theme_change_cross_fades_the_window() {
    use low_view::app::SettingsSection;
    use low_view::tokens::Palette;
    let mut env = Env::new("theme-fade", Vec::new());
    let p = env.folder("fade");
    let mut shell = env.shell(AppModel::new(true), p, None);
    shell.dispatch(AppAction::Ui(UiAction::OpenSettings(
        SettingsSection::Appearance,
    )));
    let mut h = sixty(shell);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !h.state().model().settings.loaded {
        h.step();
        assert!(Instant::now() < deadline, "Settings never loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..30 {
        h.step();
    }
    let shown = |h: &Harness<'_, Shell>| low_app::ui::theme::look_of(&h.ctx).palette.clone();
    let dark = Palette::resolve(&low_view::theme::low_dark());
    let light = Palette::resolve(&low_view::theme::low_light());
    assert_eq!(shown(&h), dark);
    h.get_by_role_and_label(Role::RadioButton, "low-light")
        .click();
    let mut between = 0;
    let mut frames = 0;
    while shown(&h) != light {
        h.step();
        let now = shown(&h);
        if now != dark && now != light {
            between += 1;
            frames += 1;
            assert!(frames <= 20, "still fading after {frames} frames");
        }
        assert!(Instant::now() < deadline, "the theme never changed");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(between >= 5, "{between} frames between the two palettes");
    for _ in 0..40 {
        h.step();
    }
    assert_eq!(shown(&h), light);
    assert_eq!(low_app::ui::motion::Motion::last_live(&h.ctx).count(), 0);
}

/// F6 and Shift+F6 move the focus through the panes in reading order, the sidebar's grip
/// among them; a focused grip moves its line by 16 with the arrow keys (ui-spec.md 4.4,
/// 7.2).
#[test]
fn f6_moves_through_the_panes_and_arrows_move_a_grip() {
    use egui::{Key, Modifiers};
    let mut env = Env::new("panes", vec![vec![MockReply::text("done")]]);
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let p = env.folder("panes");
    env.host.add_project(&p).unwrap();
    let pid = project_id(&env.host, &p);
    let mut shell = env.shell(AppModel::new(true), p.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    let mut h = harness(shell);
    wait(&mut h, "the session", |h| {
        h.query_by_label("Send").is_some()
    });
    send(&mut h, "hello");
    wait(&mut h, "the reply", |h| {
        has_text(h, "done") && h.query_by_label("Stop").is_none()
    });
    let focused = |h: &Harness<'_, Shell>| h.ctx.memory(|m| m.focused());
    let f6 = |h: &mut Harness<'_, Shell>, m: Modifiers| {
        h.key_press_modifiers(m, Key::F6);
        h.run();
    };
    f6(&mut h, Modifiers::NONE);
    assert_eq!(focused(&h), Some(low_app::ui::sidebar::list_id()));
    f6(&mut h, Modifiers::NONE);
    let grip = low_app::ui::panes::grip_id(low_view::group::Pane::Sidebar);
    assert_eq!(focused(&h), Some(grip));
    let before = h.state().model().layout.sidebar.width;
    h.key_press(Key::ArrowRight);
    h.run();
    assert_eq!(h.state().model().layout.sidebar.width, before + 16.0);
    assert_eq!(focused(&h), Some(grip), "the arrows stay on the grip");
    f6(&mut h, Modifiers::NONE);
    f6(&mut h, Modifiers::NONE);
    let id = h.state().model().active.clone().unwrap();
    let composer = low_app::ui::session::composer::text_id(&id.0);
    assert_eq!(
        focused(&h),
        Some(composer),
        "past the transcript, the composer"
    );
    f6(&mut h, Modifiers::SHIFT);
    assert_ne!(focused(&h), Some(composer));
    assert_ne!(focused(&h), Some(grip), "back on the transcript");
    f6(&mut h, Modifiers::SHIFT);
    assert_eq!(focused(&h), Some(grip));
}

// ---------------------------------------------------------------------------------------
// The frame drawn straight from model fixtures (the E2 checks of ui-spec.md 12.4).

use egui_kittest::Node;
use low_app::ui::icons::Glyph;
use low_app::ui::theme::{self as look_theme, Look};
use low_app::ui::{UiCache, sidebar};
use low_types::{AppEvent, Project, SessionId, SessionMeta};
use low_view::app::{Effect, EngineState, Outcome, RowState, SessionFacts};
use low_view::group::Pane;

/// The wall clock of the fixtures: 18 Nov 2026, 11:06 UTC.
const NOW: i64 = 1_795_000_000;
const MIN: i64 = 60;
const HOUR: i64 = 3600;
const DAY: i64 = 86_400;

/// A model on screen: the frame draws it, and what the user does goes through the reducer,
/// as the shell does, with the effects kept for the test to read.
struct Screen {
    model: AppModel,
    cache: UiCache,
    effects: Vec<Effect>,
}

fn screen(model: AppModel, width: f32) -> Harness<'static, Screen> {
    Harness::builder()
        .with_size(egui::vec2(width, 800.0))
        .with_max_steps(8)
        .with_context_setup(|ctx| look_theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, s: &mut Screen| {
                let r = ui.ctx().content_rect();
                let fx = s.model.apply(AppAction::Ui(UiAction::WindowSize {
                    width: r.width(),
                    height: r.height(),
                }));
                s.effects.extend(fx);
                let out = low_app::ui::frame(ui, &s.model, &mut s.cache, None);
                if !out.is_empty() {
                    ui.ctx().request_repaint();
                }
                for a in out {
                    let fx = s.model.apply(AppAction::Ui(a));
                    s.effects.extend(fx);
                }
                low_app::ui::end_frame(ui.ctx());
            },
            Screen {
                model,
                cache: UiCache::default(),
                effects: Vec::new(),
            },
        )
}

fn pid(s: &str) -> ProjectId {
    ProjectId(s.into())
}

fn sid(s: &str) -> SessionId {
    SessionId(s.into())
}

fn project(id: &str, name: &str) -> Project {
    Project {
        scratch: false,
        broad: None,
        id: pid(id),
        path: PathBuf::from(format!("/work/{name}")),
        name: name.into(),
        last_opened: 0,
        pinned: false,
        trusted: false,
        trust_pending: false,
        missing: false,
    }
}

/// A saved session last written `ago` seconds before [`NOW`].
fn meta(id: &str, title: &str, model: &str, turns: u32, ago: i64) -> SessionMeta {
    SessionMeta {
        forked_from: None,
        profile: None,
        id: sid(id),
        title: title.into(),
        model: model.into(),
        turns,
        updated: NOW - ago,
        cost_usd: 0.0,
    }
}

/// The workspace with these projects and their sessions, as the host lists them.
fn fixture(projects: Vec<(Project, Vec<SessionMeta>)>) -> AppModel {
    let mut m = AppModel::new(true);
    m.start(&SavedState::default());
    m.apply(AppAction::Clock {
        unix: NOW,
        utc_offset: 0,
    });
    m.apply(AppAction::Done(Outcome::Projects(
        projects.iter().map(|(p, _)| p.clone()).collect(),
    )));
    for (p, list) in projects {
        m.apply(AppAction::Done(Outcome::Sessions {
            project: p.id,
            list,
        }));
    }
    m
}

/// A session's state changed `ago` seconds before [`NOW`].
fn status(m: &mut AppModel, id: &str, status: SessionStatus, detail: Option<&str>, ago: i64) {
    m.apply(AppAction::Clock {
        unix: NOW - ago,
        utc_offset: 0,
    });
    m.apply(AppAction::Host(AppEvent::Status {
        agents: 0,
        id: sid(id),
        status,
        detail: detail.map(str::to_string),
    }));
    m.apply(AppAction::Clock {
        unix: NOW,
        utc_offset: 0,
    });
}

/// Put a saved session on screen, its engine running.
fn open(m: &mut AppModel, project: &str, id: &str, model: &str) {
    m.apply(AppAction::Ui(UiAction::SelectSession {
        project: pid(project),
        id: sid(id),
    }));
    m.apply(AppAction::Done(Outcome::Opened {
        request: low_types::OpenSession::Resume {
            project: pid(project),
            id: sid(id),
        },
        id: sid(id),
        project: pid(project),
        model: model.into(),
    }));
}

fn no_projects() -> AppModel {
    fixture(Vec::new())
}

fn one_idle_session() -> AppModel {
    fixture(vec![(
        project("p1", "api-server"),
        vec![meta(
            "s1",
            "Check for dead links",
            "local/granite-4.2-8b",
            4,
            3 * DAY,
        )],
    )])
}

/// The mockup's sessions (docs/design/mockups/workspace.html), one in each state the host
/// sends, the first on screen.
fn every_state() -> AppModel {
    let mut m = fixture(vec![
        (
            project("p1", "api-server"),
            vec![
                meta("a1", "Fix flaky parser test", "local/bonsai-2.5-27b", 3, 0),
                meta(
                    "a2",
                    "Add retry to the fetch client",
                    "local/bonsai-2.5-27b",
                    2,
                    2 * MIN,
                ),
                meta(
                    "a3",
                    "Document the config options",
                    "anthropic/claude-opus-5-5",
                    5,
                    5 * MIN,
                ),
                meta(
                    "a4",
                    "Upgrade dependencies",
                    "local/bonsai-2.5-27b",
                    6,
                    18 * MIN,
                ),
                meta(
                    "a5",
                    "Pick a log format",
                    "local/bonsai-2.5-27b",
                    1,
                    2 * HOUR,
                ),
            ],
        ),
        (
            project("p2", "notes-site"),
            vec![
                meta(
                    "b1",
                    "Draft the 0.4 changelog",
                    "local/bonsai-2.5-27b",
                    2,
                    DAY,
                ),
                meta(
                    "b2",
                    "Check for dead links",
                    "local/granite-4.2-8b",
                    4,
                    3 * DAY,
                ),
                meta(
                    "b3",
                    "Move the site to a new host",
                    "local/granite-4.2-8b",
                    9,
                    10 * DAY,
                ),
            ],
        ),
    ]);
    open(&mut m, "p1", "a1", "local/bonsai-2.5-27b");
    status(
        &mut m,
        "a1",
        SessionStatus::NeedsApproval,
        Some("edit tests/parser.rs"),
        0,
    );
    status(&mut m, "a2", SessionStatus::Starting, None, 2 * MIN);
    status(
        &mut m,
        "a3",
        SessionStatus::Running,
        Some("Writing"),
        5 * MIN,
    );
    status(
        &mut m,
        "a4",
        SessionStatus::Finished,
        Some("6 files changed"),
        18 * MIN,
    );
    status(
        &mut m,
        "a5",
        SessionStatus::Asked,
        Some("Which format?"),
        2 * HOUR,
    );
    status(
        &mut m,
        "b1",
        SessionStatus::Failed,
        Some("model ran out of memory"),
        DAY,
    );
    m.apply(AppAction::SessionFacts {
        id: sid("a1"),
        facts: SessionFacts {
            files: 2,
            added: 42,
            removed: 4,
            ..Default::default()
        },
    });
    // The states arrived as changes, which raise toasts while LOW is in front (6.7); the
    // fixture is of the workspace without them.
    m.toasts.clear();
    m
}

/// The workspace's outline: one line per element with a name or a text, its role, name,
/// value and state, indented under the named element it is in.
fn outline<S>(h: &Harness<'_, S>) -> String {
    fn walk(n: Node<'_>, depth: usize, out: &mut Vec<String>) {
        let a = n.accesskit_node();
        let label = a.label().filter(|l| !l.is_empty());
        let value = a.value().filter(|v| !v.is_empty());
        let next = if label.is_some() || value.is_some() {
            let mut line = format!("{}{:?}", "  ".repeat(depth), a.role());
            if let Some(l) = &label {
                line += &format!(" {l}");
            }
            if let Some(v) = &value {
                line += &format!(" = {v}");
            }
            if a.toggled() == Some(Toggled::True) {
                line += " (on)";
            }
            if a.is_selected() == Some(true) {
                line += " (selected)";
            }
            if a.is_disabled() {
                line += " (disabled)";
            }
            out.push(line);
            depth + 1
        } else {
            depth
        };
        for c in n.children() {
            walk(c, next, out);
        }
    }
    let mut out = Vec::new();
    walk(h.root(), 0, &mut out);
    out.join("\n")
}

const OUTLINE_NO_PROJECTS: &str = "\
Status LOW
Button New session
TextInput Search sessions
Button Filter sessions = Grouped by project
List Sessions
  Label = No projects yet
  Button Add a project
Button Local models
Button Usage
Button Settings
Splitter Resize sidebar = 264 points
Button Sidebar (on)
Label = LOW
Label = Open a project folder
Label = LOW works inside a folder: it reads, edits and runs code there.
Button Add a project…";

const OUTLINE_ONE_IDLE_SESSION: &str = "\
Status LOW
Button New session
TextInput Search sessions
Button Filter sessions = Grouped by project
List Sessions
  Row api-server, project
  Row Check for dead links = Idle, api-server, 3d
Button Local models
Button Usage
Button Settings
Splitter Resize sidebar = 264 points
Button Sidebar (on)
Label = LOW
Label = Start a session in api-server
Button New session";

const OUTLINE_EVERY_STATE: &str = "\
Status LOW = 2 sessions need you
Button New session
TextInput Search sessions
Button Filter sessions = Grouped by project
List Sessions
  Row api-server, project = 2 need you
  Row Fix flaky parser test = Needs approval, edit tests/parser.rs, api-server, now (selected)
  Row Add retry to the fetch client = Starting, api-server, 2m
  Row Document the config options = Working, Writing, api-server, 5m
  Row Upgrade dependencies = Finished, 6 files changed, api-server, 18m
  Row Pick a log format = Asked a question, Which format?, api-server, 2h
  Row notes-site, project
  Row Draft the 0.4 changelog = Failed, model ran out of memory, notes-site, 1d
  Row Check for dead links = Idle, notes-site, 3d
  Row Move the site to a new host = Idle, notes-site, 8 Nov
Button Local models
Button Usage
Button Settings
Splitter Resize sidebar = 264 points
Splitter Resize inspector = 360 points
Button Sidebar (on)
Button api-server
Heading Fix flaky parser test
RadioGroup View
  RadioButton Rich (on)
  RadioButton Terminal
Button Review = 2 files, 42 added, 4 removed
Button Inspector (on)
Button More actions
ProgressIndicator Loading
TabList Inspector
  Tab Review = 2 files (selected)
  Tab Plan
  Tab Context
  Tab Model
TabPanel Review";

/// 12.4 E2: the outline of the workspace for three fixtures.
#[test]
fn the_workspace_outline_follows_the_three_fixtures() {
    for (name, m, want) in [
        ("no projects", no_projects(), OUTLINE_NO_PROJECTS),
        (
            "one idle session",
            one_idle_session(),
            OUTLINE_ONE_IDLE_SESSION,
        ),
        ("every state", every_state(), OUTLINE_EVERY_STATE),
    ] {
        let h = screen(m, 1440.0);
        assert_eq!(outline(&h), want, "{name}");
    }
}

/// 12.4 E2: state to glyph, word and colour follows 5.9 for all nine states.
#[test]
fn every_state_has_the_glyph_word_and_colour_of_5_9() {
    let look = Look::new(&low_view::theme::low_dark());
    let role = |r: &str| look_theme::color(look.palette.color(r).unwrap());
    /// A state, its glyph and colour role (none for idle), its word, and its second line's role.
    type Row5_9 = (
        RowState,
        Option<&'static str>,
        Option<&'static str>,
        &'static str,
        &'static str,
    );
    let table: [Row5_9; 9] = [
        (RowState::Idle, None, None, "Idle", "text_muted"),
        (
            RowState::Starting,
            Some("half_ring"),
            Some("accent"),
            "Starting",
            "text_muted",
        ),
        (
            RowState::Running,
            Some("ring_dot"),
            Some("accent"),
            "Working",
            "text_muted",
        ),
        (
            RowState::NeedsApproval,
            Some("diamond_filled"),
            Some("warning"),
            "Needs approval",
            "warning",
        ),
        (
            RowState::Asked,
            Some("diamond_dot"),
            Some("warning"),
            "Asked a question",
            "warning",
        ),
        (
            RowState::Failed,
            Some("cross"),
            Some("error"),
            "Failed",
            "error",
        ),
        (
            RowState::Finished,
            Some("dot"),
            Some("accent"),
            "Finished",
            "text_muted",
        ),
        (
            RowState::Queued,
            Some("clock"),
            Some("text_muted"),
            "Queued",
            "text_muted",
        ),
        (
            RowState::Disconnected,
            Some("dash"),
            Some("text_disabled"),
            "Disconnected",
            "text_disabled",
        ),
    ];
    for (state, glyph, colour, word, line2) in table {
        let drawn = sidebar::state(state);
        assert_eq!(
            drawn.glyph(),
            glyph.map(|g| Glyph::from_name(g).unwrap()),
            "{state:?}"
        );
        if let Some(c) = colour {
            assert_eq!(drawn.color(&look), role(c), "{state:?}");
        }
        assert_eq!(state.word(), word);
        assert_eq!(drawn.word(), word, "the row says the model's word");
        assert_eq!(state.line2_role(), line2, "{state:?}");
    }

    // While the engine is down every row is disconnected, nothing new starts, and the app
    // banner says why.
    let mut m = every_state();
    m.apply(AppAction::Engine(EngineState::Restarting {
        attempt: 2,
        of: 3,
    }));
    let h = screen(m, 1440.0);
    let rows: Vec<String> = h
        .query_all_by(|n| {
            n.role() == Role::Row && !n.label().unwrap_or_default().ends_with("project")
        })
        .map(|n| n.value().unwrap_or_default())
        .collect();
    assert_eq!(rows.len(), 8);
    assert!(
        rows.iter().all(|v| v.starts_with("Disconnected")),
        "{rows:?}"
    );
    assert!(
        h.get_by_role_and_label(Role::Button, "New session")
            .accesskit_node()
            .is_disabled()
    );
    assert!(
        h.query_all_by(|n| n.role() == Role::Alert
            && n.label().as_deref() == Some("LOW's engine stopped. Restarting (attempt 2 of 3)."))
            .next()
            .is_some()
    );
}

/// 12.4 E2: relative times and second lines follow 5.13; times follow the clock when the
/// sidebar is drawn again.
#[test]
fn rows_say_their_time_and_second_line() {
    let m = every_state();
    let lines: Vec<(String, String)> = m
        .sidebar()
        .iter()
        .flat_map(|p| &p.sessions)
        .map(|s| (s.title.clone(), s.line2()))
        .collect();
    let want = [
        (
            "Fix flaky parser test",
            "Needs approval · edit tests/parser.rs",
        ),
        ("Add retry to the fetch client", "Starting"),
        ("Document the config options", "Writing"),
        ("Upgrade dependencies", "Finished · 6 files changed"),
        ("Pick a log format", "Asked a question"),
        (
            "Draft the 0.4 changelog",
            "Failed · model ran out of memory",
        ),
        ("Check for dead links", "4 turns"),
        ("Move the site to a new host", "9 turns"),
    ];
    let got: Vec<(&str, &str)> = lines
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(got, want);
    let mut h = screen(m, 1440.0);
    let value = |h: &Harness<'_, Screen>, title: &str| row(h, title).and_then(|n| n.value());
    assert_eq!(
        value(&h, "Upgrade dependencies").as_deref(),
        Some("Finished, 6 files changed, api-server, 18m")
    );
    h.state_mut().model.apply(AppAction::Clock {
        unix: NOW + 3 * MIN,
        utc_offset: 0,
    });
    h.run();
    assert_eq!(
        value(&h, "Fix flaky parser test").as_deref(),
        Some("Needs approval, edit tests/parser.rs, api-server, 3m"),
    );
    assert_eq!(
        value(&h, "Check for dead links").as_deref(),
        Some("Idle, notes-site, 3d")
    );
    // From a week on, the date.
    assert_eq!(
        value(&h, "Move the site to a new host").as_deref(),
        Some("Idle, notes-site, 8 Nov")
    );
}

fn sessions_list(h: &Harness<'_, Screen>) -> Option<egui::Rect> {
    h.query_all_by_role_and_label(Role::List, "Sessions")
        .next()
        .map(|n| n.rect())
}

fn inspector_tabs(h: &Harness<'_, Screen>) -> Option<egui::Rect> {
    h.query_all_by_role_and_label(Role::TabList, "Inspector")
        .next()
        .map(|n| n.rect())
}

fn toggle<'h>(h: &'h Harness<'_, Screen>, name: &'h str) -> Node<'h> {
    h.get_by_role_and_label(Role::Button, name)
}

fn press(h: &mut Harness<'_, Screen>, m: egui::Modifiers, key: egui::Key) {
    h.key_press_modifiers(m, key);
    h.run();
}

const CMD_SHIFT: egui::Modifiers = egui::Modifiers::COMMAND.plus(egui::Modifiers::SHIFT);

/// Below 640 the header's view switch shows its icons only; its segments keep their names.
#[test]
fn a_compact_header_shows_the_view_switch_as_icons() {
    let painted = |h: &Harness<'_, Screen>, text: &str| {
        h.output()
            .shapes
            .iter()
            .any(|c| matches!(&c.shape, egui::Shape::Text(t) if t.galley.text() == text))
    };
    let h = {
        let mut h = screen(every_state(), 1280.0);
        h.run();
        h
    };
    assert!(painted(&h, "Terminal"));
    let mut h = screen(every_state(), 600.0);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::RadioButton, "Terminal")
            .is_some()
    );
    assert!(!painted(&h, "Terminal"), "icons only");
}

/// 12.4 E2: the pane rule of 4.5 at 1280, 1000, 700 and 600: which panes are docked, which
/// are drawers.
#[test]
fn the_pane_rule_holds_at_four_widths() {
    // Both panes open (the inspector opened by itself on the session's changes).
    let mut h = screen(every_state(), 1280.0);
    assert!(h.state().model.layout.sidebar.visible && h.state().model.layout.inspector.visible);
    let near = |a: f32, b: f32| (a - b).abs() < 1.5;
    // The harness draws the window 8 in from its edges.
    const EDGE: f32 = 8.0;

    // Wide: both docked, the header between them.
    let list = sessions_list(&h).expect("the sidebar is docked");
    let tabs = inspector_tabs(&h).expect("the inspector is docked");
    assert!(
        near(list.left(), EDGE) && near(list.right(), EDGE + 264.0),
        "{list:?}"
    );
    assert!(
        near(tabs.left(), 1280.0 - EDGE - 360.0) && near(tabs.right(), 1280.0 - EDGE),
        "{tabs:?}"
    );
    assert!(near(
        toggle(&h, "Sidebar").rect().left(),
        EDGE + 264.0 + 8.0
    ));

    // Medium: one pane, the sidebar; the inspector waits.
    h.set_size(egui::vec2(1000.0, 800.0));
    h.run();
    assert!(sessions_list(&h).is_some());
    assert!(inspector_tabs(&h).is_none());
    assert_eq!(toggled(&h, "Inspector"), Some(Toggled::False));

    // Narrow and compact: nothing docked; each pane opens as a drawer over the chat area.
    for width in [700.0, 600.0] {
        h.set_size(egui::vec2(width, 800.0));
        h.run();
        assert!(sessions_list(&h).is_none(), "{width}");
        assert!(inspector_tabs(&h).is_none(), "{width}");
        assert!(
            near(toggle(&h, "Sidebar").rect().left(), EDGE + 8.0),
            "{width}"
        );
        press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
        let list = sessions_list(&h).expect("the sidebar's drawer");
        assert!(
            near(list.left(), EDGE) && near(list.right(), EDGE + 264.0),
            "{width} {list:?}"
        );
        assert!(
            near(toggle(&h, "Sidebar").rect().left(), EDGE + 8.0),
            "the drawer lies over the header: {width}"
        );
        assert_eq!(h.state().model.layout.drawer, Some(Pane::Sidebar));
        press(&mut h, CMD_SHIFT, egui::Key::B);
        assert!(sessions_list(&h).is_none(), "one drawer at a time");
        let tabs = inspector_tabs(&h).expect("the inspector's drawer");
        assert!(
            near(tabs.left(), width - EDGE - 360.0) && near(tabs.right(), width - EDGE),
            "{tabs:?}"
        );
        press(&mut h, CMD_SHIFT, egui::Key::B);
        assert!(inspector_tabs(&h).is_none());
    }

    // Wide again: both panes docked as they were.
    h.set_size(egui::vec2(1280.0, 800.0));
    h.run();
    assert!(sessions_list(&h).is_some() && inspector_tabs(&h).is_some());
}

fn toggled(h: &Harness<'_, Screen>, name: &str) -> Option<Toggled> {
    toggle(h, name).accesskit_node().toggled()
}

/// A session in Allow everything shows it in the header: a chip "Allow everything" whose
/// click returns the session to Ask (plan-frontier 3.1.3); its sidebar row knows the mode
/// (the warning ring).
#[test]
fn the_header_chip_of_allow_everything_returns_to_ask() {
    let mut m = every_state();
    let facts = m.facts(&sid("a1"));
    m.apply(AppAction::SessionFacts {
        id: sid("a1"),
        facts: SessionFacts {
            mode: low_types::PermissionMode::AllowAll,
            ..facts
        },
    });
    let entry = m
        .sidebar()
        .into_iter()
        .flat_map(|p| p.sessions)
        .find(|s| s.id == sid("a1"))
        .unwrap();
    assert_eq!(entry.mode, low_types::PermissionMode::AllowAll);
    let mut h = screen(m, 1280.0);
    h.run();
    let chip = h.get_by_role_and_label(Role::Button, "Stop allowing everything");
    chip.click();
    h.run();
    assert!(
        h.state().effects.iter().any(|e| matches!(
            e,
            Effect::Request(low_view::app::Request::Slash { session, line })
                if *session == sid("a1") && line == "/mode ask"
        )),
        "{:?}",
        h.state().effects
    );
    // In another mode, no chip.
    let facts = h.state().model.facts(&sid("a1"));
    h.state_mut().model.apply(AppAction::SessionFacts {
        id: sid("a1"),
        facts: SessionFacts {
            mode: low_types::PermissionMode::Ask,
            ..facts
        },
    });
    h.run();
    assert!(
        h.query_by_label("Stop allowing everything").is_none(),
        "the chip is gone"
    );
}

/// 12.4 E2: the sidebar and inspector keys toggle (Mod+B, Ctrl+Shift+B), and so do the
/// header's buttons and the changes chip.
#[test]
fn the_sidebar_and_inspector_keys_toggle() {
    let mut h = screen(every_state(), 1280.0);
    assert_eq!(toggled(&h, "Sidebar"), Some(Toggled::True));
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
    assert!(sessions_list(&h).is_none());
    assert_eq!(toggled(&h, "Sidebar"), Some(Toggled::False));
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
    assert!(sessions_list(&h).is_some());

    assert_eq!(toggled(&h, "Inspector"), Some(Toggled::True));
    press(&mut h, CMD_SHIFT, egui::Key::B);
    assert!(inspector_tabs(&h).is_none());
    assert_eq!(toggled(&h, "Inspector"), Some(Toggled::False));
    toggle(&h, "Inspector").click();
    h.run();
    assert!(inspector_tabs(&h).is_some());
    // The chip closes it when it shows Changes, and opens it on Changes.
    toggle(&h, "Review").click();
    h.run();
    assert!(inspector_tabs(&h).is_none());
    press(&mut h, CMD_SHIFT, egui::Key::D);
    assert!(inspector_tabs(&h).is_some());
    assert_eq!(
        h.get_by_role_and_label(Role::Tab, "Review")
            .accesskit_node()
            .is_selected(),
        Some(true)
    );
    // F2 switches the session on screen to the terminal view, and back.
    press(&mut h, egui::Modifiers::NONE, egui::Key::F2);
    assert_eq!(
        h.get_by_role_and_label(Role::RadioButton, "Terminal")
            .accesskit_node()
            .toggled(),
        Some(Toggled::True)
    );
    press(&mut h, egui::Modifiers::NONE, egui::Key::F2);
    assert_eq!(
        h.state().model.view(&sid("a1")),
        low_view::app::ViewMode::Rich
    );
}

/// The palette and the switcher in the frame (ui-spec.md 6.6): Mod+K opens and closes the
/// palette, Mod+Shift+N opens it on the projects, a quick Ctrl+Tab goes to the session
/// used before this one.
#[test]
fn the_palette_and_the_switcher_are_mounted() {
    let mut m = every_state();
    // a2 was used before a1.
    for id in ["a2", "a1"] {
        m.apply(AppAction::Ui(UiAction::SelectSession {
            project: pid("p1"),
            id: sid(id),
        }));
    }
    let mut h = screen(m, 1440.0);
    let palette = |h: &Harness<'_, Screen>| {
        h.query_all_by_role_and_label(Role::Dialog, "Command palette")
            .next()
            .is_some()
    };
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::K);
    assert!(palette(&h));
    assert!(h.state().model.palette.open);
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::K);
    assert!(!h.state().model.palette.open);
    press(&mut h, CMD_SHIFT, egui::Key::N);
    assert_eq!(
        h.state().model.palette.step,
        Some(low_view::palette::Step::Project)
    );
    press(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(!h.state().model.palette.open);
    assert!(!palette(&h));
    press(&mut h, egui::Modifiers::CTRL, egui::Key::Tab);
    assert!(!h.state().model.switcher.is_open());
    assert_eq!(h.state().model.active, Some(sid("a2")));
}

/// 12.4 E2: Esc closes a drawer; so does a click on the scrim, and choosing a session.
#[test]
fn esc_closes_a_drawer() {
    let mut h = screen(every_state(), 700.0);
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
    assert!(sessions_list(&h).is_some());
    press(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(sessions_list(&h).is_none(), "Esc closed it");
    assert_eq!(h.state().model.layout.drawer, None);

    press(&mut h, CMD_SHIFT, egui::Key::B);
    assert!(inspector_tabs(&h).is_some());
    h.hover_at(egui::pos2(100.0, 400.0));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: egui::pos2(100.0, 400.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    assert!(
        inspector_tabs(&h).is_none(),
        "a click on the scrim closed it"
    );

    press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
    row(&h, "Check for dead links").unwrap().click();
    h.run();
    assert!(sessions_list(&h).is_none(), "choosing a session closed it");
    assert_eq!(h.state().model.active, Some(sid("b2")));

    // A toast is above a drawer: Esc dismisses it first.
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::B);
    h.state_mut()
        .model
        .apply(AppAction::Ui(UiAction::CopyResumeCommand(sid("b2"))));
    h.run();
    press(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(h.state().model.toasts.is_empty());
    assert!(sessions_list(&h).is_some());
    press(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert!(sessions_list(&h).is_none());
}

/// 12.4 E2: search filters rows, by the letters of their titles in order.
#[test]
fn search_filters_rows() {
    let mut h = screen(every_state(), 1280.0);
    let titles = |h: &Harness<'_, Screen>| -> Vec<String> {
        h.query_all_by_role(Role::Row)
            .filter_map(|n| n.accesskit_node().label())
            .collect()
    };
    assert_eq!(titles(&h).len(), 10);
    h.get_by_role_and_label(Role::TextInput, "Search sessions")
        .focus();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "Search sessions")
        .type_text("chk lnk");
    h.run();
    assert_eq!(
        titles(&h),
        ["notes-site, project", "Check for dead links"],
        "only the project with a match, shown open"
    );
    // The matched letters are drawn in `text_strong`: the title is laid out in runs.
    let strong = low_app::ui::theme::look_of(&h.ctx).colors().text_strong;
    let colours: Vec<egui::Color32> = h
        .output()
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "Check for dead links" => Some(
                t.galley
                    .job
                    .sections
                    .iter()
                    .map(|sec| sec.format.color)
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(colours.len() > 2, "{colours:?}");
    assert_eq!(colours[0], strong, "C of Check matched");
    h.get_by_role_and_label(Role::TextInput, "Search sessions")
        .type_text("zz");
    h.run();
    assert!(titles(&h).is_empty());
    assert!(
        h.query_all_by(|n| n.value().as_deref() == Some("No sessions match 'chk lnkzz'"))
            .next()
            .is_some()
    );
    // Esc clears the search.
    press(&mut h, egui::Modifiers::NONE, egui::Key::Escape);
    assert_eq!(h.state().model.search, "");
    assert_eq!(titles(&h).len(), 10);
}

/// The list is one Tab stop: arrows move across projects, Enter opens, Delete archives.
#[test]
fn the_list_moves_with_the_arrow_keys() {
    let mut h = screen(every_state(), 1280.0);
    h.get_by_role_and_label(Role::List, "Sessions").focus();
    h.run();
    press(&mut h, egui::Modifiers::NONE, egui::Key::ArrowDown);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    assert_eq!(h.state().model.active, Some(sid("a2")));
    press(&mut h, egui::Modifiers::NONE, egui::Key::End);
    press(&mut h, egui::Modifiers::NONE, egui::Key::Delete);
    assert!(
        h.state().effects.contains(&Effect::ArchiveSession {
            project: pid("p2"),
            id: sid("b3"),
            archived: true,
        }),
        "{:?}",
        h.state().effects
    );
    assert!(row(&h, "Move the site to a new host").is_none());
    assert!(
        h.query_all_by(|n| n.label().as_deref() == Some("Session archived"))
            .next()
            .is_some(),
        "a toast offers Undo"
    );
    // Left folds the project of the current row's heading.
    press(&mut h, egui::Modifiers::NONE, egui::Key::Home);
    press(&mut h, egui::Modifiers::NONE, egui::Key::ArrowLeft);
    assert!(h.state().model.collapsed.contains(&pid("p1")));
}

/// The header's title renames in place (Enter saves), and archiving a working session
/// from More asks first.
#[test]
fn the_header_renames_and_archives_through_the_host() {
    let mut h = screen(every_state(), 1280.0);
    h.get_by_role_and_label(Role::Heading, "Fix flaky parser test")
        .focus();
    h.run();
    press(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    let field = h.get_by_role_and_label(Role::TextInput, "Session title");
    assert!(field.is_focused());
    press(&mut h, egui::Modifiers::COMMAND, egui::Key::A);
    h.get_by_role_and_label(Role::TextInput, "Session title")
        .type_text("Fix the lexer");
    h.run();
    press(&mut h, egui::Modifiers::NONE, egui::Key::Enter);
    assert!(h.state().effects.contains(&Effect::RenameSession {
        project: pid("p1"),
        id: sid("a1"),
        title: "Fix the lexer".into(),
    }));
    assert!(
        h.query_all_by_role_and_label(Role::Heading, "Fix the lexer")
            .next()
            .is_some()
    );

    h.get_by_role_and_label(Role::Button, "More actions")
        .click();
    h.run();
    h.get_by_role_and_label(Role::MenuItem, "Archive").click();
    h.run();
    assert!(
        h.query_all_by(
            |n| n.role() == Role::Dialog && n.label().as_deref() == Some("Archive Fix the lexer?")
        )
        .next()
        .is_some(),
        "it is working: LOW asks first"
    );
    h.get_by_role_and_label(Role::Button, "Archive").click();
    h.run();
    assert!(h.state().effects.contains(&Effect::ArchiveSession {
        project: pid("p1"),
        id: sid("a1"),
        archived: true,
    }));
    assert_eq!(h.state().model.active, None);
}

/// The first message, typed while the first session's model downloaded (ui-spec.md 6.3),
/// is handed to the session when it opens (`Shell::opened`), and only to that one.
#[test]
fn the_first_message_goes_to_the_session_that_opens() {
    let mut env = Env::new(
        "first-message",
        vec![
            vec![MockReply::text("hello back")],
            vec![MockReply::text("unused")],
        ],
    );
    config::edit::set_string(&env.paths, None, "default_model", "mock/demo").unwrap();
    let folder = env.folder("alpha");
    env.host.add_project(&folder).unwrap();
    let project = project_id(&env.host, &folder);
    let mut model = AppModel::new(true);
    model.first_message = Some("Fix the parser, please".into());
    let mut shell = env.shell(model, folder.clone(), None);
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(project.clone()))));
    let mut h = harness(shell);
    wait(&mut h, "the reply to the first message", |h| {
        h.query_by_label_contains("hello back").is_some()
    });
    assert!(
        h.query_all_by_label_contains("Fix the parser, please")
            .next()
            .is_some()
    );
    assert_eq!(h.state().model().first_message, None, "sent once");
    // A second session starts empty.
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(project))));
    wait(&mut h, "the second session", |h| {
        h.state().view_count() == 2 && h.query_by_label("Send").is_some()
    });
    let s = h.state_mut().active_view().unwrap();
    assert!(s.state.cells.is_empty(), "nothing was sent in it");
}

/// What onboarding writes to config.toml reaches the look at once: the shell follows
/// config.toml after each of its steps, as it does after Settings.
#[test]
fn the_look_follows_config_written_during_onboarding() {
    let mut env = Env::new("onboarding-config", vec![]);
    let shell = env.shell(AppModel::new(false), env.home.clone(), None);
    let mut h = harness(shell);
    h.run();
    let density = |h: &Harness<'_, Shell>| low_app::ui::theme::look_of(&h.ctx).density;
    assert_eq!(density(&h), low_view::Density::Comfortable);
    // A step wrote config.toml and the host read it again (as the effect does).
    config::edit::set_string(&env.paths, Some("app"), "density", "compact").unwrap();
    env.host.reload_config().unwrap();
    // Its outcome comes back through the inbox, as the effect's does.
    h.state()
        .bus()
        .action(AppAction::Done(low_view::app::Outcome::DefaultModeSet(Ok(
            (),
        ))));
    h.run();
    assert_eq!(density(&h), low_view::Density::Compact);
}

/// The Allow everything confirmation (plan-frontier 3.1.3): once the host has answered for
/// a project that is not confirmed, the dialog says what still asks and what is blocked;
/// Cancel is the default, and "Allow everything" confirms.
#[test]
fn the_allow_everything_dialog_confirms_or_cancels() {
    use low_app::ui::session::allow_all;
    use low_view::app::permissions::{AllowAllAsk, PermissionsAction};
    let mut m = AppModel::new(true);
    m.permissions.asking = Some(AllowAllAsk {
        session: low_types::SessionId("s1".into()),
        project: low_types::ProjectId("p1".into()),
        info: Some(low_types::AllowAllInfo {
            acked: false,
            sandbox: true,
            network: false,
            ask_rules: vec!["bash(git push*)".into()],
            deny_rules: Vec::new(),
        }),
        confirming: false,
    });
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(
            |ui, s: &mut (AppModel, Vec<UiAction>)| {
                let (m, out) = s;
                allow_all::show(ui.ctx(), m, out);
            },
            (m, Vec::new()),
        );
    h.run();
    assert!(
        h.query_by_label("Allow everything in this project?")
            .is_some()
    );
    // A click on the scrim does not close it: the choice is made on purpose.
    h.hover_at(egui::pos2(20.0, 20.0));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: egui::pos2(20.0, 20.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    assert!(h.state().1.is_empty(), "the scrim closed it");
    assert!(
        h.query_by_label("Allow everything in this project?")
            .is_some()
    );
    assert!(
        h.query_by_label(
            "Still asked: erasing a disk or your home folder; your \"ask first\" rule."
        )
        .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Allow everything")
        .click();
    h.run();
    assert_eq!(
        h.state().1,
        [UiAction::Permissions(PermissionsAction::Confirm)]
    );
    h.state_mut().1.clear();
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    assert_eq!(
        h.state().1,
        [UiAction::Permissions(PermissionsAction::Cancel)]
    );
}
