//! The composer, the chat status line and the context meter (ui-spec.md 5.17, 5.18),
//! driven headless through their accessibility tree: the E4 checks of 12.4. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::{Role, Toggled};
use egui::{Key, Modifiers, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::OpSink;
use low_app::ui::session::approval::{self, CardAction, CardProps};
use low_app::ui::session::completion::{CommandItem, FileItem};
use low_app::ui::session::composer::{self, ComposerProps, DockAction};
use low_app::ui::session::pickers::{ModelAction, Place};
use low_app::ui::theme::{self, Look};
use low_types::{
    AskRequest, BlockKind, ContextMeter, Event, ModelRef, Op, PermissionMode, QueueId,
    QueuedMessage, ReadProgressInfo, ReasoningControl, ReasoningLevel, RequestId, SessionId,
    SessionInfo, SessionStats, Snapshot, StopReason, Todo, TodoStatus, TurnStats, Usage,
};
use low_view::AppState;
use low_view::format::Activity;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
    }
}

impl Recorder {
    fn ops(&self) -> Vec<Op> {
        self.0.lock().unwrap().clone()
    }

    fn take(&self) -> Vec<Op> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

fn snapshot(busy: bool) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("composer-test".into()),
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
        reasoning: Some(ReasoningLevel::Medium),
        reasoning_control: None,
        stats: SessionStats::default(),
        server: None,
        busy,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

/// One session's dock and card, as the session screen draws them.
struct Session {
    state: AppState,
    draft: String,
    sink: Recorder,
    dock: Vec<DockAction>,
    cards: Vec<CardAction>,
    files: Vec<FileItem>,
    auto_allowed: bool,
    disabled: Option<&'static str>,
    mod_enter: bool,
    /// The status line is told a local model loads.
    loading: bool,
    /// The model runs on the ChatGPT plan.
    plan: bool,
    /// The user's own commands.
    commands: Vec<CommandItem>,
}

impl Session {
    fn new(snap: Snapshot) -> Self {
        Self {
            state: AppState::new(&snap, false),
            draft: String::new(),
            sink: Recorder::default(),
            dock: Vec::new(),
            cards: Vec::new(),
            files: [
                FileItem::file("README.md"),
                FileItem::folder("src"),
                FileItem::file("src/lexer.rs"),
                FileItem::file("src/parser.rs"),
                FileItem::file("tests/parser.rs"),
            ]
            .into(),
            auto_allowed: false,
            disabled: None,
            mod_enter: false,
            loading: false,
            plan: false,
            commands: Vec::new(),
        }
    }

