//! "Check for updates" in the egui app (docs/updates.md): About's button and General's
//! "Check now" are disabled with their reason while LOW has no releases address, a click
//! asks once, the result line says what was found, and the palette's action opens About
//! and checks, against a releases page on 127.0.0.1. The update itself: "Update" starts
//! one job per click, its progress is drawn, "Cancel" stops it, "Restart now" asks first
//! while sessions work, an installation something else updates shows its command with
//! "Copy" and no "Update", and the shell keeps LOW open over a message not sent. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::effects::Picker;
use low_app::setup::Setup;
use low_app::ui::UiCache;
use low_app::ui::pages::settings::settings_page;
use low_app::ui::theme::{self, Look};
use low_app::{Shell, ShellOptions, ShellParts};
use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::secrets::{Keys, MemoryKeyStore};
use low_types::UpdateInfo;
use low_types::{AppEvent, InstallKind, InstallUpdate, JobEvent, JobId, SessionId, SessionStatus};
use low_view::app::settings::{
    Facts, Loaded, Section, SettingsAction, SettingsEffect, SettingsJob, SettingsOutcome,
    UPDATES_HELP, UpdatePhase,
};
use low_view::app::{
    AppAction, AppModel, Effect, Outcome, PaletteAction, Route, SavedState, UiAction,
};
use low_view::palette::{Extra, Target as Run};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// The Settings page over a model; effects are kept, not run.
struct Page {
    model: AppModel,
    cache: UiCache,
    effects: Vec<Effect>,
    /// The page's actions, as it sent them.
    actions: Vec<UiAction>,
}

impl Page {
    fn frame(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        settings_page(ui, &self.model, &mut self.cache, &mut out);
        for a in out {
            self.actions.push(a.clone());
            let fx = self.model.apply(AppAction::Ui(a));
            self.effects.extend(fx);
        }
    }

    fn starts(&self) -> usize {
        self.effects
            .iter()
            .filter(|e| matches!(e, Effect::Settings(SettingsEffect::StartUpdate)))
            .count()
    }

    fn sent(&self, a: &SettingsAction) -> usize {
        self.actions
            .iter()
            .filter(|x| matches!(x, UiAction::Settings(s) if s == a))
            .count()
    }

    fn checks(&self) -> usize {
        self.effects
            .iter()
            .filter(|e| matches!(e, Effect::Settings(SettingsEffect::CheckUpdates)))
            .count()
    }
}

fn page(releases: bool) -> Harness<'static, Page> {
    let mut model = AppModel::new(true);
    model.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        None,
    ))));
    model.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(Loaded {
            theme: "low-dark".into(),
            facts: Facts {
                version: "0.2.0".into(),
                releases,
                ..Facts::default()
            },
            ..Loaded::default()
        }),
    ))));
    Harness::builder()
        .with_size(vec2(1200.0, 1600.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, p: &mut Page| p.frame(ui),
            Page {
                model,
                cache: UiCache::default(),
                effects: Vec::new(),
                actions: Vec::new(),
            },
        )
}

fn go(h: &mut Harness<'_, Page>, section: Section) {
    h.get_by_role_and_label(Role::Button, section.title())
        .click();
    h.run();
}

fn has_text(h: &Harness<'_, Page>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn without_an_address_both_buttons_are_disabled_and_ask_nobody() {
    let mut h = page(false);
    go(&mut h, Section::About);
    let b = h.get_by_role_and_label(Role::Button, "Check for updates");
    assert!(b.accesskit_node().is_disabled());
    b.click();
    h.run();
    go(&mut h, Section::General);
    // The row's help line is painted under its label (rows give it no name of its own).
    assert!(has_text(&h, "Check for updates"));
    assert_eq!(
        low_view::app::settings::row_by_id("app.check_updates").and_then(|r| r.detail),
        Some(UPDATES_HELP)
    );
    assert!(!has_text(&h, "Weekly"), "no schedule to choose");
    let b = h.get_by_role_and_label(Role::Button, "Check now");
    assert!(b.accesskit_node().is_disabled());
    b.click();
    h.run();
    assert_eq!(h.state().checks(), 0);
}

