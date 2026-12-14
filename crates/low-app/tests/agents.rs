//! A sub-agent's `task` row and its relayed approval, MCP tools' rows and cards, and the
//! sub-agent sheet (ui-spec.md 6.18) with a fake watch, in the egui app (docs/agents.md),
//! driven headless through the accessibility tree. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::bus::{AgentFeed, Feed};
use low_app::ui::session::agent_sheet::{AgentSource, WatchRequest};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ApprovalRequest, ContextMeter, Event, Message, ModelRef, Op, Origin, PermissionMode,
    PreviewKind, RequestId, SessionId, SessionInfo, SessionStats, Snapshot, TokenCount, ToolCall,
    ToolKind, ToolSummary, TranscriptItem,
};
use low_view::app::{InspectorTab, UiAction};
use low_view::{AppState, words};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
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
            id: SessionId("agents-test".into()),
            cwd: "/projects/parsekit".into(),
            title: None,
            created: "2026-11-29T10:00:00Z".into(),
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
        busy: true,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
    }
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("low-app-agents-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn harness(tag: &str) -> Harness<'static, SessionUi> {
    harness_with(tag, Recorder::default())
}

/// [`harness`], its operations recorded by `rec`.
fn harness_with(tag: &str, rec: Recorder) -> Harness<'static, SessionUi> {
    let dir = tmp(tag);
    let options = GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    };
    let ui = SessionUi::new(&snapshot(), Box::new(rec), options);
    Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

fn root_repaint_delay<S>(h: &Harness<'_, S>) -> std::time::Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(std::time::Duration::MAX)
}

/// The transcript's tool rows, top to bottom: `label = value`.
fn tool_rows(h: &Harness<'_, SessionUi>) -> Vec<String> {
    let list = h.get_by_role_and_label(Role::List, "Conversation");
    list.children().filter_map(|row| button(&row)).collect()
}

/// The first button in a row (a row may sit in a container of its own).
fn button<'t, N: NodeT<'t> + 't>(n: &N) -> Option<String> {
    let a = n.accesskit_node();
    match a.role() {
        Role::Button => Some(format!(
            "{} = {}",
            a.label().unwrap_or_default(),
            a.value().unwrap_or_default()
        )),
        Role::ListItem => None,
        _ => n.children().find_map(|c| button(&c)),
    }
}

fn started(s: &mut SessionUi, call: &str, title: &str) {
    s.apply(&Event::ToolStarted {
        call: call.into(),
        name: title.split(' ').next().unwrap().into(),
        title: title.into(),
        label: None,
    });
}

fn finished(s: &mut SessionUi, call: &str, title: &str, detail: Option<&str>, ms: u64) {
    s.apply(&Event::ToolFinished {
        call: call.into(),
        summary: ToolSummary {
            ok: true,
            title: title.into(),
            detail: detail.map(String::from),
            tokens: 120,
            elapsed_ms: ms,
            spilled: None,
            ..Default::default()
        },
    });
}

fn output(s: &mut SessionUi, call: &str, chunk: &str) {
    s.apply(&Event::ToolOutput {
        call: call.into(),
        chunk: chunk.into(),
    });
}

fn request(id: u64, kind: ToolKind, title: &str, agent: Option<&str>) -> ApprovalRequest {
    ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: "t1".into(),
            name: "bash".into(),
            input: serde_json::json!({"query": "parser"}),
        },
        kind,
        title: title.into(),
        label: None,
        preview: Some("{\n  \"query\": \"parser\"\n}".into()),
        preview_kind: PreviewKind::Text,
        risk: Vec::new(),
        suggested_rule: None,
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: agent.map(String::from),
    }
}

