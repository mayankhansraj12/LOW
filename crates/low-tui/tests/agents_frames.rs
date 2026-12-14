//! The sub-agents in the terminal (the plan for parallel sub-agents, 4.8 and 6.6): the text
//! of the screen at each size, compared with `tests/fixtures/ui/tui/frames/agents-*.txt`
//! (`LOW_BLESS=1` writes them). The chat with a live batch, one waiting, and a second
//! request behind it (T1, T3, T5); the chat after a batch that ended with a failure and a
//! stop, opened, with the notices (T4, T6); one sub-agent live and then opened (T2); the
//! Agents screen live at its three layouts (T7 to T9), in ASCII (T10), after the turn
//! (T11), empty and too small (T12).
//!
//! The sub-agent's page over the screen (ui-spec.md 6.18, the terminal): its conversation
//! live, ended, queued and with its log gone, at 120 × 40, 80 × 24 and 60 × 16, in ASCII and
//! without colour (`agent-page-*.txt`); how it opens and goes back, its window held while
//! text streams, its keys, a request over it, and no frame while nothing is live.

use low_tui::{
    AgentSource, KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind, TuiOptions,
    TuiSession, UiPrefs,
};
use low_types::{
    AgentLimit, AgentNode, AgentPhase, AgentStatus, AgentStep, AgentStepState, ApprovalRequest,
    BlockKind, ContentBlock, ContextMeter, Event, ItemId, Level, LiveTurn, Message, ModelRef, Op,
    Origin, PermissionMode, PreviewKind, RequestId, ResultPart, Role, SessionId, SessionInfo,
    SessionStats, Snapshot, StopReason, ToolCall, ToolKind, ToolSummary, TranscriptItem, TurnStats,
};
use ratatui::{Terminal, backend::TestBackend};
use serde_json::json;
use std::cell::RefCell;
use std::path::{Path, PathBuf};

/// The time the frames are drawn at, Unix ms.
const NOW: u64 = 1_795_000_000_000;

fn ago(secs: u64) -> u64 {
    NOW - secs * 1000
}

fn frames() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ui/tui/frames")
}

fn check(name: &str, w: u16, h: u16, have: &str) {
    let path = frames().join(format!("{name}-{w}x{h}.txt"));
    if std::env::var_os("LOW_BLESS").is_some() {
        std::fs::write(&path, have).unwrap();
    }
    let want = std::fs::read_to_string(&path).unwrap_or_default();
    assert!(
        want == have,
        "{} differs; run LOW_BLESS=1 cargo test -p low-tui --test agents_frames\n{have}",
        path.display()
    );
}

fn snapshot(title: Option<&str>) -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("20261202-1405-p2m8xd".into()),
            cwd: "/work/lexer".into(),
            title: title.map(String::from),
            created: "now".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter {
            window: 200_000,
            used: 18_200,
            warn_at: 150_000,
            compact_at: 180_000,
            ..Default::default()
        },
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: PermissionMode::Ask,
        model: ModelRef::new("anthropic", "claude-opus-5-5"),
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

fn options(theme: low_view::Theme) -> TuiOptions {
    TuiOptions {
        theme,
        themes_dir: std::env::temp_dir(),
        prefs: UiPrefs::default(),
        prefs_file: std::env::temp_dir().join("low-agents-frames-prefs.toml"),
        auto_allowed: false,
        gui_available: false,
        intro: false,
    }
}

fn session(title: Option<&str>, events: &[Event]) -> TuiSession {
    session_in(low_view::theme::low_dark(), title, events)
}

fn session_in(theme: low_view::Theme, title: Option<&str>, events: &[Event]) -> TuiSession {
    let mut t = TuiSession::new(&snapshot(title), options(theme));
    t.set_clock(Some(NOW));
    for e in events {
        t.apply(e);
    }
    t
}

fn text(t: &mut TuiSession, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| t.draw(f)).unwrap();
    let buf = term.backend().buffer();
    let mut out = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

#[derive(Default)]
struct Sent(RefCell<Vec<Op>>);

impl low_tui::OpSender for Sent {
    fn send(&self, op: Op) {
        self.0.borrow_mut().push(op);
    }
}

// ---------------------------------------------------------------------------------------
// The sessions

fn item(id: u64, turn: u32, origin: Origin, message: Message) -> TranscriptItem {
    TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn,
        origin,
        message,
        tokens: Default::default(),
        shown: Default::default(),
    }
}

fn user(id: u64, turn: u32, text: &str) -> Event {
    Event::ItemCommitted(item(id, turn, Origin::User, Message::user_text(text)))
}

/// The answer that hands out `calls` (call, description, prompt).
fn tasks(id: u64, turn: u32, text: &str, calls: &[(&str, &str, &str)]) -> Event {
    let mut content = vec![ContentBlock::Text { text: text.into() }];
    content.extend(
        calls
            .iter()
            .map(|(call, what, prompt)| ContentBlock::ToolUse {
                id: (*call).into(),
                name: "task".into(),
                input: json!({"description": what, "prompt": prompt}),
                raw: None,
            }),
    );
    Event::ItemCommitted(item(
        id,
        turn,
        Origin::Assistant,
        Message::new(Role::Assistant, content),
    ))
}

fn started(call: &str, what: &str) -> Event {
    Event::ToolStarted {
        call: call.into(),
        name: "task".into(),
        title: format!("task {what}"),
        label: None,
    }
}

fn log(sub: &str) -> String {
    let home = std::env::home_dir().unwrap().display().to_string();
    format!("{home}/.local/state/low/sessions/srv/active/agents/{sub}.jsonl")
}

fn node(call: &str, turn: u32, what: &str) -> AgentNode {
    AgentNode {
        status: AgentStatus::Running,
        phase: Some(AgentPhase::Model),
        max_steps: Some(25),
        max_tokens: Some(300_000),
        session: Some(SessionId(format!("20261202-1412-{call}"))),
        log: Some(log(&format!("20261202-1412-{call}"))),
        ..AgentNode::queued(call, turn, what)
    }
}

fn step(call: &str, id: &str, title: &str, state: AgentStepState, detail: Option<&str>) -> Event {
    Event::AgentStep {
        call: call.into(),
        step: AgentStep {
            id: id.into(),
            title: title.into(),
            label: None,
            state,
            detail: detail.map(String::from),
            at_ms: ago(30),
            elapsed_ms: Some(40),
        },
    }
}