#[test]
fn a_click_checks_once_and_the_line_says_what_was_found() {
    let mut h = page(true);
    go(&mut h, Section::About);
    h.get_by_role_and_label(Role::Button, "Check for updates")
        .click();
    h.run();
    // A second click while the first runs asks nothing more.
    h.get_by_role_and_label(Role::Button, "Check for updates")
        .click();
    h.run();
    assert_eq!(h.state().checks(), 1);
    assert!(has_text(&h, "Checking…"));
    h.state_mut().model.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::Updates(Ok(UpdateInfo {
            current: "0.2.0".into(),
            latest: Some("0.2.1".into()),
            url: Some("https://example.invalid/releases/v0.2.1".into()),
            install: None,
        })),
    )));
    h.run();
    assert!(has_text(&h, "LOW 0.2.1 is available."));
    h.get_by_role_and_label(Role::Button, "What's new").click();
    h.run();
    assert!(h.state().effects.contains(&Effect::OpenUrl(
        "https://example.invalid/releases/v0.2.1".into()
    )));

    // General's "Check now" is the same check, with the same line.
    go(&mut h, Section::General);
    assert!(has_text(&h, "LOW 0.2.1 is available."));
    h.get_by_role_and_label(Role::Button, "Check now").click();
    h.run();
    assert_eq!(h.state().checks(), 2);
    h.state_mut().model.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::Updates(Ok(UpdateInfo {
            current: "0.2.0".into(),
            latest: Some("0.2.0".into()),
            url: Some("https://example.invalid/releases/v0.2.0".into()),
            install: None,
        })),
    )));
    h.run();
    assert!(has_text(&h, "LOW 0.2.0 is the latest version."));
    assert!(!has_text(&h, "What's new"));
    h.state_mut().model.apply(AppAction::Done(Outcome::Settings(
        SettingsOutcome::Updates(Err("LOW could not reach the releases page".into())),
    )));
    h.run();
    assert!(has_text(
        &h,
        "Could not check: LOW could not reach the releases page"
    ));
}

// ---------------------------------------------------------------------------------------
// The update, on the page
// ---------------------------------------------------------------------------------------

const UPDATE_JOB: JobId = JobId(41);

fn found(install: InstallUpdate) -> AppAction {
    AppAction::Done(Outcome::Settings(SettingsOutcome::Updates(Ok(
        UpdateInfo {
            current: "0.2.0".into(),
            latest: Some("0.3.0".into()),
            url: Some("https://example.invalid/releases/v0.3.0".into()),
            install: Some(install),
        },
    ))))
}

fn own() -> InstallUpdate {
    InstallUpdate::Own {
        kind: InstallKind::Archive,
        asks_password: false,
    }
}

/// The page with LOW 0.3.0 found, for this installation's `install`, on About.
fn found_page(install: InstallUpdate) -> Harness<'static, Page> {
    let mut h = page(true);
    go(&mut h, Section::About);
    h.state_mut().model.apply(found(install));
    h.run();
    h
}

/// The host started the update job: the page as the executor answers `StartUpdate`.
fn job_started(h: &mut Harness<'_, Page>) {
    apply(
        h,
        AppAction::Done(Outcome::Settings(SettingsOutcome::JobStarted {
            id: UPDATE_JOB,
            job: SettingsJob::Update,
        })),
    );
}

fn job(h: &mut Harness<'_, Page>, event: JobEvent) {
    apply(
        h,
        AppAction::Host(AppEvent::Job {
            id: UPDATE_JOB,
            event,
        }),
    );
}

/// Reduce an action as the shell would, keeping its effects, and draw.
fn apply(h: &mut Harness<'_, Page>, a: AppAction) {
    let fx = h.state_mut().model.apply(a);
    h.state_mut().effects.extend(fx);
    h.run();
}

fn progress(done: u64, total: u64) -> JobEvent {
    JobEvent::Progress {
        done,
        total,
        note: String::new(),
        rate: None,
    }
}

/// "Update" was clicked, and the update downloaded and is ready to run once LOW restarts.
fn ready(h: &mut Harness<'_, Page>) {
    apply(
        h,
        AppAction::Ui(UiAction::Settings(SettingsAction::StartUpdate)),
    );
    job_started(h);
    job(
        h,
        JobEvent::Finished {
            ok: true,
            message: String::new(),
            data: Some(serde_json::json!({ "version": "0.3.0" })),
        },
    );
}

fn progress_bar<'h>(h: &'h Harness<'_, Page>) -> Option<egui_kittest::Node<'h>> {
    h.query_all_by_role_and_label(Role::ProgressIndicator, "Update progress")
        .next()
}

