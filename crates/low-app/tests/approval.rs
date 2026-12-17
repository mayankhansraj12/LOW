//! The approval, plan and question cards and the diff view (ui-spec.md 5.21, 5.23), driven
//! headless through their accessibility tree: the E4 checks of 12.4. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::OpSink;
use low_app::ui::a11y;
use low_app::ui::session::approval::{self, CardAction, CardProps};
use low_app::ui::session::composer::{self, ComposerProps, DockAction};
use low_app::ui::theme::{self, Look};
use low_app::ui::widgets::diff::{self, DiffView, Shown};
use low_types::{
    ApprovalRequest, AskRequest, ContextMeter, Decision, Event, ModelRef, Op, Pending,
    PermissionMode, PreviewKind, RequestId, SessionId, SessionInfo, SessionStats, Snapshot,
    ToolCall, ToolKind,
};
use low_view::AppState;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

impl Recorder {
    fn take(&self) -> Vec<Op> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

fn snapshot() -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("approval-test".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-11-27T10:00:00Z".into(),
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
        model: ModelRef::new("local", "bonsai-2.5-27b"),
        reasoning: None,
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy: true,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

const DIFF: &str = "--- a/tests/parser.rs
+++ b/tests/parser.rs
@@ -118,4 +118,4 @@ fn tokens_after_comment() {
     let toks = lex(\"a // note\\nb\");
     assert_eq!(
-        kinds(&toks), vec![Ident, Comment, Ident, Newline]
+        kinds(&toks), vec![Ident, Comment, Newline, Ident]
";

fn edit(id: u64, rule: Option<&str>) -> ApprovalRequest {
    ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: format!("call-{id}"),
            name: "edit".into(),
            input: serde_json::json!({"path": "tests/parser.rs"}),
        },
        kind: ToolKind::Edit,
        title: "edit tests/parser.rs".into(),
        label: None,
        preview: Some(DIFF.into()),
        preview_kind: PreviewKind::Diff,
        risk: vec!["Outside the project folder".into()],
        suggested_rule: rule.map(String::from),
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: None,
    }
}

fn command(id: u64) -> ApprovalRequest {
    ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: format!("call-{id}"),
            name: "bash".into(),
            input: serde_json::json!({"command": "cargo test parser"}),
        },
        kind: ToolKind::Execute,
        title: "bash cargo test parser".into(),
        label: None,
        preview: Some("cargo test parser".into()),
        preview_kind: PreviewKind::Command,
        risk: Vec::new(),
        suggested_rule: Some("bash(cargo test*)".into()),
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: None,
    }
}

fn plan(id: u64) -> ApprovalRequest {
    ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: format!("call-{id}"),
            name: "exit_plan".into(),
            input: serde_json::json!({}),
        },
        kind: ToolKind::Meta,
        title: "Plan ready: approve it?".into(),
        label: None,
        preview: Some("## The plan\n\n- Make `peek()` scan\n- Update the test".into()),
        preview_kind: PreviewKind::Text,
        risk: Vec::new(),
        suggested_rule: None,
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: None,
    }
}

/// A session with its card and dock, as the session screen draws them.
struct Session {
    state: AppState,
    draft: String,
    sink: Recorder,
    dock: Vec<DockAction>,
    cards: Vec<CardAction>,
    /// The sub-agents the card asked to show in the Agents tab.
    shown: Vec<String>,
    /// The files a link in a plan asked to open.
    opened: Vec<String>,
}