fn output(call: &str, text: &str) -> Event {
    Event::ToolOutput {
        call: call.into(),
        chunk: text.into(),
    }
}

fn finished(call: &str, what: &str, ok: bool, detail: &str, ms: u64) -> Event {
    Event::ToolFinished {
        call: call.into(),
        summary: ToolSummary {
            ok,
            title: format!("task {what}"),
            detail: Some(detail.into()),
            tokens: 160,
            elapsed_ms: ms,
            spilled: None,
            ..Default::default()
        },
    }
}

fn results(id: u64, turn: u32, parts: &[(&str, &str)]) -> Event {
    Event::ItemCommitted(item(
        id,
        turn,
        Origin::ToolResults,
        Message::new(
            Role::User,
            parts
                .iter()
                .map(|(call, text)| ContentBlock::ToolResult {
                    tool_use_id: (*call).into(),
                    content: vec![ResultPart::text(*text)],
                    is_error: false,
                })
                .collect(),
        ),
    ))
}

fn turn_finished(ms: u64) -> Event {
    Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats {
            wall_ms: ms,
            requests: 2,
            ..Default::default()
        },
    }
}

/// Turn 4: two sub-agents that finished.
fn turn_4() -> Vec<Event> {
    let done = |call: &str, what: &str, steps: u32, tokens: u64, from: u64, to: u64| AgentNode {
        status: AgentStatus::Done,
        phase: None,
        steps,
        actions: steps,
        tokens_in: tokens,
        tokens_out: 240,
        cost_usd: Some(0.012),
        started_ms: Some(ago(from)),
        ended_ms: Some(ago(to)),
        ..node(call, 4, what)
    };
    vec![
        user(
            1,
            4,
            "How are the crates laid out, and how many tests are there?",
        ),
        Event::TurnStarted { turn: 4 },
        tasks(
            2,
            4,
            "I'll look at both at once.",
            &[
                (
                    "toolu_a1",
                    "List the crates",
                    "List the crates of this workspace.",
                ),
                (
                    "toolu_a2",
                    "Count the tests",
                    "Count the tests in every crate.",
                ),
            ],
        ),
        started("toolu_a1", "List the crates"),
        started("toolu_a2", "Count the tests"),
        Event::Agent(done("toolu_a1", "List the crates", 3, 8000, 400, 370)),
        finished(
            "toolu_a1",
            "List the crates",
            true,
            "3 steps · 8K tok",
            30_000,
        ),
        Event::Agent(done("toolu_a2", "Count the tests", 5, 11_000, 400, 346)),
        finished(
            "toolu_a2",
            "Count the tests",
            true,
            "5 steps · 11K tok",
            54_000,
        ),
        results(
            3,
            4,
            &[
                (
                    "toolu_a1",
                    "There are four crates: lexer, parser, cli and docs.",
                ),
                (
                    "toolu_a2",
                    "There are 212 tests, 118 of them in the parser.",
                ),
            ],
        ),
        Event::ItemCommitted(item(
            4,
            4,
            Origin::Assistant,
            Message::assistant_text("Four crates and 212 tests, most of them in the parser."),
        )),
        turn_finished(61_000),
    ]
}

const BATCH: [(&str, &str, &str); 4] = [
    (
        "toolu_01",
        "Find where tokens are made",
        "Find where the lexer makes its tokens and where a number with a leading zero is refused.",
    ),
    (
        "toolu_02",
        "Check the lexer tests",
        "Run the lexer tests under tests/lexer.rs and say which fail and why. Name the failing assertions with file and line.",
    ),
    (
        "toolu_03",
        "Read the parser docs",
        "Read the parser's docs and say what they promise about comments.",
    ),
    (
        "toolu_04",
        "Summarise the open issues",
        "Summarise the open issues that mention the lexer or comments.",
    ),
];

fn approval(id: u64, call: &str, task: &str, title: &str, command: &str) -> Event {
    Event::ApprovalRequested(ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: call.into(),
            name: "bash".into(),
            input: json!({"command": command}),
        },
        kind: ToolKind::Execute,
        title: title.into(),
        label: None,
        preview: Some(command.into()),
        preview_kind: PreviewKind::Command,
        risk: Vec::new(),
        suggested_rule: Some("bash(cargo test*)".into()),
        scopes: Vec::new(),
        rules: vec!["bash(cargo test*)".into()],
        why: None,
        agent: Some(task.into()),
    })
}

/// Turn 6, live: a batch of four, one finding where tokens are made, one waiting for an
/// approval to run the lexer tests, one thinking and one queued (T7). With `second`, the
/// first asks too, so a request waits behind the one shown.
fn live(second: bool) -> Vec<Event> {
    let mut ev = turn_4();
    ev.extend([
        user(
            5,
            6,
            "The parser test tokens_after_comment fails about one run in five. Find out why.",
        ),
        Event::TurnStarted { turn: 6 },
        tasks(6, 6, "I'll look at four things at once.", &BATCH),
    ]);
    for (call, what, _) in BATCH {
        ev.push(started(call, what));
        ev.push(Event::Agent(AgentNode {
            status: AgentStatus::Queued,
            phase: None,
            ..node(call, 6, what)
        }));
    }
    ev.extend([
        Event::Agent(AgentNode {
            phase: Some(AgentPhase::Tool),
            step: Some("grep Token:: src".into()),
            steps: 3,
            actions: 4,
            tokens_in: 18_200,
            started_ms: Some(ago(42)),
            ..node("toolu_01", 6, BATCH[0].1)
        }),
        Event::Agent(AgentNode {
            phase: Some(AgentPhase::Thinking),
            steps: 2,
            actions: 2,
            tokens_in: 9600,
            started_ms: Some(ago(38)),
            ..node("toolu_03", 6, BATCH[2].1)
        }),
        step(
            "toolu_02",
            "c1",
            "glob tests/**/*.rs",
            AgentStepState::Done,
            Some("6 files"),
        ),
        step(
            "toolu_02",
            "c2",
            "read tests/lexer.rs:1-150",
            AgentStepState::Done,
            Some("1.4K tok"),
        ),
        step(
            "toolu_02",
            "c3",
            "bash cargo test lexer",
            AgentStepState::Waiting,
            None,
        ),
        approval(
            7,
            "toolu_02",
            BATCH[1].1,
            "bash cargo test lexer",
            "cargo test lexer",
        ),
        Event::Agent(AgentNode {
            status: AgentStatus::Waiting,
            phase: Some(AgentPhase::Tool),
            step: Some("bash cargo test lexer".into()),
            steps: 2,
            actions: 3,
            tokens_in: 12_400,
            tokens_out: 310,
            cost_usd: Some(0.0061),
            started_ms: Some(ago(40)),
            pending: vec![RequestId(7)],
            ..node("toolu_02", 6, BATCH[1].1)
        }),
    ]);
    if second {
        ev.push(approval(
            8,
            "toolu_01",
            BATCH[0].1,
            "bash cargo test number",
            "cargo test number",
        ));
    }
    ev
}

