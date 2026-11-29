//! The inspector, driven headless through its accessibility tree (the E5 checks of
//! ui-spec.md 12.4): the Changes list follows `changes` and selecting a file sends
//! `file_diff`; a revert asks first, "Revert all" sends one per file; the reviewed mark
//! clears when the file changes; the rewind dialog previews, rewinds with the chosen flags
//! and is disabled during a turn; the Context tab's numbers equal the meter fixture.
//! Run with `cargo test -p low-app --no-default-features`. Nothing here touches files or
//! keys.

use egui::accesskit::Role;
use egui::{Key, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::ui::a11y::names;
use low_app::ui::inspector::{
    InspectorAction, InspectorInput, InspectorTab, InspectorUi, inspector, rewind,
};
use low_app::ui::theme::{self, Look};
use low_types::{
    Command, ContextMeter, Event, FileChangeSummary, ItemId, Level, ModelRef, Op, PermissionMode,
    SessionId, SessionInfo, SessionStats, Snapshot, Todo, TodoStatus,
};
use low_view::AppState;
use std::time::Duration;

struct Fx {
    state: AppState,
    tab: InspectorTab,
    ui: InspectorUi,
    out: Vec<InspectorAction>,
}

fn file(path: &str, created: bool, added: u32, removed: u32) -> FileChangeSummary {
    FileChangeSummary {
        path: path.into(),
        created,
        added,
        removed,
        edits: 1,
    }
}

fn lexer() -> FileChangeSummary {
    file("src/lexer.rs", false, 18, 4)
}

fn peek() -> FileChangeSummary {
    file("tests/lexer_peek.rs", true, 24, 0)
}

fn snapshot(changes: Vec<FileChangeSummary>) -> Snapshot {
    Snapshot {
        session: SessionInfo {
            id: SessionId("20261127-0915-k3f9aq".into()),
            cwd: "/work/parsekit".into(),
            title: None,
            created: "2026-11-27 09:15".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter::default(),
        todos: Vec::new(),
        changes,
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("local", "granite-4.2-3b"),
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
    }
}

fn harness_of(snap: Snapshot, tab: InspectorTab) -> Harness<'static, Fx> {
    harness_stepping(snap, tab, 1.0 / 4.0)
}

/// [`harness_of`], drawing a frame every `dt` seconds.
fn harness_stepping(snap: Snapshot, tab: InspectorTab, dt: f32) -> Harness<'static, Fx> {
    let fx = Fx {
        state: AppState::new(&snap, false),
        tab,
        ui: InspectorUi::default(),
        out: Vec::new(),
    };
    Harness::builder()
        .with_size(vec2(400.0, 900.0))
        .with_max_steps(24)
        .with_step_dt(dt)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, f: &mut Fx| {
                let input = InspectorInput::new(&f.state, f.tab);
                let mut out = Vec::new();
                inspector(ui, &input, &mut f.ui, &mut out);
                rewind::show(ui.ctx(), &f.state, &mut f.ui.rewind, &mut out);
                for a in &out {
                    if let InspectorAction::Tab(t) = a {
                        f.tab = *t;
                    }
                }
                f.out.extend(out);
            },
            fx,
        )
}

fn harness(changes: Vec<FileChangeSummary>) -> Harness<'static, Fx> {
    harness_of(snapshot(changes), InspectorTab::Changes)
}

/// Another tab's content fades in over `fast_ms` (plan-frontier 1.7 #13): frames run while
/// it does and stop after; the first tab drawn, and reduced motion, show at once.
#[test]
fn another_tab_fades_in() {
    let mut h = harness_stepping(snapshot(vec![lexer()]), InspectorTab::Changes, 1.0 / 60.0);
    assert!(h.run() <= 2, "the first tab is at once");
    h.state_mut().tab = InspectorTab::Plan;
    let steps = h.run();
    assert!(steps >= 5, "faded in over {steps} frames");
    assert!(h.query_by_role_and_label(Role::TabPanel, "Plan").is_some());
    theme::apply(
        &h.ctx,
        Look::new(&low_view::theme::low_dark()).with_reduce_motion(true),
    );
    h.run();
    h.state_mut().tab = InspectorTab::Context;
    assert!(h.run() <= 2, "reduced motion: at once");
}

/// The operations sent so far.
fn ops(h: &Harness<'_, Fx>) -> Vec<Op> {
    h.state()
        .out
        .iter()
        .filter_map(|a| match a {
            InspectorAction::Op(op) => Some(op.clone()),
            _ => None,
        })
        .collect()
}

fn apply(h: &mut Harness<'_, Fx>, ev: Event) {
    h.state_mut().state.apply(&ev);
    h.run();
}

fn diff_of(path: &str) -> Event {
    Event::Diff {
        path: path.into(),
        unified: format!("--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-a\n+b\n"),
        rev: "0123456789abcdef".into(),
    }
}

