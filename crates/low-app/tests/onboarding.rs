//! Onboarding (ui-spec.md 6.3), headless: the E6 checks of 12.4.
//!
//! The app's shell runs against a real host whose sessions talk to scripted models, whose
//! key checks and server lists go to a small local server standing in for the providers,
//! whose downloads go to a local stand-in for Hugging Face that never answers, and whose
//! keychain is in memory. The page alone is also drawn from reduced states, for the
//! download's states and the local path's conditions. Nothing leaves this computer and no
//! llama-server is run. Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::{Role, Toggled};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::effects::Picker;
use low_app::setup::Setup;
use low_app::ui::pages::onboarding;
use low_app::ui::theme::{self, Look};
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::auth::fake::FakeOpenAi;
use low_core::config::{self, Paths};
use low_core::host::{Host, HostConfig};
use low_core::models::Machine;
use low_core::secrets::{Keys, MemoryKeyStore};
use low_core::setup::Endpoints;
use low_core::wiring::{ModelRequest, Target};
use low_local::hf::Hub;
use low_providers::mock::{MockProvider, MockReply};
use low_types::{AppEvent, JobEvent, JobId, JobSpec, PermissionMode, ProviderKind};
use low_view::app::{
    AppAction, AppModel, CloudProvider, Fit, JobPurpose, LocalInfo, OnboardingAction, Outcome,
    Route, SavedState, Source, Step, Suggestion, UiAction,
};
use std::path::PathBuf;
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

