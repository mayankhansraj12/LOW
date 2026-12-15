//! The background commands in the terminal (plan-windows-shell 2.3): the "Background
//! commands" section at the top of the Agents screen at its three layouts and in ASCII
//! (`tests/fixtures/ui/tui/frames/procs-*.txt`, `LOW_BLESS=1` writes them), the `bash` row's
//! tag, the status line's count, a command's keys and its output page.

use low_tui::{KeyCode, KeyEvent, KeyModifiers, TuiOptions, TuiSession, UiPrefs};
use low_types::{
    ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Op, Origin, PermissionMode,
    ProcessNode, ProcessState, ProcessStop, ResultPart, Role, SessionId, SessionInfo, SessionStats,
    Snapshot, StopReason, ToolSummary, TranscriptItem, TurnStats,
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
        "{} differs; run LOW_BLESS=1 cargo test -p low-tui --test procs_frames\n{have}",
        path.display()
    );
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
            id: SessionId("20261214-0903-b2ui01".into()),
            cwd: "/work/web".into(),
            title: Some("Run the dev server".into()),
            created: "now".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter {
            window: 200_000,
            used: 12_000,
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

fn options() -> TuiOptions {
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: std::env::temp_dir(),
        prefs: UiPrefs::default(),
        prefs_file: std::env::temp_dir().join("low-procs-frames-prefs.toml"),
        auto_allowed: false,
        gui_available: false,
        intro: false,
    }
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

fn item(id: u64, origin: Origin, message: Message) -> TranscriptItem {
    TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 3,
        origin,
        message,
        tokens: Default::default(),
        shown: Default::default(),
    }
}

/// A turn whose `bash` calls started `procs` (call, command, label, result).
fn turn(calls: &[(&str, &str, Option<&str>, &str)]) -> Vec<Event> {
    let mut out = vec![Event::ItemCommitted(item(
        1,
        Origin::User,
        Message::user_text("start the dev server and the tests"),
    ))];
    let mut content = vec![ContentBlock::Text {
        text: "Starting them in the background.".into(),
    }];
    content.extend(
        calls
            .iter()
            .map(|(call, command, label, _)| ContentBlock::ToolUse {
                id: (*call).into(),
                name: "bash".into(),
                input: json!({"command": command, "description": label, "background": true}),
                raw: None,
            }),
    );
    out.push(Event::ItemCommitted(item(
        2,
        Origin::Assistant,
        Message::new(Role::Assistant, content),
    )));
    for (call, command, label, result) in calls {
        out.push(Event::ToolStarted {
            call: (*call).into(),
            name: "bash".into(),
            title: format!("bash {command}"),
            label: label.map(String::from),
        });
        out.push(Event::ToolFinished {
            call: (*call).into(),
            summary: ToolSummary {
                ok: true,
                title: format!("bash {command}"),
                detail: Some("exit 0".into()),
                elapsed_ms: 40,
                ..Default::default()
            },
        });
        let _ = result;
    }
    out.push(Event::ItemCommitted(item(
        3,
        Origin::ToolResults,
        Message::new(
            Role::User,
            calls
                .iter()
                .map(|(call, _, _, result)| ContentBlock::ToolResult {
                    tool_use_id: (*call).into(),
                    content: vec![ResultPart::text(*result)],
                    is_error: false,
                })
                .collect(),
        ),
    )));
    out.push(Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats {
            wall_ms: 900,
            requests: 1,
            ..Default::default()
        },
    });
    out
}

fn node(id: &str, call: &str, command: &str, state: ProcessState) -> ProcessNode {
    ProcessNode {
        id: id.into(),
        call: call.into(),
        command: command.into(),
        state,
        started_ms: ago(192),
        log: Some(format!("/work/web/.low/spill/{id}.txt")),
        ..Default::default()
    }
}

/// Two that run (one moved there by the user) and one that ended.
fn processes() -> Vec<ProcessNode> {
    let mut b1 = node("b1", "toolu_b1", "npm run dev", ProcessState::Running);
    b1.label = Some("Start the dev server".into());
    b1.lines = 42;
    b1.bytes = 3120;
    let mut b2 = node(
        "b2",
        "toolu_b2",
        "cargo watch -x check",
        ProcessState::Running,
    );
    b2.started_ms = ago(7);
    b2.lines = 1;
    b2.bytes = 40;
    let mut b3 = node("b3", "toolu_b3", "npm test", ProcessState::Exited);
    b3.exit = Some(0);
    b3.started_ms = ago(90);
    b3.ended_ms = Some(ago(18));
    b3.lines = 310;
    b3.bytes = 20480;
    vec![b1, b2, b3]
}