    fn submitted(&self) -> Vec<String> {
        self.dock
            .iter()
            .filter_map(|a| match a {
                DockAction::Submit(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }
}

fn draw(ui: &mut egui::Ui, s: &mut Session) {
    let Session {
        state,
        draft,
        sink,
        dock,
        cards,
        files,
        auto_allowed,
        disabled,
        mod_enter,
        loading,
        plan,
        commands,
    } = s;
    egui::Panel::bottom("dock").show(ui, |ui| {
        let mut props = ComposerProps::new(state);
        props.auto_allowed = *auto_allowed;
        props.disabled = *disabled;
        props.send_with_mod_enter = *mod_enter;
        props.place = Place::ThisComputer;
        props.files = Some(files);
        props.commands = commands;
        props.chat_height = 800.0;
        props.plan = *plan;
        if *loading {
            props.activity = Some(Activity::Loading {
                model: "bonsai-2.5-27b",
                needs: Some((8090, 10_854)),
            });
        }
        composer::dock(ui, draft, &props, sink, dock);
    });
    egui::CentralPanel::default().show(ui, |ui| {
        let id = composer::text_id(&state.session.id.0);
        let props = CardProps::new(state, id, !draft.trim().is_empty());
        approval::approval_block(ui, &props, sink, cards);
    });
}

fn harness_with(s: Session, width: f32) -> Harness<'static, Session> {
    let look = Look::new(&low_view::theme::low_dark());
    Harness::builder()
        .with_size(vec2(width, 760.0))
        .with_max_steps(40)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(draw, s)
}

fn harness(s: Session) -> Harness<'static, Session> {
    harness_with(s, 1000.0)
}

const MESSAGE: &str = "Message";

fn text<'a>(h: &'a Harness<'_, Session>) -> egui_kittest::Node<'a> {
    h.get_by_role_and_label(Role::MultilineTextInput, MESSAGE)
}

fn focus_text(h: &mut Harness<'_, Session>) {
    text(h).focus();
    h.run();
    assert!(text(h).is_focused());
}

fn type_in(h: &mut Harness<'_, Session>, s: &str) {
    text(h).type_text(s);
    h.run();
}

fn press(h: &mut Harness<'_, Session>, m: Modifiers, key: Key) {
    h.key_press_modifiers(m, key);
    h.run();
}

fn placeholder(h: &Harness<'_, Session>) -> Option<String> {
    text(h)
        .accesskit_node()
        .data()
        .placeholder()
        .map(str::to_string)
}

fn root_repaint_delay<S>(h: &Harness<'_, S>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// The status line as it reads: its name (the words, 8.3), then its value (the clock and
/// the rest).
fn status(h: &Harness<'_, Session>) -> String {
    let n = h.get_by_role(Role::Status);
    let n = n.accesskit_node();
    let name = n.label().unwrap_or_default();
    match n.value().filter(|v| !v.is_empty()) {
        Some(v) => format!("{name} · {v}"),
        None => name,
    }
}

fn status_name(h: &Harness<'_, Session>) -> String {
    h.get_by_role(Role::Status)
        .accesskit_node()
        .label()
        .unwrap_or_default()
}

fn item(origin: low_types::Origin, text: &str) -> low_types::TranscriptItem {
    low_types::TranscriptItem {
        id: low_types::ItemId(1),
        epoch: 0,
        turn: 1,
        origin,
        message: low_types::Message::user_text(text),
        tokens: low_types::TokenCount::default(),
        shown: Default::default(),
    }
}

/// The placeholder table of 5.17, one situation at a time.
#[test]
fn the_placeholder_follows_the_table_of_5_17() {
    let after_turn = || {
        let mut snap = snapshot(false);
        snap.stats.turns = 1;
        snap.items = vec![item(low_types::Origin::User, "fix the test")];
        snap
    };
    let question = || {
        let mut snap = after_turn();
        snap.busy = true;
        snap.pending = vec![low_types::Pending::Ask(AskRequest {
            id: RequestId(9),
            question: "Which parser?".into(),
            options: Vec::new(),
        })];
        snap
    };
    let plan = || {
        let mut snap = snapshot(false);
        snap.mode = PermissionMode::Plan;
        snap
    };
    let cases: Vec<(Snapshot, Option<&'static str>, &str)> = vec![
        (
            snapshot(false),
            None,
            "Ask LOW to explain, change or run something",
        ),
        (
            after_turn(),
            None,
            "Reply, or type / for commands and @ for files",
        ),
        (
            {
                let mut s = after_turn();
                s.busy = true;
                s
            },
            None,
            "Add a message: it is sent when this turn ends",
        ),
        (question(), None, "Type your answer"),
        (
            plan(),
            None,
            "Describe what to plan. Nothing is changed in this mode.",
        ),
        (
            snapshot(false),
            Some("Set up a model to start"),
            "Set up a model to start",
        ),
    ];
    for (snap, disabled, want) in cases {
        let mut s = Session::new(snap);
        s.disabled = disabled;
        let mut h = harness(s);
        h.run();
        assert_eq!(placeholder(&h).as_deref(), Some(want));
        if disabled.is_some() {
            assert!(
                text(&h).accesskit_node().is_disabled(),
                "{want}: the box is disabled"
            );
            assert!(h.get_by_label("Send").accesskit_node().is_disabled());
        }
    }
}

/// The button table of 5.17: Send disabled, Send, Stop alone, Stop then Send.
#[test]
fn the_buttons_follow_the_table_of_5_17() {
    // Idle: Send, disabled without text, enabled with it; no Stop.
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    assert!(h.get_by_label("Send").accesskit_node().is_disabled());
    assert!(h.query_by_label("Stop").is_none());
    focus_text(&mut h);
    type_in(&mut h, "fix it");
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());
    assert!(h.query_by_label("Stop").is_none());

    // A turn runs: Stop alone without text; Stop, then Send, with text.
    let mut h = harness(Session::new(snapshot(true)));
    h.run();
    assert!(h.query_by_label("Stop").is_some());
    assert!(h.query_by_label("Send").is_none(), "no Send without text");
    focus_text(&mut h);
    type_in(&mut h, "and then the docs");
    let stop = h.get_by_label("Stop").rect();
    let send = h.get_by_label("Send").rect();
    assert!(stop.right() <= send.left(), "Stop comes before Send");
    assert!(!h.get_by_label("Send").accesskit_node().is_disabled());
    h.get_by_label("Stop").click();
    h.run();
    assert_eq!(h.state().sink.ops(), [Op::Interrupt]);

    // A `# ` line is remembered: Send is "Remember" and the status line says so.
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "# run cargo fmt first");
    assert!(h.query_by_label("Remember").is_some());
    assert_eq!(status(&h), "Enter saves this line to LOW.md");
    // The buttons are `control` square.
    let r = h.get_by_label("Remember").rect();
    assert_eq!((r.width(), r.height()), (28.0, 28.0));
}

#[test]
fn enter_sends_and_shift_enter_alt_enter_and_ctrl_j_add_a_line() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "one");
    press(&mut h, Modifiers::SHIFT, Key::Enter);
    type_in(&mut h, "two");
    press(&mut h, Modifiers::ALT, Key::Enter);
    type_in(&mut h, "three");
    press(&mut h, Modifiers::CTRL, Key::J);
    type_in(&mut h, "four");
    assert_eq!(h.state().draft, "one\ntwo\nthree\nfour");
    assert!(h.state().submitted().is_empty());
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().submitted(), ["one\ntwo\nthree\nfour"]);
    assert_eq!(h.state().draft, "", "the box is empty again");
    assert!(
        text(&h).is_focused(),
        "sending leaves focus in the composer"
    );
    // Enter in an empty box sends nothing and adds no line.
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().submitted().len(), 1);
    assert_eq!(h.state().draft, "");
    // Send does what Enter does.
    type_in(&mut h, "five");
    h.get_by_label("Send").click();
    h.run();
    assert_eq!(h.state().submitted(), ["one\ntwo\nthree\nfour", "five"]);
    assert!(text(&h).is_focused());
}

