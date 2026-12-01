//! The trust dialog (ui-spec.md 4.3): a new session in an undecided folder with its own
//! settings waits for "Trust website?", and the answer goes to the host before the session
//! opens. Driven headless through the accessibility tree. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::Key;
use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::ui::theme::{self as look_theme, Look};
use low_app::ui::{UiCache, trust};
use low_types::{OpenSession, Project, ProjectFlags, ProjectId};
use low_view::app::{AppAction, AppModel, Effect, HostChange, Outcome, UiAction};
use std::path::PathBuf;

/// A model on screen: the frame draws it, and what the user does goes through the reducer,
/// with the effects kept for the test to read.
struct Screen {
    model: AppModel,
    cache: UiCache,
    effects: Vec<Effect>,
}

fn screen(model: AppModel) -> Harness<'static, Screen> {
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_max_steps(8)
        .with_context_setup(|ctx| look_theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, s: &mut Screen| {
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

fn pid() -> ProjectId {
    ProjectId("9d41c7e2a0b3".into())
}

/// `website`, undecided, with a `.low/settings.toml`, and a new session asked for in it.
fn asking() -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::Projects(vec![Project {
        scratch: false,
        broad: None,
        id: pid(),
        path: PathBuf::from("/Users/demo/code/website"),
        name: "website".into(),
        last_opened: 0,
        pinned: false,
        trusted: false,
        trust_pending: true,
        missing: false,
    }])));
    let fx = m.apply(AppAction::Ui(UiAction::NewSession(Some(pid()))));
    assert!(
        !fx.iter().any(|e| matches!(e, Effect::Open(_))),
        "held: {fx:?}"
    );
    m
}

fn answered(h: &Harness<'_, Screen>) -> Option<bool> {
    h.state().effects.iter().find_map(|e| match e {
        Effect::SetProjectFlags {
            project,
            flags: ProjectFlags {
                trusted: Some(t), ..
            },
        } if *project == pid() => Some(*t),
        _ => None,
    })
}

fn dialog_shown(h: &Harness<'_, Screen>) -> bool {
    h.query_by_role_and_label(Role::Dialog, &trust::title("website"))
        .is_some()
}

#[test]
fn trusting_writes_the_answer_then_opens_the_session() {
    let mut h = screen(asking());
    h.run();
    assert!(dialog_shown(&h));
    assert!(
        h.query_all_by_label("/Users/demo/code/website")
            .next()
            .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::Button, trust::DONT_TRUST)
            .unwrap()
            .is_focused(),
        "Don't trust is the default"
    );
    h.query_by_role_and_label(Role::Button, trust::TRUST)
        .unwrap()
        .click();
    h.run();
    assert!(!dialog_shown(&h));
    assert_eq!(answered(&h), Some(true));
    assert!(
        !h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Open(_))),
        "not before the host has it"
    );
    // The host wrote it: the session opens.
    let fx = h.state_mut().model.apply(AppAction::Done(Outcome::Changed {
        what: HostChange::Pin,
        project: pid(),
        result: Ok(()),
    }));
    assert!(matches!(
        &fx[..],
        [Effect::Open(OpenSession::New { project, .. })] if *project == pid()
    ));
}

#[test]
fn esc_is_dont_trust() {
    let mut h = screen(asking());
    h.run();
    assert!(dialog_shown(&h));
    h.key_press(Key::Escape);
    h.run();
    assert!(!dialog_shown(&h));
    assert_eq!(answered(&h), Some(false));
    let p = h.state().model.project(&pid()).unwrap().clone();
    assert!(!p.trusted && !p.trust_pending, "not asked again");
}

#[test]
fn settings_projects_says_when_a_folder_is_not_decided() {
    use low_app::ui::pages::settings::projects::NOT_DECIDED;
    use low_view::app::SettingsSection;
    let mut m = asking();
    // Answered nothing yet, but looking at Settings instead.
    m.trust = Default::default();
    m.apply(AppAction::Ui(UiAction::OpenSettings(
        SettingsSection::Projects,
    )));
    let mut h = screen(m);
    h.run();
    assert!(h.query_by_label(NOT_DECIDED).is_some());
    assert!(h.query_all_by_label("Trusted").next().is_some());
    // Answered: the line goes.
    let mut p = h.state().model.projects[0].clone();
    p.trust_pending = false;
    h.state_mut()
        .model
        .apply(AppAction::Done(Outcome::Projects(vec![p])));
    h.run();
    assert!(h.query_by_label(NOT_DECIDED).is_none());
}
