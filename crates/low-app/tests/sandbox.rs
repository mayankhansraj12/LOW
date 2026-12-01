//! Settings › Permissions › Sandbox (plan 4.7): the status line, "Check again" and the
//! probes under "Details", driven headless through the accessibility tree. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::ui::UiCache;
use low_app::ui::pages::settings::settings_page;
use low_app::ui::theme::{self, Look};
use low_types::{AppEvent, ProbeResult, SandboxKind, SandboxState, SandboxStatus};
use low_view::app::settings::{
    Facts, Loaded, Section, SettingsAction, SettingsEffect, SettingsOutcome, Target,
};
use low_view::app::{AppAction, AppModel, Effect, Outcome, UiAction};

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
}

fn status(state: SandboxState) -> SandboxStatus {
    SandboxStatus {
        kind: SandboxKind::Seatbelt,
        state,
        enabled: true,
        auto: state == SandboxState::Verified,
        detail: Some("macOS 27.2.1 · /usr/bin/sandbox-exec".into()),
        checked: Some("2026-11-29 00:30".into()),
        probes: vec![
            ProbeResult {
                name: "write_outside_refused".into(),
                ok: true,
                detail: None,
            },
            ProbeResult {
                name: "network_refused".into(),
                ok: state == SandboxState::Verified,
                detail: (state != SandboxState::Verified).then(|| "connected to 127.0.0.1".into()),
            },
        ],
        ..Default::default()
    }
}

fn harness(s: SandboxStatus) -> Harness<'static, Page> {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Ui(UiAction::Settings(SettingsAction::Open(
        Some(Target {
            section: Section::Permissions,
            row: None,
        }),
    ))));
    let loaded = Loaded {
        config: serde_json::to_value(low_core::config::Config::default()).unwrap(),
        error: None,
        keys: Vec::new(),
        accounts: Vec::new(),
        themes: Vec::new(),
        theme: "low-dark".into(),
        show_thinking: false,
        facts: Facts {
            version: "0.1.0".into(),
            sandbox: Some(s),
            ..Facts::default()
        },
        layers: Default::default(),
    };
    m.apply(AppAction::Done(Outcome::Settings(SettingsOutcome::Loaded(
        Box::new(loaded),
    ))));
    Harness::builder()
        .with_size(vec2(1200.0, 2400.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, p: &mut Page| p.frame(ui),
            Page {
                model: m,
                cache: UiCache::default(),
                effects: Vec::new(),
            },
        )
}

#[test]
fn the_card_shows_the_status_check_again_and_the_probes() {
    let mut h = harness(status(SandboxState::Verified));
    h.run();
    assert_eq!(h.state().model.settings.section, Section::Permissions);
    assert!(
        h.query_by_label_contains("Verified · macOS 27.2.1 · /usr/bin/sandbox-exec")
            .is_some()
    );
    assert!(
        h.query_by_label_contains("Passed · network_refused")
            .is_none(),
        "closed"
    );
    h.get_by_role_and_label(Role::Button, "Details").click();
    h.run();
    assert!(h.query_by_label("Passed · write_outside_refused").is_some());
    assert!(h.query_by_label("Passed · network_refused").is_some());

    h.get_by_role_and_label(Role::Button, "Check again").click();
    h.run();
    assert!(
        h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Settings(SettingsEffect::CheckSandbox)))
    );
    assert!(h.query_by_label("Checking…").is_some(), "the button waits");

    // The host's answer (another window's check arrives the same way).
    let failed = status(SandboxState::Failed);
    h.state_mut()
        .model
        .apply(AppAction::Host(AppEvent::Sandbox(failed)));
    h.run();
    assert!(h.query_by_label("Check again").is_some());
    assert!(h.query_by_label_contains("The check failed").is_some());
    assert!(
        h.query_by_label("Failed · network_refused (connected to 127.0.0.1)")
            .is_some()
    );
}