#[test]
fn with_send_on_mod_enter_enter_adds_a_line() {
    let mut s = Session::new(snapshot(false));
    s.mod_enter = true;
    let mut h = harness(s);
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "a");
    press(&mut h, Modifiers::NONE, Key::Enter);
    type_in(&mut h, "b");
    assert_eq!(h.state().draft, "a\nb");
    assert!(h.state().submitted().is_empty());
    press(&mut h, Modifiers::COMMAND, Key::Enter);
    assert_eq!(h.state().submitted(), ["a\nb"]);
}

#[test]
fn up_in_an_empty_box_brings_back_messages_and_up_and_down_walk() {
    let mut snap = snapshot(false);
    snap.stats.turns = 1;
    snap.items = vec![item(low_types::Origin::User, "an older message")];
    let mut h = harness(Session::new(snap));
    h.run();
    focus_text(&mut h);
    for m in ["first", "second"] {
        type_in(&mut h, m);
        press(&mut h, Modifiers::NONE, Key::Enter);
    }
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().draft, "second");
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().draft, "first");
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(
        h.state().draft,
        "an older message",
        "the session's own messages too"
    );
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(
        h.state().draft,
        "an older message",
        "it stops at the oldest"
    );
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().draft, "first");
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(h.state().draft, "", "past the newest: the empty box again");
    // Up in a box with text is the caret's, not the history's.
    type_in(&mut h, "draft");
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    assert_eq!(h.state().draft, "draft");
}

#[test]
fn shift_tab_cycles_the_mode_and_tab_moves_the_focus_on() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    focus_text(&mut h);
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(
        h.state().sink.take(),
        [Op::SetMode {
            mode: PermissionMode::AcceptEdits
        }]
    );
    assert!(text(&h).is_focused(), "Shift+Tab stays in the composer");
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert!(!text(&h).is_focused(), "Tab moves on");
    assert!(
        h.get_by_role_and_label(Role::Button, "Add").is_focused(),
        "to the next control"
    );
    assert_eq!(h.state().draft, "", "no tab was typed");

    // The cycle: Ask, Accept edits, Plan, (Auto), Ask.
    let mut snap = snapshot(false);
    snap.mode = PermissionMode::Plan;
    let mut s = Session::new(snap);
    s.auto_allowed = true;
    let mut h = harness(s);
    h.run();
    focus_text(&mut h);
    press(&mut h, Modifiers::SHIFT, Key::Tab);
    assert_eq!(
        h.state().sink.take(),
        [Op::SetMode {
            mode: PermissionMode::Auto
        }]
    );
}

#[test]
fn esc_closes_the_completion_then_stops_a_turn_and_never_clears_text() {
    let mut h = harness(Session::new(snapshot(true)));
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "/co");
    assert!(
        h.query_by_role_and_label(Role::ListBoxOption, "/compact")
            .is_some()
    );
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert!(
        h.query_by_role_and_label(Role::ListBoxOption, "/compact")
            .is_none(),
        "Esc closes the completion"
    );
    assert_eq!(h.state().draft, "/co", "and keeps the text");
    assert!(text(&h).is_focused());
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().draft, "/co", "Esc never clears text");
    assert!(
        h.state().sink.ops().is_empty(),
        "with text, Esc stops nothing"
    );
    // An empty box: Esc stops the turn.
    h.state_mut().draft.clear();
    h.run();
    press(&mut h, Modifiers::NONE, Key::Escape);
    assert_eq!(h.state().sink.ops(), [Op::Interrupt]);
    assert!(text(&h).is_focused(), "and the composer keeps the focus");
}

#[test]
fn completion_opens_on_slash_and_at_filters_and_inserts() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    focus_text(&mut h);
    // `/` opens the commands.
    type_in(&mut h, "/");
    for name in ["/help", "/compact", "/context", "/rewind"] {
        assert!(
            h.query_by_role_and_label(Role::ListBoxOption, name)
                .is_some(),
            "{name}"
        );
    }
    // Typing filters: prefix first, the first item selected.
    type_in(&mut h, "co");
    let shown: Vec<String> = h
        .get_all_by_role(Role::ListBoxOption)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(shown, ["/context", "/compact"]);
    let selected = |h: &Harness<'_, Session>, name: &str| {
        h.get_by_role_and_label(Role::ListBoxOption, name)
            .accesskit_node()
            .toggled()
    };
    assert_eq!(selected(&h, "/context"), Some(Toggled::True));
    // Down moves, wrapping; Enter inserts the item and a space.
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(selected(&h, "/compact"), Some(Toggled::True));
    press(&mut h, Modifiers::NONE, Key::ArrowDown);
    assert_eq!(selected(&h, "/context"), Some(Toggled::True));
    press(&mut h, Modifiers::NONE, Key::ArrowUp);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().draft, "/compact ");
    assert!(
        h.state().submitted().is_empty(),
        "Enter inserted, it did not send"
    );
    assert!(
        h.query_by_role(Role::ListBoxOption).is_none(),
        "and closed it"
    );

    // No match: one disabled item says so.
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/zzz");
    let none = h.get_by_role_and_label(Role::ListBoxOption, "No commands match");
    assert!(none.accesskit_node().is_disabled());

    // `@` opens the files, after the query has rested 80 ms; Tab inserts too.
    h.state_mut().draft = "see ".into();
    h.run();
    text(&h).focus();
    h.run();
    h.key_press(Key::End);
    h.run();
    type_in(&mut h, "@src/le");
    h.run_steps(8);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::ListBoxOption, "src/lexer.rs")
            .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::ListBoxOption, "README.md")
            .is_none()
    );
    press(&mut h, Modifiers::NONE, Key::Tab);
    assert_eq!(h.state().draft, "see @src/lexer.rs ");
    assert!(text(&h).is_focused(), "Tab inserted, it did not move on");

    // A click inserts.
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/st");
    h.get_by_role_and_label(Role::ListBoxOption, "/stats")
        .click();
    h.run();
    assert_eq!(h.state().draft, "/stats ");
}

