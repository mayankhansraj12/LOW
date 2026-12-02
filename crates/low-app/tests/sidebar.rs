//! The sidebar's filter menu (ui-spec.md 6.1.1, 8.3): "Group by project" or "Most recent
//! first", and "Show archived", driving `SetSidebarFilter`; archived sessions are drawn
//! after a project's others. Driven headless through the accessibility tree. Run with
//! `cargo test -p low-app --no-default-features --test sidebar`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::UiCache;
use low_types::{Project, ProjectId, SessionId, SessionMeta};
use low_view::app::{AppAction, AppModel, Effect, Outcome, SavedState, SidebarFilter, reduce};
use std::path::PathBuf;

struct App {
    model: AppModel,
    cache: UiCache,
    effects: Vec<Effect>,
}

impl App {
    fn apply(&mut self, a: AppAction) {
        let fx = reduce(&mut self.model, a);
        self.effects.extend(fx);
    }
}

fn project(id: &str, name: &str) -> Project {
    Project {
        scratch: false,
        broad: None,
        id: ProjectId(id.into()),
        path: PathBuf::from(format!("/work/{name}")),
        name: name.into(),
        last_opened: 0,
        pinned: false,
        trusted: true,
        trust_pending: false,
        missing: false,
    }
}

fn meta(id: &str, title: &str, updated: i64) -> SessionMeta {
    SessionMeta {
        forked_from: None,
        profile: None,
        id: SessionId(id.into()),
        title: title.into(),
        model: "mock/demo".into(),
        turns: 1,
        updated,
        cost_usd: 0.0,
    }
}

fn harness() -> Harness<'static, App> {
    harness_stepping(0.25)
}

/// [`harness`], each frame `dt` seconds after the last.
fn harness_stepping(dt: f32) -> Harness<'static, App> {
    let mut app = App {
        model: AppModel::new(true),
        cache: UiCache::default(),
        effects: Vec::new(),
    };
    app.model.start(&SavedState::default());
    app.apply(AppAction::Done(Outcome::Projects(vec![
        project("api", "api-server"),
        project("dot", "dotfiles"),
    ])));
    for (p, list) in [
        (
            "api",
            vec![
                meta("s1", "Fix flaky parser test", 300),
                meta("s2", "Upgrade", 100),
            ],
        ),
        ("dot", vec![meta("s3", "Speed up zsh", 200)]),
    ] {
        app.apply(AppAction::Done(Outcome::Sessions {
            project: ProjectId(p.into()),
            list,
        }));
    }
    app.effects.clear();
    Harness::builder()
        .with_size(vec2(1100.0, 760.0))
        .with_step_dt(dt)
        .with_max_steps(60)
        .build_ui_state(
            |ui, app: &mut App| {
                let actions = low_app::ui::frame(ui, &app.model, &mut app.cache, None);
                for a in actions {
                    app.apply(AppAction::Ui(a));
                }
                low_app::ui::end_frame(ui.ctx());
            },
            app,
        )
}

/// The rows of the list, top to bottom, by name.
fn rows(h: &Harness<'_, App>) -> Vec<String> {
    let list = h.get_by_role_and_label(Role::List, "Sessions");
    list.children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Row)
        .filter_map(|n| n.accesskit_node().label())
        .collect()
}

fn choose(h: &mut Harness<'static, App>, item: &str) {
    h.get_by_label("Filter sessions").click();
    h.run_ok();
    h.get_by_label(item).click();
    h.run_ok();
}