/// A stand-in for the providers: Anthropic's model list, which answers only to
/// [`GOOD_KEY`], and an OpenAI-compatible server's (requests without a key). It records
/// `path key` for every request.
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
                    .map(str::to_string);
                seen.lock()
                    .unwrap()
                    .push(format!("{path} {}", key.as_deref().unwrap_or("-")));
                let (status, body) = match (path.as_str(), key.as_deref()) {
                    ("/v1/models", Some(GOOD_KEY)) => (
                        "200 OK",
                        r#"{"data":[{"id":"claude-haiku-5-5"},{"id":"claude-opus-5-5"}]}"#,
                    ),
                    ("/v1/models", None) => (
                        "200 OK",
                        r#"{"data":[{"id":"qwen3:8b"},{"id":"granite4:8b"}]}"#,
                    ),
                    _ => ("401 Unauthorized", r#"{"error":"bad key"}"#),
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

/// A stand-in for Hugging Face that takes connections and never answers, so a download
/// stays running until it is stopped.
async fn silent_hub() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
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

/// About 7 GB for models: the catalog's small models fit and the large ones do not.
fn test_machine() -> Machine {
    Machine {
        free_mib: 8_000,
        about: "a test machine".into(),
    }
}

/// A temporary LOW_HOME, a runtime, the fakes, an in-memory keychain and a host.
struct Env {
    home: PathBuf,
    paths: Paths,
    host: Host,
    events: Option<tokio::sync::mpsc::UnboundedReceiver<AppEvent>>,
    keychain: Arc<MemoryKeyStore>,
    providers: String,
    seen: Arc<Mutex<Vec<String>>>,
    /// The fake OpenAI the host's endpoints point at, for the ChatGPT sign-in.
    fake: Option<FakeOpenAi>,
    rt: tokio::runtime::Runtime,
}

impl Env {
    fn new(tag: &str) -> Self {
        Self::build(tag, false)
    }

    /// With the host's endpoints at a fake OpenAI (sign-in, tokens, models).
    fn with_fake_openai(tag: &str) -> Self {
        Self::build(tag, true)
    }

    fn build(tag: &str, fake: bool) -> Self {
        let home =
            std::env::temp_dir().join(format!("low-app-onboarding-{tag}-{}", std::process::id()));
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
        let hub = rt.block_on(silent_hub());
        let fake = fake.then(|| rt.block_on(FakeOpenAi::start()));
        let keychain = Arc::new(MemoryKeyStore::new());
        let n = Arc::new(AtomicUsize::new(0));
        let mut hc = HostConfig::new(paths.clone());
        hc.targets = Some(Arc::new(move |_req: &ModelRequest| {
            n.fetch_add(1, Ordering::SeqCst);
            Ok(mock_target(vec![MockReply::text("hi")]))
        }));
        hc.endpoints = Endpoints::all_at(fake.as_ref().map_or(&providers, |f| &f.url));
        hc.key_store = Some(keychain.clone());
        hc.machine = Some(test_machine());
        hc.hub = Some(Hub::new(&hub, None));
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
            providers,
            seen,
            fake,
            rt,
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let p = self.home.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn shell(&mut self, picked: PathBuf) -> Shell {
        // The same keychain as the host's, and no environment variables.
        let keys = Keys::with_store(&self.paths, Some(self.keychain.clone())).with_env(|_| None);
        let setup = Setup::new(self.paths.clone(), keys)
            .with_machine(test_machine())
            .with_server(None)
            .with_online(true);
        Shell::new(
            AppModel::new(false),
            &SavedState::default(),
            ShellParts {
                host: self.host.clone(),
                host_events: self.events.take().expect("one shell per host"),
                rt: self.rt.handle().clone(),
                setup: Arc::new(setup),
                picker: Arc::new(FakePicker(picked)),
                options: ShellOptions {
                    theme: low_view::theme::low_dark(),
                    themes_dir: self.home.join("themes"),
                    prefs: Default::default(),
                    prefs_file: self.home.join("ui.toml"),
                    auto_allowed: false,
                    intro: false,
                },
                state_file: None,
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
        .with_size(egui::vec2(1200.0, 1800.0))
        .with_max_steps(12)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell)
}

/// Draw frames until `ready` holds (the host answers on other threads).
fn wait<S>(h: &mut Harness<'_, S>, what: &str, ready: impl Fn(&Harness<'_, S>) -> bool) {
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

fn has_text<S>(h: &Harness<'_, S>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn button_disabled<S>(h: &Harness<'_, S>, name: &str) -> bool {
    h.get_by_role_and_label(Role::Button, name)
        .accesskit_node()
        .is_disabled()
}

fn route(h: &Harness<'_, Shell>) -> Route {
    h.state().model().route
}

fn click_radio<S>(h: &mut Harness<'_, S>, name: &str) {
    h.get_by_role_and_label(Role::RadioButton, name).click();
    h.run();
}

fn checked<S>(h: &Harness<'_, S>, role: Role, name: &str) -> bool {
    h.get_by_role_and_label(role, name)
        .accesskit_node()
        .toggled()
        == Some(Toggled::True)
}

/// Replace a field's text.
fn retype<S>(h: &mut Harness<'_, S>, name: &str, text: &str) {
    h.get_by_label(name).focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.get_by_label(name).type_text(text);
    h.run();
}

/// From the first launch to the project step, and on to the first session.
fn start_in(h: &mut Harness<'_, Shell>, folder: &str) {
    assert_eq!(route(h), Route::Onboarding(Step::Project));
    assert!(button_disabled(h, "Start"), "no folder yet");
    h.get_by_label("Choose a folder…").click();
    wait(h, "the folder", |h| has_text(h, folder));
    assert!(!button_disabled(h, "Start"));
    h.get_by_role_and_label(Role::Button, "Start").click();
    wait(h, "the first session", |h| {
        h.query_by_label("Send").is_some()
    });
    let m = h.state().model();
    assert_eq!(m.route, Route::Workspace);
    assert!(m.active.is_some());
}

#[test]
fn the_cloud_path_tests_the_key_stores_it_and_starts() {
    let mut env = Env::new("cloud");
    let folder = env.folder("first-project");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    assert!(has_text(&h, "Welcome to LOW"));
    assert!(has_text(&h, "No telemetry."));
    h.get_by_role_and_label(Role::Button, "Get started").click();
    wait(&mut h, "the model step", |h| {
        route(h) == Route::Onboarding(Step::Models)
    });
    assert!(
        checked(&h, Role::RadioButton, "On this computer"),
        "the default"
    );
    click_radio(&mut h, "Cloud API key");
    assert!(
        checked(&h, Role::RadioButton, "ChatGPT plan"),
        "the first provider"
    );
    click_radio(&mut h, "Anthropic");
    assert!(checked(&h, Role::RadioButton, "Anthropic"));
    assert!(button_disabled(&h, "Continue"), "not tested yet");

    // A wrong key: the provider refuses it, nothing is saved, Continue stays off.
    retype(&mut h, "API key", "sk-wrong");
    h.get_by_role_and_label(Role::Button, "Test").click();
    wait(&mut h, "the refusal", |h| {
        has_text(h, "Anthropic rejected the key")
    });
    assert!(button_disabled(&h, "Continue"));

    // The right one: the key-check job lists the models.
    retype(&mut h, "API key", GOOD_KEY);
    h.get_by_role_and_label(Role::Button, "Test").click();
    wait(&mut h, "the key check", |h| {
        has_text(h, "Key works · 2 models")
    });
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Model")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("claude-opus-5-5"),
        "the provider's suggested model"
    );
    assert!(env.keychain.saved("anthropic").is_none(), "not saved yet");
    assert!(!button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Continue").click();
    wait(&mut h, "the project step", |h| {
        route(h) == Route::Onboarding(Step::Project)
    });
    assert_eq!(
        env.seen.lock().unwrap().clone(),
        ["/v1/models sk-wrong", "/v1/models sk-ant-test"],
        "each key was tested with the provider"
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

    // The stepper: Welcome and Model are done and lead back.
    assert!(h.query_by_label("Step 3 of 3").is_some());
    click_radio_mode(&mut h, "Plan only");
    start_in(&mut h, "first-project");
    let cfg = config::load_user(&env.paths).unwrap();
    assert_eq!(cfg.permissions.default_mode, PermissionMode::Plan);
}

fn click_radio_mode(h: &mut Harness<'_, Shell>, name: &str) {
    click_radio(h, name);
    assert!(checked(h, Role::RadioButton, name));
}

#[test]
fn the_server_path_detects_the_server_and_a_model_is_chosen() {
    let mut env = Env::new("server");
    let folder = env.folder("served");
    let address = format!("{}/v1", env.providers);
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.get_by_role_and_label(Role::Button, "Get started").click();
    h.run();
    click_radio(&mut h, "A server I already run");
    assert!(
        h.query_all_by_label_contains("Ollama 127.0.0.1:11434")
            .next()
            .is_some(),
        "the presets"
    );
    assert!(button_disabled(&h, "Continue"), "nothing detected");
    retype(&mut h, "Server address", &address);
    assert_eq!(h.state().model().onboarding.server.url, address);
    h.get_by_role_and_label(Role::Button, "Detect").click();
    wait(&mut h, "the server's models", |h| has_text(h, "2 models"));
    assert!(
        checked(&h, Role::RadioButton, "qwen3:8b"),
        "the first is chosen"
    );
    click_radio(&mut h, "granite4:8b");
    assert!(!button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Continue").click();
    wait(&mut h, "the project step", |h| {
        route(h) == Route::Onboarding(Step::Project)
    });
    let cfg = config::load_user(&env.paths).unwrap();
    assert_eq!(cfg.default_model.as_deref(), Some("server/granite4:8b"));
    assert_eq!(
        cfg.providers["server"].base_url.as_deref(),
        Some(address.as_str())
    );
    start_in(&mut h, "served");
}

#[test]
fn the_local_path_starts_a_pull_job_and_goes_on_while_it_downloads() {
    let mut env = Env::new("local");
    let folder = env.folder("local-project");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.get_by_role_and_label(Role::Button, "Get started").click();
    wait(&mut h, "this computer", |h| {
        has_text(h, "This computer: a test machine")
    });
    // No llama-server here: the ways forward, and no download of llama.cpp.
    assert!(has_text(&h, "llama.cpp was not found."));
    h.get_by_role_and_label(Role::Button, "How to install")
        .click();
    h.run();
    assert!(
        h.query_by_label("Copy").is_some(),
        "the instructions, with Copy"
    );
    assert!(h.query_by_label("Locate…").is_some());
    assert!(h.query_by_label("Check again").is_some());
    // The suggested model is selected; those that do not fit are folded into one row,
    // and shown cannot be chosen.
    assert!(checked(&h, Role::RadioButton, "IBM Granite 4.2 8B"));
    assert!(
        h.query_by_role_and_label(Role::RadioButton, "Gemma 4 12B")
            .is_none()
    );
    assert!(has_text(
        &h,
        &onboarding::model::too_big_words(
            h.state()
                .model()
                .onboarding
                .local
                .info
                .as_ref()
                .unwrap()
                .suggestions
                .iter()
                .filter(|s| s.fit == low_view::app::Fit::TooBig)
                .count()
        )
    ));
    h.get_by_role_and_label(Role::Button, "Show").click();
    h.run();
    let too_big = h.get_by_role_and_label(Role::RadioButton, "Gemma 4 12B");
    assert!(too_big.accesskit_node().is_disabled());
    assert_eq!(
        too_big.accesskit_node().description().as_deref(),
        Some("Needs 8.2 GB; this computer has 6.8 GB for models."),
        "and say why"
    );
    assert!(!button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Continue").click();
    wait(&mut h, "the project step", |h| {
        route(h) == Route::Onboarding(Step::Project)
    });
    let pull = JobSpec::Pull {
        spec: "granite-4.2-8b".into(),
        file: None,
    };
    assert!(
        env.host.running_jobs().iter().any(|(_, s)| *s == pull),
        "a pull job started: {:?}",
        env.host.running_jobs()
    );
    // Back to the model step: the download's card.
    h.get_by_role_and_label(Role::Button, "Model").click();
    h.run();
    assert_eq!(route(&h), Route::Onboarding(Step::Models));
    assert!(has_text(&h, "You can continue while it downloads."));
    assert!(has_text(&h, "Downloading"));
    h.get_by_role_and_label(Role::Button, "Pause").click();
    h.run();
    wait(&mut h, "the pause", |h| has_text(h, "Paused at"));
    assert!(h.query_by_label("Resume").is_some());
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    wait(&mut h, "the card to go", |h| !has_text(h, "Paused at"));
    assert!(env.host.running_jobs().is_empty());
}

#[test]
fn skipping_opens_the_workspace_with_no_model() {
    let mut env = Env::new("skip");
    let folder = env.folder("skipped");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.get_by_role_and_label(Role::Button, "Skip for now")
        .click();
    h.run();
    let m = h.state().model();
    assert_eq!(m.route, Route::Workspace);
    assert!(!m.has_model, "the shell shows the no-model banner");
    assert!(
        config::load_user(&env.paths)
            .unwrap()
            .default_model
            .is_none()
    );
    // Its button leads back to the model step.
    h.state_mut().dispatch(AppAction::Ui(UiAction::SetUpModel));
    h.run();
    assert_eq!(route(&h), Route::Onboarding(Step::Models));
}

#[test]
fn enter_presses_the_main_button_and_esc_goes_back() {
    let mut env = Env::new("keys");
    let folder = env.folder("k");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(route(&h), Route::Onboarding(Step::Models));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(route(&h), Route::Onboarding(Step::Welcome));
}

// ---------------------------------------------------------------------------------------
// The page alone, drawn from reduced states.

struct Page {
    model: AppModel,
    out: Vec<UiAction>,
}

fn page(model: AppModel) -> Harness<'static, Page> {
    let look = Look::new(&low_view::theme::low_dark());
    Harness::builder()
        .with_size(egui::vec2(1200.0, 1200.0))
        .with_max_steps(8)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(
            |ui, p: &mut Page| {
                if let Route::Onboarding(step) = p.model.route {
                    let mut out = Vec::new();
                    onboarding::page(ui, &p.model, step, &mut out);
                    // As the shell does: reduce what the user did (its effects are not run).
                    for a in out {
                        p.model.apply(AppAction::Ui(a.clone()));
                        p.out.push(a);
                    }
                }
            },
            Page {
                model,
                out: Vec::new(),
            },
        )
}

fn ob(m: &mut AppModel, a: OnboardingAction) {
    m.apply(AppAction::Ui(UiAction::Onboarding(a)));
}

fn local_info(online: bool, fits: bool) -> LocalInfo {
    let s = |id: &str, name: &str, gb: f64, fit: Fit| Suggestion {
        id: id.into(),
        name: name.into(),
        about: "dense 8B".into(),
        license: "Apache-2.0".into(),
        size_gb: gb,
        fit,
        need_mib: (gb * 954.0) as u64 + 1536,
        ctx: None,
        installed: None,
    };
    let fit = if fits { Fit::Fits } else { Fit::TooBig };
    LocalInfo {
        server: Some("/usr/local/bin/llama-server".into()),
        server_version: Some("b6123".into()),
        install_hint: "brew install llama.cpp".into(),
        memory_mib: Some(16_384),
        chip: Some("Apple M5".into()),
        budget_mib: 10_854,
        suggestions: vec![
            s("granite-4.2-8b", "IBM Granite 4.2 8B", 3.4, fit),
            s("gemma-4-26b", "Gemma 4 26B", 14.6, Fit::TooBig),
        ],
        suggested: fits.then_some(0),
        online,
        ..Default::default()
    }
}

fn local_page(info: Option<LocalInfo>) -> AppModel {
    let mut m = AppModel::new(false);
    ob(&mut m, OnboardingAction::Start);
    if let Some(i) = info {
        m.apply(AppAction::Done(Outcome::Local(i)));
    }
    m
}

fn job(m: &mut AppModel, event: JobEvent) {
    m.apply(AppAction::Host(AppEvent::Job {
        id: JobId(1),
        event,
    }));
}

#[test]
fn the_local_path_shows_its_states() {
    // Looking at the machine.
    let h = page(local_page(None));
    assert!(has_text(&h, "Looking at this computer"));
    assert!(button_disabled(&h, "Continue"));
    // Found, with its version and path.
    let h = page(local_page(Some(local_info(true, true))));
    assert!(has_text(
        &h,
        "This computer: 16 GB memory, Apple M5, about 10.6 GB usable for models"
    ));
    assert!(has_text(&h, "llama.cpp found: version b6123"));
    assert!(has_text(&h, "/usr/local/bin/llama-server"));
    assert!(h.query_by_label("Suggested").is_some());
    assert!(h.query_by_label("Fits").is_some());
    assert!(
        h.query_by_label("Download").is_some(),
        "the chosen row's Download"
    );
    assert!(!button_disabled(&h, "Continue"));
    // No connection: a banner, the fit unknown, nothing to download.
    let h = page(local_page(Some(local_info(false, true))));
    assert!(has_text(
        &h,
        "No connection. Models cannot be downloaded now."
    ));
    assert!(h.query_by_label("Fits").is_none());
    assert!(h.query_all_by_label("Unknown").next().is_some());
    assert!(button_disabled(&h, "Continue"));
    // Nothing fits.
    let h = page(local_page(Some(local_info(true, false))));
    assert!(has_text(&h, "No suggested model fits in 10.6 GB."));
    // "Other": a field and "Choose a file…".
    let mut h = page(local_page(Some(local_info(true, true))));
    click_radio(&mut h, onboarding::model::OTHER);
    h.run();
    assert!(h.query_by_label(onboarding::model::REPOSITORY).is_some());
    assert!(h.query_by_label("Choose a file…").is_some());
}

#[test]
fn the_download_card_follows_its_job() {
    let mut m = local_page(Some(local_info(true, true)));
    ob(&mut m, OnboardingAction::Download);
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: JobId(1),
        purpose: JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        },
    }));
    let gb = 1_000_000_000;
    job(
        &mut m,
        JobEvent::Progress {
            rate: None,
            done: 21 * gb / 10,
            total: 34 * gb / 10,
            note: "granite-4.2-8b-Q4_K_M.gguf".into(),
        },
    );
    let mut h = page(m);
    assert!(has_text(&h, "granite-4.2-8b-Q4_K_M.gguf"));
    assert!(has_text(&h, "2.1 of 3.4 GB"));
    assert!(has_text(&h, "You can continue while it downloads."));
    assert!(
        h.query_by_label("Download of IBM Granite 4.2 8B").is_some(),
        "the bar"
    );
    h.get_by_role_and_label(Role::Button, "Pause").click();
    h.run();
    assert!(
        h.state()
            .out
            .contains(&UiAction::Onboarding(OnboardingAction::Pause))
    );
    // Verifying, then failed, as the job says.
    let m = &mut h.state_mut().model;
    job(
        m,
        JobEvent::Progress {
            rate: None,
            done: 34 * gb / 10,
            total: 34 * gb / 10,
            note: String::new(),
        },
    );
    h.run();
    assert!(has_text(&h, "Checking SHA-256"));
    let m = &mut h.state_mut().model;
    job(
        m,
        JobEvent::Finished {
            ok: false,
            message: "the file did not match its checksum".into(),
            data: None,
        },
    );
    h.run();
    assert!(has_text(
        &h,
        "The file did not match its checksum. The part already downloaded is kept."
    ));
    assert!(h.query_by_label("Retry").is_some());
    assert!(h.query_by_label("Remove").is_some());
    assert!(!has_text(&h, "You can continue while it downloads."));
}

#[test]
fn the_project_step_lists_folders_from_the_terminal() {
    let mut m = AppModel::new(false);
    m.route = Route::Onboarding(Step::Project);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    m.projects.push(low_types::Project {
        scratch: false,
        broad: None,
        id: low_types::ProjectId("api".into()),
        path: PathBuf::from("/work/api-server"),
        name: "api-server".into(),
        last_opened: now - 2 * 86_400,
        pinned: false,
        trusted: false,
        trust_pending: false,
        missing: false,
    });
    let mut h = page(m);
    assert!(has_text(&h, "Found from the terminal"));
    assert_eq!(
        h.get_by_role_and_label(Role::CheckBox, "api-server")
            .accesskit_node()
            .description()
            .as_deref(),
        Some("/work/api-server, last used 2 days ago")
    );
    assert!(
        checked(&h, Role::RadioButton, "Ask first"),
        "the default mode"
    );
    assert!(h.query_by_label("Recommended").is_some());
    assert!(button_disabled(&h, "Start"));
    h.get_by_role_and_label(Role::CheckBox, "api-server")
        .click();
    h.run();
    assert_eq!(
        h.state().out,
        [UiAction::Onboarding(OnboardingAction::ChooseProject(
            low_types::ProjectId("api".into())
        ))]
    );
    h.run();
    assert!(checked(&h, Role::CheckBox, "api-server"));
    assert!(!button_disabled(&h, "Start"));
}

#[test]
fn the_cards_stack_below_720_and_the_page_goes_idle() {
    let look = Look::new(&low_view::theme::low_dark());
    for width in [1200.0, 700.0] {
        let mut m2 = AppModel::new(false);
        ob(&mut m2, OnboardingAction::Start);
        ob(&mut m2, OnboardingAction::Source(Source::Cloud));
        let mut h = Harness::builder()
            .with_size(egui::vec2(width, 900.0))
            .with_context_setup({
                let look = look.clone();
                move |ctx| theme::apply(ctx, look)
            })
            .build_ui_state(
                |ui, m: &mut AppModel| {
                    let mut out = Vec::new();
                    onboarding::page(ui, m, Step::Models, &mut out);
                },
                m2,
            );
        h.run();
        let cards: Vec<egui::Rect> = ["On this computer", "Cloud API key"]
            .iter()
            .map(|n| h.get_by_role_and_label(Role::RadioButton, n).rect())
            .collect();
        if width > 720.0 {
            assert_eq!(cards[0].top(), cards[1].top(), "one row");
        } else {
            assert!(cards[1].top() > cards[0].bottom(), "stacked");
        }
        // Nothing moves while the page waits: no frame is asked for.
        h.run();
        let delay = h
            .output()
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|v| v.repaint_delay)
            .unwrap_or(Duration::MAX);
        assert_eq!(delay, Duration::MAX);
    }
}

#[test]
fn the_shell_shows_the_no_model_banner_or_the_download_it_waits_for() {
    use low_app::ui::banners;
    use low_view::app::{NO_MODEL, SET_UP_MODEL};
    // Skipped: the app banner, with "Set up a model".
    let mut m = AppModel::new(false);
    ob(&mut m, OnboardingAction::Skip);
    let b = banners::app_banner(&m).expect("the no-model banner");
    assert_eq!(b.text, NO_MODEL);
    assert_eq!(
        b.buttons,
        [(
            SET_UP_MODEL.into(),
            banners::BannerAct::Ui(UiAction::SetUpModel)
        )]
    );
    assert!(banners::session_banner(&m, None).is_none());
    // "Start" while the chosen model downloads: the session banner says so instead.
    let mut m = local_page(Some(local_info(true, true)));
    ob(&mut m, OnboardingAction::Continue);
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: JobId(1),
        purpose: JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        },
    }));
    job(
        &mut m,
        JobEvent::Progress {
            rate: None,
            done: 62,
            total: 100,
            note: String::new(),
        },
    );
    ob(
        &mut m,
        OnboardingAction::DropFolder(PathBuf::from("/work/api")),
    );
    ob(&mut m, OnboardingAction::Finish);
    assert_eq!(m.route, Route::Workspace);
    assert!(banners::app_banner(&m).is_none());
    assert_eq!(
        banners::session_banner(&m, None).map(|b| b.text).as_deref(),
        Some("granite-4.2-8b is downloading (62 %). Your first message is sent when it is ready.")
    );
}

