//! A very broad folder (docs/trust.md): a new chat in the home folder waits for "This is
//! your home folder.", with "Use a scratch folder" the default, "Work here" remembered by
//! the host, and "Cancel"; the new-session view says where a chat works, and in a scratch
//! folder offers "Choose a folder…". Driven headless through the accessibility tree. Run
//! with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::session_ui::SessionRequest;
use low_app::ui::UiCache;
use low_app::ui::theme::{self as look_theme, Look};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    Broad, ContextMeter, ModelRef, Op, OpenSession, PermissionMode, Project, ProjectFlags,
    ProjectId, SessionId, SessionInfo, SessionStats, Snapshot,
};
use low_view::app::{AppAction, AppModel, Effect, HostChange, Outcome, UiAction};
use low_view::words;
use std::path::PathBuf;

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
    ProjectId("1f0c6a7d9e22".into())
}

fn home_project() -> Project {
    Project {
        scratch: false,
        broad: Some(Broad::Home),
        id: pid(),
        path: PathBuf::from("/Users/demo"),
        name: "demo".into(),
        last_opened: 0,
        pinned: false,
        trusted: true,
        trust_pending: false,
        missing: false,
    }
}

/// The home folder is a project (as a terminal run left it), and a new session was asked
/// for in it by name.
fn asking() -> AppModel {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::Projects(vec![home_project()])));
    let fx = m.apply(AppAction::Ui(UiAction::NewSession(Some(pid()))));
    assert!(
        !fx.iter().any(|e| matches!(e, Effect::Open(_))),
        "held: {fx:?}"
    );
    m
}

fn dialog_shown(h: &Harness<'_, Screen>) -> bool {
    h.query_by_role_and_label(Role::Dialog, words::BROAD_HOME)
        .is_some()
}

fn button<'a>(h: &'a Harness<'_, Screen>, name: &'a str) -> egui_kittest::Node<'a> {
    h.get_by_role_and_label(Role::Button, name)
}

#[test]
fn the_home_folder_asks_and_work_here_goes_to_the_host_first() {
    let mut h = screen(asking());
    h.run();
    assert!(dialog_shown(&h));
    assert!(h.query_by_label(words::BROAD_DETAIL).is_some());
    assert!(h.query_all_by_label("/Users/demo").next().is_some());
    assert!(
        button(&h, words::USE_SCRATCH).is_focused(),
        "a scratch folder is the default"
    );
    assert!(
        h.query_by_role_and_label(Role::Button, words::CANCEL)
            .is_some()
    );
    button(&h, words::WORK_HERE).click();
    h.run();
    assert!(!dialog_shown(&h));
    assert!(h.state().effects.iter().any(|e| matches!(
        e,
        Effect::SetProjectFlags {
            flags: ProjectFlags {
                work_here: Some(true),
                ..
            },
            ..
        }
    )));
    assert!(
        !h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Open(_))),
        "not before the host has it"
    );
    let fx = h.state_mut().model.apply(AppAction::Done(Outcome::Changed {
        what: HostChange::Pin,
        project: pid(),
        result: Ok(()),
    }));
    assert!(matches!(
        &fx[..],
        [Effect::Open(OpenSession::New { project, .. })] if *project == pid()
    ));
    // Remembered: the next new session there asks nothing.
    let fx = h
        .state_mut()
        .model
        .apply(AppAction::Ui(UiAction::NewSession(Some(pid()))));
    assert!(h.state().model.broad.asking.is_none(), "{fx:?}");
}

#[test]
fn enter_uses_a_scratch_folder_and_esc_cancels() {
    let mut h = screen(asking());
    h.run();
    h.key_press(Key::Enter);
    h.run();
    assert!(!dialog_shown(&h));
    assert!(h.state().effects.contains(&Effect::Scratch));
    assert!(
        !h.state()
            .effects
            .iter()
            .any(|e| matches!(e, Effect::Open(_) | Effect::SetProjectFlags { .. }))
    );

    let mut h = screen(asking());
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert!(!dialog_shown(&h));
    assert!(h.state().effects.is_empty(), "{:?}", h.state().effects);
    assert!(h.state().model.broad.asking.is_none());
}

#[test]
fn adding_the_home_folder_asks_and_cancel_takes_it_away_again() {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::Projects(Vec::new())));
    m.apply(AppAction::Ui(UiAction::OpenFolder));
    m.apply(AppAction::Done(Outcome::FolderPicked(Some(
        "/Users/demo".into(),
    ))));
    m.apply(AppAction::Done(Outcome::ProjectAdded(Ok(home_project()))));
    let mut h = screen(m);
    h.run();
    assert!(dialog_shown(&h));
    button(&h, words::CANCEL).click();
    h.run();
    assert_eq!(h.state().effects, [Effect::RemoveProject(pid())]);
    assert!(h.state().model.project(&pid()).is_none());
}

#[test]
fn a_broad_folder_that_is_not_home_says_so() {
    let mut m = AppModel::new(true);
    m.apply(AppAction::Done(Outcome::Projects(vec![Project {
        broad: Some(Broad::Wide),
        path: "/Users/demo/Desktop".into(),
        name: "Desktop".into(),
        ..home_project()
    }])));
    m.apply(AppAction::Ui(UiAction::NewSession(Some(pid()))));
    let mut h = screen(m);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Dialog, words::BROAD_WIDE)
            .is_some()
    );
}

// ---------------------------------------------------------------------------------------
// The new-session view

#[derive(Clone, Default)]
struct Nothing;

impl OpSink for Nothing {
    fn send(&self, _op: Op) {}
}

fn session(cwd: &str) -> SessionUi {
    let dir = std::env::temp_dir().join(format!("low-app-broad-{}", std::process::id()));
    let snapshot = Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("broad-test".into()),
            cwd: cwd.into(),
            title: None,
            created: "2026-12-01T10:00:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("mock", "demo"),
        reasoning: None,
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    };
    let opts = GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    };
    SessionUi::new(&snapshot, Box::new(Nothing), opts)
}

fn view(ui: SessionUi) -> Harness<'static, SessionUi> {
    Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

#[test]
fn the_new_session_view_says_where_the_chat_works() {
    let mut h = view(session("/projects/parsekit"));
    h.run_ok();
    assert!(h.query_by_label("Working in /projects/parsekit").is_some());
    assert!(h.query_by_label(words::CHOOSE_FOLDER).is_none());

    let scratch = "/data/low/scratch/20261201-1015";
    let mut ui = session(scratch);
    ui.set_scratch(true);
    let mut h = view(ui);
    h.run_ok();
    assert!(h.query_by_label(&format!("Working in {scratch}")).is_some());
    assert!(
        h.query_by_label("What should we do?").is_some(),
        "a scratch folder's name is a time"
    );
    h.get_by_role_and_label(Role::Button, words::CHOOSE_FOLDER)
        .click();
    h.run_ok();
    let asked = h.state_mut().take_requests();
    assert!(
        asked
            .iter()
            .any(|r| matches!(r, SessionRequest::Ui(UiAction::OpenFolder))),
        "{asked:?}"
    );
}