fn changed(path: &str, created: bool, added: u32, removed: u32) -> Event {
    Event::FileChanged {
        path: path.into(),
        call: "c9".into(),
        created,
        added,
        removed,
    }
}

fn rows(h: &Harness<'_, Fx>) -> Vec<(String, Option<String>)> {
    h.query_all_by_role(Role::Row)
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.value()))
        .collect()
}

/// A file row says what happens to its file ("restored", "deleted") in its value.
fn row_says(h: &Harness<'_, Fx>, word: &str) -> bool {
    rows(h)
        .iter()
        .any(|(_, v)| v.as_deref().is_some_and(|v| v.ends_with(word)))
}

fn has_label(h: &Harness<'_, Fx>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

fn click(h: &mut Harness<'_, Fx>, role: Role, label: &str) {
    h.query_all_by_role_and_label(role, label)
        .next()
        .unwrap_or_else(|| panic!("no {role:?} {label:?}"))
        .click();
    h.run();
}

fn root_repaint_delay(h: &Harness<'_, Fx>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

// ---------------------------------------------------------------------------------------
// Changes

#[test]
fn the_changes_list_follows_changes() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    assert_eq!(
        rows(&h),
        [
            (
                "src/lexer.rs".to_string(),
                Some("changed, 18 added, 4 removed".to_string())
            ),
            (
                "tests/lexer_peek.rs".to_string(),
                Some("created, 24 added, 0 removed".to_string())
            ),
        ]
    );
    assert!(has_label(&h, "2 files changed"));
    assert!(has_label(&h, "+42 \u{2212}4"));
    let tab = |h: &Harness<'_, Fx>| {
        h.query_all_by_role_and_label(Role::Tab, names::CHANGES)
            .next()
            .unwrap()
            .value()
    };
    assert_eq!(tab(&h).as_deref(), Some("2 files"));

    apply(&mut h, changed("src/new.rs", true, 3, 0));
    assert_eq!(rows(&h).len(), 3);
    assert!(has_label(&h, "3 files changed"));
    assert_eq!(tab(&h).as_deref(), Some("3 files"));
    apply(
        &mut h,
        Event::FileReverted {
            path: "src/lexer.rs".into(),
        },
    );
    let paths: Vec<String> = rows(&h).into_iter().map(|r| r.0).collect();
    assert_eq!(paths, ["tests/lexer_peek.rs", "src/new.rs"]);
    apply(
        &mut h,
        Event::Changes {
            files: vec![file("b.rs", false, 0, 2)],
        },
    );
    assert_eq!(
        rows(&h),
        [(
            "b.rs".to_string(),
            Some("changed, 0 added, 2 removed".to_string())
        )]
    );
    apply(&mut h, Event::Changes { files: vec![] });
    assert!(rows(&h).is_empty());
    assert!(has_label(&h, "No changes yet"));
    assert!(has_label(&h, "Files this session edits appear here."));
}

#[test]
fn selecting_a_file_sends_file_diff() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    // The first file is selected when the tab opens, and its diff asked for once.
    assert_eq!(
        ops(&h),
        [Op::FileDiff {
            path: "src/lexer.rs".into()
        }]
    );
    h.run();
    assert_eq!(ops(&h).len(), 1, "asked once");
    apply(&mut h, diff_of("src/lexer.rs"));
    assert!(has_label(&h, "Diff of src/lexer.rs"));

    click(&mut h, Role::Row, "tests/lexer_peek.rs");
    assert_eq!(
        ops(&h).last(),
        Some(&Op::FileDiff {
            path: "tests/lexer_peek.rs".into()
        })
    );
    apply(&mut h, diff_of("tests/lexer_peek.rs"));
    assert!(has_label(&h, "Diff of tests/lexer_peek.rs"));
    assert_eq!(ops(&h).len(), 2);

    // The shown file changes again: its diff is asked for again, the old one shown
    // meanwhile.
    apply(&mut h, changed("tests/lexer_peek.rs", true, 30, 0));
    assert_eq!(ops(&h).len(), 3);
    assert!(has_label(&h, "Diff of tests/lexer_peek.rs"));
    // Another file changing asks for nothing.
    apply(&mut h, changed("src/lexer.rs", false, 19, 4));
    assert_eq!(ops(&h).len(), 3);
}

#[test]
fn the_list_is_one_tab_stop_with_arrows_inside() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    h.query_all_by_role_and_label(Role::List, names::CHANGES)
        .next()
        .unwrap()
        .focus();
    h.run();
    h.key_press(Key::ArrowDown);
    h.run();
    assert_eq!(
        ops(&h).last(),
        Some(&Op::FileDiff {
            path: "tests/lexer_peek.rs".into()
        })
    );
    assert_eq!(
        h.state().ui.changes.selected.as_deref(),
        Some("tests/lexer_peek.rs")
    );
    h.key_press(Key::Home);
    h.run();
    assert_eq!(
        h.state().ui.changes.selected.as_deref(),
        Some("src/lexer.rs")
    );
}