/// Turn 6, after it: three sub-agents, one done after 12 steps, one failed and one stopped
/// at its step limit (T11), and the notices of T6.
fn history() -> Vec<Event> {
    let mut ev = turn_4();
    let batch = &BATCH[..3];
    ev.extend([
        user(
            5,
            6,
            "The parser test tokens_after_comment fails about one run in five. Find out why.",
        ),
        Event::TurnStarted { turn: 6 },
        tasks(6, 6, "I'll look at three things at once.", batch),
    ]);
    for (call, what, _) in batch {
        ev.push(started(call, what));
        ev.push(Event::Agent(AgentNode {
            status: AgentStatus::Queued,
            phase: None,
            ..node(call, 6, what)
        }));
    }
    let steps: [(&str, AgentStepState, Option<&str>); 12] = [
        ("glob src/**/*.rs", AgentStepState::Done, Some("14 files")),
        ("grep Token:: src", AgentStepState::Done, Some("23 matches")),
        (
            "read src/lexer.rs:1-80",
            AgentStepState::Done,
            Some("1.2K tok"),
        ),
        (
            "grep next_token src",
            AgentStepState::Done,
            Some("4 matches"),
        ),
        (
            "read src/lexer.rs:80-160",
            AgentStepState::Done,
            Some("1.3K tok"),
        ),
        ("grep peek src", AgentStepState::Done, Some("9 matches")),
        ("read src/buffer.rs", AgentStepState::Done, Some("640 tok")),
        ("grep number src", AgentStepState::Done, Some("7 matches")),
        (
            "read src/lexer.rs:1-150",
            AgentStepState::Done,
            Some("1.6K tok"),
        ),
        (
            "read src/lexer/num.rs",
            AgentStepState::Failed,
            Some("not found"),
        ),
        (
            "read src/lexer/number.rs",
            AgentStepState::Done,
            Some("820 tok"),
        ),
        (
            "grep leading_zero src",
            AgentStepState::Done,
            Some("2 matches"),
        ),
    ];
    for (k, (title, state, detail)) in steps.into_iter().enumerate() {
        ev.push(step("toolu_01", &format!("s{k}"), title, state, detail));
    }
    let report = "Tokens are made in src/lexer.rs:88 (Lexer::next_token). Numbers go through \
                  src/lexer/number.rs:12, which is where a leading zero is refused.";
    let lines: Vec<&str> = steps.iter().map(|(t, _, _)| *t).collect();
    let text = format!(
        "{}\n\n{report}\n\nsub-agent log: {}\n",
        lines.join("\n"),
        log("20261202-1412-toolu_01")
    );
    ev.extend([
        Event::Agent(AgentNode {
            status: AgentStatus::Done,
            phase: None,
            steps: 12,
            actions: 12,
            tokens_in: 48_000,
            tokens_out: 1100,
            cost_usd: Some(0.021),
            started_ms: Some(ago(80)),
            ended_ms: Some(ago(48)),
            ..node("toolu_01", 6, BATCH[0].1)
        }),
        output("toolu_01", &text),
        finished("toolu_01", BATCH[0].1, true, "12 steps · 48K tok", 32_000),
        Event::Notice {
            level: Level::Warn,
            text: "The provider is limiting requests. Sub-agents now run 2 at a time and wait \
                   before they retry."
                .into(),
        },
        Event::Agent(AgentNode {
            status: AgentStatus::Failed,
            phase: None,
            steps: 3,
            actions: 3,
            tokens_in: 9_000,
            started_ms: Some(ago(79)),
            ended_ms: Some(ago(31)),
            error: Some("the provider limited requests".into()),
            ..node("toolu_02", 6, BATCH[1].1)
        }),
        finished("toolu_02", BATCH[1].1, false, "failed", 48_000),
        Event::Agent(AgentNode {
            status: AgentStatus::Stopped,
            phase: None,
            steps: 25,
            actions: 25,
            tokens_in: 61_000,
            started_ms: Some(ago(80)),
            ended_ms: Some(ago(8)),
            limit: Some(AgentLimit::Steps(25)),
            ..node("toolu_03", 6, BATCH[2].1)
        }),
        finished("toolu_03", BATCH[2].1, false, "stopped", 72_000),
        Event::Notice {
            level: Level::Warn,
            text: "Sub-agents stopped: this turn reached its limit of 1M input tokens for \
                   sub-agents. Change it in Settings › Advanced › Sub-agents."
                .into(),
        },
        results(
            7,
            6,
            &[
                ("toolu_01", report),
                ("toolu_02", "failed: the provider limited requests"),
                ("toolu_03", "stopped at the step limit of 25"),
            ],
        ),
        Event::ItemCommitted(item(
            8,
            6,
            Origin::Assistant,
            Message::assistant_text("The leading zero is refused in src/lexer/number.rs:12."),
        )),
        turn_finished(84_000),
    ]);
    ev
}

/// One sub-agent, live: three of its steps so far (T2).
fn one_live() -> Vec<Event> {
    let (call, what, prompt) = BATCH[0];
    let mut ev = vec![
        user(1, 1, "Where are tokens made?"),
        Event::TurnStarted { turn: 1 },
        tasks(
            2,
            1,
            "I'll hand that to a sub-agent.",
            &[(call, what, prompt)],
        ),
        started(call, what),
        Event::Agent(AgentNode {
            phase: Some(AgentPhase::Tool),
            step: Some("read src/lexer.rs:1-150".into()),
            steps: 3,
            actions: 3,
            tokens_in: 12_000,
            started_ms: Some(ago(12)),
            ..node(call, 1, what)
        }),
    ];
    ev.extend([
        step(
            call,
            "s1",
            "glob src/**/*.rs",
            AgentStepState::Done,
            Some("14 files"),
        ),
        step(
            call,
            "s2",
            "grep Token:: src",
            AgentStepState::Done,
            Some("23 matches"),
        ),
        step(
            call,
            "s3",
            "read src/lexer.rs:1-150",
            AgentStepState::Running,
            None,
        ),
    ]);
    ev
}

