//! A sub-agent's `task` row and its relayed approval, and MCP tools' rows and cards, in the
//! egui app (docs/agents.md), driven headless through the accessibility tree. Run with
//! `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::vec2;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::{GuiOptions, OpSink, SessionUi};
use low_types::{
    ApprovalRequest, ContextMeter, Event, Message, ModelRef, Op, Origin, PermissionMode,
    PreviewKind, RequestId, SessionId, SessionInfo, SessionStats, Snapshot, TokenCount, ToolCall,
    ToolKind, ToolSummary, TranscriptItem,
};
use low_view::app::{InspectorTab, UiAction};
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
    let dir = tmp(tag);
    let options = GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    };
    let ui = SessionUi::new(&snapshot(), Box::new(Recorder::default()), options);
    Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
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
    h.get_by_role_and_label(Role::Button, "Sub-agent: List the crates")
        .click();
    h.run_ok();
    h.get_by_role_and_label(Role::Button, "Show in Agents")
        .click();
    h.run_ok();
    assert_eq!(
        h.state_mut().take_agent_shown().as_deref(),
        Some("toolu_a1")
    );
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