/// One sub-agent is a step of its own (the plan for parallel sub-agents, 4.4): "Sub-agent ·
/// task" (spoken "Sub-agent: task"), live while it runs, waiting while its sub-agent asks
/// (the card says who asks), then folded with its totals; opened, its report card, whose
/// "Show in Agents" asks for the Agents tab on it. Without a node (an engine that told of
/// none), its `task` row stands in for its steps.
#[test]
fn a_sub_agent_is_a_step_that_waits_for_its_approval_and_ends_with_its_report() {
    let mut h = harness("task");
    let s = h.state_mut();
    s.apply(&Event::ItemCommitted(TranscriptItem {
        id: low_types::ItemId(1),
        epoch: 0,
        turn: 1,
        origin: Origin::User,
        message: Message::user_text("Where is the input parsed?"),
        tokens: TokenCount::default(),
        shown: Default::default(),
    }));
    s.apply(&Event::TurnStarted { turn: 1 });
    started(s, "t1", "task Find the parser");
    output(s, "t1", "grep parse src\n");
    output(s, "t1", "bash cargo test\n");
    h.run_ok();
    let rows = tool_rows(&h);
    assert_eq!(rows, ["Sub-agent: Find the parser = live"]);
    let line = h
        .query_all_by_label("Sub-agent: Find the parser")
        .filter_map(|n| n.accesskit_node().value())
        .find(|v| v.starts_with("running"))
        .expect("its row under the step");
    assert!(
        line.starts_with("running, bash cargo test · 0:0"),
        "the newest step and the time: {line}"
    );

    // Its sub-agent asks: the step waits, and the card says who asks.
    h.state_mut().apply(&Event::ApprovalRequested(request(
        7,
        ToolKind::Execute,
        "bash cargo test",
        Some("Find the parser"),
    )));
    h.run_ok();
    assert_eq!(tool_rows(&h)[0], "Sub-agent: Find the parser = waiting");
    assert!(
        h.query_by_value("From the sub-agent: Find the parser")
            .is_some()
    );
    assert!(h.query_by_value("Allow this command?").is_some());

    // Answered, it goes on, then ends with its report and its totals.
    let s = h.state_mut();
    s.apply(&Event::ApprovalDecided {
        request: RequestId(7),
        call: "t1".into(),
        allowed: true,
    });
    s.state.pending.clear();
    output(
        s,
        "t1",
        "\nIt is in src/parse.rs:12.\n\nsub-agent log: /tmp/agents/a.jsonl\n",
    );
    finished(
        s,
        "t1",
        "task Find the parser",
        Some("3 steps · 12K tokens"),
        1500,
    );
    s.apply(&Event::TurnFinished {
        reason: low_types::StopReason::EndTurn,
        stats: Default::default(),
    });
    h.run_ok();
    let rows = tool_rows(&h);
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert!(
        rows[0].starts_with("Sub-agent: Find the parser = 3 steps · 12K tokens"),
        "{rows:#?}"
    );
    assert!(
        h.query_by_value("From the sub-agent: Find the parser")
            .is_none()
    );
    assert!(h.query_by_label("Show in Agents").is_none(), "folded");
    h.get_by_role_and_label(Role::Button, "Sub-agent: Find the parser")
        .click();
    h.run_ok();
    assert!(
        h.query_all_by_value("It is in src/parse.rs:12.")
            .next()
            .is_some()
            || h.query_all_by_label("It is in src/parse.rs:12.")
                .next()
                .is_some(),
        "the report"
    );
    assert!(h.query_by_label("Open log").is_some());
    h.get_by_role_and_label(Role::Button, "Show in Agents")
        .click();
    h.run_ok();
    assert_eq!(h.state_mut().take_agent_shown().as_deref(), Some("t1"));
    assert!(h.state_mut().take_requests().iter().any(|r| matches!(
        r,
        low_app::session_ui::SessionRequest::Ui(UiAction::ShowInspector(InspectorTab::Agents))
    )));
}

/// The fixture's session (`low_view::fixtures::agents_events`): turn 4's two sub-agents,
/// finished, and turn 6's batch of four, one waiting for request 7.
fn fixture_harness(tag: &str) -> Harness<'static, SessionUi> {
    let mut h = harness(tag);
    for e in low_view::fixtures::agents_events() {
        h.state_mut().apply(&e);
    }
    h.run_ok();
    h
}

/// The value of a sub-agent's line, by its task.
fn sub(h: &Harness<'_, SessionUi>, task: &str) -> String {
    value_of(h, &format!("Sub-agent: {task}")).unwrap_or_default()
}

/// The value of the button named `name` that has one.
fn value_of(h: &Harness<'_, SessionUi>, name: &str) -> Option<String> {
    h.query_all_by_label(name)
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .find_map(|n| n.accesskit_node().value())
}

/// Several sub-agents from one answer are one step, "4 sub-agents", with a line each, its
/// glyph and its details (4.4): the one that waits waits, the others work or are queued.
/// A finished batch folds to its totals; opened, its lines open to their reports.
#[test]
fn a_batch_is_one_step_with_a_line_per_sub_agent() {
    let mut h = fixture_harness("batch");
    let rows = tool_rows(&h);
    assert!(
        rows.iter()
            .any(|r| r.starts_with("2 sub-agents = 8 steps · 19K tok")),
        "turn 4's batch folds to its totals: {rows:#?}"
    );
    assert!(
        rows.contains(&"4 sub-agents = waiting".to_string()),
        "{rows:#?}"
    );
    assert!(
        sub(&h, "Find where tokens are made").starts_with("grep Token:: src, 18.2K tokens"),
        "{}",
        sub(&h, "Find where tokens are made")
    );
    assert!(sub(&h, "Check the lexer tests").starts_with("waiting for approval, 12.4K tokens"));
    assert!(
        sub(&h, "Read the parser docs").starts_with("Thinking, 9.6K tokens"),
        "{}",
        sub(&h, "Read the parser docs")
    );
    assert_eq!(sub(&h, "Summarise the open issues"), "queued");
    // The finished batch: folded, then opened; a line opens to its report.
    assert!(h.query_by_label("Sub-agent: List the crates").is_none());
    h.get_by_role_and_label(Role::Button, "2 sub-agents")
        .click();
    h.run_ok();
    assert!(
        sub(&h, "List the crates").starts_with("done, 3 steps, 8K tokens"),
        "{}",
        sub(&h, "List the crates")
    );
    assert!(h.query_by_label("Show in Agents").is_none());
    // Its chevron opens its report (the line itself opens its transcript, 6.18).
    click_chevron(&mut h, "Sub-agent: List the crates");
    assert!(h.state().agent_sheet().is_none());
    h.get_by_role_and_label(Role::Button, "Show in Agents")
        .click();
    h.run_ok();
    assert_eq!(
        h.state_mut().take_agent_shown().as_deref(),
        Some("toolu_a1")
    );
}