// ---------------------------------------------------------------------------------------
// The chat

#[test]
fn the_chat_with_a_live_batch_one_waiting_and_a_second_request() {
    for (w, h) in [(120, 40), (80, 24)] {
        let mut t = session(Some("Fix flaky parser test"), &live(true));
        let s = text(&mut t, w, h);
        // T1: the counts, no clock while one waits, the key to the screen.
        assert!(
            s.contains("◆ 2 sub-agents working · 1 waiting for you · 1 queued   ctrl+g agents"),
            "{s}"
        );
        // T5: who asks, and the line about the request behind it.
        assert!(
            s.contains("From the sub-agent: Check the lexer tests"),
            "{s}"
        );
        assert!(s.contains("1 more waiting · tab shows the next"), "{s}");
        check("agents-chat-live", w, h, &s);
    }
    // Tab shows the next request without answering the first.
    let mut t = session(Some("Fix flaky parser test"), &live(true));
    let sent = Sent::default();
    t.on_key(key(KeyCode::Tab), &sent);
    assert!(sent.0.borrow().is_empty());
    let s = text(&mut t, 120, 40);
    assert!(
        s.contains("From the sub-agent: Find where tokens are made"),
        "{s}"
    );
    assert!(s.contains("$ cargo test number"), "{s}");
    // `y` answers the request shown; the other one is shown next.
    t.on_key(key(KeyCode::Char('y')), &sent);
    assert!(
        matches!(sent.0.borrow().as_slice(), [Op::Approval { request, .. }] if *request == RequestId(8)),
        "{:?}",
        sent.0.borrow()
    );
    let s = text(&mut t, 120, 40);
    assert!(
        s.contains("From the sub-agent: Check the lexer tests"),
        "{s}"
    );
    assert!(!s.contains("more waiting"), "{s}");
}

#[test]
fn the_chat_after_a_batch_that_failed_and_stopped_opened_with_its_notices() {
    for (w, h) in [(120, 40), (80, 24)] {
        let mut t = session(Some("Fix flaky parser test"), &history());
        let folded = text(&mut t, w, h);
        assert!(
            folded.contains("✗ 3 sub-agents") && folded.contains("1 done · 1 failed · 1 stopped"),
            "{folded}"
        );
        assert!(
            folded.contains("! The provider is limiting requests."),
            "{folded}"
        );
        // Ctrl+O opens it: a line per sub-agent (T4).
        t.on_key(ctrl('o'), &Sent::default());
        let s = text(&mut t, w, h);
        assert!(
            s.contains("✓ Find where tokens are made · 12 steps · 48K tok · 32.0 s"),
            "{s}"
        );
        assert!(
            s.contains("✗ Check the lexer tests · failed · the provider limited requests"),
            "{s}"
        );
        assert!(
            s.contains("– Read the parser docs · stopped · step limit of 25"),
            "{s}"
        );
        check("agents-chat-ended", w, h, &s);
    }
}

#[test]
fn one_sub_agent_live_then_done_and_opened() {
    for (w, h) in [(120, 40), (80, 24)] {
        let mut t = session(None, &one_live());
        let s = text(&mut t, w, h);
        assert!(
            s.contains("● Sub-agent · Find where tokens are made"),
            "{s}"
        );
        assert!(
            s.contains("1 sub-agent working · read src/lexer.rs:1-150 · "),
            "{s}"
        );
        check("agents-chat-one", w, h, &s);
    }
    // Done, it folds to its line; Ctrl+O shows its report and its log.
    let (call, what, _) = BATCH[0];
    let mut ev = one_live();
    let report = "Tokens are made in src/lexer.rs:88 (Lexer::next_token).";
    ev.extend([
        Event::Agent(AgentNode {
            status: AgentStatus::Done,
            phase: None,
            steps: 12,
            actions: 12,
            tokens_in: 48_000,
            started_ms: Some(ago(44)),
            ended_ms: Some(ago(12)),
            ..node(call, 1, what)
        }),
        output(
            call,
            &format!(
                "glob src/**/*.rs\n\n{report}\n\nsub-agent log: {}\n",
                log("20261202-1412-toolu_01")
            ),
        ),
        finished(call, what, true, "12 steps · 48K tok", 32_000),
        turn_finished(40_000),
    ]);
    let mut t = session(None, &ev);
    let s = text(&mut t, 80, 24);
    assert!(
        s.contains("○ Sub-agent · Find where tokens are made")
            && s.contains("12 steps · 48K tok · 0:32"),
        "{s}"
    );
    t.on_key(ctrl('o'), &Sent::default());
    let s = text(&mut t, 80, 24);
    assert!(s.contains(&format!("│     {report}")), "{s}");
    assert!(
        s.contains("│     sub-agent log: ~/.local/state/low/…/agents/20261202-1412-toolu_01.jsonl"),
        "{s}"
    );
}

// ---------------------------------------------------------------------------------------
// The Agents screen

/// The live session with the screen open on the sub-agent that waits, its steps open.
fn live_screen() -> TuiSession {
    let mut t = session(Some("Fix flaky parser test"), &live(false));
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    assert!(t.agents_open());
    t.on_key(key(KeyCode::Right), &none);
    t
}

#[test]
fn the_screen_live_with_the_request_over_it() {
    let mut t = live_screen();
    for (w, h) in [(120, 40), (80, 24)] {
        let s = text(&mut t, w, h);
        assert!(s.contains("Allow bash cargo test lexer?"), "{s}");
        check("agents-box", w, h, &s);
    }
    // The box takes `y` and the rest first; the arrows and `q` go on to the tree.
    let sent = Sent::default();
    t.on_key(key(KeyCode::Down), &sent);
    assert!(sent.0.borrow().is_empty() && t.agents_open());
}