#[test]
fn a_diff_that_fails_says_so_and_can_be_asked_for_again() {
    let mut h = harness(vec![lexer()]);
    h.run();
    h.state_mut().state.note(
        Level::Error,
        "cannot show the changes to src/lexer.rs: the saved copy is gone",
    );
    h.run();
    assert!(has_label(&h, "Could not load the diff."));
    click(&mut h, Role::Button, "Try again");
    assert_eq!(
        ops(&h),
        [
            Op::FileDiff {
                path: "src/lexer.rs".into()
            },
            Op::FileDiff {
                path: "src/lexer.rs".into()
            }
        ]
    );
    apply(&mut h, diff_of("src/lexer.rs"));
    assert!(!has_label(&h, "Could not load the diff."));
    assert!(has_label(&h, "Diff of src/lexer.rs"));
}

fn reverts(h: &Harness<'_, Fx>) -> Vec<String> {
    ops(h)
        .into_iter()
        .filter_map(|op| match op {
            Op::RevertFile { path } => Some(path),
            _ => None,
        })
        .collect()
}

fn label_containing(h: &Harness<'_, Fx>, part: &str) -> bool {
    h.query_all_by_label_contains(part).next().is_some()
}

#[test]
fn a_revert_sends_revert_file_only_after_the_user_confirms() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    click(&mut h, Role::Button, names::REVERT_FILE);
    assert!(label_containing(
        &h,
        "Revert src/lexer.rs? It goes back to its content before this session. LOW tells the model."
    ));
    assert!(reverts(&h).is_empty(), "nothing before the yes");
    click(&mut h, Role::Button, "Cancel");
    assert!(!label_containing(&h, "Revert src/lexer.rs?"));
    assert!(reverts(&h).is_empty());

    click(&mut h, Role::Button, names::REVERT_FILE);
    click(&mut h, Role::Button, "Revert");
    assert_eq!(reverts(&h), ["src/lexer.rs"]);
    assert!(
        !label_containing(&h, "Revert src/lexer.rs?"),
        "the popover closed"
    );
    // Afterwards the row is gone and a toast confirms.
    apply(
        &mut h,
        Event::FileReverted {
            path: "src/lexer.rs".into(),
        },
    );
    assert!(
        h.state()
            .out
            .contains(&InspectorAction::Toast("Reverted src/lexer.rs".into()))
    );

    // A file the session created is deleted.
    click(&mut h, Role::Button, names::REVERT_FILE);
    assert!(label_containing(
        &h,
        "Delete tests/lexer_peek.rs? This session created it."
    ));
    click(&mut h, Role::Button, "Delete file");
    assert_eq!(reverts(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
}

#[test]
fn the_row_undo_asks_in_the_same_popover() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    h.query_by_role_and_label(Role::Row, "tests/lexer_peek.rs")
        .unwrap()
        .hover();
    h.run();
    let undo = h
        .query_all_by_role_and_label(Role::Button, names::REVERT_FILE)
        .count();
    assert_eq!(undo, 2, "the row's undo shows on hover beside the header's");
    // The row's button is drawn after the list's rows, before the header's.
    h.query_all_by_role_and_label(Role::Button, names::REVERT_FILE)
        .next()
        .unwrap()
        .click();
    h.run();
    assert!(label_containing(&h, "Delete tests/lexer_peek.rs?"));
    assert!(reverts(&h).is_empty());
}

