//! The inspector, driven headless through its accessibility tree (the E5 checks of
//! ui-spec.md 12.4; plan-frontier 5.2): the Review tab follows `changes` and asks for each
//! file's diff as its section nears the view; a hunk keeps and reverts (`revert_hunks` with
//! the `rev` it was shown), lines take comments and the comments go as one message, the
//! fixture's; rows wrap at every width and never run past their column, review mode has its
//! file rail and its split view; a file revert asks first, "Revert all" sends one per file; the Plan tab edits
//! the plan (`edit_todos`); the rewind dialog previews, rewinds with the chosen flags and is
//! disabled during a turn; the Context tab's numbers equal the meter fixture.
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
use low_view::app::review::{ReviewAction, ReviewEffect, hunk_key, hunks};
use low_view::app::{AppAction, AppModel, Effect, UiAction, reduce};
use std::time::Duration;

struct Fx {
    state: AppState,
    tab: InspectorTab,
    ui: InspectorUi,
    out: Vec<InspectorAction>,
    /// The model the Review tab's notes go to, and what came of them.
    model: AppModel,
    effects: Vec<Effect>,
}

fn file(path: &str, created: bool, added: u32, removed: u32) -> FileChangeSummary {
    FileChangeSummary {
        path: path.into(),
        created,
        added,
        removed,
        edits: 1,
        ..Default::default()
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
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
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
    harness_sized(snap, tab, dt, vec2(400.0, 900.0))
}

/// [`harness_stepping`] in a region of `size`.
fn harness_sized(
    snap: Snapshot,
    tab: InspectorTab,
    dt: f32,
    size: egui::Vec2,
) -> Harness<'static, Fx> {
    harness_state(AppState::new(&snap, false), tab, dt, size)
}

/// [`harness_sized`] on a session state as it is.
fn harness_state(
    state: AppState,
    tab: InspectorTab,
    dt: f32,
    size: egui::Vec2,
) -> Harness<'static, Fx> {
    let fx = Fx {
        state,
        tab,
        ui: InspectorUi::default(),
        out: Vec::new(),
        model: AppModel::new(true),
        effects: Vec::new(),
    };
    Harness::builder()
        .with_size(size)
        .with_max_steps(24)
        .with_step_dt(dt)
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            |ui, f: &mut Fx| {
                let mut input = InspectorInput::new(&f.state, f.tab);
                input.review = f.model.review.of(&f.state.session.id);
                input.review_mode = f.model.review.mode;
                input.prefs = f.model.review.prefs;
                // The fixtures' clock, so the Agents tab's times read as they were written.
                input.now_ms = low_view::fixtures::NOW as u64 * 1000;
                let mut out = Vec::new();
                inspector(ui, &input, &mut f.ui, &mut out);
                rewind::show(ui.ctx(), &f.state, &mut f.ui.rewind, &mut out);
                for a in &out {
                    match a {
                        InspectorAction::Tab(t) => f.tab = *t,
                        InspectorAction::Ui(u @ UiAction::Review(_)) => {
                            let fx = reduce(&mut f.model, AppAction::Ui(u.clone()));
                            f.effects.extend(fx);
                        }
                        _ => {}
                    }
                }
                f.out.extend(out);
            },
            fx,
        )
}

fn harness(changes: Vec<FileChangeSummary>) -> Harness<'static, Fx> {
    harness_of(snapshot(changes), InspectorTab::Review)
}