#[test]
fn the_screen_without_a_request_at_each_size_and_in_ascii() {
    // The request is answered: the screen is whole.
    let mut t = live_screen();
    let sent = Sent::default();
    t.on_key(key(KeyCode::Char('y')), &sent);
    assert!(
        matches!(sent.0.borrow().as_slice(), [Op::Approval { request, .. }] if *request == RequestId(7))
    );
    assert!(t.agents_open(), "the screen stays open");
    for (w, h) in [(120, 40), (100, 24), (80, 24), (56, 16)] {
        let s = text(&mut t, w, h);
        check("agents", w, h, &s);
    }
    let s = text(&mut t, 100, 24);
    assert!(s.contains(" Agents · Fix flaky parser test"), "{s}");
    assert!(s.contains("2 working · 1 waiting · 1 queued"), "{s}");
    assert!(
        s.contains("▌├─◆ Check the lexer tests · waiting for …"),
        "{s}"
    );
    assert!(s.contains("0:40 · 12.4K tok │"), "{s}");
    assert!(s.contains("Steps                       2 of 25"), "{s}");
    // `l` copies the log's path and says so.
    t.on_key(key(KeyCode::Char('l')), &sent);
    assert_eq!(
        t.take_request(),
        Some(low_tui::Request::Copy(log("20261202-1412-toolu_02")))
    );
    let s = text(&mut t, 100, 24);
    assert!(
        s.lines()
            .last()
            .unwrap()
            .starts_with(" Copied the log's path."),
        "{s}"
    );
    // The tree alone: Enter shows the selected row's details as a page; Esc goes back.
    text(&mut t, 56, 16);
    t.on_key(key(KeyCode::Enter), &sent);
    let s = text(&mut t, 56, 16);
    assert!(s.contains(" Task") && !s.contains("▸ Turn 4"), "{s}");
    check("agents-page", 56, 16, &s);
    t.on_key(key(KeyCode::Esc), &sent);
    let s = text(&mut t, 56, 16);
    assert!(s.contains("▸ Turn 4") && t.agents_open(), "{s}");
    // T10: ASCII.
    t.set_ascii(true);
    let s = text(&mut t, 80, 24);
    assert!(s.is_ascii(), "{s}");
    assert!(s.contains(" Agents - Fix flaky parser test"), "{s}");
    assert!(
        s.contains(">|-! Check the lexer tests - waiting for approval"),
        "{s}"
    );
    check("agents-ascii", 80, 24, &s);
}

#[test]
fn the_screen_after_the_turn() {
    let mut t = session(Some("Fix flaky parser test"), &history());
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    // The first sub-agent: open its steps.
    t.on_key(key(KeyCode::Right), &none);
    for (w, h) in [(120, 40), (100, 24), (80, 24)] {
        let s = text(&mut t, w, h);
        assert!(s.contains("5 sub-agents in 2 turns"), "{s}");
        // Nothing is live: no `s`.
        assert!(!s.contains(" s stop"), "{s}");
        check("agents-history", w, h, &s);
    }
}

#[test]
fn the_screen_empty_and_too_small() {
    let mut t = session(Some("Fix flaky parser test"), &[]);
    t.on_paste("/agents");
    t.on_key(key(KeyCode::Enter), &Sent::default());
    assert!(t.agents_open());
    for (w, h) in [(120, 40), (80, 24)] {
        let s = text(&mut t, w, h);
        assert!(s.contains("No sub-agents yet"), "{s}");
        check("agents-empty", w, h, &s);
    }
    // A model not offered sub-agents says why (4.9), in the apps' words.
    for (off, title, line) in [
        (
            low_types::AgentsOff::Model,
            low_view::words::AGENTS_OFF_MODEL,
            "does not offer it sub-agents",
        ),
        (
            low_types::AgentsOff::Off,
            low_view::words::AGENTS_OFF,
            "Settings › Advanced › Sub-agents",
        ),
    ] {
        let mut snap = snapshot(Some("Fix flaky parser test"));
        snap.agents_off = Some(off);
        let mut t = TuiSession::new(&snap, options(low_view::theme::low_dark()));
        t.set_clock(Some(NOW));
        t.on_paste("/agents");
        t.on_key(key(KeyCode::Enter), &Sent::default());
        let s = text(&mut t, 120, 40);
        assert!(s.contains(title) && s.contains(line), "{s}");
        assert!(!s.contains("No sub-agents yet"), "{s}");
    }
    let mut t = live_screen();
    let s = text(&mut t, 39, 9);
    assert!(s.starts_with(" Make the terminal larger for Agents"), "{s}");
    check("agents-small", 39, 9, &s);
    // Esc goes back to the chat.
    t.on_key(key(KeyCode::Char('q')), &Sent::default());
    assert!(!t.agents_open());
}

// ---------------------------------------------------------------------------------------
// The sub-agent's page (ui-spec.md 6.18, the terminal)

const SIZES: [(u16, u16); 3] = [(120, 40), (80, 24), (60, 16)];

fn uses(id: u64, text: &str, calls: &[(&str, &str, serde_json::Value)]) -> TranscriptItem {
    let mut content = vec![ContentBlock::Text { text: text.into() }];
    content.extend(
        calls
            .iter()
            .map(|(call, name, input)| ContentBlock::ToolUse {
                id: (*call).into(),
                name: (*name).into(),
                input: input.clone(),
                raw: None,
            }),
    );
    item(
        id,
        1,
        Origin::Assistant,
        Message::new(Role::Assistant, content),
    )
}

fn result(id: u64, call: &str, text: &str) -> TranscriptItem {
    item(
        id,
        1,
        Origin::ToolResults,
        Message::new(
            Role::User,
            vec![ContentBlock::ToolResult {
                tool_use_id: call.into(),
                content: vec![ResultPart::text(text)],
                is_error: false,
            }],
        ),
    )
}

/// The first sub-agent's own session as the embedder finds it: its task, a search and a
/// read; `live`, its answer streaming, else its answer.
fn child(live: bool) -> Snapshot {
    let mut snap = snapshot(None);
    snap.session.id = SessionId("20261202-1412-toolu_01".into());
    snap.items = vec![
        item(1, 1, Origin::User, Message::user_text(BATCH[0].2)),
        uses(
            2,
            "I'll search the lexer first.",
            &[("c1", "grep", json!({"pattern": "Token::", "path": "src"}))],
        ),
        result(
            3,
            "c1",
            "src/lexer.rs:88:        Token::new(kind, span)\nsrc/lexer/number.rs:12:    Token::number(text)",
        ),
        uses(
            4,
            "",
            &[(
                "c2",
                "read",
                json!({"path": "src/lexer.rs", "offset": 1, "limit": 150}),
            )],
        ),
        result(5, "c2", "fn next_token(&mut self) -> Token {"),
    ];
    let answer = "The tokens are made in two places: `Lexer::next_token` (src/lexer.rs:88) and";
    if live {
        snap.busy = true;
        snap.live = Some(LiveTurn {
            turn: 1,
            text: answer.into(),
            ..Default::default()
        });
    } else {
        snap.items.push(item(
            6,
            1,
            Origin::Assistant,
            Message::assistant_text(format!(
                "{answer} `number::read` (src/lexer/number.rs:12), which is where a leading \
                 zero is refused."
            )),
        ));
    }
    snap
}