#[test]
fn slash_completion_offers_the_users_own_commands_after_the_built_in_ones() {
    let mut s = Session::new(snapshot(false));
    s.commands = vec![
        CommandItem::new("/review", "<file>", "Review a file"),
        CommandItem::new("/compact", "", "Mine"),
    ];
    let mut h = harness(s);
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "/rev");
    let shown: Vec<String> = h
        .get_all_by_role(Role::ListBoxOption)
        .filter_map(|n| n.accesskit_node().label())
        .collect();
    assert_eq!(shown, ["/review"]);
    press(&mut h, Modifiers::NONE, Key::Enter);
    assert_eq!(h.state().draft, "/review ");
    // A built-in name is offered once, as the built-in command.
    h.state_mut().draft.clear();
    h.run();
    type_in(&mut h, "/compact");
    assert_eq!(h.get_all_by_role(Role::ListBoxOption).count(), 1);
}

#[test]
fn the_place_comes_from_the_host_when_it_says() {
    use low_app::ui::session::composer::place_of;
    let mut snap = snapshot(false);
    assert_eq!(place_of(&AppState::new(&snap, false)), Place::ThisComputer);
    snap.place = Some(low_types::ModelPlace::Server);
    assert_eq!(place_of(&AppState::new(&snap, false)), Place::Server);
    snap.model = ModelRef::new("lab", "qwen");
    snap.place = None;
    assert_eq!(place_of(&AppState::new(&snap, false)), Place::Cloud);
    snap.place = Some(low_types::ModelPlace::Local);
    assert_eq!(place_of(&AppState::new(&snap, false)), Place::ThisComputer);
}

/// The left side of the status line, phase by phase (ui-spec.md 5.18).
#[test]
fn the_status_line_follows_5_18_for_each_phase() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    assert_eq!(
        status(&h),
        "Enter to send · Shift+Enter for a new line · / for commands · @ for files"
    );
    let apply = |h: &mut Harness<'_, Session>, e: Event| {
        h.state_mut().state.apply(&e);
        h.run();
    };
    apply(&mut h, Event::TurnStarted { turn: 1 });
    assert_eq!(status(&h), "Waiting for the model · 0:00");
    assert_eq!(
        status_name(&h),
        "Waiting for the model",
        "the clock is the value"
    );
    apply(
        &mut h,
        Event::ReadProgress(ReadProgressInfo {
            processed: 4100,
            total: 8100,
            cached: 0,
            tok_per_s: 128.0,
        }),
    );
    assert_eq!(
        status(&h),
        "Reading 4.1K of 8.1K tok · 128 tok/s · about 31 s left"
    );
    // While a local model reads, the reading line lies on the box.
    let reading = h.get_by_role_and_label(Role::ProgressIndicator, "Reading the prompt");
    assert_eq!(reading.rect().height(), 2.0);
    apply(
        &mut h,
        Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        },
    );
    assert_eq!(status(&h), "Thinking · 0:00");
    assert!(h.query_by_label("Working").is_some(), "the spinner turns");
    apply(
        &mut h,
        Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        },
    );
    assert_eq!(status(&h), "Writing · 0:00");
    apply(
        &mut h,
        Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            title: "bash cargo test parser".into(),
            label: None,
        },
    );
    assert_eq!(status(&h), "Running cargo test parser · 0:00");
    apply(
        &mut h,
        Event::ApprovalRequested(low_types::ApprovalRequest {
            id: RequestId(1),
            call: low_types::ToolCall {
                id: "c1".into(),
                name: "bash".into(),
                input: serde_json::json!({"command": "cargo test parser"}),
            },
            kind: low_types::ToolKind::Execute,
            title: "bash cargo test parser".into(),
            label: None,
            preview: Some("cargo test parser".into()),
            preview_kind: low_types::PreviewKind::Command,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: Vec::new(),
            rules: Vec::new(),
            why: None,
            agent: None,
        }),
    );
    // The wait counts from the phase's start, in minutes that need no clock to tick.
    assert_eq!(status(&h), "Waiting for your approval · just now");
    assert!(
        h.query_by_label("Working").is_none(),
        "nothing turns while it waits"
    );
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "and nothing is scheduled"
    );
    h.state_mut().state.phase_since = std::time::Instant::now() - Duration::from_secs(250);
    h.run();
    assert_eq!(status(&h), "Waiting for your approval · 4 min");
    assert_eq!(root_repaint_delay(&h), Duration::MAX);
    apply(
        &mut h,
        Event::ApprovalDecided {
            request: RequestId(1),
            call: "c1".into(),
            allowed: true,
        },
    );
    assert_eq!(status(&h), "Running cargo test parser · 0:00");
    apply(
        &mut h,
        Event::AskRequested(AskRequest {
            id: RequestId(2),
            question: "Which parser?".into(),
            options: Vec::new(),
        }),
    );
    assert_eq!(status(&h), "Waiting for your answer");
    h.state_mut().state.pending.clear();
    apply(
        &mut h,
        Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats {
                usage: Usage {
                    web_searches: 0,
                    cache_write_reported: None,
                    input: 200,
                    cache_read: 7900,
                    cache_write: 0,
                    output: 412,
                    reasoning: None,
                    cache_write_long: None,
                },
                wall_ms: 42_000,
                ..Default::default()
            },
        },
    );
    assert_eq!(
        status(&h),
        "Last turn 0:42 · input 8.1K · output 412 · 97 % cached"
    );
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "idle: nothing scheduled"
    );

    // A local model that loads, as the session knows from its server.
    let mut s = Session::new(snapshot(true));
    s.loading = true;
    let mut h = harness(s);
    h.run_steps(2);
    assert_eq!(status(&h), "Loading bonsai-2.5-27b · needs 7.9 of 10.6 GB");
}