fn draw(ui: &mut egui::Ui, s: &mut Session) {
    let Session {
        state,
        draft,
        sink,
        dock,
        cards,
        shown,
        opened,
    } = s;
    egui::Panel::bottom("dock").show(ui, |ui| {
        let props = ComposerProps::new(state);
        composer::dock(ui, draft, &props, sink, dock);
    });
    egui::CentralPanel::default().show(ui, |ui| {
        let id = composer::text_id(&state.session.id.0);
        let props = CardProps::new(state, id, !draft.trim().is_empty());
        approval::approval_block(ui, &props, sink, cards);
    });
    // The session takes an answered question out of `pending`: no event does.
    let from_dock = dock.iter().filter_map(|a| match a {
        DockAction::Answered(id) => Some(*id),
        _ => None,
    });
    let mut answered: Vec<RequestId> = from_dock.collect();
    for a in cards.drain(..) {
        match a {
            CardAction::Answered(id) => answered.push(id),
            CardAction::Step { forward } => state.step_pending(forward),
            CardAction::ShowAgent(call) => shown.push(call),
            CardAction::OpenFile(path) => opened.push(path),
        }
    }
    for id in answered {
        state
            .pending
            .retain(|p| !matches!(p, Pending::Ask(q) if q.id == id));
    }
}

fn harness_with(width: f32) -> Harness<'static, Session> {
    let look = Look::new(&low_view::theme::low_dark());
    let s = Session {
        state: AppState::new(&snapshot(), false),
        draft: String::new(),
        sink: Recorder::default(),
        dock: Vec::new(),
        cards: Vec::new(),
        shown: Vec::new(),
        opened: Vec::new(),
    };
    Harness::builder()
        .with_size(vec2(width, 900.0))
        .with_max_steps(40)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(draw, s)
}

fn harness() -> Harness<'static, Session> {
    harness_with(1000.0)
}

/// A request arrives, as the engine sends it.
fn arrive(h: &mut Harness<'_, Session>, r: ApprovalRequest) {
    h.state_mut().state.apply(&Event::ToolStarted {
        call: r.call.id.clone(),
        name: r.call.name.clone(),
        title: r.title.clone(),
        label: None,
    });
    h.state_mut().state.apply(&Event::ApprovalRequested(r));
    h.run();
}

/// The engine answers a decision: the card goes.
fn decided(h: &mut Harness<'_, Session>, id: u64, allowed: bool) {
    h.state_mut().state.apply(&Event::ApprovalDecided {
        request: RequestId(id),
        call: format!("call-{id}"),
        allowed,
    });
    h.run();
}

fn approval(id: u64, decision: Decision) -> Op {
    Op::Approval {
        request: RequestId(id),
        decision,
    }
}

fn press(h: &mut Harness<'_, Session>, m: Modifiers, key: Key) {
    h.key_press_modifiers(m, key);
    h.run();
}

fn button<'a>(h: &'a Harness<'_, Session>, name: &'a str) -> egui_kittest::Node<'a> {
    h.get_by_role_and_label(Role::Button, name)
}

fn text<'a>(h: &'a Harness<'_, Session>) -> egui_kittest::Node<'a> {
    h.get_by_role_and_label(Role::MultilineTextInput, "Message")
}