// ---------------------------------------------------------------------------------------
// The sub-agent sheet (ui-spec.md 6.18; the plan for seamless history, 5.3 and 5.4)

/// A primary click at `at`.
fn click_at<S>(h: &mut Harness<'_, S>, at: egui::Pos2) {
    h.event(egui::Event::PointerMoved(at));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_ok();
}

/// A click on the chevron at the right end of the sub-agent line named `name`: inside its
/// hit area (`hit_min` around the 12 chevron, 6 in from the line's own end).
fn click_chevron(h: &mut Harness<'_, SessionUi>, name: &str) {
    let r = h.get_by_role_and_label(Role::Button, name).rect();
    click_at(h, egui::pos2(r.right() - 12.0, r.center().y));
}

/// The open sheet's sub-agent.
fn sheet_on(h: &Harness<'_, SessionUi>) -> Option<String> {
    h.state().agent_sheet().map(|s| s.call().to_string())
}

/// The fake watch: what the sheet asked for, answered with `source` as the shell answers
/// (`Inbound::Agent`).
fn answer(h: &mut Harness<'_, SessionUi>, source: AgentSource) -> WatchRequest {
    let w = h
        .state_mut()
        .take_agent_watch()
        .expect("the sheet asks for its sub-agent");
    assert!(h.state_mut().agent_opened(w.ticket, source));
    h.run_ok();
    w
}

/// A sub-agent's own state: its task, a word, a command it ran and, when `done`, its
/// report with the turn ended; else the command still runs.
fn guest(done: bool) -> AppState {
    let mut snap = snapshot();
    snap.session.id = SessionId("20261202-1412-k3f9aq".into());
    snap.busy = false;
    let mut s = AppState::new(&snap, false);
    let events = [
        Event::ItemCommitted(TranscriptItem {
            id: low_types::ItemId(1),
            epoch: 0,
            turn: 1,
            origin: Origin::User,
            message: Message::user_text("Run the lexer's tests and say which fail and why."),
            tokens: TokenCount::default(),
            shown: Default::default(),
        }),
        Event::TurnStarted { turn: 1 },
        Event::TextDelta {
            index: 0,
            text: "I'll run the lexer's tests.".into(),
        },
        Event::ToolStarted {
            call: "c1".into(),
            name: "bash".into(),
            title: "bash cargo test lexer".into(),
            label: Some("Run the lexer tests".into()),
        },
    ];
    for e in &events {
        s.apply(e);
    }
    if done {
        for e in [
            Event::ToolFinished {
                call: "c1".into(),
                summary: ToolSummary {
                    ok: true,
                    title: "bash cargo test lexer".into(),
                    detail: Some("14 passed".into()),
                    elapsed_ms: 2100,
                    ..Default::default()
                },
            },
            Event::ItemCommitted(TranscriptItem {
                id: low_types::ItemId(4),
                epoch: 0,
                turn: 1,
                origin: Origin::Assistant,
                message: Message::assistant_text("All 14 of the lexer's tests pass."),
                tokens: TokenCount::default(),
                shown: Default::default(),
            }),
            Event::TurnFinished {
                reason: low_types::StopReason::EndTurn,
                stats: Default::default(),
            },
        ] {
            s.apply(&e);
        }
    }
    s
}

/// Some text anywhere in the sheet: a name or a value.
fn sheet_says(h: &Harness<'_, SessionUi>, text: &str) -> bool {
    h.get_by_role(Role::Dialog).children_recursive().any(|n| {
        let a = n.accesskit_node();
        a.label().is_some_and(|l| l.contains(text)) || a.value().is_some_and(|v| v.contains(text))
    })
}