#[test]
fn during_a_turn_a_revert_waits_and_the_row_says_so() {
    let mut h = harness(vec![lexer(), peek()]);
    h.state_mut().state.busy = true;
    h.run();
    click(&mut h, Role::Button, names::REVERT_FILE);
    assert!(label_containing(
        &h,
        "LOW tells the model. It is reverted when the current turn ends."
    ));
    click(&mut h, Role::Button, "Revert");
    assert_eq!(reverts(&h), ["src/lexer.rs"]);
    assert!(has_label(&h, "revert queued"));
    // Asking for all of them now sends only the one not queued yet.
    click(&mut h, Role::Button, names::REVERT_ALL);
    click(&mut h, Role::Button, "Revert 2 files");
    assert_eq!(reverts(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
    // The turn ends, the reverts land, the rows go.
    h.state_mut().state.busy = false;
    apply(&mut h, Event::Changes { files: vec![] });
    assert!(!has_label(&h, "revert queued"));
}

#[test]
fn revert_all_asks_in_a_dialog_then_sends_one_revert_file_per_file() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    click(&mut h, Role::Button, names::REVERT_ALL);
    assert!(
        h.query_by_role_and_label(Role::Dialog, "Revert 2 files?")
            .is_some()
    );
    assert!(row_says(&h, "restored") && row_says(&h, "deleted"));
    assert!(
        h.query_by_role_and_label(Role::Button, "Cancel")
            .unwrap()
            .is_focused(),
        "Cancel is the default"
    );
    h.key_press(Key::Escape);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Dialog, "Revert 2 files?")
            .is_none()
    );
    assert!(reverts(&h).is_empty());

    click(&mut h, Role::Button, names::REVERT_ALL);
    click(&mut h, Role::Button, "Revert 2 files");
    assert_eq!(reverts(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
    assert!(
        h.query_by_role_and_label(Role::Dialog, "Revert 2 files?")
            .is_none()
    );
    // One toast for them all, once both are done (ui-spec.md 12.5).
    let toasts = |h: &Harness<'_, Fx>| -> Vec<String> {
        h.state()
            .out
            .iter()
            .filter_map(|a| match a {
                InspectorAction::Toast(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    };
    for path in ["src/lexer.rs", "tests/lexer_peek.rs"] {
        apply(&mut h, Event::FileReverted { path: path.into() });
    }
    assert_eq!(toasts(&h), ["Reverted 2 files"]);
}

#[test]
fn the_reviewed_mark_clears_when_the_file_changes() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    assert!(has_label(&h, "0 of 2 reviewed"));
    click(&mut h, Role::CheckBox, names::MARK_REVIEWED);
    assert_eq!(
        rows(&h)[0].1.as_deref(),
        Some("changed, 18 added, 4 removed, reviewed")
    );
    assert!(has_label(&h, "1 of 2 reviewed"));
    // Another file changing leaves the mark.
    apply(&mut h, changed("tests/lexer_peek.rs", true, 25, 0));
    assert!(has_label(&h, "1 of 2 reviewed"));
    // The file changing again clears it.
    apply(&mut h, changed("src/lexer.rs", false, 20, 4));
    assert_eq!(
        rows(&h)[0].1.as_deref(),
        Some("changed, 20 added, 4 removed")
    );
    assert!(has_label(&h, "0 of 2 reviewed"));
    assert!(h.state().ui.changes.reviewed.is_empty());
    let checked = h
        .query_by_role_and_label(Role::CheckBox, names::MARK_REVIEWED)
        .unwrap()
        .accesskit_node()
        .toggled();
    assert_eq!(checked, Some(egui::accesskit::Toggled::False));
}

// ---------------------------------------------------------------------------------------
// Rewind

fn preview() -> Event {
    Event::RewindPreview {
        to: ItemId(5),
        files: vec![lexer(), peek()],
    }
}

#[test]
fn the_rewind_dialog_previews_shows_its_files_and_sends_the_chosen_flags() {
    let message = "The parser test fails about one time in ten.\nIt looks flaky.";
    for (choice, conversation, files) in [
        ("Conversation and files", true, true),
        ("Conversation only", true, false),
        ("Files only", false, true),
    ] {
        let mut h = harness(Vec::new());
        h.state_mut().ui.open_rewind(ItemId(5), message);
        h.run();
        assert_eq!(ops(&h), [Op::RewindPreview { to: ItemId(5) }], "{choice}");
        assert!(
            h.query_by_role_and_label(Role::Dialog, "Rewind to this message?")
                .is_some()
        );
        assert!(has_label(
            &h,
            "\u{201C}The parser test fails about one time in ten.\u{201D}"
        ));
        apply(&mut h, preview());
        assert!(has_label(&h, "Files that will change"));
        let listed: Vec<String> = rows(&h).into_iter().map(|r| r.0).collect();
        assert_eq!(listed, ["src/lexer.rs", "tests/lexer_peek.rs"]);
        assert!(row_says(&h, "restored") && row_says(&h, "deleted"));
        assert_eq!(ops(&h).len(), 1, "the preview is asked for once");

        click(&mut h, Role::RadioButton, choice);
        if !files {
            assert!(has_label(&h, "Files stay as they are"));
        }
        click(&mut h, Role::Button, "Rewind");
        assert_eq!(
            ops(&h).last(),
            Some(&Op::Rewind {
                to: ItemId(5),
                conversation,
                files
            }),
            "{choice}"
        );
        let out = &h.state().out;
        assert_eq!(
            out.contains(&InspectorAction::OldMessage(message.into())),
            conversation,
            "{choice}"
        );
        let toast = if files {
            "Rewound · 2 files restored"
        } else {
            "Rewound"
        };
        assert!(
            out.contains(&InspectorAction::Toast(toast.into())),
            "{choice}"
        );
        assert!(!h.state().ui.rewind.is_open());
    }
}

#[test]
fn the_rewind_dialog_asks_again_when_files_change_and_says_when_none_do() {
    let mut h = harness(vec![lexer()]);
    h.state_mut().ui.open_rewind(ItemId(5), "Fix it");
    h.run();
    apply(
        &mut h,
        Event::RewindPreview {
            to: ItemId(9),
            files: vec![lexer()],
        },
    );
    // A preview for another message is not this one's.
    assert!(!has_label(&h, "No files change.") && !row_says(&h, "restored"));
    apply(
        &mut h,
        Event::RewindPreview {
            to: ItemId(5),
            files: vec![],
        },
    );
    assert!(has_label(&h, "No files change."));
    // A file changes: the preview is out of date and is asked for again.
    apply(&mut h, changed("src/lexer.rs", false, 19, 4));
    let previews = ops(&h)
        .into_iter()
        .filter(|op| matches!(op, Op::RewindPreview { .. }))
        .count();
    assert_eq!(previews, 2);
    // Esc cancels.
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().ui.rewind.is_open());
}

#[test]
fn the_rewind_dialog_is_disabled_during_a_turn() {
    let mut h = harness(Vec::new());
    h.state_mut().state.busy = true;
    h.state_mut().ui.open_rewind(ItemId(7), "Add a benchmark");
    h.run();
    apply(&mut h, preview());
    let rewind = h
        .query_all_by_role_and_label(Role::Button, "Rewind")
        .next()
        .unwrap();
    assert!(rewind.accesskit_node().is_disabled());
    rewind.click();
    h.run();
    assert!(
        !ops(&h).iter().any(|op| matches!(op, Op::Rewind { .. })),
        "nothing during a turn"
    );
    assert!(h.state().ui.rewind.is_open());
    click(&mut h, Role::Button, names::STOP_TURN);
    assert_eq!(ops(&h).last(), Some(&Op::Interrupt));
    // The turn ends: it can rewind.
    h.state_mut().state.busy = false;
    h.run();
    // The dialog got shorter: a centred area moves to its new place on the next frame.
    h.step();
    click(&mut h, Role::Button, "Rewind");
    assert_eq!(
        ops(&h).last(),
        Some(&Op::Rewind {
            to: ItemId(7),
            conversation: true,
            files: true
        })
    );
}

// ---------------------------------------------------------------------------------------
// Context, Plan, Model

/// The meter of `tests/fixtures/bridge/chat_basic.jsonl`, as the host sends it.
fn fixture_meter() -> ContextMeter {
    const FIXTURE: &str = include_str!("../../../tests/fixtures/bridge/chat_basic.jsonl");
    let start = FIXTURE.find("\"meter\":").expect("the fixture has a meter") + 8;
    serde_json::Deserializer::from_str(&FIXTURE[start..])
        .into_iter::<ContextMeter>()
        .next()
        .expect("the fixture has a meter")
        .expect("a context meter")
}

fn value_of(h: &Harness<'_, Fx>, label: &str) -> Option<String> {
    h.query_all_by_role_and_label(Role::ListItem, label)
        .next()
        .and_then(|n| n.value())
}

#[test]
fn the_context_tab_numbers_equal_the_meter_fixture() {
    let mut snap = snapshot(Vec::new());
    snap.meter = fixture_meter();
    let mut h = harness_of(snap, InspectorTab::Context);
    h.run();
    for label in [
        "epoch 0",
        "6.1K of 32.8K tokens · 19 %",
        "Warns at 70 % · compacts at 90 %",
    ] {
        assert!(has_label(&h, label), "{label}");
    }
    for (name, value) in [
        ("System prompt", "2.4K"),
        ("Tool definitions", "2K"),
        ("Replies", "998"),
        ("Your messages", "420"),
        ("Memory and summary", "312"),
        ("Cached on the server", "6K"),
        ("Reading speed", "413 tok/s"),
        ("Re-reading everything", "about 15 s"),
        ("Free", "22.6K"),
        ("Kept for the reply", "4.1K"),
    ] {
        assert_eq!(value_of(&h, name).as_deref(), Some(value), "{name}");
    }
    assert!(!has_label(&h, "Reasoning"), "zero categories are left out");
    let bar = h
        .query_by_role_and_label(Role::Meter, names::CONTEXT)
        .unwrap()
        .value();
    assert_eq!(
        bar.as_deref(),
        Some("19 percent used, 6.1K of 32.8K tokens, re-reading takes about 15 seconds")
    );

    // The compaction popover states the formatted re-read time.
    click(&mut h, Role::Button, "Compact\u{2026}");
    assert!(label_containing(
        &h,
        "Re-reading everything now would take about 15 s; after compacting it takes less."
    ));
    click(&mut h, Role::Button, "Compact");
    assert_eq!(
        ops(&h),
        [Op::Command {
            command: Command::Compact
        }]
    );
    click(&mut h, Role::Button, "Clear\u{2026}");
    assert!(label_containing(&h, "Start fresh in this session?"));
    click(&mut h, Role::Button, "Clear");
    click(&mut h, Role::Button, "Reload memory files");
    click(&mut h, Role::Button, "Full report");
    let commands: Vec<Command> = ops(&h)
        .into_iter()
        .filter_map(|op| match op {
            Op::Command { command } => Some(command),
            _ => None,
        })
        .collect();
    assert_eq!(
        commands,
        [
            Command::Compact,
            Command::Clear,
            Command::MemoryReload,
            Command::ContextReport
        ]
    );
}

#[test]
fn a_cloud_model_leaves_the_reading_costs_out() {
    let mut snap = snapshot(Vec::new());
    snap.meter = fixture_meter();
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    let mut h = harness_of(snap, InspectorTab::Context);
    h.run();
    assert!(!has_label(&h, "Reading speed") && !has_label(&h, "Cached on the server"));
    click(&mut h, Role::Button, "Compact\u{2026}");
    assert!(has_label(
        &h,
        "Compact the conversation? LOW writes a summary and carries on from it."
    ));
}

#[test]
fn pins_are_listed_and_unpinned() {
    let mut snap = snapshot(Vec::new());
    snap.pins = vec![low_types::Pin {
        id: 1,
        text: "Always run cargo fmt before finishing".into(),
    }];
    let mut h = harness_of(snap, InspectorTab::Context);
    h.run();
    assert!(has_label(&h, "Always run cargo fmt before finishing"));
    click(&mut h, Role::Button, "Unpin");
    assert_eq!(
        ops(&h),
        [Op::Command {
            command: Command::Unpin { id: 1 }
        }]
    );
}

#[test]
fn the_plan_tab_follows_todos() {
    let mut snap = snapshot(Vec::new());
    let todo = |text: &str, status| Todo::new(text, status);
    snap.todos = vec![
        todo("Read the lexer", TodoStatus::Done),
        todo("Fix peek", TodoStatus::Done),
        todo("Update the test", TodoStatus::InProgress),
        todo("Run the tests", TodoStatus::Pending),
        todo("Write the changelog", TodoStatus::Pending),
    ];
    snap.mode = PermissionMode::Plan;
    let mut h = harness_of(snap, InspectorTab::Plan);
    h.run();
    assert!(has_label(&h, "2 of 5 done"));
    let progress = h
        .query_by_role_and_label(Role::ProgressIndicator, names::PLAN)
        .unwrap();
    assert_eq!(progress.accesskit_node().numeric_value(), Some(40.0));
    let items: Vec<(String, Option<String>)> = h
        .query_all_by_role(Role::ListItem)
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.value()))
        .collect();
    assert_eq!(
        items[2],
        ("Update the test".into(), Some("in progress".into()))
    );
    assert_eq!(items[0].1.as_deref(), Some("done"));
    assert_eq!(items[4].1.as_deref(), Some("pending"));
    assert!(has_label(
        &h,
        "Plan mode: nothing is changed until you approve a plan."
    ));
    let tab = h
        .query_all_by_role_and_label(Role::Tab, names::PLAN)
        .next()
        .unwrap()
        .value();
    assert_eq!(tab.as_deref(), Some("2 of 5"));

    let mut empty = harness_of(snapshot(Vec::new()), InspectorTab::Plan);
    empty.run();
    assert!(has_label(&empty, "No plan yet"));
}