#[test]
fn update_starts_one_job_a_click_and_draws_its_progress() {
    let mut h = found_page(own());
    assert!(has_text(&h, "LOW 0.3.0 is available."));
    assert!(progress_bar(&h).is_none(), "no bar before the update");
    h.get_by_role_and_label(Role::Button, "Update").click();
    h.run();
    // A second click before the job is under way starts nothing more.
    if let Some(b) = h.query_by_role_and_label(Role::Button, "Update") {
        b.click();
        h.run();
    }
    assert_eq!(h.state().starts(), 1);
    job_started(&mut h);
    // The size is not known yet: a bar that says nothing of how far it is.
    job(&mut h, progress(0, 0));
    let bar = progress_bar(&h).expect("the bar while the size is not known");
    assert_eq!(bar.accesskit_node().numeric_value(), None);
    job(&mut h, progress(25, 100));
    let bar = progress_bar(&h).expect("the bar while it downloads");
    assert_eq!(bar.accesskit_node().numeric_value(), Some(25.0));
    assert!(h.query_by_role_and_label(Role::Button, "Update").is_none());
    assert_eq!(h.state().starts(), 1);
}

#[test]
fn cancel_stops_the_update_job() {
    let mut h = found_page(own());
    h.get_by_role_and_label(Role::Button, "Update").click();
    h.run();
    job_started(&mut h);
    job(&mut h, progress(10, 100));
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    assert_eq!(h.state().sent(&SettingsAction::CancelUpdate), 1);
    assert!(
        h.state().effects.contains(&Effect::CancelJob(UPDATE_JOB)),
        "{:?}",
        h.state().effects
    );
}

#[test]
fn a_failed_update_offers_try_again_which_starts_it_again() {
    let mut h = found_page(own());
    h.get_by_role_and_label(Role::Button, "Update").click();
    h.run();
    job_started(&mut h);
    job(
        &mut h,
        JobEvent::Finished {
            ok: false,
            message: "the download stopped".into(),
            data: None,
        },
    );
    assert!(has_text(&h, "the download stopped"));
    h.get_by_role_and_label(Role::Button, "Try again").click();
    h.run();
    assert_eq!(h.state().starts(), 2);
}

fn restarts(p: &Page) -> usize {
    p.effects
        .iter()
        .filter(|e| matches!(e, Effect::Settings(SettingsEffect::Restart)))
        .count()
}

#[test]
fn restart_now_restarts_at_once_when_nothing_works() {
    let mut h = found_page(own());
    ready(&mut h);
    assert!(matches!(
        h.state().model.settings.update,
        UpdatePhase::Ready { .. }
    ));
    // Ready while nothing works: LOW restarts by itself (the shell may decline, and the
    // button stays).
    assert_eq!(restarts(h.state()), 1);
    h.get_by_role_and_label(Role::Button, "Restart now").click();
    h.run();
    assert_eq!(h.state().sent(&SettingsAction::RestartToUpdate), 1);
    assert_eq!(restarts(h.state()), 2, "{:?}", h.state().effects);
}

#[test]
fn restart_now_asks_first_while_sessions_work() {
    let mut h = found_page(own());
    for id in ["a", "b"] {
        h.state_mut()
            .model
            .statuses
            .insert(SessionId(id.into()), SessionStatus::Running);
    }
    ready(&mut h);
    assert_eq!(restarts(h.state()), 0, "not by itself while sessions work");
    h.get_by_role_and_label(Role::Button, "Restart now").click();
    h.run();
    assert!(has_text(&h, "2 sessions are still working."));
    assert!(has_text(&h, "They stop now and can be resumed later."));
    assert_eq!(h.state().sent(&SettingsAction::RestartToUpdate), 0);
    // Cancel: nothing restarts, and the question is gone.
    h.get_by_role_and_label(Role::Button, "Cancel").click();
    h.run();
    assert!(!has_text(&h, "2 sessions are still working."));
    assert_eq!(h.state().sent(&SettingsAction::RestartToUpdate), 0);
    // Again, and Restart.
    h.get_by_role_and_label(Role::Button, "Restart now").click();
    h.run();
    h.get_by_role_and_label(Role::Button, "Restart").click();
    h.run();
    assert_eq!(h.state().sent(&SettingsAction::RestartToUpdate), 1);
    assert_eq!(restarts(h.state()), 1);
}