/// A compaction says "Compacting" over the phase its summary is in, with the clock as
/// its value, and its clock ticks (ui-spec.md 5.18, 12.7).
#[test]
fn a_compaction_says_compacting_with_its_clock() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    let apply = |h: &mut Harness<'_, Session>, e: Event| {
        h.state_mut().state.apply(&e);
        h.run_steps(2);
    };
    apply(&mut h, Event::TurnStarted { turn: 1 });
    apply(
        &mut h,
        Event::CompactionStarted(low_types::Compaction {
            tokens: 40_000,
            in_turn: true,
        }),
    );
    assert_eq!(status_name(&h), "Compacting");
    assert_eq!(status(&h), "Compacting · 0:00", "the clock is the value");
    assert!(h.query_by_label("Working").is_some(), "the spinner turns");
    let delay = root_repaint_delay(&h);
    assert!(
        delay <= Duration::from_secs(1),
        "the clock asks for a frame within a second: {delay:?}"
    );
    // The summary is read and written under it: still Compacting.
    apply(
        &mut h,
        Event::ReadProgress(ReadProgressInfo {
            processed: 4100,
            total: 8100,
            cached: 0,
            tok_per_s: 128.0,
        }),
    );
    assert_eq!(status_name(&h), "Compacting");
    apply(
        &mut h,
        Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        },
    );
    assert_eq!(status(&h), "Compacting · 0:00");
    apply(
        &mut h,
        Event::CompactionFinished {
            ok: true,
            stats: None,
        },
    );
    assert_eq!(status(&h), "Waiting for the model · 0:00");
}

fn context(used: u32) -> ContextMeter {
    ContextMeter {
        window: 64_000,
        used,
        reserved_output: 8000,
        free: 64_000 - used,
        read_tps: 118.0,
        full_reread_secs: 150.0,
        warn_at: 44_800,
        compact_at: 57_600,
        cached_prefix: 17_900,
        epoch: 2,
        ..Default::default()
    }
}

/// The meter's state and label change at `warn_at` and `compact_at`; its value is the
/// sentence of 8.3.
#[test]
fn the_meter_changes_at_warn_at_and_compact_at() {
    let mut h = harness(Session::new(snapshot(false)));
    for (used, want) in [
        (
            18_200,
            "28 percent used, 18.2K of 64K tokens, re-reading takes about 2.5 minutes",
        ),
        (
            44_799,
            "70 percent used, 44.8K of 64K tokens, re-reading takes about 2.5 minutes",
        ),
        (
            44_800,
            "70 percent used, 44.8K of 64K tokens, compacts at 57.6K",
        ),
        (
            57_599,
            "90 percent used, 57.6K of 64K tokens, compacts at 57.6K",
        ),
        (
            57_600,
            "90 percent used, 57.6K of 64K tokens, compacting next turn",
        ),
    ] {
        h.state_mut().state.meter = context(used);
        h.run();
        let meter = h.get_by_role_and_label(Role::Button, "Context");
        assert_eq!(meter.value().as_deref(), Some(want), "{used}");
        assert_eq!(meter.rect().height(), 20.0);
    }
    // The popover: the breakdown, and "Compact…" asks before it compacts.
    h.state_mut().state.meter = context(18_200);
    h.run();
    h.get_by_role_and_label(Role::Button, "Context").click();
    h.run();
    assert!(h.query_by_label("Open the Context tab").is_some());
    h.get_by_label("Compact…").click();
    h.run();
    assert!(h.state().sink.ops().is_empty(), "it asks first");
    h.get_by_label("Compact").click();
    h.run();
    assert_eq!(
        h.state().sink.ops(),
        [Op::Command {
            command: low_types::Command::Compact
        }]
    );
    assert!(
        h.query_by_label("Open the Context tab").is_none(),
        "and closes"
    );
    // "Open the Context tab" is the session's to carry out.
    h.get_by_role_and_label(Role::Button, "Context").click();
    h.run();
    h.get_by_label("Open the Context tab").click();
    h.run();
    assert!(h.state().dock.contains(&DockAction::OpenContext));
}