/// A click, Enter or Space on a sub-agent's line opens its transcript in the sheet; its
/// chevron opens its report. A line from before nodes (the engine told of none) opens its
/// report, as before.
#[test]
fn a_click_on_a_sub_agents_line_opens_its_sheet_and_its_chevron_its_report() {
    let mut h = fixture_harness("line");
    // A live line of turn 6's batch.
    h.get_by_role_and_label(Role::Button, "Sub-agent: Check the lexer tests")
        .click();
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_02"));
    let w = h.state_mut().take_agent_watch().expect("its watch");
    assert_eq!(w.node.title, "Check the lexer tests");
    assert!(
        h.query_by_role_and_label(Role::Dialog, "Sub-agent: Check the lexer tests")
            .is_some()
    );
    h.key_press(egui::Key::Escape);
    h.run_ok();
    assert_eq!(sheet_on(&h), None);
    // Turn 4's finished batch: the chevron opens a report, the line the transcript.
    h.get_by_role_and_label(Role::Button, "2 sub-agents")
        .click();
    h.run_ok();
    click_chevron(&mut h, "Sub-agent: List the crates");
    assert_eq!(sheet_on(&h), None, "the chevron is the report's");
    assert!(
        h.query_by_role_and_label(Role::Button, "Show in Agents")
            .is_some(),
        "its report"
    );
    // The view followed the report down: the line's lower part is the one in view.
    let r = h
        .get_by_role_and_label(Role::Button, "Sub-agent: List the crates")
        .rect();
    click_at(&mut h, egui::pos2(r.center().x, r.bottom() - 8.0));
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_a1"));
    h.key_press(egui::Key::Escape);
    h.run_ok();
    // Enter on the focused line does the same.
    h.get_by_role_and_label(Role::Button, "Sub-agent: Count the tests")
        .focus();
    h.run_ok();
    h.key_press(egui::Key::Enter);
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_a2"));
}

/// One sub-agent is a step "Sub-agent · task": with its node, a click on the step's line
/// or Enter on it in the focused list opens its transcript.
#[test]
fn one_sub_agents_step_line_opens_its_sheet() {
    use low_types::{AgentNode, AgentStatus};
    let mut h = harness("one");
    let s = h.state_mut();
    s.apply(&Event::ItemCommitted(TranscriptItem {
        id: low_types::ItemId(1),
        epoch: 0,
        turn: 1,
        origin: Origin::User,
        message: Message::user_text("Where is the input parsed?"),
        tokens: TokenCount::default(),
        shown: Default::default(),
    }));
    s.apply(&Event::TurnStarted { turn: 1 });
    started(s, "t1", "task Find the parser");
    s.apply(&Event::Agent(AgentNode {
        status: AgentStatus::Running,
        started_ms: Some(1),
        ..AgentNode::queued("t1", 1, "Find the parser")
    }));
    h.run_ok();
    // The step's line, then its task row under it while it runs.
    h.query_all_by_role_and_label(Role::Button, "Sub-agent: Find the parser")
        .next()
        .expect("its step's line")
        .click();
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("t1"));
    h.key_press(egui::Key::Escape);
    h.run_ok();
    assert_eq!(sheet_on(&h), None);
    // The list's one Tab stop: Down to the step, Enter.
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    for _ in 0..3 {
        h.key_press(egui::Key::ArrowDown);
        h.run_ok();
    }
    h.key_press(egui::Key::Enter);
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("t1"));
}

/// The menu of a sub-agent's line: "Open transcript" first, "Show report" once it ended.
#[test]
fn a_sub_agents_menu_opens_its_transcript_and_shows_its_report() {
    let mut h = fixture_harness("menu");
    h.get_by_role_and_label(Role::Button, "2 sub-agents")
        .click();
    h.run_ok();
    h.get_by_role_and_label(Role::Button, "Sub-agent: List the crates")
        .click_secondary();
    h.run_ok();
    let items: Vec<String> = h
        .query_all_by_role(Role::MenuItem)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    assert_eq!(
        items.first().map(String::as_str),
        Some("Open transcript"),
        "{items:?}"
    );
    assert_eq!(items.get(1).map(String::as_str), Some("Show report"));
    h.get_by_role_and_label(Role::MenuItem, "Show report")
        .click();
    h.run_ok();
    assert!(
        h.query_by_role_and_label(Role::Button, "Show in Agents")
            .is_some(),
        "its report"
    );
    assert_eq!(sheet_on(&h), None);
    h.get_by_role_and_label(Role::Button, "Sub-agent: List the crates")
        .click_secondary();
    h.run_ok();
    h.get_by_role_and_label(Role::MenuItem, "Open transcript")
        .click();
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_a1"));
}