#[test]
fn an_installation_something_else_updates_shows_its_command_to_copy() {
    let mut h = found_page(InstallUpdate::Other {
        kind: InstallKind::Homebrew,
        why: "Homebrew updates LOW.".into(),
        command: Some("brew upgrade low".into()),
    });
    assert!(has_text(&h, "brew upgrade low"));
    assert!(h.query_by_role_and_label(Role::Button, "Update").is_none());
    h.get_by_role_and_label(Role::Button, "Copy").click();
    h.run();
    assert_eq!(h.state().sent(&SettingsAction::CopyUpdateCommand), 1);
    assert!(
        h.state()
            .effects
            .contains(&Effect::Copy("brew upgrade low".into()))
    );
    assert_eq!(h.state().starts(), 0);
    // General shows the same.
    go(&mut h, Section::General);
    assert!(has_text(&h, "brew upgrade low"));
    assert!(h.query_by_role_and_label(Role::Button, "Update").is_none());
}

// ---------------------------------------------------------------------------------------
// The palette, through the shell and a real host
// ---------------------------------------------------------------------------------------

struct NoPicker;

impl Picker for NoPicker {
    fn pick_folder(&self) -> Option<PathBuf> {
        None
    }
    fn pick_model_file(&self) -> Option<PathBuf> {
        None
    }
}

/// A releases page that answers with `v99.0.0` and keeps each request's head.
async fn releases(seen: Arc<Mutex<Vec<String>>>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/releases", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                seen.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&head).into_owned());
                let body =
                    r#"{"tag_name":"v99.0.0","html_url":"https://example.invalid/r/v99.0.0"}"#;
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

#[test]
fn the_palettes_action_opens_about_and_checks_once() {
    let home = std::env::temp_dir().join(format!("low-app-updates-{}", std::process::id()));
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
    let base = rt.block_on(releases(seen.clone()));
    let keychain = Arc::new(MemoryKeyStore::new());
    let mut hc = HostConfig::new(paths.clone());
    hc.key_store = Some(keychain.clone());
    hc.update_api = Some(base);
    let (host, events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let keys = Keys::with_store(&paths, Some(keychain)).with_env(|_| None);
    let shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), keys)),
            picker: Arc::new(NoPicker),
            options: ShellOptions {
                theme: low_view::theme::low_dark(),
                themes_dir: home.join("themes"),
                prefs: Default::default(),
                prefs_file: home.join("ui.toml"),
                auto_allowed: false,
                intro: false,
            },
            state_file: None,
        },
    );
    let mut h = Harness::builder()
        .with_size(vec2(1200.0, 800.0))
        .with_max_steps(12)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell);
    h.run();
    assert!(seen.lock().unwrap().is_empty(), "nothing asks on its own");
    h.state_mut()
        .dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Run(
            Run::Extra(Extra::CheckForUpdates),
        ))));
    let deadline = Instant::now() + Duration::from_secs(10);
    while h.state().model().settings.updates.is_none() {
        assert!(Instant::now() < deadline, "the check never finished");
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run();
    assert_eq!(h.state().model().route, Route::Settings(Section::About));
    let Some(Ok(found)) = h.state().model().settings.updates.clone() else {
        panic!("{:?}", h.state().model().settings.updates);
    };
    assert_eq!(
        (found.current, found.latest, found.url),
        (
            env!("CARGO_PKG_VERSION").into(),
            Some("99.0.0".into()),
            Some("https://example.invalid/r/v99.0.0".into()),
        )
    );
    assert!(
        h.query_all_by_label_contains("LOW 99.0.0 is available.")
            .next()
            .is_some()
    );
    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "one request: {seen:?}");
    assert!(
        seen[0]
            .to_ascii_lowercase()
            .contains("\r\nuser-agent: low\r\n"),
        "{}",
        seen[0]
    );
    drop(h);
    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);
}

// ---------------------------------------------------------------------------------------
// "Restart now", through the shell and a real host
// ---------------------------------------------------------------------------------------