#[test]
fn the_filter_menu_groups_lists_by_time_and_shows_archived_sessions() {
    let mut h = harness();
    h.run_ok();
    let button = h.get_by_label("Filter sessions");
    assert_eq!(
        button.accesskit_node().value().as_deref(),
        Some("Grouped by project")
    );
    assert!(button.accesskit_node().has_popup().is_some());
    assert_eq!(
        rows(&h),
        [
            "api-server, project",
            "Fix flaky parser test",
            "Upgrade",
            "dotfiles, project",
            "Speed up zsh"
        ]
    );

    // Most recent first: one list, no project rows.
    choose(&mut h, "Most recent first");
    assert_eq!(
        h.state().model.sidebar_filter,
        SidebarFilter {
            recent_first: true,
            show_archived: false
        }
    );
    assert_eq!(
        rows(&h),
        ["Fix flaky parser test", "Speed up zsh", "Upgrade"]
    );
    assert_eq!(
        h.get_by_label("Filter sessions")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("Most recent first")
    );

    // Show archived: each project's archived sessions are read, and listed.
    choose(&mut h, "Show archived");
    assert!(h.state().model.sidebar_filter.show_archived);
    let reads: Vec<&Effect> = h
        .state()
        .effects
        .iter()
        .filter(|e| matches!(e, Effect::LoadArchived(_)))
        .collect();
    assert_eq!(reads.len(), 2, "{reads:?}");
    h.state_mut().apply(AppAction::Done(Outcome::Archived {
        project: ProjectId("api".into()),
        list: vec![meta("s0", "Old experiment", 50)],
    }));
    h.run_ok();
    assert_eq!(
        rows(&h),
        [
            "Fix flaky parser test",
            "Speed up zsh",
            "Upgrade",
            "Old experiment"
        ]
    );

    // Grouped again: the archived session comes after its project's others.
    choose(&mut h, "Group by project");
    assert_eq!(
        rows(&h),
        [
            "api-server, project",
            "Fix flaky parser test",
            "Upgrade",
            "Old experiment",
            "dotfiles, project",
            "Speed up zsh"
        ]
    );
    assert_eq!(
        h.get_by_label("Filter sessions")
            .accesskit_node()
            .value()
            .as_deref(),
        Some("Grouped by project, archived shown")
    );
}

/// A session another LOW program holds stays selected, and the chat area says which one
/// holds it, with Try again (ui-spec.md 6.11).
#[test]
fn a_session_open_elsewhere_says_who_has_it_and_tries_again() {
    use low_types::{Holder, OpenSession};
    let mut h = harness();
    h.run_ok();
    let (project, id) = (ProjectId("api".into()), SessionId("s1".into()));
    h.state_mut()
        .apply(AppAction::Ui(low_view::app::UiAction::SelectSession {
            project: project.clone(),
            id: id.clone(),
        }));
    h.state_mut().apply(AppAction::Done(Outcome::OpenElsewhere {
        request: OpenSession::Resume {
            project: project.clone(),
            id: id.clone(),
        },
        holder: Holder {
            pid: 4242,
            app: Some("terminal".into()),
        },
    }));
    h.state_mut().effects.clear();
    h.run_ok();
    assert!(h.query_by_label("This session is open elsewhere").is_some());
    assert!(
        h.query_by_label("It is in use by low in a terminal (process 4242).")
            .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Try again").click();
    h.run_ok();
    assert!(
        h.state()
            .effects
            .contains(&Effect::Open(OpenSession::Resume { project, id })),
        "{:?}",
        h.state().effects
    );
}

/// The sidebar slides closed and open again, its width on the `smooth` spring
/// (plan-frontier 1.7 #13); with reduced motion it goes at once.
#[test]
fn the_sidebar_slides_and_reduced_motion_makes_it_instant() {
    use low_view::app::UiAction;
    let sidebar_buttons = |h: &Harness<'_, App>| {
        h.query_all_by_role_and_label(Role::Button, "New session")
            .count()
    };
    let mut h = harness_stepping(1.0 / 60.0);
    h.run_ok();
    let grip = |h: &Harness<'_, App>| h.query_by_label("Resize sidebar").is_some();
    assert!(grip(&h));
    let both = sidebar_buttons(&h);
    h.state_mut().apply(AppAction::Ui(UiAction::ToggleSidebar));
    h.step();
    assert!(!grip(&h), "no grip while it moves");
    assert_eq!(sidebar_buttons(&h), both, "still drawn while it closes");
    h.run_ok();
    assert_eq!(sidebar_buttons(&h), both - 1, "closed");
    h.state_mut().apply(AppAction::Ui(UiAction::ToggleSidebar));
    h.step();
    assert!(!grip(&h) && sidebar_buttons(&h) == both, "opening");
    h.run_ok();
    assert!(grip(&h), "open");

    // Reduced motion: at once.
    let look = low_app::ui::theme::Look::new(&low_view::theme::low_dark()).with_reduce_motion(true);
    low_app::ui::theme::apply(&h.ctx, look);
    h.state_mut().apply(AppAction::Ui(UiAction::ToggleSidebar));
    h.step();
    assert_eq!(sidebar_buttons(&h), both - 1);
    h.state_mut().apply(AppAction::Ui(UiAction::ToggleSidebar));
    h.step();
    assert!(grip(&h));
}