fn session_with(procs: Vec<ProcessNode>) -> TuiSession {
    let mut t = TuiSession::new(&snapshot(), options());
    t.set_clock(Some(NOW));
    for e in turn(&[
        (
            "toolu_b1",
            "npm run dev",
            Some("Start the dev server"),
            "Started in the background as b1 (pid 48213).",
        ),
        (
            "toolu_b2",
            "cargo watch -x check",
            None,
            "[moved to the background as b2 by the user]",
        ),
        (
            "toolu_b3",
            "npm test",
            None,
            "Started in the background as b3.",
        ),
    ]) {
        t.apply(&e);
    }
    for p in procs {
        t.apply(&Event::Process(p));
    }
    t
}

fn screen() -> TuiSession {
    let mut t = session_with(processes());
    t.on_key(ctrl('g'), &Sent::default());
    assert!(t.agents_open());
    t
}

#[test]
fn the_chat_tags_the_calls_and_counts_what_runs() {
    let mut t = session_with(processes());
    let s = text(&mut t, 100, 30);
    assert!(
        s.contains("2 background commands running · Enter send"),
        "{s}"
    );
    // Ctrl+O opens the folded step's last call: its row says what it started.
    t.on_key(ctrl('o'), &Sent::default());
    let s = text(&mut t, 100, 30);
    assert!(s.contains("✓ bash  npm test · started · b3"), "{s}");
    // A call the user moved to the background, and one with a label.
    for (call, command, label, result, id, want) in [
        (
            "toolu_b2",
            "cargo watch -x check",
            None,
            "[moved to the background as b2 by the user]",
            "b2",
            "✓ bash  cargo watch -x check · background · b2",
        ),
        (
            "toolu_b1",
            "npm run dev",
            Some("Start the dev server"),
            "Started in the background as b1 (pid 48213).",
            "b1",
            "✓ Start the dev server  npm run dev · started · b1",
        ),
    ] {
        let mut t = TuiSession::new(&snapshot(), options());
        t.set_clock(Some(NOW));
        for e in turn(&[(call, command, label, result)]) {
            t.apply(&e);
        }
        t.apply(&Event::Process(node(
            id,
            call,
            command,
            ProcessState::Running,
        )));
        t.on_key(ctrl('o'), &Sent::default());
        let s = text(&mut t, 100, 30);
        assert!(s.contains(want), "{s}");
        assert!(
            s.contains("1 background command running · Enter send"),
            "{s}"
        );
    }
    // None runs: the line says nothing of them.
    let mut ended = processes();
    for p in &mut ended {
        p.state = ProcessState::Stopped;
        p.why = Some(ProcessStop::Closed);
    }
    let mut t = session_with(ended);
    let s = text(&mut t, 100, 30);
    assert!(!s.contains("background commands running"), "{s}");
}

#[test]
fn the_section_at_each_size_and_in_ascii() {
    let mut t = screen();
    for (w, h) in [(120, 30), (80, 24), (56, 16)] {
        let s = text(&mut t, w, h);
        assert!(s.contains("Background commands · 2 running"), "{s}");
        check("procs", w, h, &s);
    }
    let s = text(&mut t, 120, 30);
    assert!(s.contains("Start the dev server · npm run dev"), "{s}");
    assert!(s.contains("running · 3:12 · 42 lines · b1"), "{s}");
    assert!(s.contains("exited 0 · 1:12 · b3"), "{s}");
    assert!(s.contains(" Command"), "{s}");
    assert!(s.contains("s stop  o show output  c show in chat"), "{s}");
    t.set_ascii(true);
    let s = text(&mut t, 80, 24);
    assert!(s.is_ascii(), "{s}");
    assert!(s.contains("Background commands - 2 running"), "{s}");
    check("procs-ascii", 80, 24, &s);
}

#[test]
fn the_keys_copy_show_in_chat_and_go_back() {
    let mut t = screen();
    let sent = Sent::default();
    text(&mut t, 120, 30);
    // The first command is selected: `y` copies its command, `l` its log's path.
    t.on_key(key(KeyCode::Char('y')), &sent);
    assert_eq!(
        t.take_request(),
        Some(low_tui::Request::Copy("npm run dev".into()))
    );
    let s = text(&mut t, 120, 30);
    assert!(
        s.lines()
            .last()
            .unwrap()
            .starts_with(" Copied the command."),
        "{s}"
    );
    t.on_key(key(KeyCode::Char('l')), &sent);
    assert_eq!(
        t.take_request(),
        Some(low_tui::Request::Copy("/work/web/.low/spill/b1.txt".into()))
    );
    // The section: ← goes up to it and closes it; → opens it again.
    t.on_key(key(KeyCode::Up), &sent);
    t.on_key(key(KeyCode::Left), &sent);
    let s = text(&mut t, 120, 30);
    assert!(!s.contains("running · 3:12"), "{s}");
    assert!(s.contains("s stop all"), "{s}");
    t.on_key(key(KeyCode::Right), &sent);
    let s = text(&mut t, 120, 30);
    assert!(s.contains("running · 3:12"), "{s}");
    // `c` shows the call in the chat.
    t.on_key(key(KeyCode::Down), &sent);
    t.on_key(key(KeyCode::Char('c')), &sent);
    assert!(!t.agents_open());
    assert!(sent.0.borrow().is_empty(), "no op for these keys");
}