#[test]
fn each_button_sends_the_exact_op() {
    let mut h = harness();
    h.run();
    // Allow once; the buttons are disabled until the engine answers, then the card goes.
    arrive(&mut h, edit(1, Some("edit(tests/*)")));
    assert!(
        h.query_by_role_and_label(Role::Group, "Approval needed: edit tests/parser.rs")
            .is_some()
    );
    button(&h, "Allow once").click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowOnce)]);
    assert!(button(&h, "Allow once").accesskit_node().is_disabled());
    assert!(button(&h, "Stop turn").accesskit_node().is_disabled());
    decided(&mut h, 1, true);
    assert!(h.query_by_label("Allow once").is_none(), "the card is gone");

    // The pattern, for this session and for this project.
    for (id, item, decision) in [
        (2, "This pattern: edit(tests/*)", Decision::AllowSession),
        (
            3,
            "This pattern, for this project · saved to .low/settings.toml",
            Decision::AllowProject,
        ),
    ] {
        arrive(&mut h, edit(id, Some("edit(tests/*)")));
        let always = button(&h, "Allow for this session");
        assert_eq!(always.value().as_deref(), Some("edit(tests/*)"), "the rule");
        always.click();
        h.run();
        h.get_by_role_and_label(Role::MenuItem, item).click();
        h.run();
        assert_eq!(h.state().sink.take(), [approval(id, decision)]);
        decided(&mut h, id, true);
    }

    // Without a rule: "Allow for this session", no menu.
    arrive(&mut h, edit(4, None));
    button(&h, "Allow for this session").click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(4, Decision::AllowSession)]);
    decided(&mut h, 4, true);

    // Deny… opens the form; Deny sends the note.
    arrive(&mut h, edit(5, None));
    button(&h, "Deny").click();
    h.run();
    let note = h.get_by_role_and_label(Role::TextInput, "What should LOW do instead?");
    assert!(note.is_focused(), "the form starts in its field");
    note.type_text("use the other parser");
    h.run();
    button(&h, "Deny").click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [approval(
            5,
            Decision::Deny {
                feedback: Some("use the other parser".into())
            }
        )]
    );
    decided(&mut h, 5, false);

    // Cancel closes the form and sends nothing; a Deny without a note sends none.
    arrive(&mut h, edit(6, None));
    button(&h, "Deny").click();
    h.run();
    button(&h, "Cancel").click();
    h.run();
    assert!(h.state().sink.take().is_empty());
    assert!(
        h.query_by_label("Allow once").is_some(),
        "the actions are back"
    );
    button(&h, "Deny").click();
    h.run();
    button(&h, "Deny").click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [approval(6, Decision::Deny { feedback: None })]
    );
    decided(&mut h, 6, false);

    // Stop turn.
    arrive(&mut h, command(7));
    button(&h, "Stop turn").click();
    h.run();
    assert_eq!(h.state().sink.take(), [Op::Interrupt]);
}

#[test]
fn each_key_sends_the_exact_op() {
    let mut h = harness();
    h.run();
    // Anywhere in the window: Mod+Enter, Mod+Shift+Enter, Mod+Shift+Backspace.
    arrive(&mut h, edit(1, Some("edit(tests/*)")));
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowOnce)]);
    decided(&mut h, 1, true);
    arrive(&mut h, edit(2, Some("edit(tests/*)")));
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(2, Decision::AllowSession)]);
    decided(&mut h, 2, true);
    arrive(&mut h, edit(3, None));
    press(
        &mut h,
        Modifiers::COMMAND | Modifiers::SHIFT,
        Key::Backspace,
    );
    let note = h.get_by_role_and_label(Role::TextInput, "What should LOW do instead?");
    assert!(note.is_focused());
    assert!(h.state().sink.take().is_empty(), "it only opens the form");
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(
        h.state().sink.take(),
        [approval(3, Decision::Deny { feedback: None })],
        "Enter runs the form's default, Deny"
    );
    decided(&mut h, 3, false);

    // With focus on the card (it takes it when the composer is empty): Y, A, N, N, Esc.
    for (id, keys, decision) in [
        (4, vec![Key::Y], Some(Decision::AllowOnce)),
        (5, vec![Key::A], Some(Decision::AllowSession)),
        (
            6,
            vec![Key::N, Key::N],
            Some(Decision::Deny { feedback: None }),
        ),
        (7, vec![Key::Escape], None),
    ] {
        arrive(&mut h, edit(id, None));
        let card = h.get_by_role_and_label(Role::Group, "Approval needed: edit tests/parser.rs");
        assert!(card.is_focused(), "{id}: focus moved to the card");
        for k in keys {
            press(&mut h, Modifiers::NONE, k);
        }
        let want = match decision {
            Some(d) => approval(id, d),
            None => Op::Interrupt,
        };
        assert_eq!(h.state().sink.take(), [want], "{id}");
        decided(&mut h, id, true);
    }

    // Esc with an empty composer, focus anywhere but another field: stop the turn.
    arrive(&mut h, command(8));
    h.get_by_role_and_label(Role::Group, "Approval needed: bash cargo test parser")
        .focus();
    h.run();
    h.ctx.memory_mut(|m| {
        if let Some(f) = m.focused() {
            m.surrender_focus(f);
        }
    });
    h.run();
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().sink.take(), [Op::Interrupt]);
}