/// A live sub-agent's events are drawn in the sheet, from its own state: the chat's does
/// not change.
#[test]
fn live_events_draw_in_the_sheet_and_not_in_the_chat() {
    let mut h = fixture_harness("live");
    let ctx = h.ctx.clone();
    h.state_mut().open_agent(&ctx, "toolu_02");
    h.run_ok();
    let feed = Arc::new(Feed::default());
    answer(
        &mut h,
        AgentSource::Live(Box::new(guest(false)), AgentFeed::detached(feed.clone())),
    );
    assert!(h.state().agent_sheet().unwrap().is_live());
    let chat = h.state().state.cells.clone();
    feed.push(Event::ToolFinished {
        call: "c1".into(),
        summary: ToolSummary {
            ok: false,
            title: "bash cargo test lexer".into(),
            detail: Some("1 failed".into()),
            elapsed_ms: 2100,
            ..Default::default()
        },
    });
    feed.push(Event::TextDelta {
        index: 1,
        text: "The test peek_after_comment fails at tests/lexer.rs:88.".into(),
    });
    h.run_ok();
    let sheet = h.state().agent_sheet().unwrap();
    assert!(
        sheet
            .guest()
            .unwrap()
            .cells
            .iter()
            .any(|c| c.text.contains("peek_after_comment")),
        "the sub-agent's state took them"
    );
    assert!(
        sheet_says(&h, "peek_after_comment"),
        "and the sheet draws them"
    );
    assert_eq!(h.state().state.cells.len(), chat.len());
    assert!(
        !h.state()
            .state
            .cells
            .iter()
            .any(|c| c.text.contains("peek_after_comment")),
        "the chat's state is its own"
    );
}

/// Esc and a click on the scrim close the sheet; the focus returns to what had it. Opening
/// it moves the focus to its conversation.
#[test]
fn esc_and_the_scrim_close_the_sheet_and_the_focus_returns() {
    let mut h = fixture_harness("close");
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    let chat = h
        .ctx
        .memory(|m| m.focused())
        .expect("the chat's list has the focus");
    let ctx = h.ctx.clone();
    for close in ["esc", "scrim"] {
        h.state_mut().open_agent(&ctx, "toolu_a1");
        h.run_ok();
        answer(&mut h, AgentSource::Saved(Box::new(guest(true))));
        assert!(
            h.query_by_role_and_label(Role::List, "Sub-agent conversation")
                .is_some()
        );
        let list = h
            .state()
            .agent_sheet()
            .and_then(|s| s.transcript())
            .and_then(|t| t.list_id());
        assert!(list.is_some());
        assert_eq!(
            h.ctx.memory(|m| m.focused()),
            list,
            "{close}: its conversation has the focus"
        );
        match close {
            "esc" => {
                h.key_press(egui::Key::Escape);
                h.run_ok();
            }
            _ => click_at(&mut h, egui::pos2(4.0, 4.0)),
        }
        assert_eq!(sheet_on(&h), None, "{close} closes it");
        assert_eq!(
            h.ctx.memory(|m| m.focused()),
            Some(chat),
            "{close}: focus returns"
        );
    }
}

/// The sheet's states with no transcript say the sheet's words: queued (and its watch is
/// asked for once it starts), never started, its log gone.
#[test]
fn queued_not_started_and_missing_say_their_words() {
    use low_types::{AgentNode, AgentStatus};
    let mut h = fixture_harness("words");
    let ctx = h.ctx.clone();
    // Queued: no watch until it starts.
    h.state_mut().open_agent(&ctx, "toolu_04");
    h.run_ok();
    assert!(sheet_says(&h, words::SHEET_QUEUED));
    assert!(sheet_says(&h, words::SHEET_QUEUED_LINE));
    assert!(h.state_mut().take_agent_watch().is_none());
    let node = h.state().state.agents.get("toolu_04").unwrap().node.clone();
    h.state_mut().apply(&Event::Agent(AgentNode {
        status: AgentStatus::Running,
        started_ms: Some(1),
        ..node.clone()
    }));
    h.run_ok();
    let w = h
        .state_mut()
        .take_agent_watch()
        .expect("it attaches once it starts");
    assert_eq!(w.call, "toolu_04");
    h.key_press(egui::Key::Escape);
    h.run_ok();
    // Never started: the reason as a sentence.
    h.state_mut().apply(&Event::Agent(AgentNode {
        status: AgentStatus::Stopped,
        started_ms: None,
        error: Some("more than 16 in one step".into()),
        ..node
    }));
    h.state_mut().open_agent(&ctx, "toolu_04");
    h.run_ok();
    assert!(h.state_mut().take_agent_watch().is_none());
    assert!(sheet_says(&h, words::SHEET_NOT_STARTED));
    assert!(sheet_says(&h, "More than 16 in one step."));
    h.key_press(egui::Key::Escape);
    h.run_ok();
    // Its log is gone: the words, and "Show in chat".
    h.state_mut().open_agent(&ctx, "toolu_a1");
    h.run_ok();
    answer(&mut h, AgentSource::Missing);
    assert!(sheet_says(&h, words::SHEET_LOG_GONE));
    assert!(
        h.get_by_role(Role::Dialog)
            .children_recursive()
            .filter(|n| n.accesskit_node().label().as_deref() == Some("Show in chat"))
            .count()
            >= 2,
        "in the body and the foot"
    );
    assert!(
        h.get_by_role(Role::Dialog).children_recursive().all(|n| n
            .accesskit_node()
            .label()
            .as_deref()
            != Some("Open log")),
        "no log to open"
    );
}