#[test]
fn the_model_tab_describes_the_model_and_the_session() {
    let mut snap = snapshot(Vec::new());
    snap.meter = fixture_meter();
    snap.stats = SessionStats {
        turns: 1,
        requests: 1,
        usage: low_types::Usage {
            input: 4710,
            output: 998,
            ..Default::default()
        },
        read_ms: 11_420.0,
        gen_ms: 21_380.0,
        last_read_tps: Some(412.5),
        last_gen_tps: Some(46.7),
        ..Default::default()
    };
    let mut h = harness_of(snap, InspectorTab::Model);
    h.run();
    for label in [
        "granite-4.2-3b",
        "local",
        "Effort: default",
        "32.8K context",
        "Reads 413 tok/s · Writes 47 tok/s",
    ] {
        assert!(has_label(&h, label), "{label}");
    }
    for (label, value) in [
        ("Turns", "1"),
        ("Requests", "1"),
        ("Tokens read", "4.7K · 0 from cache"),
        ("Tokens written", "998"),
        ("Time reading", "11.4 s"),
        ("Time writing", "21.4 s"),
        ("Started", "2026-11-27 09:15"),
        ("Folder", "/work/parsekit"),
    ] {
        assert_eq!(value_of(&h, label).as_deref(), Some(value), "{label}");
    }
    click(&mut h, Role::Button, "Copy session id");
    click(&mut h, Role::Button, "Copy resume command");
    click(&mut h, Role::Button, "Open the model manager");
    let id = SessionId("20261127-0915-k3f9aq".into());
    assert_eq!(
        h.state().out,
        [
            InspectorAction::Copy(id.to_string()),
            InspectorAction::Ui(low_view::app::UiAction::CopyResumeCommand(id)),
            InspectorAction::OpenModels,
        ]
    );
}

