//! "Check for updates" in the egui app (docs/updates.md): About's button and General's
//! "Check now" are disabled with their reason while LOW has no releases address, a click
//! asks once, the result line says what was found, and the palette's action opens About
//! and checks, against a releases page on 127.0.0.1. Run with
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
use low_view::app::settings::{
    Facts, Loaded, Section, SettingsAction, SettingsEffect, SettingsOutcome, UPDATES_HELP,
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
}

impl Page {
    fn frame(&mut self, ui: &mut egui::Ui) {
        let mut out = Vec::new();
        settings_page(ui, &self.model, &mut self.cache, &mut out);
        for a in out {
            let fx = self.model.apply(AppAction::Ui(a));
            self.effects.extend(fx);
        }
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
        })),
    )));
    h.run();
    assert!(has_text(&h, "LOW 0.2.1 is available."));
    h.get_by_role_and_label(Role::Button, "Open the release page")
        .click();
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
        })),
    )));
    h.run();
    assert!(has_text(&h, "LOW 0.2.0 is the latest version."));
    assert!(!has_text(&h, "Open the release page"));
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
    assert_eq!(
        h.state().model().settings.updates,
        Some(Ok(UpdateInfo {
            current: env!("CARGO_PKG_VERSION").into(),
            latest: Some("99.0.0".into()),
            url: Some("https://example.invalid/r/v99.0.0".into()),
        }))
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