/// `[` and `]` go to the turn's other sub-agents in the same sheet; `s` stops a live one,
/// `c` shows it in the chat (the sheet closes); the head's buttons do the same.
#[test]
fn the_sheets_keys_walk_the_turn_stop_and_show_in_chat() {
    let rec = Recorder::default();
    let mut h = harness_with("keys", rec.clone());
    for e in low_view::fixtures::agents_events() {
        h.state_mut().apply(&e);
    }
    h.run_ok();
    let ctx = h.ctx.clone();
    h.state_mut().open_agent(&ctx, "toolu_02");
    h.run_ok();
    assert!(sheet_says(&h, "2 of 4") || h.query_by_label("Next sub-agent").is_some());
    h.key_press(egui::Key::CloseBracket);
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_03"));
    h.key_press(egui::Key::OpenBracket);
    h.key_press(egui::Key::OpenBracket);
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_01"));
    h.get_by_role_and_label(Role::Button, "Next sub-agent")
        .click();
    h.run_ok();
    assert_eq!(sheet_on(&h).as_deref(), Some("toolu_02"));
    // A watch is asked for the one shown, and an answer for an earlier one is left aside.
    let w = h.state_mut().take_agent_watch().expect("its watch");
    assert_eq!(w.call, "toolu_02");
    assert!(
        !h.state_mut()
            .agent_opened(w.ticket - 1, AgentSource::Missing)
    );
    h.key_press(egui::Key::S);
    h.run_ok();
    assert!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .any(|op| matches!(op, Op::StopAgent { call } if call == "toolu_02"))
    );
    h.key_press(egui::Key::C);
    h.run_ok();
    assert_eq!(sheet_on(&h), None, "shown in the chat: the sheet closes");
}

/// A finished sub-agent's sheet, once it arrived, asks for no frame.
#[test]
fn an_idle_sheet_asks_for_no_frame() {
    let mut h = harness("idle");
    // Turn 4's finished batch alone: the session itself is idle.
    for e in low_view::fixtures::agents_events()
        .into_iter()
        .take_while(|e| !matches!(e, Event::TurnStarted { turn: 6 }))
    {
        h.state_mut().apply(&e);
    }
    h.run_ok();
    assert!(!h.state().state.busy);
    let ctx = h.ctx.clone();
    h.state_mut().open_agent(&ctx, "toolu_a1");
    h.run_ok();
    answer(&mut h, AgentSource::Saved(Box::new(guest(true))));
    h.run_ok();
    assert!(h.query_by_role(Role::Dialog).is_some());
    assert_eq!(root_repaint_delay(&h), std::time::Duration::MAX);
}

#[test]
fn mcp_calls_join_their_step_and_an_mcp_card_names_its_server() {
    let mut h = harness("mcp");
    let s = h.state_mut();
    s.apply(&Event::TurnStarted { turn: 1 });
    for (call, title) in [
        ("r1", "read src/lib.rs"),
        ("m1", "mcp github:search_issues"),
        ("r2", "read src/parse.rs"),
        ("g1", "grep peek"),
    ] {
        started(s, call, title);
        finished(s, call, title, None, 0);
    }
    h.run_ok();
    // An MCP call is a step's action like any other (ui-spec.md 5.20); the live step
    // shows its last rows, the MCP call among them.
    let rows = tool_rows(&h);
    assert_eq!(rows, ["Explored 2 files, 1 search, used mcp = live"]);
    assert!(
        h.query_by_label("mcp github:search_issues").is_some(),
        "{rows:#?}"
    );

    let s = h.state_mut();
    started(s, "m2", "mcp github:create_issue");
    s.apply(&Event::ApprovalRequested(ApprovalRequest {
        call: ToolCall {
            id: "m2".into(),
            name: "mcp__github__create_issue".into(),
            input: serde_json::json!({"query": "parser"}),
        },
        ..request(8, ToolKind::Mcp, "mcp github:create_issue", None)
    }));
    h.run_ok();
    assert!(h.query_by_value("MCP tool · github").is_some());
    assert!(
        h.query_by_value("{\n  \"query\": \"parser\"\n}").is_some(),
        "the arguments are the preview"
    );
    assert!(h.query_by_value("From the sub-agent: x").is_none());
}

// ---------------------------------------------------------------------------------------
// The header's chip (the plan for parallel sub-agents, 4.2)

struct Screen {
    model: low_view::app::AppModel,
    cache: low_app::ui::UiCache,
}