#[test]
fn the_keys_do_nothing_while_the_composer_has_focus_and_text() {
    let mut h = harness();
    h.run();
    text(&h).focus();
    h.run();
    text(&h).type_text("wait, also");
    h.run();
    arrive(&mut h, edit(1, Some("edit(tests/*)")));
    assert!(text(&h).is_focused(), "typing: the focus stays put");
    for (m, k) in [
        (Modifiers::COMMAND, Key::Enter),
        (Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter),
        (Modifiers::NONE, Key::Escape),
    ] {
        press(&mut h, m, k);
    }
    assert_eq!(h.state().draft, "wait, also", "the text is kept");
    // Mod+Shift+Backspace is the text field's own key then.
    press(
        &mut h,
        Modifiers::COMMAND | Modifiers::SHIFT,
        Key::Backspace,
    );
    assert!(h.state().sink.take().is_empty(), "no approval, no stop");
    assert!(
        h.query_by_label("Allow once").is_some(),
        "no deny form either"
    );
    // An empty composer with the focus: the keys work again.
    h.state_mut().draft.clear();
    h.run();
    assert!(text(&h).is_focused());
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowOnce)]);
}

#[test]
fn the_card_asks_shows_the_risk_and_the_preview_and_is_announced() {
    let mut h = harness();
    h.run();
    arrive(&mut h, edit(1, Some("edit(tests/*)")));
    h.state_mut().state.apply(&Event::AskRequested(AskRequest {
        id: RequestId(2),
        question: "Later".into(),
        options: Vec::new(),
    }));
    h.run();
    assert!(h.query_by_value("Allow edit to tests/parser.rs?").is_some());
    assert!(h.query_by_value("Outside the project folder").is_some());
    let view = h.get_by_role_and_label(Role::MultilineTextInput, "Diff of tests/parser.rs");
    let value = view.value().unwrap_or_default();
    assert!(value.contains("removed:         kinds(&toks), vec![Ident, Comment, Ident, Newline]"));
    assert!(value.contains("added:         kinds(&toks), vec![Ident, Comment, Newline, Ident]"));
    assert_eq!(
        a11y::last_announcement(&h.ctx).map(|a| a.0).as_deref(),
        Some("Approval needed: edit tests/parser.rs")
    );
    // A command: the question, and the command after a `$`.
    decided(&mut h, 1, true);
    h.state_mut().state.pending.clear();
    arrive(&mut h, command(3));
    assert!(h.query_by_value("Allow this command?").is_some());
    assert!(h.query_by_value("$ cargo test parser").is_some());
    assert_eq!(
        button(&h, "Allow for this session").value().as_deref(),
        Some("bash(cargo test*)")
    );
    // A command the model labelled asks in its words; the command stays under it.
    decided(&mut h, 3, true);
    h.state_mut().state.pending.clear();
    let mut labelled = command(4);
    labelled.label = Some("Run the parser tests.".into());
    arrive(&mut h, labelled);
    assert!(h.query_by_value("Run the parser tests?").is_some());
    assert!(h.query_by_value("Allow this command?").is_none());
    assert!(h.query_by_value("$ cargo test parser").is_some());
}

#[test]
fn narrower_than_520_stop_turn_moves_to_a_second_row() {
    for (width, below) in [(1000.0, false), (480.0, true)] {
        let mut h = harness_with(width);
        h.run();
        arrive(&mut h, command(1));
        let allow = button(&h, "Allow once").rect();
        let stop = button(&h, "Stop turn").rect();
        assert_eq!(stop.top() >= allow.bottom(), below, "{width}");
    }
}