/// F5-08: a session row's menu forks the session, listed first and opened; a scratch
/// folder's sessions are under "No project", not the folder's name.
#[test]
fn a_row_forks_its_session_and_scratch_folders_have_no_project() {
    let mut h = harness();
    h.run_ok();
    let row = h
        .query_all_by(|n| {
            n.role() == Role::Row && n.label().is_some_and(|l| l.starts_with("Speed up zsh"))
        })
        .next()
        .expect("the row");
    row.click_secondary();
    h.run_ok();
    h.get_by_role_and_label(Role::MenuItem, "Fork").click();
    h.run_ok();
    assert!(
        h.state().effects.iter().any(|e| matches!(
            e,
            Effect::Fork { id, at: None, .. } if id.0 == "s3"
        )),
        "{:?}",
        h.state().effects
    );

    // A scratch folder: its heading says "No project".
    let mut scratch = project("tmp", "scratch-1795773600");
    scratch.scratch = true;
    h.state_mut().apply(AppAction::Done(Outcome::Projects(vec![
        project("api", "api-server"),
        project("dot", "dotfiles"),
        scratch,
    ])));
    h.state_mut().apply(AppAction::Done(Outcome::Sessions {
        project: ProjectId("tmp".into()),
        list: vec![meta("s9", "Sketch a parser", 50)],
    }));
    h.run_ok();
    let rows = rows(&h);
    assert!(rows.iter().any(|r| r.starts_with("No project")), "{rows:?}");
    assert!(
        !rows.iter().any(|r| r.contains("scratch-1795773600")),
        "{rows:?}"
    );
}

/// The plan for parallel sub-agents, 4.6: a session whose sub-agents work says so on its
/// second line (the host's words) and draws the marker, the `agents` glyph and the count;
/// its value says "3 sub-agents working", also while one needs the user (the line says
/// that). The marker goes with the count.
#[test]
fn a_session_with_live_sub_agents_shows_the_marker_and_says_them() {
    use low_types::{AppEvent, SessionStatus};
    let mut h = harness();
    let status = |h: &mut Harness<'static, App>, status, detail: &str, agents| {
        h.state_mut().apply(AppAction::Host(AppEvent::Status {
            id: SessionId("s1".into()),
            status,
            detail: Some(detail.into()),
            agents,
        }));
        h.run_ok();
    };
    let value = |h: &Harness<'static, App>| {
        h.get_by_role_and_label(Role::Row, "Fix flaky parser test")
            .accesskit_node()
            .value()
            .unwrap_or_default()
    };
    status(&mut h, SessionStatus::Running, "3 sub-agents working", 3);
    assert_eq!(
        h.state().model.agents.get(&SessionId("s1".into())),
        Some(&3)
    );
    assert!(value(&h).contains("3 sub-agents working"), "{}", value(&h));
    assert!(
        h.query_by_label("3 sub-agents working").is_none(),
        "not a node of its own"
    );
    status(
        &mut h,
        SessionStatus::NeedsApproval,
        "Needs approval · bash cargo test lexer",
        3,
    );
    let v = value(&h);
    assert!(
        v.contains("Needs approval · bash cargo test lexer") && v.contains("3 sub-agents working"),
        "{v}"
    );
    status(&mut h, SessionStatus::Running, "Working", 0);
    assert!(!value(&h).contains("sub-agent"), "{}", value(&h));
}