/// The app's frame with one session open on screen, `width` wide.
fn screen(width: f32) -> Harness<'static, Screen> {
    use low_types::{Project, ProjectId, SessionMeta};
    use low_view::app::{AppAction, AppModel, Outcome, SavedState};
    let mut m = AppModel::new(true);
    m.start(&SavedState::default());
    let pid = ProjectId("p1".into());
    m.apply(AppAction::Done(Outcome::Projects(vec![Project {
        scratch: false,
        broad: None,
        id: pid.clone(),
        path: PathBuf::from("/work/parsekit"),
        name: "parsekit".into(),
        last_opened: 0,
        pinned: false,
        trusted: true,
        trust_pending: false,
        missing: false,
    }])));
    m.apply(AppAction::Done(Outcome::Sessions {
        project: pid.clone(),
        list: vec![SessionMeta {
            forked_from: None,
            profile: None,
            id: SessionId("s1".into()),
            title: "Fix flaky parser test".into(),
            model: "mock/demo".into(),
            turns: 1,
            updated: 0,
            cost_usd: 0.0,
        }],
    }));
    m.apply(AppAction::Ui(UiAction::SelectSession {
        project: pid.clone(),
        id: SessionId("s1".into()),
    }));
    m.apply(AppAction::Done(Outcome::Opened {
        request: low_types::OpenSession::Resume {
            project: pid.clone(),
            id: SessionId("s1".into()),
        },
        id: SessionId("s1".into()),
        project: pid,
        model: "mock/demo".into(),
    }));
    Harness::builder()
        .with_size(vec2(width, 760.0))
        .with_max_steps(40)
        .build_ui_state(
            |ui, s: &mut Screen| {
                let r = ui.ctx().content_rect();
                s.model.apply(AppAction::Ui(UiAction::WindowSize {
                    width: r.width(),
                    height: r.height(),
                }));
                let out = low_app::ui::frame(ui, &s.model, &mut s.cache, None);
                for a in out {
                    s.model.apply(AppAction::Ui(a));
                }
                low_app::ui::end_frame(ui.ctx());
            },
            Screen {
                model: m,
                cache: Default::default(),
            },
        )
}

/// The running turn's sub-agents, as the session view reports them to the shell.
fn counts(h: &mut Harness<'static, Screen>, agents: low_types::AgentCounts) {
    use low_view::app::{AppAction, SessionFacts};
    let id = SessionId("s1".into());
    let facts = h.state().model.facts(&id);
    h.state_mut().model.apply(AppAction::SessionFacts {
        id,
        facts: SessionFacts { agents, ..facts },
    });
    h.run_ok();
}

fn chip(h: &Harness<'_, Screen>) -> Option<String> {
    h.query_by_role_and_label(Role::Button, "Sub-agents")
        .map(|n| n.accesskit_node().value().unwrap_or_default())
}

/// The chip shows while the running turn has sub-agents: its value says them as 4.2's
/// table does; its name stays "Sub-agents". A click shows the Agents tab, a second closes
/// the inspector. No sub-agent, no chip.
#[test]
fn the_chip_says_the_turns_sub_agents_and_opens_agents() {
    use low_types::AgentCounts;
    let mut h = screen(1200.0);
    h.run_ok();
    assert_eq!(chip(&h), None, "no sub-agent, no chip");
    counts(
        &mut h,
        AgentCounts {
            working: 2,
            waiting: 1,
            ..Default::default()
        },
    );
    assert_eq!(chip(&h).as_deref(), Some("2 working, 1 waiting for you"));
    counts(
        &mut h,
        AgentCounts {
            working: 4,
            queued: 2,
            ..Default::default()
        },
    );
    assert_eq!(chip(&h).as_deref(), Some("4 working, 2 queued"));
    counts(
        &mut h,
        AgentCounts {
            done: 2,
            failed: 1,
            ..Default::default()
        },
    );
    assert_eq!(chip(&h).as_deref(), Some("2 done, 1 failed"));
    h.get_by_role_and_label(Role::Button, "Sub-agents").click();
    h.run_ok();
    assert_eq!(
        h.state().model.inspector_shown(),
        Some(InspectorTab::Agents),
        "the chip shows the Agents tab"
    );
    h.get_by_role_and_label(Role::Button, "Sub-agents").click();
    h.run_ok();
    assert_eq!(
        h.state().model.inspector_shown(),
        None,
        "and closes it again"
    );
    counts(&mut h, AgentCounts::default());
    assert_eq!(chip(&h), None, "the turn ended: the chip goes");
}

/// In a compact window (below 640) the chip stays, the count alone, as the Review chip
/// gives way.
#[test]
fn the_chip_stays_in_a_compact_window() {
    use low_types::AgentCounts;
    let mut h = screen(600.0);
    counts(
        &mut h,
        AgentCounts {
            working: 3,
            ..Default::default()
        },
    );
    assert_eq!(chip(&h).as_deref(), Some("3 working"));
}