/// While the first session waits for its model's download, the chat area takes the first
/// message, which waits for the session to open (ui-spec.md 6.3).
#[test]
fn the_first_message_is_typed_while_the_model_downloads() {
    let mut m = local_page(Some(local_info(true, true)));
    ob(&mut m, OnboardingAction::Continue);
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: JobId(1),
        purpose: JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        },
    }));
    job(
        &mut m,
        JobEvent::Progress {
            rate: None,
            done: 30,
            total: 100,
            note: String::new(),
        },
    );
    ob(
        &mut m,
        OnboardingAction::DropFolder(PathBuf::from("/work/api")),
    );
    ob(&mut m, OnboardingAction::Finish);
    assert!(m.waits_for_download());
    struct Screen {
        model: AppModel,
        cache: low_app::ui::UiCache,
    }
    let look = Look::new(&low_view::theme::low_dark());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .with_max_steps(12)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(
            |ui, s: &mut Screen| {
                for a in low_app::ui::frame(ui, &s.model, &mut s.cache, None) {
                    s.model.apply(AppAction::Ui(a));
                }
            },
            Screen {
                model: m,
                cache: Default::default(),
            },
        );
    h.run();
    assert!(
        h.query_all_by_label_contains("is downloading")
            .next()
            .is_some()
    );
    let text = h.get_by_role(Role::MultilineTextInput);
    text.focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("Explain the parser");
    h.run();
    h.get_by_label("Send").click();
    h.run();
    assert_eq!(
        h.state().model.first_message.as_deref(),
        Some("Explain the parser")
    );
    let text = h.get_by_role(Role::MultilineTextInput);
    assert!(text.accesskit_node().is_disabled(), "it takes no more");
    assert_eq!(
        text.accesskit_node().value().as_deref(),
        Some("Explain the parser")
    );
}