// ---------------------------------------------------------------------------------------
// Tabs and idling

#[test]
fn the_tabs_switch_by_click_and_arrows() {
    let mut h = harness(vec![lexer()]);
    h.run();
    click(&mut h, Role::Tab, names::CONTEXT);
    assert_eq!(h.state().tab, InspectorTab::Context);
    assert!(
        h.query_by_role_and_label(Role::TabPanel, names::CONTEXT)
            .is_some()
    );
    h.query_by_role_and_label(Role::TabList, names::INSPECTOR)
        .unwrap()
        .focus();
    h.run();
    h.key_press(Key::ArrowRight);
    h.run();
    assert_eq!(h.state().tab, InspectorTab::Model);
}

#[test]
fn every_tab_goes_idle() {
    for tab in InspectorTab::ALL {
        let mut snap = snapshot(vec![lexer(), peek()]);
        snap.meter = fixture_meter();
        let mut h = harness_of(snap, tab);
        h.run();
        if tab == InspectorTab::Changes {
            // Idle once the diff it asked for has come.
            apply(&mut h, diff_of("src/lexer.rs"));
        }
        let frames = h.run();
        assert!(frames <= 2, "{tab:?}: settled after {frames} frames");
        assert_eq!(root_repaint_delay(&h), Duration::MAX, "{tab:?}");
    }
}