#[test]
fn o_shows_the_output_and_reads_it_again_only_when_it_printed() {
    let dir = std::env::temp_dir().join(format!("low-procs-frames-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let log = dir.join("b1.txt");
    std::fs::write(&log, "> web@1.0.0 dev\n> vite\n\n  VITE ready in 312 ms\n").unwrap();
    let mut procs = processes();
    procs[0].log = Some(log.display().to_string());
    procs[0].lines = 4;
    let mut t = session_with(procs.clone());
    let sent = Sent::default();
    t.on_key(ctrl('g'), &sent);
    text(&mut t, 80, 24);
    t.on_key(key(KeyCode::Char('o')), &sent);
    let s = text(&mut t, 80, 24);
    assert!(s.contains("VITE ready in 312 ms"), "{s}");
    assert!(s.contains("Agents › Start the dev server"), "{s}");
    assert!(s.contains("running · 3:12 · 4 lines · b1"), "{s}");
    // It printed more, but its counters did not change: not read again.
    std::fs::write(
        &log,
        "> web@1.0.0 dev\n> vite\n\n  VITE ready in 312 ms\n  page reload\n",
    )
    .unwrap();
    let s = text(&mut t, 80, 24);
    assert!(!s.contains("page reload"), "{s}");
    procs[0].lines = 5;
    t.apply(&Event::Process(procs[0].clone()));
    let s = text(&mut t, 80, 24);
    assert!(s.contains("page reload"), "{s}");
    // `l` copies the log's path from the page; Esc goes back to the tree.
    t.on_key(key(KeyCode::Char('l')), &sent);
    assert_eq!(
        t.take_request(),
        Some(low_tui::Request::Copy(log.display().to_string()))
    );
    t.on_key(key(KeyCode::Esc), &sent);
    let s = text(&mut t, 80, 24);
    assert!(
        s.contains("Background commands · 2 running") && t.agents_open(),
        "{s}"
    );
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_session_with_only_ended_commands_schedules_nothing() {
    let mut ended = processes();
    for p in &mut ended {
        p.state = ProcessState::Exited;
        p.exit = Some(0);
        p.ended_ms = Some(ago(2));
    }
    let mut t = session_with(ended);
    t.on_key(ctrl('g'), &Sent::default());
    let s = text(&mut t, 120, 30);
    assert!(
        s.contains("Background commands") && !s.contains("running"),
        "{s}"
    );
    assert!(!t.tick(), "nothing runs: no frame");
}

#[test]
fn s_stops_the_selected_command_and_the_clock_ticks_only_while_one_shows() {
    let mut t = session_with(processes());
    let sent = Sent::default();
    // Closed, nothing ticks for the commands.
    text(&mut t, 120, 30);
    assert!(!t.procs_ticking());
    t.on_key(ctrl('g'), &sent);
    text(&mut t, 120, 30);
    assert!(t.procs_ticking(), "a command runs on the open screen");
    assert!(!t.tick(), "its time has not turned yet");
    t.set_clock(Some(NOW + 1_500));
    assert!(t.tick(), "a second later it draws again");
    t.set_clock(Some(NOW));
    // `s` stops the selected one: the chat sends the op.
    t.on_key(key(KeyCode::Char('s')), &sent);
    assert_eq!(
        sent.0.borrow().as_slice(),
        &[Op::StopProcess { id: "b1".into() }]
    );
    // Closed again: no clock.
    t.on_key(key(KeyCode::Esc), &sent);
    assert!(!t.agents_open());
    assert!(!t.procs_ticking());
}

#[test]
fn quitting_while_commands_run_asks_first() {
    let mut t = session_with(processes());
    let sent = Sent::default();
    t.on_key(ctrl('c'), &sent);
    assert_eq!(t.exit(), None, "asked first");
    let s = text(&mut t, 100, 30);
    assert!(
        s.contains("This session has 2 background commands running. Closing it stops them."),
        "{s}"
    );
    assert!(
        s.contains("[y] Close and stop") && s.contains("[Esc] Cancel"),
        "{s}"
    );
    // Esc cancels.
    t.on_key(key(KeyCode::Esc), &sent);
    assert_eq!(t.exit(), None);
    assert!(!text(&mut t, 100, 30).contains("Closing it stops them"));
    // `y` closes.
    t.on_key(ctrl('d'), &sent);
    t.on_key(key(KeyCode::Char('y')), &sent);
    assert_eq!(t.exit(), Some(low_tui::TuiExit::Quit));
    // None runs: it quits at once.
    let mut ended = processes();
    for p in &mut ended {
        p.state = ProcessState::Stopped;
    }
    let mut t = session_with(ended);
    t.on_key(ctrl('c'), &sent);
    assert_eq!(t.exit(), Some(low_tui::TuiExit::Quit));
}