// ---------------------------------------------------------------------------------------
// The ChatGPT plan

/// Pages the frames of `h` asked the system browser to open since the last call.
fn opened_urls<S>(h: &Harness<'_, S>) -> Vec<String> {
    h.output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect()
}

/// Draw frames one at a time until `ready`, keeping every page opened on the way.
fn step_until(
    h: &mut Harness<'_, Shell>,
    what: &str,
    opened: &mut Vec<String>,
    ready: impl Fn(&Harness<'_, Shell>) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.step();
        opened.extend(opened_urls(h));
        if ready(h) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// "Continue with ChatGPT" runs a sign-in job through the real host: its page (an address
/// on this computer) opens in the browser once, the page waits with Cancel and "Open the
/// page again", and Cancel stops the job and says nothing.
#[test]
fn the_chatgpt_plan_signs_in_in_the_browser_and_can_be_cancelled() {
    let mut env = Env::new("chatgpt");
    let folder = env.folder("plan");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.get_by_role_and_label(Role::Button, "Get started").click();
    wait(&mut h, "the model step", |h| {
        route(h) == Route::Onboarding(Step::Models)
    });
    assert_eq!(
        h.get_by_role_and_label(Role::RadioButton, "Cloud API key")
            .accesskit_node()
            .description()
            .as_deref(),
        Some("ChatGPT plan, or an API key: Claude, OpenAI, OpenRouter, Venice")
    );
    click_radio(&mut h, "Cloud API key");
    assert!(checked(&h, Role::RadioButton, "ChatGPT plan"));
    assert!(has_text(&h, "Use your ChatGPT plan"));
    assert!(h.query_by_label("API key").is_none(), "no key to paste");
    assert!(button_disabled(&h, "Continue"));
    assert!(button_disabled(&h, "Model"), "nothing to choose yet");

    let mut opened = Vec::new();
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    step_until(&mut h, "the sign-in page", &mut opened, |h| {
        h.state()
            .model()
            .onboarding
            .cloud
            .signing_in
            .as_ref()
            .is_some_and(|w| w.url.is_some())
    });
    for _ in 0..4 {
        h.step();
        opened.extend(opened_urls(&h));
    }
    assert_eq!(opened.len(), 1, "opened once: {opened:?}");
    assert!(
        opened[0].starts_with("http://127.0.0.1:") && opened[0].contains("/auth/start"),
        "a page on this computer: {}",
        opened[0]
    );
    assert!(has_text(&h, "Finish signing in in your browser."));
    assert!(button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Open the page again")
        .click();
    let mut again = Vec::new();
    step_until(&mut h, "the page again", &mut again, |_| true);
    h.step();
    again.extend(opened_urls(&h));
    assert_eq!(again, opened, "the same page");

    h.get_by_role_and_label(Role::Button, "Cancel").click();
    wait(&mut h, "the sign-in to stop", |h| {
        h.state().model().onboarding.cloud.signing_in.is_none()
    });
    let c = &h.state().model().onboarding.cloud;
    assert_eq!(c.plan_error, None, "Cancel says nothing");
    assert!(c.account.is_none());
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Button, "Continue with ChatGPT")
            .is_some()
    );
    assert!(!has_text(&h, "Finish signing in in your browser."));
}

fn account(plan: bool) -> low_types::AccountInfo {
    low_types::AccountInfo {
        state: low_types::SignInState::SignedIn,
        label: Some("ada@example.com".into()),
        email: Some("ada@example.com".into()),
        plan_usage: plan,
    }
}

/// The cloud path with a sign-in started as job 1 (its effects not run).
fn plan_page() -> AppModel {
    let mut m = AppModel::new(false);
    ob(&mut m, OnboardingAction::Start);
    ob(&mut m, OnboardingAction::Source(Source::Cloud));
    ob(
        &mut m,
        OnboardingAction::SignIn {
            consent: false,
            fresh: false,
        },
    );
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: JobId(1),
        purpose: JobPurpose::SignIn(CloudProvider::ChatGpt),
    }));
    m
}