/// The live screen with its request answered, and `t` on the first sub-agent: its page,
/// its conversation so far as the embedder found it.
fn live_page(theme: low_view::Theme) -> TuiSession {
    let mut t = session_in(theme, Some("Fix flaky parser test"), &live(false));
    let sent = Sent::default();
    t.on_key(ctrl('g'), &sent);
    t.on_key(key(KeyCode::Char('y')), &sent);
    t.on_key(key(KeyCode::Up), &sent);
    t.on_key(key(KeyCode::Char('t')), &sent);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_01"));
    t.agent_opened("toolu_01", AgentSource::Live(Box::new(child(true))));
    t
}

/// After the turn: the first sub-agent's page, its conversation read from its log.
fn ended_page(theme: low_view::Theme) -> TuiSession {
    let mut t = session_in(theme, Some("Fix flaky parser test"), &history());
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    t.on_key(key(KeyCode::Char('t')), &none);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_01"));
    t.agent_opened("toolu_01", AgentSource::Saved(Box::new(child(false))));
    t
}

/// The live screen: the queued sub-agent's page.
fn queued_page(theme: low_view::Theme) -> TuiSession {
    let mut t = session_in(theme, Some("Fix flaky parser test"), &live(false));
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    t.on_key(key(KeyCode::Char('y')), &none);
    t.on_key(key(KeyCode::Down), &none);
    t.on_key(key(KeyCode::Down), &none);
    t.on_key(key(KeyCode::Char('t')), &none);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_04"));
    t.agent_opened("toolu_04", AgentSource::NotStarted);
    t
}

/// After the turn: the stopped sub-agent's page, its log gone.
fn missing_page(theme: low_view::Theme) -> TuiSession {
    let mut t = session_in(theme, Some("Fix flaky parser test"), &history());
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    t.on_key(key(KeyCode::Down), &none);
    t.on_key(key(KeyCode::Down), &none);
    t.on_key(key(KeyCode::Char('t')), &none);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_03"));
    t.agent_opened("toolu_03", AgentSource::Missing);
    t
}

type Page = fn(low_view::Theme) -> TuiSession;

const PAGES: [(&str, Page); 4] = [
    ("live", live_page),
    ("ended", ended_page),
    ("queued", queued_page),
    ("missing", missing_page),
];

#[test]
fn the_page_live_ended_queued_and_missing_at_each_size() {
    for (name, page) in PAGES {
        let mut t = page(low_view::theme::low_dark());
        for (w, h) in SIZES {
            let s = text(&mut t, w, h);
            check(&format!("agent-page-{name}"), w, h, &s);
        }
    }
    let s = text(&mut live_page(low_view::theme::low_dark()), 120, 40);
    assert!(
        s.starts_with(" Agents › Find where tokens are made   1 of 4"),
        "{s}"
    );
    assert!(
        s.lines()
            .next()
            .unwrap()
            .ends_with("● live · 0:42 · 3 of 25 steps · 18.2K of 300K tok"),
        "{s}"
    );
    assert!(s.contains("› Find where the lexer makes its tokens"), "{s}");
    assert!(s.contains("The tokens are made in two places"), "{s}");
    assert!(s.contains("s stop this sub-agent"), "{s}");
    let s = text(&mut ended_page(low_view::theme::low_dark()), 120, 40);
    assert!(s.lines().next().unwrap().contains("✓ done · 0:32"), "{s}");
    assert!(
        s.contains("which is where a leading zero is refused"),
        "{s}"
    );
    assert!(!s.contains(" s stop"), "{s}");
    let s = text(&mut queued_page(low_view::theme::low_dark()), 80, 24);
    assert!(s.contains("◷ Queued"), "{s}");
    assert!(
        s.contains("It starts when another sub-agent finishes."),
        "{s}"
    );
    let s = text(&mut missing_page(low_view::theme::low_dark()), 80, 24);
    assert!(s.contains("Its conversation is not shown"), "{s}");
    // `l` has no log to copy.
    assert!(!s.contains("l log path") && !s.contains("l copy"), "{s}");
}

#[test]
fn the_page_in_ascii_and_without_colour() {
    for (name, page) in PAGES {
        let mut t = page(low_view::theme::low_dark());
        t.set_ascii(true);
        let s = text(&mut t, 80, 24);
        assert!(s.is_ascii(), "{name}\n{s}");
        check(&format!("agent-page-{name}-ascii"), 80, 24, &s);
        // `NO_COLOR`: the terminal's own colours everywhere, every state still in words.
        let mut t = page(low_view::theme::mono());
        for (w, h) in SIZES {
            let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
            term.draw(|f| t.draw(f)).unwrap();
            let buf = term.backend().buffer();
            for y in 0..h {
                for x in 0..w {
                    let c = &buf[(x, y)];
                    assert!(
                        c.fg == ratatui::style::Color::Reset
                            && c.bg == ratatui::style::Color::Reset,
                        "{name} {w}x{h} ({x}, {y}) {c:?}"
                    );
                }
            }
        }
    }
    let s = text(&mut live_page(low_view::theme::low_dark()), 39, 9);
    assert!(s.starts_with(" Make the terminal larger for Agents"), "{s}");
}