#[test]
fn the_pickers_send_their_ops() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    // Mode: the menu lists Plan, Ask and Accept edits; Auto only when allowed.
    h.get_by_role_and_label(Role::Button, "Permission mode")
        .click();
    h.run();
    for m in ["Plan", "Ask", "Accept edits"] {
        assert!(
            h.query_by_role_and_label(Role::MenuItemRadio, m).is_some(),
            "{m}"
        );
    }
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Auto")
            .is_none()
    );
    assert!(h.query_by_label("Shift+Tab cycles").is_some());
    h.get_by_role_and_label(Role::MenuItemRadio, "Plan").click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [Op::SetMode {
            mode: PermissionMode::Plan
        }]
    );
    // Effort: Default and the six levels, with the price of a change.
    h.get_by_role_and_label(Role::Button, "Reasoning effort")
        .click();
    h.run();
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Reasoning effort")
            .value()
            .as_deref(),
        Some("Effort: medium")
    );
    h.get_by_role_and_label(Role::MenuItemRadio, "Extra high")
        .click();
    h.run();
    assert_eq!(
        h.state().sink.take(),
        [Op::SetReasoning {
            level: Some(ReasoningLevel::XHigh)
        }]
    );
    // Model: "Manage models" is the session's to carry out.
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Model")
            .value()
            .as_deref(),
        Some("bonsai-2.5-27b")
    );
    h.get_by_role_and_label(Role::Button, "Model").click();
    h.run();
    h.get_by_role_and_label(Role::MenuItemRadio, "Manage models")
        .click();
    h.run();
    assert!(
        h.state()
            .dock
            .contains(&DockAction::Model(ModelAction::Manage))
    );
    // Add: each item puts its character in the box.
    for (item, want) in [
        ("Mention a file", "@"),
        ("Command", "/"),
        ("Remember a note in LOW.md", "# "),
    ] {
        h.state_mut().draft.clear();
        h.run();
        h.get_by_role_and_label(Role::Button, "Add").click();
        h.run();
        h.get_by_role_and_label(Role::MenuItem, item).click();
        h.run();
        assert_eq!(h.state().draft, want, "{item}");
        assert!(
            text(&h).accesskit_node().is_focused_in_tree(),
            "{item}: focus in the box"
        );
    }

    // Auto when allowed; no effort picker for a model without a control.
    let mut snap = snapshot(false);
    snap.reasoning_control = Some(ReasoningControl::fixed());
    let mut s = Session::new(snap);
    s.auto_allowed = true;
    let mut h = harness(s);
    h.run();
    assert!(
        h.query_by_role_and_label(Role::Button, "Reasoning effort")
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, "Permission mode")
        .click();
    h.run();
    assert!(
        h.query_by_role_and_label(Role::MenuItemRadio, "Auto")
            .is_some()
    );
}

#[test]
fn queued_messages_show_three_and_can_be_taken_back() {
    let mut snap = snapshot(true);
    snap.queued = (1..=4)
        .map(|i| QueuedMessage {
            id: QueueId(i),
            text: format!("message {i}\nwith a second line"),
        })
        .collect();
    let mut h = harness(Session::new(snap));
    h.run();
    for i in 1..=3 {
        assert!(
            h.query_by_label(&format!("Queued: message {i}")).is_some()
                || h.query_by_value(&format!("Queued: message {i}")).is_some(),
            "row {i}"
        );
    }
    assert!(h.query_by_value("Queued: message 4").is_none());
    assert!(h.query_by_value("1 more queued").is_some());
    h.get_all_by_label("Take back").next().unwrap().click();
    h.run();
    assert_eq!(h.state().sink.ops(), [Op::Unqueue { id: QueueId(1) }]);
}

#[test]
fn the_plan_strip_names_the_step_and_opens_the_plan() {
    let mut snap = snapshot(false);
    let todo = |text: &str, status| Todo::new(text, status);
    snap.todos = vec![
        todo("Read the lexer", TodoStatus::Done),
        todo("Fix peek", TodoStatus::Done),
        todo("Run the tests", TodoStatus::Done),
        todo(
            "Update the parser test's expectation",
            TodoStatus::InProgress,
        ),
        todo("Run them again", TodoStatus::Pending),
    ];
    let mut h = harness(Session::new(snap));
    h.run();
    let strip = h.get_by_role_and_label(Role::Button, "Plan");
    assert_eq!(
        strip.value().as_deref(),
        Some("3 of 5 done. Now: Update the parser test's expectation")
    );
    assert_eq!(strip.rect().height(), 28.0);
    // It is the composer's top shelf: as wide as the box, above its text.
    let text_rect = text(&h).rect();
    assert!(strip.rect().bottom() <= text_rect.top());
    assert!(strip.rect().left() < text_rect.left() && strip.rect().right() > text_rect.right());
    strip.click();
    h.run();
    assert!(h.state().dock.contains(&DockAction::OpenPlan));
}