/// Signed in: the account, then the plan's models by their names; Continue saves the slug.
#[test]
fn the_chatgpt_plan_shows_the_account_then_its_models() {
    let mut m = plan_page();
    let result = serde_json::json!({"provider": "chatgpt", "first_time": true,
        "account": {"state": "signed_in", "label": "ada@example.com",
                    "email": "ada@example.com", "plan_usage": true}});
    job(
        &mut m,
        JobEvent::Finished {
            ok: true,
            message: "Signed in as ada@example.com".into(),
            data: Some(result),
        },
    );
    assert!(m.plan_welcome);
    let mut h = page(m);
    assert!(has_text(&h, "Signed in as ada@example.com"));
    assert!(button_disabled(&h, "Model"), "listing");
    let m = &mut h.state_mut().model;
    m.apply(AppAction::Done(Outcome::JobStarted {
        id: JobId(2),
        purpose: JobPurpose::CloudModels(CloudProvider::ChatGpt),
    }));
    m.apply(AppAction::Host(AppEvent::Job {
        id: JobId(2),
        event: JobEvent::Finished {
            ok: true,
            message: "2 models".into(),
            data: Some(
                serde_json::json!({"provider": "chatgpt", "default": 0, "models": [
                {"id": "gpt-6.2-sol", "name": "GPT-6.2 Sol"},
                {"id": "gpt-6.1-sol", "name": "GPT-6.1 Sol"}]}),
            ),
        },
    }));
    h.run();
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Model")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("GPT-6.2 Sol"),
        "the display name, first listed"
    );
    assert!(!button_disabled(&h, "Continue"));
    assert!(
        h.query_by_role_and_label(Role::Button, "Continue with ChatGPT")
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, "Continue").click();
    h.run();
    assert_eq!(
        h.state().model.onboarding.chosen_model().as_deref(),
        Some("chatgpt/gpt-6.2-sol")
    );
}