#[test]
fn a_plan_card_approves_asks_or_keeps_planning() {
    let mut h = harness();
    h.run();
    arrive(&mut h, plan(1));
    assert!(
        h.query_by_role_and_label(Role::Group, "Plan ready")
            .is_some()
    );
    // Drawn by the markdown renderer: the list item's text is there.
    assert!(h.query_all_by_value("Make peek() scan").next().is_some());
    button(&h, "Approve and allow edits").click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowSession)]);
    decided(&mut h, 1, true);

    arrive(&mut h, plan(2));
    button(&h, "Approve, ask before each edit").click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(2, Decision::AllowOnce)]);
    decided(&mut h, 2, true);

    arrive(&mut h, plan(3));
    button(&h, "Keep planning").click();
    h.run();
    h.get_by_role_and_label(Role::TextInput, "What should change?")
        .type_text("test the lexer first");
    h.run();
    button(&h, "Keep planning").click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [approval(
            3,
            Decision::Deny {
                feedback: Some("test the lexer first".into())
            }
        )]
    );
    decided(&mut h, 3, false);

    // Its keys: Mod+Enter approves and allows edits, Mod+Shift+Enter asks before each.
    arrive(&mut h, plan(4));
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(4, Decision::AllowSession)]);
    decided(&mut h, 4, true);
    arrive(&mut h, plan(5));
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(5, Decision::AllowOnce)]);
}

#[test]
fn a_question_is_answered_by_its_option_or_its_digit() {
    let mut h = harness();
    h.run();
    let ask = |id| {
        Event::AskRequested(AskRequest {
            id: RequestId(id),
            question: "Which parser?".into(),
            options: vec!["The new one".into(), "The old one".into()],
        })
    };
    h.state_mut().state.apply(&ask(1));
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Group, "LOW asks: Which parser?")
            .is_some()
    );
    assert!(h.query_by_value("Or type an answer below.").is_some());
    let option = button(&h, "1: The new one");
    assert_eq!(option.rect().height(), 32.0);
    option.click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [Op::AskAnswer {
            request: RequestId(1),
            answer: "The new one".into()
        }]
    );
    assert!(
        h.state().state.pending.is_empty(),
        "answered: the card goes"
    );

    // The digit, with focus on the card.
    h.state_mut().state.apply(&ask(2));
    h.run();
    assert!(
        h.get_by_role_and_label(Role::Group, "LOW asks: Which parser?")
            .is_focused()
    );
    press(&mut h, Modifiers::NONE, Key::Num2);
    assert_eq!(
        h.state().sink.take(),
        [Op::AskAnswer {
            request: RequestId(2),
            answer: "The old one".into()
        }]
    );
}

/// A view of the fixture at a width, recording whether it drew one number column.
fn diff_harness(width: f32) -> Harness<'static, Option<bool>> {
    let look = Look::new(&low_view::theme::low_dark());
    Harness::builder()
        .with_size(vec2(width, 300.0))
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(
            |ui, one: &mut Option<bool>| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let out = DiffView::new(DIFF, "tests/parser.rs").show(ui);
                        *one = Some(out.one_column);
                    });
            },
            None,
        )
}

#[test]
fn diff_line_numbers_are_right_and_one_number_is_used_below_560() {
    let Shown::Lines { lines, .. } = diff::shown(DIFF, false) else {
        panic!("lines");
    };
    let two: Vec<[Option<u32>; 2]> = lines.iter().map(|l| diff::numbers(l, false)).collect();
    assert_eq!(
        two,
        [
            [None, None],
            [Some(118), Some(118)],
            [Some(119), Some(119)],
            [Some(120), None],
            [None, Some(120)],
        ]
    );
    let one: Vec<Option<u32>> = lines.iter().map(|l| diff::numbers(l, true)[0]).collect();
    assert_eq!(one, [None, Some(118), Some(119), Some(120), Some(120)]);
    for (width, want) in [(640.0, false), (580.0, false), (540.0, true), (360.0, true)] {
        let mut h = diff_harness(width);
        h.run();
        assert_eq!(*h.state(), Some(want), "{width}");
        let view = h.get_by_role_and_label(Role::MultilineTextInput, "Diff of tests/parser.rs");
        assert!(view.accesskit_node().is_read_only());
        // A hunk header 24 high and four lines of 18.
        assert_eq!(view.rect().height(), 24.0 + 4.0 * 18.0, "{width}");
    }
}

