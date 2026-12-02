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

#[test]
fn a_task_row_shows_its_steps_waits_for_its_sub_agents_approval_and_ends_with_its_totals() {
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
    assert_eq!(rows.len(), 1, "{rows:#?}");
    assert!(
        rows[0].starts_with("task Find the parser = running, bash cargo test · 0:0"),
        "the newest step and the time: {rows:#?}"
    );

    // Its sub-agent asks: the row waits, and the card says who asks.
    h.state_mut().apply(&Event::ApprovalRequested(request(
        7,
        ToolKind::Execute,
        "bash cargo test",
        Some("Find the parser"),
    )));
    h.run_ok();
    assert_eq!(
        tool_rows(&h)[0],
        "task Find the parser = waiting for approval"
    );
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
        "\nIt is in src/parse.rs:12.\n\nsub-agent log: ~/agents/a.jsonl\n",
    );
    finished(
        s,
        "t1",
        "task Find the parser",
        Some("3 steps · 12K tokens"),
        1500,
    );
    h.run_ok();
    assert_eq!(
        tool_rows(&h)[0],
        "task Find the parser = done, 3 steps · 12K tokens · 1.5 s"
    );
    assert!(
        h.query_by_value("From the sub-agent: Find the parser")
            .is_none()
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