/// A model that is never asked anything.
fn quiet_target() -> low_core::wiring::Target {
    low_core::wiring::Target {
        provider: Arc::new(low_providers::mock::MockProvider::new(Vec::new())),
        model: "demo".into(),
        kind: low_types::ProviderKind::Mock,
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

/// LOW 0.3.0 found, "Update" clicked, and the update ready, before the next frame runs
/// the effects: the host's own job, started then, is cancelled as one that is not shown.
fn update_ready(shell: &mut Shell) {
    shell.dispatch(found(own()));
    shell.dispatch(AppAction::Ui(UiAction::Settings(
        SettingsAction::StartUpdate,
    )));
    shell.dispatch(AppAction::Done(Outcome::Settings(
        SettingsOutcome::JobStarted {
            id: UPDATE_JOB,
            job: SettingsJob::Update,
        },
    )));
    shell.dispatch(AppAction::Host(AppEvent::Job {
        id: UPDATE_JOB,
        event: JobEvent::Finished {
            ok: true,
            message: String::new(),
            data: Some(serde_json::json!({ "version": "0.3.0" })),
        },
    }));
}

fn restart(h: &mut Harness<'_, Shell>) {
    h.state_mut().dispatch(AppAction::Ui(UiAction::Settings(
        SettingsAction::RestartToUpdate,
    )));
    h.run();
    h.run();
}

fn is_ready(h: &Harness<'_, Shell>) -> bool {
    h.state().model().settings.update
        == UpdatePhase::Ready {
            version: "0.3.0".into(),
            command: None,
        }
}

#[test]
fn a_message_not_sent_keeps_low_open_and_the_update_ready() {
    let home = std::env::temp_dir().join(format!("low-app-restart-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let project = home.join("project");
    std::fs::create_dir_all(&project).unwrap();
    let h = home.clone();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    low_core::config::edit::set_string(&paths, None, "default_model", "mock/demo").unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let keychain = Arc::new(MemoryKeyStore::new());
    let mut hc = HostConfig::new(paths.clone());
    hc.key_store = Some(keychain.clone());
    hc.targets = Some(Arc::new(|_req: &low_core::wiring::ModelRequest| {
        Ok::<_, anyhow::Error>(quiet_target())
    }));
    let (host, events) = {
        let _g = rt.enter();
        Host::start(hc)
    };
    let pid = host.add_project(&project).unwrap().id;
    let keys = Keys::with_store(&paths, Some(keychain)).with_env(|_| None);
    let mut shell = Shell::new(
        AppModel::new(true),
        &SavedState::default(),
        ShellParts {
            host: host.clone(),
            host_events: events,
            rt: rt.handle().clone(),
            setup: Arc::new(Setup::new(paths.clone(), keys)),
            picker: Arc::new(NoPicker),
            options: ShellOptions {
                theme: low_view::theme::low_dark(),
                themes_dir: home.join("themes"),
                prefs: Default::default(),
                prefs_file: home.join("ui.toml"),
                auto_allowed: false,
                intro: false,
            },
            state_file: None,
        },
    );
    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(pid))));
    let mut h = Harness::builder()
        .with_size(vec2(1200.0, 800.0))
        .with_max_steps(12)
        .build_ui_state(|ui, s: &mut Shell| s.show(ui), shell);
    let deadline = Instant::now() + Duration::from_secs(30);
    while h.query_by_label("Send").is_none() {
        assert!(Instant::now() < deadline, "the session never opened");
        h.run();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run();
    h.get_by_role(Role::MultilineTextInput)
        .type_text("half typed");
    h.run();
    assert!(h.state().unsent_text());

    update_ready(h.state_mut());
    h.run();
    assert!(is_ready(&h));
    restart(&mut h);
    assert!(is_ready(&h), "{:?}", h.state().model().settings.update);
    assert!(has_text_in(&h, low_app::shell::UNSENT_KEEPS_OPEN));

    // Sent or cleared, the host is asked; with no update downloaded here it says why,
    // and LOW stays open with the update as it was.
    let ctx = h.ctx.clone();
    h.state_mut().active_view().unwrap().set_draft(&ctx, "");
    h.run();
    assert!(!h.state().unsent_text());
    restart(&mut h);
    assert!(is_ready(&h), "{:?}", h.state().model().settings.update);
    assert!(has_text_in(&h, "Could not restart to update"));

    drop(h);
    rt.block_on(host.shutdown());
    let _ = std::fs::remove_dir_all(&home);
}

fn has_text_in<S>(h: &Harness<'_, S>, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}