/// The Model tab's Stop: at once when no other session uses the model, else it asks first
/// (plan 1.2's words); either way it asks the shell to stop it.
#[test]
fn stop_model_stops_the_server_and_asks_first_when_sessions_use_it() {
    use low_app::ui::inspector::{ServerInfo, ServerState};
    let build = |users: usize| {
        let fx = Fx {
            state: AppState::new(&snapshot(Vec::new()), false),
            tab: InspectorTab::Model,
            ui: InspectorUi::default(),
            out: Vec::new(),
        };
        Harness::builder()
            .with_size(vec2(400.0, 900.0))
            .with_max_steps(24)
            .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
            .build_ui_state(
                move |ui, f: &mut Fx| {
                    let mut input = InspectorInput::new(&f.state, f.tab);
                    input.server = Some(ServerInfo {
                        state: ServerState::Ready,
                        port: 41231,
                        ctx: 32768,
                    });
                    input.sessions = users;
                    let mut out = Vec::new();
                    inspector(ui, &input, &mut f.ui, &mut out);
                    f.out.extend(out);
                },
                fx,
            )
    };
    let stops = |h: &Harness<'_, Fx>| {
        h.state()
            .out
            .iter()
            .filter(|a| matches!(a, InspectorAction::StopModel(m) if m == "local/granite-4.2-3b"))
            .count()
    };
    let mut h = build(0);
    h.run();
    h.get_by_role_and_label(Role::Button, names::STOP_MODEL)
        .click();
    h.run();
    assert_eq!(stops(&h), 1);

    let mut h = build(2);
    h.run();
    h.get_by_role_and_label(Role::Button, names::STOP_MODEL)
        .click();
    h.run();
    assert_eq!(stops(&h), 0, "it asks first");
    assert!(
        h.query_by_label_contains("2 sessions use this model.")
            .is_some()
    );
    h.get_by_role_and_label(Role::Button, "Stop").click();
    h.run();
    assert_eq!(stops(&h), 1);
}

// ---------------------------------------------------------------------------------------
// The Model tab's memory, from the overview's running server (6.1.5, 12.7)

/// The Model tab with what the shell knows of the session's server and its memory.
struct ModelFx {
    state: AppState,
    tab: InspectorTab,
    ui: InspectorUi,
    out: Vec<InspectorAction>,
    memory: Option<low_app::ui::inspector::ServerMemory>,
    /// The overview can be asked for (it is not on its way).
    reads: bool,
    /// The inspector pane is drawn.
    shown: bool,
}

fn model_harness(
    memory: Option<low_app::ui::inspector::ServerMemory>,
    reads: bool,
) -> Harness<'static, ModelFx> {
    model_harness_of(snapshot(Vec::new()), memory, reads)
}