/// The scopes of plan-frontier 3.1.2: the button says the default scope in words, its
/// menu lists exactly the scopes offered, Mod+Shift+Enter takes the default, and a request
/// that offers only "once" has no second button but says why.
#[test]
fn an_approval_offers_exactly_its_scopes_in_words() {
    use low_types::ApprovalScope as S;
    let scoped = |id: u64, scopes: Vec<S>, why: Option<&str>| {
        let mut r = command(id);
        r.scopes = scopes;
        r.rules = vec!["bash(cargo test*)".into()];
        r.why = why.map(String::from);
        r
    };
    let mut h = harness();
    h.run();
    arrive(
        &mut h,
        scoped(1, vec![S::Once, S::Rule, S::Tool, S::Project], None),
    );
    let b = button(&h, "Allow for this session");
    assert_eq!(
        b.value().as_deref(),
        Some("Allow cargo test for this session"),
        "the default scope in words"
    );
    b.click();
    h.run();
    for item in [
        "This pattern: bash(cargo test*)",
        "Every bash command, this session",
        "This pattern, for this project · saved to .low/settings.toml",
    ] {
        assert!(
            h.query_by_role_and_label(Role::MenuItem, item).is_some(),
            "{item}"
        );
    }
    h.get_by_role_and_label(Role::MenuItem, "Every bash command, this session")
        .click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowTool)]);
    decided(&mut h, 1, true);

    // The key takes the default scope: the pattern.
    arrive(&mut h, scoped(2, vec![S::Once, S::Rule, S::Tool], None));
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
    assert_eq!(h.state().sink.take(), [approval(2, Decision::AllowSession)]);
    decided(&mut h, 2, true);

    // Without a rule: the whole tool, one scope, no menu.
    let mut r = scoped(3, vec![S::Once, S::Tool], None);
    r.rules.clear();
    r.suggested_rule = None;
    arrive(&mut h, r);
    let b = button(&h, "Allow for this session");
    assert_eq!(
        b.value().as_deref(),
        Some("Allow every bash command this session")
    );
    b.click();
    h.run();
    assert_eq!(h.state().sink.take(), [approval(3, Decision::AllowTool)]);
    decided(&mut h, 3, true);

    // Only once: no second button, and the line says why; the key does nothing.
    let why = "Asked every time: runs as administrator";
    arrive(&mut h, scoped(4, vec![S::Once], Some(why)));
    assert!(h.query_by_label("Allow for this session").is_none());
    assert!(h.query_by_label(why).is_some());
    press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
    assert!(h.state().sink.take().is_empty());
}