/// A failed sign-in shows the host's sentence and "Register again"; plan use off offers
/// "Enable ChatGPT plan usage".
#[test]
fn the_chatgpt_plan_shows_errors_and_asks_for_plan_use() {
    let declined = "You declined to connect LOW to your ChatGPT plan. Nothing was changed.";
    let mut m = plan_page();
    job(
        &mut m,
        JobEvent::Finished {
            ok: false,
            message: declined.into(),
            data: None,
        },
    );
    let mut h = page(m);
    assert!(has_text(&h, declined));
    h.get_by_role_and_label(Role::Button, "Register again")
        .click();
    h.run();
    assert!(
        h.state()
            .out
            .contains(&UiAction::Onboarding(OnboardingAction::SignIn {
                consent: false,
                fresh: true
            }))
    );
    // Plan use not allowed.
    let mut m = plan_page();
    m.onboarding.cloud.signing_in = None;
    m.apply(AppAction::Done(Outcome::AccountFound {
        provider: CloudProvider::ChatGpt,
        account: Some(account(false)),
    }));
    let mut h = page(m);
    assert!(has_text(
        &h,
        "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. Enable it, \
         or use an API key."
    ));
    assert!(button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Enable ChatGPT plan usage")
        .click();
    h.run();
    assert!(
        h.state()
            .out
            .contains(&UiAction::Onboarding(OnboardingAction::SignIn {
                consent: true,
                fresh: false
            }))
    );
}

/// The whole sign-in against a fake OpenAI: the page opened in the "browser" is approved,
/// the account and the plan's models show, the first-time dialog is shown once, and
/// Continue saves `chatgpt/<slug>` (no key, no token in config.toml).
#[test]
fn the_chatgpt_plan_signs_in_against_openai_and_saves_its_model() {
    let mut env = Env::with_fake_openai("chatgpt-fake");
    let folder = env.folder("plan");
    let shell = env.shell(folder);
    let mut h = harness(shell);
    h.run();
    h.get_by_role_and_label(Role::Button, "Get started").click();
    wait(&mut h, "the model step", |h| {
        route(h) == Route::Onboarding(Step::Models)
    });
    click_radio(&mut h, "Cloud API key");
    let mut opened = Vec::new();
    h.get_by_role_and_label(Role::Button, "Continue with ChatGPT")
        .click();
    step_until(&mut h, "the sign-in page", &mut opened, |h| {
        h.state()
            .model()
            .onboarding
            .cloud
            .signing_in
            .as_ref()
            .is_some_and(|w| w.url.is_some())
    });
    assert_eq!(opened.len(), 1, "opened once: {opened:?}");
    // The user approves in the browser.
    let fake = env.fake.clone().unwrap();
    let (status, _) = env.rt.block_on(fake.browse(&opened[0])).unwrap();
    assert_eq!(status, 200, "LOW's page after the callback");
    wait(&mut h, "the account", |h| {
        has_text(h, "Signed in as ada@example.com")
    });
    wait(&mut h, "the plan's models", |h| {
        !h.state().model().onboarding.cloud.models.is_empty()
    });
    h.run();
    let c = &h.state().model().onboarding.cloud;
    assert_eq!(
        c.models,
        ["gpt-6.2-sol", "gpt-6.1-sol"],
        "listed only, in order"
    );
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Model")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("GPT-6.2 Sol")
    );
    // The first sign-in with plan use: the dialog, once.
    assert!(h.state().model().plan_welcome);
    assert!(has_text(&h, "You're using your ChatGPT plan"));
    h.get_by_role_and_label(Role::Button, "Got it").click();
    h.run();
    assert!(!h.state().model().plan_welcome);
    assert!(!has_text(&h, "You're using your ChatGPT plan"));
    assert!(!button_disabled(&h, "Continue"));
    h.get_by_role_and_label(Role::Button, "Continue").click();
    wait(&mut h, "the project step", |h| {
        route(h) == Route::Onboarding(Step::Project)
    });
    let cfg = config::load_user(&env.paths).unwrap();
    assert_eq!(cfg.default_model.as_deref(), Some("chatgpt/gpt-6.2-sol"));
    let text = std::fs::read_to_string(env.paths.config_file()).unwrap();
    assert!(!text.contains("token"), "no token in config.toml:\n{text}");
    // The browser reached OpenAI only through LOW's page; the models were asked for.
    assert!(!fake.requests_to("/v1/models").is_empty());
}