// ---------------------------------------------------------------------------------------
// The Agents tab opens the sheet (ui-spec.md 6.1.6, 6.18)

/// The agents screen as the shell draws it: the session with its batch, and its inspector
/// on the Agents tab.
struct Tab {
    model: low_view::app::AppModel,
    cache: low_app::ui::UiCache,
    view: SessionUi,
    inspector: low_app::ui::inspector::InspectorUi,
    actions: Vec<low_app::ui::inspector::InspectorAction>,
}

fn agents_tab(tag: &str) -> Harness<'static, Tab> {
    use low_view::fixtures::{self, Screen};
    let st = fixtures::screen(Screen::Agents);
    let state = st.session.expect("the agents screen's session");
    let dir = tmp(tag);
    let mut view = SessionUi::new(
        &snapshot(),
        Box::new(Recorder::default()),
        GuiOptions {
            theme: low_view::theme::low_dark(),
            themes_dir: dir.join("themes"),
            prefs: Default::default(),
            prefs_file: dir.join("ui.toml"),
            auto_allowed: false,
        },
    );
    view.set_embedded(true);
    view.state = state;
    let (w, h) = Screen::Agents.size();
    // A frame each 1/60 s: a double-click's two clicks fall within its 0.3 s.
    let mut harness = Harness::builder()
        .with_size(vec2(w, h))
        .with_max_steps(40)
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(
            |ui, t: &mut Tab| {
                let on = low_app::ui::frame::OnScreen {
                    view: &mut t.view,
                    term: None,
                    inspector: &mut t.inspector,
                    actions: &mut t.actions,
                    server_log: None,
                };
                let acts = low_app::ui::frame(ui, &t.model, &mut t.cache, Some(on));
                for a in acts {
                    let _ = low_view::app::reduce(&mut t.model, low_view::app::AppAction::Ui(a));
                }
                low_app::ui::end_frame(ui.ctx());
            },
            Tab {
                model: st.model,
                cache: Default::default(),
                view,
                inspector: Default::default(),
                actions: Vec::new(),
            },
        );
    harness.run_ok();
    harness
}

fn tab_sheet(h: &Harness<'_, Tab>) -> Option<String> {
    h.state().view.agent_sheet().map(|s| s.call().to_string())
}

/// In the Agents tab a click selects; "Open transcript" (the first of the foot's right
/// group), `T` with a sub-agent selected and a double-click on its row open the sheet. The
/// focus returns to the tree when it closes.
#[test]
fn open_transcript_t_and_a_double_click_in_the_agents_tab_open_the_sheet() {
    let mut h = agents_tab("tab");
    let key = format!("agent/{}", low_view::fixtures::AGENTS_WAITING);
    {
        let t = h.state_mut();
        t.inspector.agents.select(&t.view.state.agents, &key);
    }
    h.run_ok();
    assert_eq!(tab_sheet(&h), None, "selecting opens nothing");
    // "Open transcript" comes before "Show in chat" in the foot.
    let foot: Vec<String> = h
        .get_by_role_and_label(Role::Group, "Sub-agent: Check the lexer tests")
        .children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    let at = |name: &str| foot.iter().position(|b| b == name);
    assert!(at("Open transcript") < at("Show in chat"), "{foot:?}");
    h.get_by_role_and_label(Role::Button, "Open transcript")
        .click();
    h.run_ok();
    assert_eq!(
        tab_sheet(&h).as_deref(),
        Some(low_view::fixtures::AGENTS_WAITING)
    );
    h.key_press(egui::Key::Escape);
    h.run_ok();
    assert_eq!(tab_sheet(&h), None);

    // T with the tree focused; Esc gives the focus back to the tree.
    h.get_by_role_and_label(Role::Tree, "Sub-agents").focus();
    h.run_ok();
    h.key_press(egui::Key::T);
    h.run_ok();
    assert_eq!(
        tab_sheet(&h).as_deref(),
        Some(low_view::fixtures::AGENTS_WAITING)
    );
    h.key_press(egui::Key::Escape);
    h.run_ok();
    assert_eq!(tab_sheet(&h), None);
    assert_eq!(
        h.ctx.memory(|m| m.focused()),
        Some(low_app::ui::inspector::agents::tree_id()),
        "the focus is back on the tree"
    );

    // A click selects; a double-click opens.
    let row = h
        .get_by_role_and_label(Role::TreeItem, "Sub-agent: Find where tokens are made")
        .rect()
        .center();
    click_at(&mut h, row);
    assert_eq!(tab_sheet(&h), None);
    assert_eq!(
        h.state().inspector.agents.selected(),
        Some("agent/toolu_01")
    );
    // Well after that click (a double-click's delay is 0.3 s), two in a row.
    h.run_steps(30);
    h.event(egui::Event::PointerMoved(row));
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: row,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run_ok();
    assert_eq!(tab_sheet(&h).as_deref(), Some("toolu_01"));
}