/// The card's actions flow (ui-spec.md 5.21, plan-design-pass 2.3): at a 430 wide column
/// every button is whole and inside the card, none overlaps another, the scope button
/// says its scope in words and is at least 160 wide, and Stop turn is at the right.
#[test]
fn approval_buttons_flow_at_430() {
    for width in [430.0, 560.0, 1000.0] {
        let mut h = harness_with(width);
        h.run();
        arrive(&mut h, edit(1, Some("edit(tests/*)")));
        let card = h
            .get_by_role_and_label(Role::Group, "Approval needed: edit tests/parser.rs")
            .rect();
        let rects: Vec<egui::Rect> = [
            button(&h, "Allow once").rect(),
            button(&h, "Allow for this session").rect(),
            button(&h, "Deny").rect(),
            button(&h, "Stop turn").rect(),
        ]
        .into();
        for (i, r) in rects.iter().enumerate() {
            assert!(
                card.left() <= r.left() && r.right() <= card.right(),
                "{width}: button {i} at {r:?} is inside the card {card:?}"
            );
            for o in &rects[i + 1..] {
                assert!(
                    !r.intersects(o.shrink(0.5)),
                    "{width}: {r:?} overlaps {o:?}"
                );
            }
        }
        assert!(rects[1].width() >= 160.0, "{width}: the scope button");
        // Stop turn sits at the right of its row.
        assert!(rects[3].right() >= card.right() - 13.0, "{width}");
        if width == 430.0 {
            assert!(
                rects[2].top() > rects[0].top(),
                "Deny… flows onto a second row"
            );
        }
        if width == 1000.0 {
            assert_eq!(rects[3].top(), rects[0].top(), "one row");
        }
    }
}

/// The scope button names the default scope in the shared words (ui-spec.md 5.21): an
/// edit's pattern is "Allow edits in tests/ for this session", a command's "Allow cargo
/// test for this session"; T takes the whole tool when offered.
#[test]
fn the_scope_button_says_the_shared_words() {
    use low_types::ApprovalScope as S;
    let mut h = harness();
    h.run();
    let mut r = edit(1, None);
    r.risk.clear();
    r.scopes = vec![S::Once, S::Rule, S::Tool];
    r.rules = vec!["edit(tests/*)".into()];
    arrive(&mut h, r);
    assert_eq!(
        button(&h, "Allow for this session").value().as_deref(),
        Some("Allow edits in tests/ for this session")
    );
    // T, with focus on the card: every edit, this session.
    assert!(
        h.get_by_role_and_label(Role::Group, "Approval needed: edit tests/parser.rs")
            .is_focused()
    );
    press(&mut h, Modifiers::NONE, Key::T);
    assert_eq!(h.state().sink.take(), [approval(1, Decision::AllowTool)]);
}

/// A session grant that is more than a pattern says what it covers (`low_view::format::
/// session_grant`): a pattern that may leave the sandbox, this exact command, a folder to
/// read; the line under the header says how long it can last.
#[test]
fn a_session_grant_says_what_it_covers() {
    use low_types::ApprovalScope as S;
    let why = "For this session at most: runs outside the sandbox";
    let mut h = harness();
    h.run();
    for (id, rule, words) in [
        (
            1,
            "bash-outside(npm install*)",
            "Allow npm install outside the sandbox for this session",
        ),
        (
            2,
            "bash-exact(git push --force)",
            "Allow this command for this session",
        ),
        (
            3,
            "read(/srv/data/**)",
            "Allow reading /srv/data for this session",
        ),
    ] {
        let mut r = command(id);
        r.scopes = vec![S::Once, S::Rule];
        r.rules = vec![rule.into()];
        r.suggested_rule = Some(rule.into());
        r.why = Some(why.into());
        arrive(&mut h, r);
        assert_eq!(
            button(&h, "Allow for this session").value().as_deref(),
            Some(words),
            "{rule}"
        );
        assert!(h.query_by_label(why).is_some(), "{rule}: the why line");
        press(&mut h, Modifiers::COMMAND | Modifiers::SHIFT, Key::Enter);
        assert_eq!(
            h.state().sink.take(),
            [approval(id, Decision::AllowSession)]
        );
        decided(&mut h, id, true);
    }
}