fn model_harness_of(
    snap: Snapshot,
    memory: Option<low_app::ui::inspector::ServerMemory>,
    reads: bool,
) -> Harness<'static, ModelFx> {
    use low_app::ui::inspector::{ServerInfo, ServerState};
    let fx = ModelFx {
        state: AppState::new(&snap, false),
        tab: InspectorTab::Model,
        ui: InspectorUi::default(),
        out: Vec::new(),
        memory,
        reads,
        shown: true,
    };
    Harness::builder()
        .with_size(vec2(400.0, 900.0))
        .with_max_steps(24)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, f: &mut ModelFx| {
                if !f.shown {
                    return;
                }
                let mut input = InspectorInput::new(&f.state, f.tab);
                input.server = Some(ServerInfo {
                    state: ServerState::Ready,
                    port: 51234,
                    ctx: 64_000,
                });
                input.memory = f.memory.clone();
                input.reads_overview = f.reads;
                let mut out = Vec::new();
                inspector(ui, &input, &mut f.ui, &mut out);
                for a in &out {
                    if let InspectorAction::Tab(t) = a {
                        f.tab = *t;
                    }
                }
                f.out.extend(out);
            },
            fx,
        )
}

fn running_memory(waiting: usize) -> low_app::ui::inspector::ServerMemory {
    low_app::ui::inspector::ServerMemory {
        used_mib: 8090,
        budget_mib: 10_854,
        parts: Some(low_app::ui::widgets::MemoryParts {
            weights: 5530,
            kv_cache: 2150,
            compute: 410,
            budget: 10_854,
        }),
        kv: Some("q8_0".into()),
        waiting: Some(waiting),
    }
}

/// How many times the overview was asked for.
fn overview_reads(out: &[InspectorAction]) -> usize {
    out.iter()
        .filter(|a| {
            matches!(
                a,
                InspectorAction::Ui(low_view::app::UiAction::Models(
                    low_view::app::ModelsAction::Load
                ))
            )
        })
        .count()
}

const WAITING: &str = "1 other session is waiting for this model";

#[test]
fn a_running_server_shows_its_memory_kv_cache_and_who_waits() {
    let mut h = model_harness(Some(running_memory(0)), false);
    h.run();
    let bar = h.get_by_role_and_label(Role::Image, "Memory");
    assert_eq!(
        bar.value().as_deref(),
        Some("7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7")
    );
    assert!(has_label_m(&h, "port 51234 · 64K context · q8_0 KV cache"));
    assert!(!has_label_m(&h, WAITING), "nobody waits");

    // One other session is queued for the model.
    h.state_mut().memory = Some(running_memory(1));
    h.run();
    assert!(has_label_m(&h, WAITING));
    let frames = h.run();
    assert!(frames <= 2, "settled after {frames} frames");
    assert_eq!(model_repaint_delay(&h), Duration::MAX, "nothing scheduled");
}

#[test]
fn without_a_running_server_there_is_no_bar() {
    let mut h = model_harness(None, false);
    h.run();
    assert!(h.query_by_role_and_label(Role::Image, "Memory").is_none());
    assert!(!has_label_m(&h, "Memory"));
    assert!(has_label_m(&h, "port 51234 · 64K context"));
    assert!(!has_label_m(&h, WAITING));
}

/// The overview is asked for once when the Model tab comes on screen, never while it
/// stays, and again when it comes back; never while it is on its way.
#[test]
fn the_model_tab_asks_for_the_overview_once_each_time_it_is_shown() {
    let mut h = model_harness(None, true);
    h.run();
    assert_eq!(overview_reads(&h.state().out), 1, "on showing");
    h.run();
    h.run();
    assert_eq!(overview_reads(&h.state().out), 1, "not while it stays");
    assert_eq!(
        model_repaint_delay(&h),
        Duration::MAX,
        "and nothing is scheduled"
    );

    // Another tab, then back.
    click_m(&mut h, Role::Tab, names::CONTEXT);
    assert_eq!(h.state().tab, InspectorTab::Context);
    assert_eq!(overview_reads(&h.state().out), 1);
    click_m(&mut h, Role::Tab, names::MODEL);
    assert_eq!(overview_reads(&h.state().out), 2, "shown again");

    // The pane goes away and comes back.
    h.state_mut().shown = false;
    h.run();
    h.state_mut().shown = true;
    h.run();
    assert_eq!(overview_reads(&h.state().out), 3, "back on screen");

    // While it is on its way, nothing more is asked.
    h.state_mut().reads = false;
    h.state_mut().shown = false;
    h.run();
    h.state_mut().shown = true;
    h.run();
    assert_eq!(overview_reads(&h.state().out), 3);

    // A cloud model's tab asks for nothing.
    let mut snap = snapshot(Vec::new());
    snap.model = ModelRef::new("anthropic", "claude-opus-5-5");
    let mut h = model_harness_of(snap, None, true);
    h.run();
    assert_eq!(overview_reads(&h.state().out), 0);
}

fn has_label_m(h: &Harness<'_, ModelFx>, label: &str) -> bool {
    h.query_all_by_label(label).next().is_some()
}

fn click_m(h: &mut Harness<'_, ModelFx>, role: Role, label: &str) {
    h.get_by_role_and_label(role, label).click();
    h.run();
}

fn model_repaint_delay(h: &Harness<'_, ModelFx>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}