#[test]
fn an_idle_dock_asks_for_no_frames() {
    let mut h = harness(Session::new(snapshot(false)));
    let frames = h.run();
    assert!(frames <= 4, "settled after {frames} frames");
    assert_eq!(root_repaint_delay(&h), Duration::MAX);
    assert!(text(&h).is_focused(), "focus starts in the composer");
    // A busy session moves: its working indicator asks for a frame at the ambient rate
    // (at most 30 a second), and its clock within a second.
    let mut h = harness(Session::new(snapshot(true)));
    h.run_steps(3);
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(30) && delay <= Duration::from_secs(1),
        "next frame in {delay:?}"
    );
}

#[test]
fn a_question_is_answered_with_its_digit_from_an_empty_composer() {
    let mut snap = snapshot(true);
    snap.pending = vec![low_types::Pending::Ask(AskRequest {
        id: RequestId(4),
        question: "Which parser?".into(),
        options: vec!["The new one".into(), "The old one".into()],
    })];
    let mut h = harness(Session::new(snap));
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "2");
    assert_eq!(h.state().draft, "", "the digit is not typed");
    assert_eq!(
        h.state().sink.ops(),
        [Op::AskAnswer {
            request: RequestId(4),
            answer: "The old one".into()
        }]
    );
    assert!(h.state().dock.contains(&DockAction::Answered(RequestId(4))));
}

/// The inspector's "Comment to the agent" puts its reference at the caret, with spaces.
#[test]
fn a_reference_goes_in_at_the_caret() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    focus_text(&mut h);
    type_in(&mut h, "look at");
    let id = composer::text_id("composer-test");
    let ctx = h.ctx.clone();
    composer::insert_at_caret(&ctx, id, &mut h.state_mut().draft, "@src/lexer.rs:40-49");
    h.run();
    assert_eq!(h.state().draft, "look at @src/lexer.rs:40-49 ");
    type_in(&mut h, "please");
    assert_eq!(h.state().draft, "look at @src/lexer.rs:40-49 please");
}

/// A session on the ChatGPT plan says so beside the model picker, and "Manage usage" opens
/// ChatGPT's usage settings; other sessions say nothing of it.
#[test]
fn a_session_on_the_chatgpt_plan_says_so_with_manage_usage() {
    let h = harness(Session::new(snapshot(false)));
    assert!(h.query_by_label("Using ChatGPT plan").is_none());
    let mut s = Session::new(snapshot(false));
    s.plan = true;
    let mut h = harness(s);
    assert!(h.query_by_label("Using ChatGPT plan").is_some());
    h.get_by_role_and_label(Role::Button, "Manage usage")
        .click();
    h.step();
    let opened: Vec<String> = h
        .output()
        .platform_output
        .commands
        .iter()
        .filter_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(opened, [low_types::CHATGPT_USAGE_URL]);
}

/// A session on a shared local model: what the app model knows of the model's queue, and
/// the session's own state, drawn as `session_ui` draws it.
struct Queued {
    app: low_view::app::AppModel,
    state: AppState,
    draft: String,
    sink: Recorder,
    dock: Vec<DockAction>,
}

fn draw_queued(ui: &mut egui::Ui, s: &mut Queued) {
    let id = s.state.session.id.clone();
    let queue = low_view::app::queue_note(&s.app, &id);
    let cache = low_view::app::cache_note(&s.app, &id, &s.state.meter);
    egui::Panel::bottom("dock").show(ui, |ui| {
        let mut props = ComposerProps::new(&s.state);
        props.place = Place::ThisComputer;
        props.chat_height = 800.0;
        props.activity = queue.as_ref().map(|q| q.activity(&s.state.meter));
        props.note = cache.as_deref();
        composer::dock(ui, &mut s.draft, &props, &s.sink, &mut s.dock);
    });
}