/// A `path:line` chip or a file link in a plan opens the file, as in the transcript.
#[test]
fn a_link_in_a_plan_opens_its_file() {
    let mut h = harness();
    h.run();
    let mut r = plan(1);
    r.preview = Some(
        "## The plan\n\n- Fix the scan in src/lexer.rs:40\n\n[the lexer's test](tests/lexer.rs)"
            .into(),
    );
    arrive(&mut h, r);
    h.get_by_role_and_label(Role::Link, "src/lexer.rs:40, reference")
        .click();
    h.run();
    assert_eq!(h.state().opened, ["src/lexer.rs"]);
    assert!(h.state().sink.take().is_empty(), "the plan still waits");
    // The link is in the text's label: a click on it.
    let at = h
        .query_all_by_role(Role::Label)
        .find(|n| {
            let a = n.accesskit_node();
            a.label()
                .or(a.value())
                .is_some_and(|l| l.contains("the lexer's test"))
        })
        .expect("the link's text")
        .rect()
        .center();
    h.hover_at(at);
    h.run();
    h.drag_at(at);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    h.run();
    assert_eq!(h.state().opened, ["src/lexer.rs", "tests/lexer.rs"]);
}

/// A sub-agent's approval, relayed: its `call` is the `task` call the sub-agent runs in.
fn relayed(id: u64, task_call: &str, agent: &str) -> ApprovalRequest {
    ApprovalRequest {
        call: ToolCall {
            id: task_call.into(),
            name: "bash".into(),
            input: serde_json::json!({"command": "cargo test"}),
        },
        agent: Some(agent.into()),
        ..command(id)
    }
}

/// The plan for parallel sub-agents, 4.7: requests queue with a count; the badge is a
/// button, "Next request", that shows the next one without answering this one; `]` and
/// `[` do the same with focus on the card; an answer goes to the request on the card; the
/// "From the sub-agent" line is a link to that sub-agent.
#[test]
fn next_request_steps_through_the_queue_and_the_answer_goes_to_the_card_shown() {
    let mut h = harness();
    h.run();
    for (id, call, task) in [(1, "t1", "Check the lexer"), (2, "t2", "Run the docs")] {
        h.state_mut().state.apply(&Event::ToolStarted {
            call: call.into(),
            name: "task".into(),
            title: format!("task {task}"),
            label: None,
        });
        h.state_mut()
            .state
            .apply(&Event::ApprovalRequested(relayed(id, call, task)));
    }
    h.run();
    assert!(
        h.query_by_value("From the sub-agent: Check the lexer")
            .is_some()
    );
    let next = button(&h, "Next request");
    assert_eq!(
        next.accesskit_node().value().as_deref(),
        Some("1 more waiting")
    );
    next.click();
    h.run();
    h.run();
    assert!(
        h.query_by_value("From the sub-agent: Run the docs")
            .is_some(),
        "the second request is on the card"
    );
    assert_eq!(h.state().state.pending.len(), 2, "nothing was answered");
    // The answer goes to the request on the card.
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(
        h.state().sink.take(),
        vec![approval(2, Decision::AllowOnce)]
    );
    h.state_mut().state.apply(&Event::ApprovalDecided {
        request: RequestId(2),
        call: "t2".into(),
        allowed: true,
    });
    h.run();
    h.run();
    assert!(
        h.query_by_value("From the sub-agent: Check the lexer")
            .is_some()
    );
    assert!(h.query_by_label("Next request").is_none(), "one waits now");

    // `]` and `[` with focus on the card, and the from-line's link.
    h.state_mut()
        .state
        .apply(&Event::ApprovalRequested(relayed(3, "t2", "Run the docs")));
    h.run();
    h.run();
    let card = h.get_by_role_and_label(Role::Group, "Approval needed: bash cargo test parser");
    card.focus();
    h.run();
    press(&mut h, Modifiers::NONE, Key::CloseBracket);
    h.run();
    assert!(
        h.query_by_value("From the sub-agent: Run the docs")
            .is_some()
    );
    press(&mut h, Modifiers::NONE, Key::OpenBracket);
    h.run();
    assert!(
        h.query_by_value("From the sub-agent: Check the lexer")
            .is_some()
    );
    h.get_by_role_and_label(Role::Link, "From the sub-agent: Check the lexer")
        .click();
    h.run();
    assert_eq!(h.state().shown, ["t1"]);
}