#[test]
fn t_and_enter_open_the_page_and_esc_q_and_left_go_back_to_the_same_row() {
    for back in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Left] {
        let mut t = session(Some("Fix flaky parser test"), &history());
        let none = Sent::default();
        t.on_key(ctrl('g'), &none);
        t.on_key(key(KeyCode::Down), &none);
        let tree = text(&mut t, 120, 40);
        assert!(tree.contains("▌├─✗ Check the lexer tests"), "{tree}");
        assert!(tree.contains("t transcript"), "{tree}");
        t.on_key(key(KeyCode::Char('t')), &none);
        assert_eq!(t.agent_page(), Some("toolu_02"));
        assert_eq!(t.take_agent_request().as_deref(), Some("toolu_02"));
        // Until the embedder answers: the head at once, "Loading" under it.
        let s = text(&mut t, 120, 40);
        assert!(
            s.starts_with(" Agents › Check the lexer tests   2 of 3"),
            "{s}"
        );
        assert!(s.contains("Loading"), "{s}");
        t.agent_opened("toolu_02", AgentSource::Saved(Box::new(child(false))));
        let s = text(&mut t, 120, 40);
        assert!(s.contains("✗ failed"), "{s}");
        t.on_key(key(back), &none);
        assert!(t.agent_page().is_none() && t.agents_open(), "{back:?}");
        assert!(t.take_agent_closed());
        assert!(!t.take_agent_closed(), "said once");
        assert_eq!(text(&mut t, 120, 40), tree, "{back:?}");
    }
    // The tree alone: Enter shows the details, Enter on them the conversation, and Esc goes
    // back to the tree.
    let mut t = session(Some("Fix flaky parser test"), &history());
    let none = Sent::default();
    t.on_key(ctrl('g'), &none);
    let tree = text(&mut t, 56, 16);
    t.on_key(key(KeyCode::Enter), &none);
    let s = text(&mut t, 56, 16);
    assert!(s.contains("Enter transcript"), "{s}");
    t.on_key(key(KeyCode::Enter), &none);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_01"));
    t.agent_opened("toolu_01", AgentSource::Saved(Box::new(child(false))));
    let s = text(&mut t, 56, 16);
    assert!(s.starts_with(" Agents › Find where tokens are…"), "{s}");
    t.on_key(key(KeyCode::Esc), &none);
    assert_eq!(text(&mut t, 56, 16), tree);
    // A row with no sub-agent opens nothing.
    t.on_key(key(KeyCode::Up), &none);
    t.on_key(key(KeyCode::Char('t')), &none);
    assert!(t.agent_page().is_none() && t.take_agent_request().is_none());
}

/// The live page with a long answer streaming, enough to scroll.
fn streaming(t: &mut TuiSession, from: usize, n: usize) {
    for i in from..from + n {
        t.agent_event(
            "toolu_01",
            &Event::TextDelta {
                index: 0,
                text: format!("\n\nLine {i} of what it found."),
            },
        );
    }
}

/// The body's first line, under the head and its rule.
fn first_body_line(s: &str) -> String {
    s.lines().nth(2).unwrap().to_string()
}

#[test]
fn a_held_page_stays_while_text_streams() {
    let mut t = live_page(low_view::theme::low_dark());
    let none = Sent::default();
    streaming(&mut t, 0, 30);
    let s = text(&mut t, 80, 24);
    assert!(s.contains("Line 29 of what it found."), "{s}");
    assert!(!s.contains("lines below"), "{s}");
    // Up a page and a line: held.
    t.on_key(key(KeyCode::PageUp), &none);
    t.on_key(key(KeyCode::Char('k')), &none);
    let held = text(&mut t, 80, 24);
    assert!(held.contains("lines below · End"), "{held}");
    assert!(held.contains("End latest"), "{held}");
    let top = first_body_line(&held);
    // Twenty more paragraphs: the window does not move, the label counts them.
    streaming(&mut t, 30, 20);
    let s = text(&mut t, 80, 24);
    assert_eq!(first_body_line(&s), top, "{s}");
    assert!(!s.contains("Line 49 of"), "{s}");
    // The wheel moves it too.
    t.on_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        },
        &none,
    );
    assert_ne!(first_body_line(&text(&mut t, 80, 24)), top);
    // So does the apps' scroll input; End follows the end again.
    let wheeled = first_body_line(&text(&mut t, 80, 24));
    t.on_scroll(-1);
    assert_ne!(first_body_line(&text(&mut t, 80, 24)), wheeled);
    t.on_key(key(KeyCode::End), &none);
    let s = text(&mut t, 80, 24);
    assert!(s.contains("Line 49 of what it found."), "{s}");
    assert!(!s.contains("lines below"), "{s}");
    // Home: its task at the top.
    t.on_key(key(KeyCode::Home), &none);
    let s = text(&mut t, 80, 24);
    assert!(s.contains("› Find where the lexer"), "{s}");
}

#[test]
fn s_c_l_and_the_brackets_on_the_page() {
    let mut t = live_page(low_view::theme::low_dark());
    let sent = Sent::default();
    // `s` stops it, and says so.
    t.on_key(key(KeyCode::Char('s')), &sent);
    assert_eq!(
        sent.0.borrow().as_slice(),
        &[Op::StopAgent {
            call: "toolu_01".into()
        }]
    );
    let s = text(&mut t, 120, 40);
    assert!(
        s.lines()
            .last()
            .unwrap()
            .starts_with(" Stopped Find where tokens are made."),
        "{s}"
    );
    // `l` copies its log's path.
    t.on_key(key(KeyCode::Char('l')), &sent);
    assert_eq!(
        t.take_request(),
        Some(low_tui::Request::Copy(log("20261202-1412-toolu_01")))
    );
    let s = text(&mut t, 120, 40);
    assert!(
        s.lines()
            .last()
            .unwrap()
            .starts_with(" Copied the log's path."),
        "{s}"
    );
    // `]`: the next sub-agent of the turn; the one before stops being followed.
    t.on_key(key(KeyCode::Char(']')), &sent);
    assert!(t.take_agent_closed());
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_02"));
    assert_eq!(t.agent_page(), Some("toolu_02"));
    let s = text(&mut t, 120, 40);
    assert!(
        s.starts_with(" Agents › Check the lexer tests   2 of 4"),
        "{s}"
    );
    // An answer for the page left is dropped.
    t.agent_opened("toolu_01", AgentSource::Live(Box::new(child(true))));
    assert!(text(&mut t, 120, 40).contains("Loading"));
    // `[` twice: the first, then nothing before it.
    t.on_key(key(KeyCode::Char('[')), &sent);
    assert!(t.take_agent_closed());
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_01"));
    t.on_key(key(KeyCode::Char('[')), &sent);
    assert!(!t.take_agent_closed() && t.take_agent_request().is_none());
    assert_eq!(t.agent_page(), Some("toolu_01"));
    // `]` to the second, then back to the tree: on its row.
    t.on_key(key(KeyCode::Char(']')), &sent);
    t.on_key(key(KeyCode::Esc), &sent);
    let s = text(&mut t, 120, 40);
    assert!(s.contains("▌├─◆ Check the lexer tests"), "{s}");
    // `c`: the chat, at its row; the page and the screen close.
    t.on_key(key(KeyCode::Char('t')), &sent);
    t.on_key(key(KeyCode::Char('c')), &sent);
    assert!(!t.agents_open() && t.agent_page().is_none());
    assert!(t.take_agent_closed());
    // Ctrl+T shows reasoning there as in the chat.
    let mut t = live_page(low_view::theme::low_dark());
    let shown = t.state().show_thinking;
    t.on_key(ctrl('t'), &sent);
    assert_ne!(t.state().show_thinking, shown);
    assert_eq!(t.agent_page(), Some("toolu_01"));
}