/// 5.18: a turn that waits for a local model another session has says so, behind whom
/// and what it will read again; before sending, the price of the cache holding another
/// session is on the status line.
#[test]
fn a_queued_session_says_whom_it_waits_behind() {
    use low_types::AppEvent;
    use low_view::app::{AppAction, AppModel, OpenRow};
    let mut snap = snapshot(false);
    snap.meter = context(18_000);
    let me = snap.session.id.clone();
    let other = SessionId("fix-parser".into());
    let mut app = AppModel::new(true);
    for (id, title) in [(&me, "Add a CSV export"), (&other, "Fix flaky parser test")] {
        app.open.push(OpenRow {
            id: id.clone(),
            project: low_types::ProjectId("p".into()),
            model: "local/bonsai-2.5-27b".into(),
            live: true,
            title: Some(title.into()),
            draft: false,
        });
    }
    let s = Queued {
        app,
        state: AppState::new(&snap, false),
        draft: String::new(),
        sink: Recorder::default(),
        dock: Vec::new(),
    };
    let look = Look::new(&low_view::theme::low_dark());
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .with_context_setup(move |ctx| theme::apply(ctx, look))
        .build_ui_state(draw_queued, s);
    h.run();
    let status = |h: &Harness<'_, Queued>| {
        let n = h.get_by_role(Role::Status);
        let n = n.accesskit_node();
        let name = n.label().unwrap_or_default();
        match n.value().filter(|v| !v.is_empty()) {
            Some(v) => format!("{name} · {v}"),
            None => name,
        }
    };
    let host = |h: &mut Harness<'_, Queued>, e: AppEvent| {
        h.state_mut().app.apply(AppAction::Host(e));
        h.run();
    };
    let queue = |holder: Option<&SessionId>, waiting: Vec<SessionId>| AppEvent::Queue {
        model: "bonsai-2.5-27b".into(),
        holder: holder.cloned(),
        waiting,
    };

    // The other session's turn has the model; this one is idle: what sending costs.
    host(&mut h, queue(Some(&other), vec![]));
    assert_eq!(
        status(&h),
        "This session is not in the model's cache: about 2.5 min to re-read 18K tokens."
    );

    // It sent: its turn waits in line.
    h.state_mut().state.apply(&Event::TurnStarted { turn: 1 });
    host(&mut h, queue(Some(&other), vec![me.clone()]));
    assert_eq!(
        status(&h),
        "Queued for bonsai-2.5-27b · behind \"Fix flaky parser test\" · will re-read 18K tok, \
         about 2.5 min"
    );

    // It has the model now: its own words again, and no price.
    host(&mut h, queue(Some(&me), vec![]));
    assert_eq!(status(&h), "Waiting for the model · 0:00");
}

/// Allow everything is the mode menu's last item, under a separator (plan-frontier 3.1.3):
/// choosing it sends no mode but asks for its confirmation; in the mode, the chip says so.
#[test]
fn allow_everything_is_last_and_asks_first() {
    let mut h = harness(Session::new(snapshot(false)));
    h.run();
    h.get_by_role_and_label(Role::Button, "Permission mode")
        .click();
    h.run();
    h.get_by_role_and_label(Role::MenuItemRadio, "Allow everything")
        .click();
    h.run();
    assert!(h.state().sink.take().is_empty(), "no mode is sent");
    assert!(h.state().dock.contains(&DockAction::AllowEverything));
    // In the mode: the chip names it.
    h.state_mut().state.apply(&Event::ModeChanged {
        mode: PermissionMode::AllowAll,
    });
    h.run();
    assert_eq!(
        h.get_by_role_and_label(Role::Button, "Permission mode")
            .value()
            .as_deref(),
        Some("Allow everything")
    );
    // Idle, the status line says the mode and the session's own sandbox (when the host has
    // said), and so does the chip beside the mode picker.
    assert_eq!(status_name(&h), "Allow everything");
    assert!(h.query_by_label("sandbox on").is_none());
    h.state_mut()
        .state
        .set_sandbox(Some(low_types::SessionSandbox {
            state: low_types::SandboxState::Verified,
            ..Default::default()
        }));
    h.run();
    assert!(
        status(&h).starts_with("Allow everything · sandbox on"),
        "{}",
        status(&h)
    );
    assert!(h.query_by_label("sandbox on").is_some());
    h.state_mut()
        .state
        .set_sandbox(Some(low_types::SessionSandbox::default()));
    h.run();
    assert!(
        status(&h).starts_with("Allow everything · sandbox off"),
        "{}",
        status(&h)
    );
    assert!(h.query_by_label("sandbox off").is_some());
    // In every mode, not only Allow everything.
    h.state_mut().state.apply(&Event::ModeChanged {
        mode: PermissionMode::Ask,
    });
    h.state_mut()
        .state
        .set_sandbox(Some(low_types::SessionSandbox {
            state: low_types::SandboxState::Unavailable,
            ..Default::default()
        }));
    h.run();
    assert!(h.query_by_label("sandbox unavailable").is_some());
}

/// A pasted image's PNG decodes to the same pixels (the `image` crate reads it back).
#[test]
fn a_pasted_image_is_written_as_a_png_that_decodes_to_its_pixels() {
    use low_app::ui::session::png;
    let (w, h) = (37u32, 23u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            // Runs and gradients, as a screenshot has.
            let v = if (x / 8) % 2 == 0 {
                30
            } else {
                (x * 7 + y * 3) as u8
            };
            rgba.extend_from_slice(&[v, v.wrapping_add(40), 200, 255]);
        }
    }
    let bytes = png::encode(w, h, &rgba);
    let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .expect("a PNG")
        .to_rgba8();
    assert_eq!(img.dimensions(), (w, h));
    assert_eq!(img.into_raw(), rgba);
    // A flat image, 480 KB of pixels, compresses to a few KB.
    let flat = png::encode(400, 300, &vec![128u8; 4 * 400 * 300]);
    assert!(flat.len() < 8_000, "{} bytes", flat.len());
    let back = image::load_from_memory(&flat).unwrap().to_rgba8();
    assert!(back.pixels().all(|p| p.0 == [128, 128, 128, 128]));
}