/// Another tab's content fades in over `fast_ms` (plan-frontier 1.7 #13): frames run while
/// it does and stop after; the first tab drawn, and reduced motion, show at once.
#[test]
fn another_tab_fades_in() {
    let mut h = harness_stepping(snapshot(vec![lexer()]), InspectorTab::Review, 1.0 / 60.0);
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
        hunks: None,
        deleted: false,
        binary: false,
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

/// Choose `item` from the menu of the `k`th button named `menu` ("File actions", "Review
/// options").
fn choose(h: &mut Harness<'_, Fx>, menu: &str, k: usize, item: &str) {
    h.query_all_by_role_and_label(Role::Button, menu)
        .nth(k)
        .unwrap_or_else(|| panic!("no menu button {menu:?} #{k}"))
        .click();
    h.run();
    h.query_all_by_label(item)
        .find(|n| {
            matches!(
                n.accesskit_node().role(),
                Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio
            )
        })
        .unwrap_or_else(|| panic!("no menu item {item:?}"))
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
// Review

/// src/lexer.rs with two hunks: the fixture's line 43, and three lines added at 61.
const LEXER: &str = "--- a/src/lexer.rs
+++ b/src/lexer.rs
@@ -40,5 +40,5 @@ impl Lexer {
     /// Look at the next token.
     pub fn peek(&mut self) -> Option<&Token> {
         if self.buf.is_empty() {
-            let tok = self.next()?;
+            let tok = self.scan()?;
             self.buf.push_back(tok);
@@ -60,2 +60,5 @@ impl Lexer {
     fn next_token(&mut self) -> Option<Token> {
+        if self.at_comment() {
+            return self.comment();
+        }
         self.skip_trivia();
";

const REV: &str = "5f1c2a9e07b3d468";

fn lexer_diff() -> Event {
    Event::Diff {
        path: "src/lexer.rs".into(),
        unified: LEXER.into(),
        rev: REV.into(),
    }
}

/// The groups of the file sections, by path, with their values.
fn sections(h: &Harness<'_, Fx>) -> Vec<(String, Option<String>)> {
    h.query_all_by_role(Role::Group)
        .filter(|n| {
            let l = n.accesskit_node().label().unwrap_or_default();
            l.contains('/') || l.ends_with(".rs")
        })
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.value()))
        .collect()
}

fn diff_asks(h: &Harness<'_, Fx>) -> Vec<String> {
    ops(h)
        .into_iter()
        .filter_map(|op| match op {
            Op::FileDiff { path } => Some(path),
            _ => None,
        })
        .collect()
}

/// The Review actions the tab sent so far.
fn review_actions(h: &Harness<'_, Fx>) -> Vec<ReviewAction> {
    h.state()
        .out
        .iter()
        .filter_map(|a| match a {
            InspectorAction::Ui(UiAction::Review(r)) => Some(r.clone()),
            _ => None,
        })
        .collect()
}

/// The middle of row `k` of the first hunk's lines of `path`.
fn row_at(h: &Harness<'_, Fx>, path: &str, k: usize) -> egui::Pos2 {
    let name = format!("Diff of {path}");
    let lines = h
        .query_all_by_role_and_label(Role::MultilineTextInput, &name)
        .next()
        .unwrap_or_else(|| panic!("no {name}"))
        .rect();
    egui::pos2(lines.center().x, lines.top() + 18.0 * k as f32 + 9.0)
}

fn click_at(h: &mut Harness<'_, Fx>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

#[test]
fn the_review_tab_follows_changes() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    assert_eq!(
        sections(&h),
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
    assert!(has_label(&h, "Open src/lexer.rs"));
    // The file index lists both, name first.
    let index: Vec<String> = rows(&h).into_iter().map(|r| r.0).collect();
    assert_eq!(index, ["src/lexer.rs", "tests/lexer_peek.rs"]);
    // A created file's menu deletes it.
    h.query_all_by_role_and_label(Role::Button, names::FILE_ACTIONS)
        .nth(1)
        .unwrap()
        .click();
    h.run();
    assert!(
        has_label(&h, "Delete this file\u{2026}"),
        "a created file is deleted"
    );
    h.key_press(Key::Escape);
    h.run();
    let tab = |h: &Harness<'_, Fx>| {
        h.query_all_by_role_and_label(Role::Tab, names::REVIEW)
            .next()
            .unwrap()
            .value()
    };
    assert_eq!(tab(&h).as_deref(), Some("2 files"));
    // The diff comes: its hunks, and the summary counts them.
    apply(&mut h, lexer_diff());
    assert!(has_label(&h, "Hunk at line 40") && has_label(&h, "Hunk at line 60"));
    assert_eq!(
        sections(&h)[0].1.as_deref(),
        Some("changed, 18 added, 4 removed, 0 of 2 hunks kept")
    );
    let next = h
        .query_by_role_and_label(Role::Button, names::NEXT_HUNK)
        .unwrap();
    assert_eq!(next.value().as_deref(), Some("No hunks kept"));

    apply(&mut h, changed("src/new.rs", true, 3, 0));
    assert_eq!(sections(&h).len(), 3);
    assert_eq!(tab(&h).as_deref(), Some("3 files"));
    apply(
        &mut h,
        Event::FileReverted {
            path: "src/lexer.rs".into(),
        },
    );
    let paths: Vec<String> = sections(&h).into_iter().map(|r| r.0).collect();
    assert_eq!(paths, ["tests/lexer_peek.rs", "src/new.rs"]);
    apply(&mut h, Event::Changes { files: vec![] });
    assert!(sections(&h).is_empty());
    assert!(has_label(&h, "No changes yet"));
    assert!(has_label(&h, "Files this session edits appear here."));
}

#[test]
fn diffs_are_asked_for_one_at_a_time_and_again_when_their_file_changes() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    assert_eq!(diff_asks(&h), ["src/lexer.rs"], "one at a time");
    h.run();
    assert_eq!(diff_asks(&h).len(), 1, "asked once");
    apply(&mut h, lexer_diff());
    assert!(has_label(&h, "Diff of src/lexer.rs"));
    assert_eq!(diff_asks(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
    apply(&mut h, diff_of("tests/lexer_peek.rs"));
    assert!(has_label(&h, "Diff of tests/lexer_peek.rs"));
    // Both diffs stay: the session state holds only the last.
    assert!(has_label(&h, "Diff of src/lexer.rs"));
    let (rev, keys) = h.state().ui.changes.shown_diff("src/lexer.rs").unwrap();
    assert_eq!((rev, keys.len()), (REV, 2));
    // A file that changes again is asked for again, its old diff shown meanwhile.
    apply(&mut h, changed("tests/lexer_peek.rs", true, 30, 0));
    assert_eq!(diff_asks(&h).len(), 3);
    assert!(has_label(&h, "Diff of tests/lexer_peek.rs"));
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
    assert_eq!(diff_asks(&h), ["src/lexer.rs", "src/lexer.rs"]);
    apply(&mut h, diff_of("src/lexer.rs"));
    assert!(!has_label(&h, "Could not load the diff."));
    assert!(has_label(&h, "Diff of src/lexer.rs"));
}

/// Plan-frontier 7.4's "done when": a hunk revert sends `revert_hunks` with the `rev` the
/// hunk was shown with, and its place among the diff's hunks.
#[test]
fn a_hunk_revert_sends_revert_hunks_with_the_rev_it_was_shown() {
    let mut h = harness(vec![lexer()]);
    h.run();
    apply(&mut h, lexer_diff());
    h.query_all_by_role_and_label(Role::Button, names::REVERT_HUNK)
        .nth(1)
        .unwrap()
        .click();
    h.run();
    let sent: Vec<Op> = ops(&h)
        .into_iter()
        .filter(|op| matches!(op, Op::RevertHunks { .. }))
        .collect();
    assert_eq!(
        sent,
        [Op::RevertHunks {
            path: "src/lexer.rs".into(),
            rev: REV.into(),
            hunks: vec![1],
        }]
    );
    let hunk = h
        .query_by_role_and_label(Role::Group, "Hunk at line 60")
        .unwrap();
    assert_eq!(hunk.value().as_deref(), Some("reverting\u{2026}"));
    // Another hunk of the file waits for the diff after the first revert: its `rev` is
    // about to change.
    h.query_all_by_role_and_label(Role::Button, names::REVERT_HUNK)
        .next()
        .unwrap()
        .click();
    h.run();
    assert_eq!(
        ops(&h)
            .iter()
            .filter(|op| matches!(op, Op::RevertHunks { .. }))
            .count(),
        1
    );
    // The engine reverts it and says so; the fresh diff has the first hunk alone.
    h.state_mut()
        .state
        .note(Level::Info, "reverted lines 60\u{2013}61 of src/lexer.rs");
    let first: String = LEXER.split("@@ -60").next().unwrap().into();
    apply(
        &mut h,
        Event::Diff {
            path: "src/lexer.rs".into(),
            unified: first,
            rev: "0000000000000002".into(),
        },
    );
    assert!(h.state().out.contains(&InspectorAction::Toast(
        "Reverted lines 60\u{2013}61 of src/lexer.rs".into()
    )));
    h.run();
    assert_eq!(
        ops(&h).last(),
        Some(&Op::RevertHunks {
            path: "src/lexer.rs".into(),
            rev: "0000000000000002".into(),
            hunks: vec![0],
        }),
        "the waiting revert goes with the new rev"
    );
}

#[test]
fn during_a_turn_a_hunk_revert_is_queued() {
    let mut h = harness(vec![lexer()]);
    h.state_mut().state.busy = true;
    h.run();
    apply(&mut h, lexer_diff());
    click(&mut h, Role::Button, names::REVERT_HUNK);
    let hunk = h
        .query_by_role_and_label(Role::Group, "Hunk at line 40")
        .unwrap();
    assert_eq!(hunk.value().as_deref(), Some("revert queued"));
    // A stale rev: nothing reverted, and the tab says why.
    h.state_mut().state.note(
        Level::Warn,
        "src/lexer.rs changed since its diff was made; nothing was reverted",
    );
    h.run();
    assert!(h.state().out.contains(&InspectorAction::Toast(
        "Src/lexer.rs changed since its diff was made; nothing was reverted".into()
    )));
    let hunk = h
        .query_by_role_and_label(Role::Group, "Hunk at line 40")
        .unwrap();
    assert_eq!(hunk.value(), None);
}

#[test]
fn keeping_folds_a_hunk_and_the_marks_follow_its_text() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    apply(&mut h, lexer_diff());
    let keys: Vec<String> = hunks(LEXER).into_iter().map(|h| h.key).collect();
    let session = h.state().state.session.id.clone();
    click(&mut h, Role::Button, names::KEEP_HUNK);
    assert!(review_actions(&h).contains(&ReviewAction::Keep {
        session: session.clone(),
        hunks: vec![("src/lexer.rs".into(), keys[0].clone())],
    }));
    h.run();
    let hunk = h
        .query_by_role_and_label(Role::Group, "Hunk at line 40")
        .unwrap();
    assert_eq!(hunk.value().as_deref(), Some("kept"));
    assert_eq!(
        h.query_all_by_label("Diff of src/lexer.rs").count(),
        1,
        "the kept hunk folds its lines"
    );
    let next = h
        .query_by_role_and_label(Role::Button, names::NEXT_HUNK)
        .unwrap();
    assert_eq!(next.value().as_deref(), Some("1 of 2 hunks kept"));
    // Keep file keeps the rest.
    choose(&mut h, names::FILE_ACTIONS, 0, names::KEEP_FILE);
    assert_eq!(
        sections(&h)[0].1.as_deref(),
        Some("changed, 18 added, 4 removed, 2 of 2 hunks kept")
    );
    // A new diff of the file drops the marks of hunks no longer in it.
    let second = format!(
        "--- a/src/lexer.rs\n+++ b/src/lexer.rs\n{}",
        LEXER
            .split_once("@@ -60")
            .map(|(_, r)| format!("@@ -60{r}"))
            .unwrap()
    );
    let other = second.replace("comment()", "comment_block()");
    apply(
        &mut h,
        Event::Diff {
            path: "src/lexer.rs".into(),
            unified: other,
            rev: "0000000000000003".into(),
        },
    );
    h.run();
    let kept = &h.state().model.review.of(&session).unwrap().kept;
    assert!(kept.is_empty(), "both hunks' texts changed: {kept:?}");
    assert_eq!(
        hunk_key(["-a", "+b"]),
        hunks("@@ -1 +1 @@\n-a\n+b\n")[0].key,
        "keys are the shared ones"
    );
}

/// Plan-frontier 7.4's "done when": a comment on a line, sent, is the fixture's message.
#[test]
fn line_comments_go_as_one_message_the_fixture_s() {
    let mut h = harness(vec![lexer()]);
    h.run();
    apply(&mut h, lexer_diff());
    // The pointer over line 43 (the added one) offers its comment button.
    let at = row_at(&h, "src/lexer.rs", 4);
    h.hover_at(at);
    h.run();
    click(&mut h, Role::Button, "Comment on line 43");
    let field = h
        .query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
        .expect("the comment field");
    assert!(field.is_focused());
    field.type_text("use peek_token here; scan() consumes whitespace");
    h.run();
    click(&mut h, Role::Button, names::SAVE_COMMENT);
    let session = h.state().state.session.id.clone();
    let drafts = h.state().model.review.of(&session).unwrap().drafts.clone();
    let doc: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tests/fixtures/ui/review-message.json"
    ))
    .unwrap();
    let case = &doc["messages"][0];
    let want = &case["comments"][0];
    assert_eq!(drafts.len(), 1);
    assert_eq!(
        (
            drafts[0].path.as_str(),
            drafts[0].line,
            drafts[0].code.as_str(),
            drafts[0].text.as_str()
        ),
        (
            want["path"].as_str().unwrap(),
            want["line"].as_u64().unwrap() as u32,
            want["code"].as_str().unwrap(),
            want["text"].as_str().unwrap()
        )
    );
    // The comment shows under its line as a note, and the send bar offers to send it.
    assert!(has_label(&h, names::EDIT_COMMENT) && has_label(&h, names::DELETE_COMMENT));
    let note = h
        .query_by_role_and_label(Role::Button, names::COMMENT)
        .expect("the saved comment");
    assert_eq!(
        note.value().as_deref(),
        Some("use peek_token here; scan() consumes whitespace")
    );
    let send = h
        .query_by_role_and_label(Role::Button, names::SEND_COMMENTS)
        .expect("Send comments to LOW");
    assert_eq!(send.value().as_deref(), Some("1 comment"));
    send.click();
    h.run();
    let sent: Vec<&str> = h
        .state()
        .effects
        .iter()
        .filter_map(|e| match e {
            Effect::Review(ReviewEffect::Send { text, .. }) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(sent, [case["message"].as_str().unwrap()]);
    assert!(!has_label(&h, names::SEND_COMMENTS), "the drafts went");
}

#[test]
fn a_selection_takes_a_comment_by_c_and_the_keys_move_and_keep() {
    let mut h = harness(vec![lexer()]);
    h.run();
    apply(&mut h, lexer_diff());
    // A click on the removed line 43 selects it and focuses the lines; C comments on it.
    let at = row_at(&h, "src/lexer.rs", 3);
    click_at(&mut h, at);
    h.key_press(Key::C);
    h.run();
    let field = h
        .query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
        .expect("C opens the field");
    field.type_text("why was this wrong?");
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::Enter);
    h.run();
    let session = h.state().state.session.id.clone();
    let drafts = &h.state().model.review.of(&session).unwrap().drafts;
    assert_eq!(drafts[0].place(), "src/lexer.rs:43 (removed)");
    // N goes to the next hunk; A keeps it and goes on.
    h.query_all_by_role_and_label(Role::Button, names::KEEP_HUNK)
        .next()
        .unwrap()
        .focus();
    h.run();
    h.key_press(Key::N);
    h.run();
    let cur = h.state().ui.changes.current.clone().unwrap();
    assert_eq!(cur.1, hunks(LEXER)[1].key);
    h.key_press(Key::A);
    h.run();
    let kept = &h.state().model.review.of(&session).unwrap().kept;
    assert!(kept.contains(&cur), "{kept:?}");
    // X reverts the hunk the keys are on.
    h.key_press(Key::X);
    h.run();
    assert!(
        ops(&h)
            .iter()
            .any(|op| matches!(op, Op::RevertHunks { hunks, .. } if !hunks.is_empty())),
        "{:?}",
        ops(&h)
    );
    // O opens the file.
    h.key_press(Key::O);
    h.run();
    assert!(review_actions(&h).iter().any(
        |a| matches!(a, ReviewAction::Open { path, line: Some(_), .. } if path == "src/lexer.rs")
    ));
}

#[test]
fn the_path_opens_the_file_and_the_counts_filter_the_lines() {
    let mut h = harness(vec![lexer()]);
    h.run();
    apply(&mut h, lexer_diff());
    click(&mut h, Role::Button, "Open src/lexer.rs");
    assert!(review_actions(&h).contains(&ReviewAction::Open {
        session: h.state().state.session.id.clone(),
        path: "src/lexer.rs".into(),
        line: Some(40),
    }));
    let lines = |h: &Harness<'_, Fx>| -> String {
        h.query_all_by_role_and_label(Role::MultilineTextInput, "Diff of src/lexer.rs")
            .map(|n| n.value().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(lines(&h).contains("    /// Look at the next token."));
    // The file menu's radios filter the lines.
    choose(&mut h, names::FILE_ACTIONS, 0, "Only added lines");
    let only = lines(&h);
    assert!(
        only.lines().all(|l| l.starts_with("added: ")),
        "only the added lines: {only}"
    );
    assert_eq!(only.lines().count(), 4);
    choose(&mut h, names::FILE_ACTIONS, 0, names::ALL_LINES);
    assert!(lines(&h).contains("removed: "));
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
    choose(&mut h, names::FILE_ACTIONS, 0, "Revert this file\u{2026}");
    assert!(label_containing(
        &h,
        "Revert src/lexer.rs? It goes back to its content before this session. LOW tells the model."
    ));
    assert!(reverts(&h).is_empty(), "nothing before the yes");
    click(&mut h, Role::Button, "Cancel");
    assert!(!label_containing(&h, "Revert src/lexer.rs?"));
    assert!(reverts(&h).is_empty());

    choose(&mut h, names::FILE_ACTIONS, 0, "Revert this file\u{2026}");
    click(&mut h, Role::Button, "Revert");
    assert_eq!(reverts(&h), ["src/lexer.rs"]);
    assert!(
        !label_containing(&h, "Revert src/lexer.rs?"),
        "the popover closed"
    );
    // Afterwards the section is gone and a toast confirms.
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
    choose(&mut h, names::FILE_ACTIONS, 0, "Delete this file\u{2026}");
    assert!(label_containing(
        &h,
        "Delete tests/lexer_peek.rs? This session created it."
    ));
    click(&mut h, Role::Button, "Delete file");
    assert_eq!(reverts(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
}

#[test]
fn during_a_turn_a_revert_waits_and_the_header_says_so() {
    let mut h = harness(vec![lexer(), peek()]);
    h.state_mut().state.busy = true;
    h.run();
    choose(&mut h, names::FILE_ACTIONS, 0, "Revert this file\u{2026}");
    assert!(label_containing(
        &h,
        "LOW tells the model. It is reverted when the current turn ends."
    ));
    click(&mut h, Role::Button, "Revert");
    assert_eq!(reverts(&h), ["src/lexer.rs"]);
    assert!(has_label(&h, "revert queued"));
    // Asking for all of them now sends only the one not queued yet.
    choose(&mut h, names::REVIEW_OPTIONS, 0, "Revert all\u{2026}");
    click(&mut h, Role::Button, "Revert 2 files");
    assert_eq!(reverts(&h), ["src/lexer.rs", "tests/lexer_peek.rs"]);
    // The turn ends, the reverts land, the sections go.
    h.state_mut().state.busy = false;
    apply(&mut h, Event::Changes { files: vec![] });
    assert!(!has_label(&h, "revert queued"));
}

#[test]
fn revert_all_asks_in_a_dialog_then_sends_one_revert_file_per_file() {
    let mut h = harness(vec![lexer(), peek()]);
    h.run();
    choose(&mut h, names::REVIEW_OPTIONS, 0, "Revert all\u{2026}");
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

    choose(&mut h, names::REVIEW_OPTIONS, 0, "Revert all\u{2026}");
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
fn review_mode_is_a_toggle_in_the_tab_bar() {
    let mut h = harness(vec![lexer()]);
    h.run();
    let toggle = h
        .query_by_role_and_label(Role::Button, names::REVIEW_MODE)
        .unwrap();
    assert_eq!(
        toggle.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    toggle.click();
    h.run();
    assert!(h.state().model.review.mode);
    h.run();
    let toggle = h
        .query_by_role_and_label(Role::Button, names::REVIEW_MODE)
        .unwrap();
    assert_eq!(
        toggle.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
}

/// A Review tab `w` wide showing src/lexer.rs with the fixture's diff: two hunks, the
/// second with a line too long for the panel (plan-design-pass 1.2).
fn long_lines(w: f32, mode: bool) -> Harness<'static, Fx> {
    let snap = snapshot(vec![file("src/lexer.rs", false, 5, 4), peek()]);
    // The harness's ui is inset 8 on each side: the tab is `w` wide.
    let mut h = harness_sized(snap, InspectorTab::Review, 0.25, vec2(w + 16.0, 1400.0));
    if mode {
        let fx = reduce(
            &mut h.state_mut().model,
            AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))),
        );
        h.state_mut().effects.extend(fx);
    }
    h.run();
    apply(
        &mut h,
        Event::Diff {
            path: "src/lexer.rs".into(),
            unified: low_view::fixtures::LEXER_DIFF.into(),
            rev: REV.into(),
        },
    );
    h.run();
    h
}

/// Plan-design-pass 1.7: at 300, 360, 480 and 640 every row of code fits its column; the
/// long line wraps (continuation rows) where it does not fit, and at 640 the panel has two
/// number columns' width and still wraps nothing past its edge.
#[test]
fn review_rows_wrap_and_never_clip() {
    for w in [300.0, 360.0, 480.0, 640.0] {
        let h = long_lines(w, false);
        let stats = h.state().ui.changes.stats().clone();
        assert!(stats.rows > 20, "{w}: rows drawn {stats:?}");
        assert!(
            stats.overflow <= 0.5,
            "{w}: a row runs {} past its column",
            stats.overflow
        );
        if w < 640.0 {
            assert!(stats.continued > 0, "{w}: the long line wraps");
        }
        // The lines are as wide as the panel: nothing is drawn past it.
        let view = h
            .query_all_by_role_and_label(Role::MultilineTextInput, "Diff of src/lexer.rs")
            .next()
            .unwrap()
            .rect();
        assert!(view.width() <= w + 0.5, "{w}: {}", view.width());
    }
    // With wrapping off a line is one row and scrolls sideways under a veil.
    let mut h = long_lines(360.0, false);
    let mut prefs = h.state().model.review.prefs;
    prefs.wrap = false;
    let _ = reduce(
        &mut h.state_mut().model,
        AppAction::Ui(UiAction::Review(ReviewAction::Prefs(prefs))),
    );
    h.run();
    assert_eq!(h.state().ui.changes.stats().continued, 0, "one row a line");
}

/// Plan-design-pass 1.13: review mode shows the file list as a rail beside the diff from a
/// 720 wide area, and above it (in the scroll) when narrower.
#[test]
fn review_mode_has_a_rail_from_720() {
    let files_and_diff = |h: &Harness<'_, Fx>| {
        assert!(
            h.query_by_role_and_label(Role::List, names::FILES)
                .is_some()
        );
        // The list's place is its rows'.
        let files = h
            .query_all_by_role_and_label(Role::Row, "src/lexer.rs")
            .next()
            .expect("the file list's row")
            .rect();
        let diff = h
            .query_all_by_role_and_label(Role::MultilineTextInput, "Diff of src/lexer.rs")
            .next()
            .expect("the diff")
            .rect();
        (files, diff)
    };
    let h = long_lines(720.0, true);
    let (files, diff) = files_and_diff(&h);
    assert!(
        files.right() <= diff.left() + 0.5,
        "a rail beside the diff: {files:?} {diff:?}"
    );
    let rail = low_view::tokens::Tokens::get().layout.review_rail;
    assert!((files.right() - 8.0 - rail).abs() <= 1.0, "{files:?}");
    let h = long_lines(719.0, true);
    let (files, diff) = files_and_diff(&h);
    assert!(
        files.bottom() <= diff.top() + 0.5 && files.left() < diff.right(),
        "the list above the diff: {files:?} {diff:?}"
    );
    // The band leaves review mode.
    assert!(has_label(&h, names::BACK_TO_CHAT));
}

/// Plan-design-pass 1.13: side by side, a mixed hunk has two columns and a one-sided hunk
/// (only additions) one, full width.
#[test]
fn one_sided_hunks_are_one_column_in_split() {
    let snap = snapshot(vec![lexer()]);
    let mut h = harness_sized(snap, InspectorTab::Review, 0.25, vec2(1300.0, 900.0));
    let _ = reduce(
        &mut h.state_mut().model,
        AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))),
    );
    h.run();
    apply(&mut h, lexer_diff());
    h.run();
    let keys: Vec<String> = hunks(LEXER).into_iter().map(|h| h.key).collect();
    let columns = |h: &Harness<'_, Fx>| -> Vec<u8> {
        let stats = h.state().ui.changes.stats();
        keys.iter()
            .map(|k| {
                stats
                    .hunks
                    .iter()
                    .find(|(p, key, _)| p == "src/lexer.rs" && key == k)
                    .map_or(0, |x| x.2)
            })
            .collect()
    };
    assert_eq!(columns(&h), [2, 1], "mixed, then only additions");
    // "Unified" puts both in one column, and is remembered.
    click(&mut h, Role::RadioButton, names::UNIFIED);
    h.run();
    assert_eq!(columns(&h), [1, 1]);
    assert_eq!(
        h.state().model.review.prefs.split,
        low_view::app::review::Split::Unified
    );
}

/// Ui-spec.md 7.1: Esc in a comment field that holds text keeps it as a draft and closes
/// the field; Esc in an empty one only closes it.
#[test]
fn esc_keeps_a_comment_s_text() {
    let mut h = harness(vec![lexer()]);
    h.run();
    apply(&mut h, lexer_diff());
    let at = row_at(&h, "src/lexer.rs", 4);
    h.hover_at(at);
    h.run();
    click(&mut h, Role::Button, "Comment on line 43");
    let field = h
        .query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
        .expect("the comment field");
    field.type_text("keep me");
    h.run();
    h.key_press(Key::Escape);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
            .is_none(),
        "the field closed"
    );
    let session = h.state().state.session.id.clone();
    let drafts = &h.state().model.review.of(&session).expect("a draft").drafts;
    assert_eq!(drafts.len(), 1);
    assert_eq!((drafts[0].line, drafts[0].text.as_str()), (43, "keep me"));
    // An empty field: Esc closes it and keeps nothing.
    let at = row_at(&h, "src/lexer.rs", 3);
    h.hover_at(at);
    h.run();
    click(&mut h, Role::Button, "Comment on line 43");
    assert!(
        h.query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
            .is_some()
    );
    h.key_press(Key::Escape);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::MultilineTextInput, names::COMMENT)
            .is_none()
    );
    assert_eq!(h.state().model.review.of(&session).unwrap().drafts.len(), 1);
}