#[test]
fn a_request_drawn_over_the_page_takes_its_keys_first() {
    let mut t = session(Some("Fix flaky parser test"), &live(true));
    let sent = Sent::default();
    t.on_key(ctrl('g'), &sent);
    // The box does not take ↑ or `t` (it offers no "allow the tool"): the tree does.
    t.on_key(key(KeyCode::Up), &sent);
    t.on_key(key(KeyCode::Char('t')), &sent);
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_01"));
    t.agent_opened("toolu_01", AgentSource::Live(Box::new(child(true))));
    assert!(sent.0.borrow().is_empty());
    let s = text(&mut t, 120, 40);
    assert!(s.starts_with(" Agents › Find where tokens are made"), "{s}");
    assert!(s.contains("Allow bash cargo test lexer?"), "{s}");
    check("agent-page-box", 120, 40, &s);
    // `]` steps through the requests, not the sub-agents.
    t.on_key(key(KeyCode::Char(']')), &sent);
    assert!(t.take_agent_request().is_none() && !t.take_agent_closed());
    assert_eq!(t.agent_page(), Some("toolu_01"));
    let s = text(&mut t, 120, 40);
    assert!(s.contains("$ cargo test number"), "{s}");
    // `y` answers the request shown; the page stays.
    t.on_key(key(KeyCode::Char('y')), &sent);
    assert!(
        matches!(sent.0.borrow().as_slice(), [Op::Approval { request, .. }] if *request == RequestId(8)),
        "{:?}",
        sent.0.borrow()
    );
    assert_eq!(t.agent_page(), Some("toolu_01"));
    // `q` is not the box's: back to the tree.
    t.on_key(key(KeyCode::Char('q')), &sent);
    assert!(t.agent_page().is_none() && t.agents_open());
}

#[test]
fn a_finished_sub_agent_s_page_never_asks_for_a_frame() {
    let mut t = ended_page(low_view::theme::low_dark());
    assert!(!t.state().busy);
    assert!(!t.tick(), "nothing live: no frame");
    let before = text(&mut t, 80, 24);
    // Another sub-agent's event is not this page's.
    t.agent_event(
        "toolu_02",
        &Event::TextDelta {
            index: 0,
            text: "elsewhere".into(),
        },
    );
    assert!(!t.tick());
    assert_eq!(text(&mut t, 80, 24), before);
    assert!(t.take_agent_request().is_none(), "asked once");
    // While its sub-agent works, the page moves.
    let mut t = live_page(low_view::theme::low_dark());
    assert!(t.tick());
}

#[test]
fn a_queued_page_attaches_by_itself_once_its_sub_agent_starts() {
    let mut t = queued_page(low_view::theme::low_dark());
    assert!(t.take_agent_request().is_none());
    // Another sub-agent's news asks nothing.
    t.apply(&Event::Agent(AgentNode {
        steps: 4,
        ..node("toolu_03", 6, BATCH[2].1)
    }));
    assert!(t.take_agent_request().is_none());
    t.apply(&Event::Agent(AgentNode {
        started_ms: Some(ago(1)),
        ..node("toolu_04", 6, BATCH[3].1)
    }));
    assert_eq!(t.take_agent_request().as_deref(), Some("toolu_04"));
    let s = text(&mut t, 80, 24);
    assert!(s.contains("Loading") && !s.contains("Queued"), "{s}");
}

#[test]
fn the_page_says_once_that_its_sub_agent_ended() {
    let mut t = live_page(low_view::theme::low_dark());
    t.agent_event(
        "toolu_01",
        &Event::BlockStart {
            index: 0,
            kind: BlockKind::Text,
            note: false,
        },
    );
    t.apply(&Event::Agent(AgentNode {
        status: AgentStatus::Done,
        phase: None,
        steps: 5,
        actions: 5,
        tokens_in: 21_000,
        started_ms: Some(ago(42)),
        ended_ms: Some(ago(0)),
        ..node("toolu_01", 6, BATCH[0].1)
    }));
    let s = text(&mut t, 120, 40);
    assert!(s.lines().next().unwrap().contains("✓ done"), "{s}");
    assert_eq!(s.lines().last().unwrap(), " Sub-agent finished", "{s}");
    // Said once: the next key's line is the keys again, without `s`.
    t.on_key(key(KeyCode::Down), &Sent::default());
    let s = text(&mut t, 120, 40);
    let last = s.lines().last().unwrap();
    assert!(
        last.contains("Esc back") && !last.contains(" s stop"),
        "{s}"
    );
    t.apply(&Event::Agent(AgentNode {
        status: AgentStatus::Done,
        phase: None,
        ..node("toolu_01", 6, BATCH[0].1)
    }));
    assert!(!text(&mut t, 120, 40).contains("Sub-agent finished"));
}

#[test]
fn a_rewind_that_takes_the_sub_agent_away_closes_its_page() {
    let mut t = ended_page(low_view::theme::low_dark());
    // Another turn's news keeps it.
    t.apply(&Event::Notice {
        level: Level::Info,
        text: "a note".into(),
    });
    assert_eq!(t.agent_page(), Some("toolu_01"));
    // Back to before turn 6: its sub-agents are gone, and so is the page.
    t.apply(&Event::Rewound { to: ItemId(5) });
    assert!(t.agent_page().is_none() && t.agents_open());
    assert!(t.take_agent_closed());
    let s = text(&mut t, 120, 40);
    assert!(s.contains("▾ Turn 4") && !s.contains("Turn 6"), "{s}");
}
