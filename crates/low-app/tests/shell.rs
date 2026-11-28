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
use low_view::app::{AppAction, AppModel, Route, SavedState, Step, UiAction};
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
    /// Requests the fake providers received.
    seen: Arc<Mutex<Vec<String>>>,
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
            seen,
            rt,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let p = self.home.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn shell(&mut self, model: AppModel, picked: PathBuf, state_file: Option<PathBuf>) -> Shell {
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
        .with_max_steps(12)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell)
}

/// Draw frames until `ready` holds (the host and the sessions answer on other threads).
fn wait(h: &mut Harness<'_, Shell>, what: &str, ready: impl Fn(&Harness<'_, Shell>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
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
    let path = std::fs::canonicalize(path).unwrap();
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

/// Type into the onboarding's key field and press Test.
fn test_key(h: &mut Harness<'_, Shell>, key: &str) {
    h.get_by_label("API key").focus();
    h.run();
    h.get_by_label("API key").type_text(key);
    h.run();
    h.get_by_label("Test").click();
}

#[test]
fn onboarding_cloud_path_stores_the_key_and_writes_the_default_model() {
    let mut env = Env::new("onboard", vec![vec![MockReply::text("hi")]]);
    let folder = env.folder("first-project");
    let shell = env.shell(AppModel::new(false), folder.clone(), None);
    let mut h = harness(shell);
    h.run();
    assert!(has_text(&h, "Private by default"));
    h.get_by_label("Get started").click();
    h.run();
    h.get_by_label("Cloud API key").click();
    h.run();
    assert_eq!(
        h.get_by_label("Anthropic (Claude)")
            .accesskit_node()
            .toggled(),
        Some(Toggled::True),
        "Anthropic is the default provider"
    );
    assert!(h.get_by_label("Continue").accesskit_node().is_disabled());

    // A wrong key: the provider refuses it and nothing is saved.
    test_key(&mut h, "sk-wrong");
    wait(&mut h, "the refusal", |h| has_text(h, "rejected this key"));
    assert!(h.get_by_label("Continue").accesskit_node().is_disabled());

    // The right one: the host's key-check job lists the models it can use.
    h.get_by_label("API key").focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    test_key(&mut h, GOOD_KEY);
    wait(&mut h, "the key check", |h| has_text(h, "The key works."));
    assert_eq!(
        h.get_by_label("Model").accesskit_node().value().as_deref(),
        Some("claude-opus-5-5"),
        "the provider's suggested model is chosen"
    );
    assert!(env.keychain.saved("anthropic").is_none(), "not saved yet");
    h.get_by_label("Continue").click();
    wait(&mut h, "the project step", |h| {
        h.state().model().route == Route::Onboarding(Step::Project)
    });

    assert_eq!(
        env.seen.lock().unwrap().clone(),
        ["/v1/models sk-wrong", "/v1/models sk-ant-test"],
        "each key was checked with the provider"
    );
    assert_eq!(
        env.keychain.saved("anthropic").as_deref(),
        Some(GOOD_KEY),
        "the key went to the keychain"
    );
    let cfg = config::load_user(&env.paths).unwrap();
    assert_eq!(
        cfg.default_model.as_deref(),
        Some("anthropic/claude-opus-5-5")
    );
    let text = std::fs::read_to_string(env.paths.config_file()).unwrap();
    assert!(!text.contains(GOOD_KEY), "keys never go in config.toml");
    assert_eq!(
        env.host.config().default_model.as_deref(),
        Some("anthropic/claude-opus-5-5"),
        "the host re-read config.toml"
    );

    // The first project folder, then the first session in it.
    assert!(h.get_by_label("Open").accesskit_node().is_disabled());
    h.get_by_label("Choose a folder…").click();
    wait(&mut h, "the folder", |h| has_text(h, "first-project"));
    h.get_by_label("Open").click();
    wait(&mut h, "the first session", |h| {
        h.query_by_label("Send").is_some()
    });
    let m = h.state().model();
    assert_eq!(m.route, Route::Workspace);
    assert!(m.active.is_some());
    assert_eq!(m.projects.len(), 1);
    assert!(
        has_text(&h, "first-project"),
        "the header names the project"
    );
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
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::NewSession(Some(pid.clone()))));
    wait(&mut h, "the second session", |h| {
        h.state().view_count() == 2
    });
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
        2,
        "load the projects, resume the active session: {fx:?}"
    );
    assert!(!next.layout.sidebar.visible);
}