// ---------------------------------------------------------------------------------------
// Rewind

fn preview() -> Event {
    Event::RewindPreview {
        notes: Vec::new(),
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
            "Rewound · restored 2 files. What they held is kept with this session."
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
            notes: Vec::new(),
            to: ItemId(9),
            files: vec![lexer()],
        },
    );
    // A preview for another message is not this one's.
    assert!(!has_label(&h, "No files change.") && !row_says(&h, "restored"));
    apply(
        &mut h,
        Event::RewindPreview {
            notes: Vec::new(),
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
    assert!(
        !label_containing(&h, "epoch"),
        "no epoch before a compaction"
    );
    for label in [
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
    // The rest are in the `more` menu; "Clear…" asks first there too.
    let more = low_app::ui::inspector::context::MORE;
    click(&mut h, Role::Button, more);
    click(&mut h, Role::MenuItem, "Clear\u{2026}");
    assert!(label_containing(&h, "Start fresh in this session?"));
    click(&mut h, Role::Button, "Clear");
    click(&mut h, Role::Button, more);
    click(&mut h, Role::MenuItem, "Reload memory files");
    click(&mut h, Role::Button, more);
    click(&mut h, Role::MenuItem, "Full report");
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

fn plan_snapshot() -> Snapshot {
    let mut snap = snapshot(Vec::new());
    let todo = |id: u32, text: &str, status| Todo {
        id,
        text: text.into(),
        status,
    };
    snap.todos = vec![
        todo(1, "Read the lexer", TodoStatus::Done),
        todo(2, "Fix peek", TodoStatus::Done),
        todo(3, "Update the test", TodoStatus::InProgress),
        todo(4, "Run the tests", TodoStatus::Pending),
        todo(5, "Write the changelog", TodoStatus::Pending),
    ];
    snap
}

/// The to-do rows of the Plan tab: buttons in its list, with their values.
fn plan_rows(h: &Harness<'_, Fx>) -> Vec<(String, Option<String>)> {
    let list = h
        .query_by_role_and_label(Role::List, names::PLAN)
        .expect("the plan's list");
    list.children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .filter(|n| n.accesskit_node().label().as_deref() != Some(names::STEP_ACTIONS))
        .map(|n| (n.accesskit_node().label().unwrap_or_default(), n.value()))
        .collect()
}

fn edits(h: &Harness<'_, Fx>) -> Vec<Vec<(u32, String, TodoStatus)>> {
    ops(h)
        .into_iter()
        .filter_map(|op| match op {
            Op::EditTodos { todos } => Some(
                todos
                    .into_iter()
                    .map(|t| (t.id, t.text, t.status))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

#[test]
fn the_plan_tab_follows_todos() {
    let mut snap = plan_snapshot();
    snap.mode = PermissionMode::Plan;
    let mut h = harness_of(snap, InspectorTab::Plan);
    h.run();
    assert!(has_label(&h, "2 done"));
    let progress = h
        .query_by_role_and_label(Role::ProgressIndicator, names::PLAN)
        .unwrap();
    assert_eq!(progress.accesskit_node().numeric_value(), Some(40.0));
    let items = plan_rows(&h);
    assert_eq!(
        items[2],
        ("Update the test".into(), Some("in progress".into()))
    );
    assert_eq!(items[0].1.as_deref(), Some("done"));
    assert_eq!(items[4].1.as_deref(), Some("pending"));
    // Only pending rows have the menu (and a drag handle).
    assert_eq!(
        h.query_all_by_role_and_label(Role::Button, names::STEP_ACTIONS)
            .count(),
        2
    );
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
    assert!(has_label(&empty, names::ADD_STEP));
}

/// Plan-frontier 7.4's "done when": an edited to-do sends `edit_todos` with the whole new
/// list, ids kept; the list shows it at once.
#[test]
fn an_edited_todo_sends_edit_todos() {
    let mut h = harness_of(plan_snapshot(), InspectorTab::Plan);
    h.run();
    // Edit, from the row's "Step actions" (pending rows only: the 4th is the first).
    h.query_all_by_role_and_label(Role::Button, names::STEP_ACTIONS)
        .next()
        .unwrap()
        .click();
    h.run();
    click(&mut h, Role::MenuItem, "Edit");
    let field = h
        .query_by_role_and_label(Role::TextInput, names::STEP)
        .expect("the step's field");
    assert!(field.is_focused());
    field.type_text(" with --release");
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let sent = edits(&h);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        sent[0][3],
        (
            4,
            "Run the tests with --release".to_string(),
            TodoStatus::Pending
        )
    );
    assert_eq!(sent[0].len(), 5);
    assert_eq!(
        plan_rows(&h)[3].0,
        "Run the tests with --release",
        "shown at once"
    );
    // Move down, Skip and Remove, from the menu.
    h.query_all_by_role_and_label(Role::Button, names::STEP_ACTIONS)
        .next()
        .unwrap()
        .click();
    h.run();
    click(&mut h, Role::MenuItem, "Move down");
    let moved = edits(&h).pop().unwrap();
    assert_eq!((moved[3].0, moved[4].0), (5, 4));
    h.query_all_by_role_and_label(Role::Button, names::STEP_ACTIONS)
        .nth(1)
        .unwrap()
        .click();
    h.run();
    click(&mut h, Role::MenuItem, "Skip");
    assert_eq!(edits(&h).pop().unwrap()[4].2, TodoStatus::Done);
    h.query_all_by_role_and_label(Role::Button, names::STEP_ACTIONS)
        .next()
        .unwrap()
        .click();
    h.run();
    click(&mut h, Role::MenuItem, "Remove");
    let left = edits(&h).pop().unwrap();
    assert_eq!(left.len(), 4);
    assert!(left.iter().all(|t| t.0 != 5), "the pending row went");
    // The engine's list comes back: it is the one shown.
    h.state_mut().state.todos = vec![Todo {
        id: 9,
        text: "From the engine".into(),
        status: TodoStatus::Pending,
    }];
    h.run();
    assert_eq!(plan_rows(&h)[0].0, "From the engine");
}

#[test]
fn a_step_is_added_and_the_foot_asks_low_to_revise() {
    let mut h = harness_of(plan_snapshot(), InspectorTab::Plan);
    h.run();
    click(&mut h, Role::Button, names::ADD_STEP);
    let field = h
        .query_by_role_and_label(Role::TextInput, names::STEP)
        .unwrap();
    field.type_text("Update the changelog");
    h.run();
    h.key_press(Key::Enter);
    h.run();
    let added = edits(&h).pop().unwrap();
    assert_eq!(
        added.last(),
        Some(&(0, "Update the changelog".to_string(), TodoStatus::Pending))
    );
    assert!(
        h.query_by_role_and_label(Role::TextInput, names::STEP)
            .is_some(),
        "the field stays open for the next step"
    );
    click(&mut h, Role::Button, names::REVISE_PLAN);
    assert!(
        h.state()
            .out
            .contains(&InspectorAction::Mention("Please revise the plan: ".into()))
    );
}

#[test]
fn a_row_that_ran_scrolls_the_transcript_to_its_step() {
    let mut h = harness_of(plan_snapshot(), InspectorTab::Plan);
    // The `todo` call put "Update the test" in progress, then a read ran.
    for ev in [
        Event::ToolStarted {
            call: "t1".into(),
            name: "todo".into(),
            title: "todo (5 items)".into(),
            label: None,
        },
        Event::ToolOutput {
            call: "t1".into(),
            chunk: "Task list updated (2/5 done):\n[x] Read the lexer\n[x] Fix peek\n[~] Update the test\n[ ] Run the tests\n[ ] Write the changelog".into(),
        },
        Event::ToolFinished {
            call: "t1".into(),
            summary: low_types::ToolSummary {
                ok: true,
                title: "todo (5 items)".into(),
                ..Default::default()
            },
        },
        Event::ToolStarted {
            call: "c1".into(),
            name: "read".into(),
            title: "read tests/parser.rs".into(),
            label: None,
        },
        Event::ToolFinished {
            call: "c1".into(),
            summary: low_types::ToolSummary {
                ok: true,
                title: "read tests/parser.rs".into(),
                elapsed_ms: 2500,
                ..Default::default()
            },
        },
    ] {
        h.state_mut().state.apply(&ev);
    }
    h.run();
    let rows = plan_rows(&h);
    assert_eq!(rows[2].1.as_deref(), Some("in progress, 0:02, 1 action"));
    click(&mut h, Role::Button, "Update the test");
    assert!(h.state().out.contains(&InspectorAction::Reveal(1)));
    // The live step shows its last rows; each goes to its place in the transcript.
    click(&mut h, Role::Button, "read tests/parser.rs");
    assert!(h.state().out.contains(&InspectorAction::Reveal(1)));
}

/// A done step opens what it did: its calls as rows, each a way to the transcript.
#[test]
fn a_done_step_lists_its_steps() {
    let mut h = harness_of(plan_snapshot(), InspectorTab::Plan);
    let todo = |call: &str, list: &str| {
        [
            Event::ToolStarted {
                call: call.into(),
                name: "todo".into(),
                title: "todo (5 items)".into(),
                label: None,
            },
            Event::ToolOutput {
                call: call.into(),
                chunk: list.into(),
            },
            Event::ToolFinished {
                call: call.into(),
                summary: low_types::ToolSummary {
                    ok: true,
                    title: "todo (5 items)".into(),
                    ..Default::default()
                },
            },
        ]
    };
    let mut events = todo("t1", "[x] Read the lexer\n[x] Fix peek\n[~] Update the test\n[ ] Run the tests\n[ ] Write the changelog").to_vec();
    for (call, title) in [
        ("c1", "read tests/parser.rs"),
        ("c2", "edit tests/parser.rs"),
    ] {
        events.push(Event::ToolStarted {
            call: call.into(),
            name: title.split(' ').next().unwrap().into(),
            title: title.into(),
            label: None,
        });
        events.push(Event::ToolFinished {
            call: call.into(),
            summary: low_types::ToolSummary {
                ok: true,
                title: title.into(),
                elapsed_ms: 1200,
                ..Default::default()
            },
        });
    }
    events.extend(todo("t2", "[x] Read the lexer\n[x] Fix peek\n[x] Update the test\n[~] Run the tests\n[ ] Write the changelog"));
    for ev in &events {
        h.state_mut().state.apply(ev);
    }
    h.state_mut().state.todos[2].status = TodoStatus::Done;
    h.state_mut().state.todos[3].status = TodoStatus::InProgress;
    h.run();
    assert!(
        h.query_by_label("edit tests/parser.rs").is_none(),
        "folded at rest: its summary line"
    );
    click(&mut h, Role::Button, "Update the test");
    assert!(h.query_by_label("read tests/parser.rs").is_some());
    click(&mut h, Role::Button, "edit tests/parser.rs");
    assert!(h.state().out.contains(&InspectorAction::Reveal(2)));
    // A pending row moves with Alt+Down: the new list goes out.
    let row = h.get_by_role_and_label(Role::Button, "Write the changelog");
    row.focus();
    h.run();
    h.key_press_modifiers(egui::Modifiers::ALT, Key::ArrowUp);
    h.run();
    let moved = edits(&h).pop().expect("an edit");
    assert_eq!(moved[3].1, "Write the changelog");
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
        "Input 413 tok/s · Output 47 tok/s",
    ] {
        assert!(has_label(&h, label), "{label}");
    }
    // The 2 x 2 tiles (D2-09), each a group read as "{value}, {note}".
    for (label, value) in [
        ("Turns", "1"),
        ("Requests", "1"),
        ("Input", "4.7K, 0 cached"),
        ("Output", "998"),
    ] {
        let tile = h
            .query_by_role_and_label(Role::Group, label)
            .unwrap_or_else(|| panic!("{label}"));
        assert_eq!(tile.value().as_deref(), Some(value), "{label}");
    }
    for (label, value) in [
        ("Time reading", "11.4 s"),
        ("Time writing", "21.4 s"),
        ("Started", "2026-11-27 09:15"),
        ("Folder", "/work/parsekit"),
    ] {
        assert_eq!(value_of(&h, label).as_deref(), Some(value), "{label}");
    }
    // No server is known and the overview has none running: the state is "—".
    assert!(has_label(&h, "—"));
    assert!(!has_label(&h, "Stopped"));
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
        if tab == InspectorTab::Review {
            // Idle once the diffs it asked for have come.
            apply(&mut h, lexer_diff());
            apply(&mut h, diff_of("tests/lexer_peek.rs"));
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
            model: AppModel::new(true),
            effects: Vec::new(),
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

/// Changes that arrive while the Review list is scrolled away wait behind a pill at the
/// panel's bottom (plan-design-pass D2-18); "Show" goes back to the top.
#[test]
fn changes_arriving_while_scrolled_away_wait_behind_a_pill() {
    use low_app::ui::inspector::changes::{changed_since, pill_words};
    let base = vec![("a.rs".to_string(), 1)];
    assert_eq!(changed_since(&base, &base), 0);
    assert_eq!(
        changed_since(&base, &[("a.rs".into(), 2), ("b.rs".into(), 1)]),
        2
    );
    assert_eq!(pill_words(1), "1 file changed · Show");
    assert_eq!(pill_words(3), "3 files changed · Show");

    let mut h = harness_sized(
        snapshot(vec![lexer(), peek()]),
        InspectorTab::Review,
        0.25,
        vec2(400.0, 260.0),
    );
    h.run();
    apply(&mut h, lexer_diff());
    apply(&mut h, diff_of("tests/lexer_peek.rs"));
    assert!(h.query_by_label("1 file changed · Show").is_none());
    // Scroll away from the top.
    h.hover_at(egui::pos2(200.0, 180.0));
    for _ in 0..6 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -120.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        });
        h.step();
    }
    h.run();
    h.state_mut()
        .state
        .changes
        .push(file("README.md", false, 2, 0));
    h.run();
    let pill = h.get_by_label("1 file changed · Show");
    pill.click();
    h.run();
    assert!(h.query_by_label("1 file changed · Show").is_none());
}

/// The Context tab lists the files in context with their tokens and the fact under them;
/// a row goes to its message, and earlier epochs' files are folded away (plan 7.12).
#[test]
fn the_context_tab_lists_the_files_in_context() {
    use low_app::ui::inspector::context::{ContextFile, ContextFiles};
    let files = ContextFiles {
        now: vec![
            ContextFile {
                cell: 0,
                file: 0,
                name: "report.pdf".into(),
                kind: low_types::FileKind::Pdf,
                facts: "PDF · 12 pages · as text".into(),
                tokens: 9_100,
            },
            ContextFile {
                cell: 0,
                file: 1,
                name: "screenshot.png".into(),
                kind: low_types::FileKind::Image,
                facts: "1456 × 819".into(),
                tokens: 1_600,
            },
        ],
        note: Some(
            "Sent again with every request: 2.1 MB. Cached input makes repeats cheap.".into(),
        ),
        earlier: vec![ContextFile {
            cell: 0,
            file: 2,
            name: "old.md".into(),
            kind: low_types::FileKind::Text,
            facts: "Markdown · 3 lines".into(),
            tokens: 40,
        }],
    };
    let fx = Fx {
        state: AppState::new(&snapshot(Vec::new()), false),
        tab: InspectorTab::Context,
        ui: InspectorUi::default(),
        out: Vec::new(),
        model: AppModel::new(true),
        effects: Vec::new(),
    };
    let mut h = Harness::builder()
        .with_size(egui::vec2(380.0, 900.0))
        .with_context_setup(|ctx| theme::apply(ctx, Look::new(&low_view::theme::low_dark())))
        .build_ui_state(
            move |ui, f: &mut Fx| {
                let mut input = InspectorInput::new(&f.state, f.tab);
                input.files = Some(&files);
                let mut out = Vec::new();
                inspector(ui, &input, &mut f.ui, &mut out);
                f.out.extend(out);
            },
            fx,
        );
    h.run();
    assert!(
        h.query_by_role_and_label(Role::List, "Files in context")
            .is_some()
    );
    let row = h.get_by_role_and_label(Role::Button, "report.pdf");
    assert_eq!(
        row.accesskit_node().value().as_deref(),
        Some("PDF, 12 pages, as text, 9.1K tokens")
    );
    assert!(
        h.query_by_label_contains("Cached input makes repeats cheap")
            .is_some()
    );
    assert!(
        h.query_by_label("old.md").is_none(),
        "earlier files are folded"
    );
    h.get_by_role_and_label(Role::Button, "report.pdf").click();
    h.run();
    assert!(
        h.state()
            .out
            .iter()
            .any(|a| matches!(a, InspectorAction::Reveal(0)))
    );
}

// ---------------------------------------------------------------------------------------
// The Agents tab (plan-parallel-agents 4.3, 6.7)

/// The agents screen's session (a batch of four in turn 6, one waiting for approval, and
/// two finished sub-agents in turn 4) with the inspector on Agents.
fn agents_harness() -> Harness<'static, Fx> {
    let mut h = harness_state(
        low_view::fixtures::agents_session(),
        InspectorTab::Agents,
        1.0 / 4.0,
        vec2(400.0, 900.0),
    );
    h.run();
    h
}

fn selected(h: &Harness<'_, Fx>) -> Option<String> {
    h.state().ui.agents.selected().map(str::to_string)
}

fn tree_rows(h: &Harness<'_, Fx>) -> Vec<String> {
    h.query_all_by_role(Role::TreeItem)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect()
}

fn press(h: &mut Harness<'_, Fx>, key: Key) {
    h.key_press(key);
    h.run();
}

/// The tab is there in a session that has had a sub-agent, with the live dot said as
/// "live"; in one without, the window's Agents shows Review until the user asks, and then
/// the empty state.
#[test]
fn the_agents_tab_comes_with_sub_agents_or_when_asked() {
    let mut h = harness_of(snapshot(vec![lexer()]), InspectorTab::Agents);
    h.run();
    assert!(h.query_by_role_and_label(Role::Tab, "Agents").is_none());
    assert!(
        h.query_by_role_and_label(Role::TabPanel, "Review")
            .is_some()
    );
    h.state_mut().ui.agents.ask();
    h.run();
    assert!(h.query_by_role_and_label(Role::Tab, "Agents").is_some());
    assert!(
        h.query_by_role_and_label(Role::TabPanel, "Agents")
            .is_some()
    );
    assert!(has_label(&h, "No sub-agents yet"));

    let h = agents_harness();
    let tab = h.get_by_role_and_label(Role::Tab, "Agents");
    assert_eq!(tab.value().as_deref(), Some("live"));
    assert_eq!(
        h.query_all_by_role(Role::Tab).count(),
        5,
        "Review, Plan, Context, Model, Agents"
    );
    assert!(has_label(&h, "Fix flaky parser test"));
}

/// One Tab stop: the arrows move and open, Home and End jump, Enter opens and closes, all
/// without the pointer (4.12).
#[test]
fn the_agents_tree_works_with_the_keyboard_alone() {
    let mut h = agents_harness();
    h.get_by_role_and_label(Role::Tree, "Sub-agents").focus();
    h.run();
    press(&mut h, Key::ArrowDown);
    assert_eq!(selected(&h).as_deref(), Some("turn/6"));
    press(&mut h, Key::ArrowDown);
    press(&mut h, Key::ArrowDown);
    assert_eq!(selected(&h).as_deref(), Some("agent/toolu_02"));
    assert!(!tree_rows(&h).contains(&"glob tests/**/*.rs".to_string()));
    // Right opens it, then goes to its first step; Left goes back up, then closes it.
    press(&mut h, Key::ArrowRight);
    assert!(tree_rows(&h).contains(&"glob tests/**/*.rs".to_string()));
    press(&mut h, Key::ArrowRight);
    assert!(selected(&h).unwrap().starts_with("step/toolu_02/"));
    press(&mut h, Key::ArrowLeft);
    assert_eq!(selected(&h).as_deref(), Some("agent/toolu_02"));
    press(&mut h, Key::ArrowLeft);
    assert!(!tree_rows(&h).contains(&"glob tests/**/*.rs".to_string()));
    // End: the closed turn 4; Enter opens it.
    press(&mut h, Key::End);
    assert_eq!(selected(&h).as_deref(), Some("turn/4"));
    let before = tree_rows(&h).len();
    press(&mut h, Key::Enter);
    assert_eq!(tree_rows(&h).len(), before + 2, "turn 4's two sub-agents");
    press(&mut h, Key::Home);
    assert_eq!(selected(&h).as_deref(), Some("turn/6"));
    // Left on an open turn closes it.
    press(&mut h, Key::ArrowLeft);
    assert!(
        !tree_rows(&h)
            .iter()
            .any(|r| r.contains("Find where tokens"))
    );
    // The selected row says so, and whether it is open.
    let turn = h.get_by_role_and_label(Role::TreeItem, "Turn 6");
    assert_eq!(turn.accesskit_node().is_selected(), Some(true));
    assert_eq!(turn.accesskit_node().data().is_expanded(), Some(false));
}

/// S, C and L act on the selected sub-agent, as the foot's buttons do; "Review in chat"
/// puts its request on the card.
#[test]
fn the_agents_keys_and_buttons_act_on_the_selected_sub_agent() {
    let mut h = agents_harness();
    let key = format!("agent/{}", low_view::fixtures::AGENTS_WAITING);
    {
        let f = h.state_mut();
        f.ui.agents.select(&f.state.agents, &key);
    }
    h.run();
    h.get_by_role_and_label(Role::Tree, "Sub-agents").focus();
    h.run();
    press(&mut h, Key::S);
    press(&mut h, Key::C);
    press(&mut h, Key::L);
    let stop = Op::StopAgent {
        call: low_view::fixtures::AGENTS_WAITING.into(),
    };
    assert_eq!(ops(&h), vec![stop.clone()]);
    let out = h.state().out.clone();
    assert!(
        out.iter()
            .any(|a| matches!(a, InspectorAction::ShowInChat(_)))
    );
    assert!(
        out.iter()
            .any(|a| matches!(a, InspectorAction::OpenLog(l) if l.ends_with(".jsonl")))
    );
    h.state_mut().out.clear();

    click(&mut h, Role::Button, "Stop this sub-agent");
    assert_eq!(ops(&h), vec![stop]);
    click(&mut h, Role::Button, "Show in chat");
    click(&mut h, Role::Button, "Review in chat");
    let out = h.state().out.clone();
    assert!(
        out.iter()
            .any(|a| matches!(a, InspectorAction::ShowInChat(_)))
    );
    assert!(out.iter().any(|a| matches!(
        a,
        InspectorAction::ShowRequest { request, .. }
            if *request == low_types::RequestId(low_view::fixtures::AGENTS_REQUEST)
    )));
    // The detail is a group named by the row, with the facts so far.
    assert!(
        h.query_by_role_and_label(Role::Group, "Sub-agent: Check the lexer tests")
            .is_some()
    );
    assert!(has_label(&h, "So far"));
}

/// A finished sub-agent's steps are not in memory: opening it asks for them once, a
/// skeleton holds their place, and they show once read; a log that is gone says so.
#[test]
fn a_finished_sub_agent_s_steps_are_read_from_its_log() {
    let mut h = agents_harness();
    let earlier: Vec<(String, Option<String>)> = h
        .state()
        .state
        .agents
        .of_turn(4)
        .map(|e| (e.node.call.clone(), e.node.log.clone()))
        .collect();
    assert_eq!(earlier.len(), 2);
    let (call, log) = earlier[0].clone();
    {
        let f = h.state_mut();
        f.ui.agents
            .select(&f.state.agents, &format!("agent/{call}"));
    }
    h.run();
    h.run();
    let asked: Vec<_> = h
        .state()
        .out
        .iter()
        .filter_map(|a| match a {
            InspectorAction::ReadAgent { call, log } => Some((call.clone(), log.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(asked, vec![(call.clone(), log)], "asked once");
    // The shell read it (as `Shell::read_agent` does) and gave it to the tree.
    let step = |id: &str, title: &str| low_types::AgentStep {
        id: id.into(),
        title: title.into(),
        label: None,
        state: low_types::AgentStepState::Done,
        detail: Some("23 matches".into()),
        at_ms: 1,
        elapsed_ms: Some(100),
    };
    h.state_mut().state.agents.loaded(
        &call,
        Some(low_types::AgentTrace {
            steps: vec![
                step("a", "grep Token:: src"),
                step("b", "read src/lexer.rs"),
            ],
            earlier: 0,
        }),
    );
    h.run();
    let rows = tree_rows(&h);
    assert!(rows.contains(&"grep Token:: src".to_string()), "{rows:?}");
    // The other one's log is gone.
    let (other, _) = earlier[1].clone();
    h.state_mut().state.agents.loaded(&other, None);
    {
        let f = h.state_mut();
        f.ui.agents
            .select(&f.state.agents, &format!("agent/{other}"));
    }
    h.run();
    assert!(has_label(&h, low_view::words::AGENT_LOG_GONE));
    assert!(
        h.query_by_role_and_label(Role::Button, "Open log")
            .is_none()
    );
}

/// Only what runs moves in the tab (4.11): the running sub-agents' marks turn, through the
/// scheduler at the ambient rate, never a frame at once; with reduced motion the tab asks
/// for no frame at all.
#[test]
fn the_agents_tab_turns_only_what_runs() {
    let mut h = agents_harness();
    let key = format!("agent/{}", low_view::fixtures::AGENTS_WAITING);
    {
        let f = h.state_mut();
        f.ui.agents.select(&f.state.agents, &key);
    }
    h.run();
    let frames = h.run();
    assert!(frames <= 2, "settled after {frames} frames");
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(33) && delay <= Duration::from_millis(50),
        "{delay:?}"
    );
    theme::apply(
        &h.ctx,
        Look::new(&low_view::theme::low_dark()).with_reduce_motion(true),
    );
    h.run();
    h.run();
    assert_eq!(root_repaint_delay(&h), Duration::MAX);
}
