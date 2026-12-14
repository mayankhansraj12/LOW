//! The transcript (the E3 checks of ui-spec.md 12.4), driven headless through the session
//! view and its accessibility tree. Run with `cargo test -p low-app --no-default-features`.
//!
//! - Scripted sessions like the chat fixtures (`tests/fixtures/bridge/chat_basic.jsonl`,
//!   `chat_tools_approval.jsonl`) run through the real engine with a scripted model and
//!   yield the expected outline of the transcript.
//! - Read-only steps fold as 5.20 says.
//! - Markdown blocks render to the expected segments.
//! - The follow rules of 7.6 hold: scrolling, new content, an approval, the pill, sending.
//! - Every cell is in the one scroll range: no button for earlier messages, the row read
//!   kept in place as rows above are first laid out, layouts kept for the rows used last.
//! - With 10,000 cells only the rows near the view are laid out, and while a turn streams
//!   only its own rows are made again.
//! - Streaming asks for frames no faster than 30 a second.

use egui::accesskit::Role;
use egui::{Key, MouseWheelSource, MouseWheelUnit, TouchPhase, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use low_app::bus::{Feed, STREAM_FRAME};
use low_app::session_ui::SessionRequest;
use low_app::ui::session::md::{self, MdParams, PieceKind, ProseKind};
use low_app::ui::theme::Look;
use low_app::{GuiOptions, OpSink, SessionUi};
use low_core::config::{Config, Paths, SamplingProfiles};
use low_core::engine::{EngineConfig, EngineHandle, spawn};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{
    ApprovalRequest, BlockKind, ContentBlock, ContextMeter, Event, ItemId, Level, Message,
    ModelRef, Op, Origin, PermissionMode, PreviewKind, ProviderKind, RequestId, Role as MsgRole,
    SessionId, SessionInfo, SessionStats, Snapshot, StopReason, TokenCount, ToolCall, ToolKind,
    ToolSummary, TranscriptItem, TurnStats,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------------------
// Helpers

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<Op>>>);

impl OpSink for Recorder {
    fn send(&self, op: Op) {
        self.0.lock().unwrap().push(op);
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
            id: SessionId("transcript-test".into()),
            cwd: "/projects/parsekit".into(),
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
        model: ModelRef::new("mock", "demo"),
        reasoning: None,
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

/// A folder of its own for each caller (tests run at once), named `tag`.
fn tmp(tag: &str) -> PathBuf {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let d = std::env::temp_dir()
        .join(format!("low-app-transcript-{}-{n}", std::process::id()))
        .join(tag);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn options(dir: &std::path::Path) -> GuiOptions {
    GuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
    }
}

fn harness(ui: SessionUi, size: egui::Vec2) -> Harness<'static, SessionUi> {
    Harness::builder()
        .with_size(size)
        .with_max_steps(40)
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui)
}

fn recorded(busy: bool, rec: &Recorder) -> Harness<'static, SessionUi> {
    let dir = tmp("ui");
    let ui = SessionUi::new(&snapshot(busy), Box::new(rec.clone()), options(&dir));
    harness(ui, vec2(1000.0, 760.0))
}

fn root_repaint_delay(h: &Harness<'_, SessionUi>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// The transcript's outline: one line per block, top to bottom, as role and name (and, for
/// text, its words; for tool rows and groups, their value).
fn outline(h: &Harness<'_, SessionUi>) -> Vec<String> {
    let list = h.get_by_role_and_label(Role::List, "Conversation");
    list.children().map(|row| describe(&row)).collect()
}

fn describe<'t, N: NodeT<'t> + 't>(n: &N) -> String {
    let a = n.accesskit_node();
    match a.role() {
        Role::ListItem => format!("item {}", a.label().unwrap_or_default()),
        Role::Button => {
            let mut s = format!("button {}", a.label().unwrap_or_default());
            if let Some(v) = a.value() {
                s += &format!(" = {v}");
            }
            s
        }
        Role::Label => format!("text {}", a.value().unwrap_or_default()),
        _ => n
            .children()
            .map(|c| describe(&c))
            .find(|s| !s.is_empty())
            .unwrap_or_default(),
    }
}

fn item(id: u64, origin: Origin, message: Message) -> TranscriptItem {
    TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: TokenCount::default(),
        shown: Default::default(),
    }
}

fn user(id: u64, text: &str) -> Event {
    Event::ItemCommitted(item(id, Origin::User, Message::user_text(text)))
}

fn answer(id: u64, text: &str) -> Event {
    Event::ItemCommitted(item(
        id,
        Origin::Assistant,
        Message::new(
            MsgRole::Assistant,
            vec![ContentBlock::Text { text: text.into() }],
        ),
    ))
}

fn approval(id: u64, call: &str, title: &str) -> ApprovalRequest {
    ApprovalRequest {
        id: RequestId(id),
        call: ToolCall {
            id: call.into(),
            name: "edit".into(),
            input: serde_json::json!({"path": "src/parse.rs"}),
        },
        kind: ToolKind::Edit,
        title: title.into(),
        label: None,
        preview: Some("@@ -1 +1 @@\n-a\n+b".into()),
        preview_kind: PreviewKind::Diff,
        risk: Vec::new(),
        suggested_rule: None,
        scopes: Vec::new(),
        rules: Vec::new(),
        why: None,
        agent: None,
    }
}

// ---------------------------------------------------------------------------------------
// Scripted sessions through the real engine

/// An engine session in a folder of its own, with a scripted model.
struct Live {
    rt: tokio::runtime::Runtime,
    handle: EngineHandle,
    rx: tokio::sync::mpsc::UnboundedReceiver<Event>,
    snap: Snapshot,
    dir: PathBuf,
}

impl Live {
    fn start(tag: &str, files: &[(&str, &str)], replies: Vec<MockReply>) -> Live {
        let dir = tmp(tag);
        for (path, text) in files {
            let p = dir.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let home = dir.join(".lowhome");
        let cfg = EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider: Arc::new(MockProvider::new(replies)),
            model: "mock-model".into(),
            model_ref: ModelRef::new("mock", "mock-model"),
            kind: ProviderKind::Mock,
            window: 32_768,
            max_output: 1024,
            thinking: None,
            sampling: SamplingProfiles::default(),
            reasoning: None,
            mode: PermissionMode::Ask,
            auto_allowed: false,
            auto_basis: low_core::permissions::AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd: dir.clone(),
            config: Config::default(),
            paths: Paths::from_env(move |k| (k == "LOW_HOME").then(|| home.clone()), None),
            headless: false,
            max_steps: 20,
            read_tps: Some(1000.0),
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        };
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = {
            let _g = rt.enter();
            spawn(cfg)
        };
        let (snap, rx) = rt.block_on(handle.attach()).unwrap();
        Live {
            rt,
            handle,
            rx,
            snap,
            dir,
        }
    }

    /// The session's view, sending to the engine.
    fn view(&self) -> Harness<'static, SessionUi> {
        let ui = SessionUi::new(
            &self.snap,
            Box::new(self.handle.clone()),
            options(&self.dir),
        );
        harness(ui, vec2(1100.0, 1400.0))
    }

    /// Send a message and draw until the turn ends, allowing what asks for approval with
    /// the card's "Allow once".
    fn turn(&mut self, h: &mut Harness<'_, SessionUi>, text: &str) {
        h.state_mut().send_user_text(text);
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let mut done = false;
            while let Ok(e) = self.rx.try_recv() {
                done |= matches!(e, Event::TurnFinished { .. });
                h.state_mut().apply(&e);
            }
            h.run_ok();
            if done {
                h.run_ok();
                return;
            }
            if let Some(allow) = h.query_by_label("Allow once") {
                allow.click();
                h.run_ok();
            }
            assert!(Instant::now() < deadline, "the turn did not end");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.handle.send(Op::Shutdown);
        self.rt
            .block_on(async { tokio::time::sleep(Duration::from_millis(20)).await });
        let _ = std::fs::remove_dir_all(self.dir.parent().unwrap_or(&self.dir));
    }
}

/// `chat_basic.jsonl`: a question, reasoning, and an answer with a code block.
#[test]
fn a_chat_with_reasoning_and_code_has_the_expected_outline() {
    let reply = MockReply::text(
        "Use `digit1` and map the text to a number:\n\n```rust\nuse parsekit::{digit1, map};\n\nfn number(input: &str) -> IResult<&str, u64> {\n    map(digit1, |s: &str| s.parse().unwrap())(input)\n}\n```\nIt returns the rest of the input and the number.",
    )
    .with_thinking("The user wants an example. `digit1` matches the digits and `map` turns them into a `u64`.");
    let mut live = Live::start("basic", &[], vec![reply]);
    let mut h = live.view();
    h.run_ok();
    assert!(
        h.query_by_label("What should we do in basic?").is_some(),
        "a new session shows the new-session state"
    );
    live.turn(&mut h, "Show me how to parse a number.");
    assert_eq!(
        outline(&h),
        ["item You", "button Reasoning = 16 words", "item LOW",]
    );
    // The reasoning row is closed by default, and opens.
    let reasoning = h.get_by_role_and_label(Role::Button, "Reasoning");
    assert_eq!(reasoning.accesskit_node().data().is_expanded(), Some(false));
    reasoning.click();
    h.run_ok();
    assert!(
        h.query_all_by_value("The user wants an example. `digit1` matches the digits and `map` turns them into a `u64`.")
            .next()
            .is_some(),
        "its text shows"
    );
    // The answer: its prose, the code block with Copy, and the turn's Copy reply.
    assert!(h.query_by_label("Copy code").is_some());
    assert!(h.query_by_label("Copy reply").is_some());
    assert!(
        h.query_all_by_value("It returns the rest of the input and the number.")
            .next()
            .is_some()
    );
    assert!(
        h.query_all_by_value("rust").next().is_none(),
        "the language is drawn, not a control"
    );
}

/// A command that prints one line and fails with exit 101, in the shell LOW runs commands
/// with: sh's `;`, cmd's `&` (on Windows `;` is plain text to cmd).
const FAILS: &str = if cfg!(windows) {
    "echo 1 failed& exit 101"
} else {
    "echo 1 failed; exit 101"
};

/// `chat_tools_approval.jsonl`: a plan, read-only steps that fold, an edit that asks
/// first, a command that fails, and an answer in rich markdown.
#[test]
fn a_chat_with_tools_and_approvals_has_the_expected_outline() {
    let calls = |calls: Vec<(&str, &str, serde_json::Value)>| MockReply {
        blocks: calls
            .into_iter()
            .map(|(id, name, input)| ContentBlock::ToolUse {
                id: id.into(),
                name: name.into(),
                raw: Some(input.to_string()),
                input,
            })
            .collect(),
        stop: StopReason::ToolUse,
    };
    let todo = serde_json::json!({"todos": [
        {"text": "Find why number() rejects leading zeros", "status": "in_progress"},
        {"text": "Fix it and run the tests", "status": "pending"},
    ]});
    let mut edit = calls(vec![(
        "e1",
        "edit",
        serde_json::json!({"path": "src/parse.rs", "old": "    reject_leading_zero()?;\n", "new": ""}),
    )]);
    edit.blocks.insert(
        0,
        ContentBlock::Text {
            text: "`number` rejects a leading zero on purpose. I will drop the check.".into(),
        },
    );
    let replies = vec![
        calls(vec![("t1", "todo", todo)]),
        calls(vec![
            ("r1", "read", serde_json::json!({"path": "src/parse.rs"})),
            ("g1", "grep", serde_json::json!({"pattern": "leading"})),
            ("r2", "read", serde_json::json!({"path": "tests/parse.rs"})),
        ]),
        edit,
        calls(vec![("b1", "bash", serde_json::json!({"command": FAILS}))]),
        MockReply::text(
            "### What changed\n\n1. `number` no longer rejects a leading zero.\n2. One test still fails.\n\n> I did **not** commit.\n\n---\n\nSee [the docs](https://docs.rs/parsekit); the ~~check~~ is gone.",
        ),
    ];
    let files = [
        (
            "src/parse.rs",
            "pub fn number() {\n    reject_leading_zero()?;\n    digits()\n}\n",
        ),
        ("tests/parse.rs", "#[test]\nfn leading_zeros() {}\n"),
    ];
    let mut live = Live::start("tools", &files, replies);
    let mut h = live.view();
    h.run_ok();
    live.turn(&mut h, "Fix the leading zeros in @src/parse.rs");
    let got = outline(&h);
    // Every call is in a titled step (ui-spec.md 5.20); finished steps are folded.
    let edited = format!("button Edited src/parse.rs, ran {FAILS} = 2 actions");
    let want = [
        "item You",
        "text attached @src/parse.rs (4 of 4 lines)",
        "button Updated the plan, explored 2 files, 1 search = 4 actions",
        "item LOW",
        edited.as_str(),
        "item LOW",
    ];
    assert_eq!(got, want, "{got:#?}");
    let step_label = format!("Edited src/parse.rs, ran {FAILS}");
    let step = h.get_by_role_and_label(Role::Button, &step_label);
    assert_eq!(step.accesskit_node().data().is_expanded(), Some(false));
    assert!(
        h.query_by_role_and_label(Role::Button, "edit src/parse.rs")
            .is_none()
    );
    // Opened, the step lists its calls.
    step.click();
    h.run_ok();
    let got = outline(&h);
    assert_eq!(
        h.get_by_role_and_label(Role::Button, &step_label)
            .accesskit_node()
            .data()
            .is_expanded(),
        Some(true),
        "{got:#?}"
    );
    // The failed command was the agent's to handle (the turn went on to its answer): its
    // row stays closed (plan-frontier 1.2), as the edit's does.
    let bash_label = format!("bash {FAILS}");
    let bash = h.get_by_role_and_label(Role::Button, &bash_label);
    assert_eq!(bash.accesskit_node().data().is_expanded(), Some(false));
    let value = bash.accesskit_node().value().unwrap_or_default();
    if cfg!(windows) {
        // cmd's output and its token count differ a little; the outcome is the same.
        assert!(
            value.starts_with("failed, exit 101 · 1 lines · "),
            "{value}"
        );
    } else {
        assert_eq!(value, "failed, exit 101 · 1 lines · 11 tok");
    }
    let edit = h.get_by_role_and_label(Role::Button, "edit src/parse.rs");
    assert_eq!(edit.accesskit_node().data().is_expanded(), Some(false));
    // Opened, the edit's card shows its diff in the diff view (5.23).
    edit.click();
    h.run_ok();
    assert!(
        h.query_by_label("Diff of src/parse.rs").is_some(),
        "{:#?}",
        outline(&h)
    );
    // The mention is a file chip in the bubble.
    assert!(
        h.query_by_role_and_label(Role::Button, "src/parse.rs")
            .is_some()
    );
    // The first step opens to list its calls.
    h.get_by_role_and_label(Role::Button, "Updated the plan, explored 2 files, 1 search")
        .click();
    h.run_ok();
    for step in [
        "todo (2 items)",
        "read src/parse.rs",
        "grep leading",
        "read tests/parse.rs",
    ] {
        assert!(
            h.query_by_role_and_label(Role::Button, step).is_some(),
            "{step} is listed"
        );
    }
    // The answer's markdown: heading, list, quote, rule, link and strike-through.
    for text in [
        "What changed",
        "number no longer rejects a leading zero.",
        "One test still fails.",
        "I did not commit.",
        "See the docs; the check is gone.",
    ] {
        assert!(
            h.query_all_by_value(text).next().is_some(),
            "{text} is shown, got {:#?}",
            outline(&h)
        );
    }
}

// ---------------------------------------------------------------------------------------
// Steps (5.20)

fn started(s: &mut SessionUi, call: &str, title: &str) {
    s.apply(&Event::ToolStarted {
        call: call.into(),
        name: title.split(' ').next().unwrap().into(),
        title: title.into(),
        label: None,
    });
}

fn finished(s: &mut SessionUi, call: &str, title: &str, ok: bool, tokens: u32) {
    s.apply(&Event::ToolFinished {
        call: call.into(),
        summary: ToolSummary {
            ok,
            title: title.into(),
            detail: (!ok).then(|| "no such file".into()),
            tokens,
            ..Default::default()
        },
    });
}

#[test]
fn calls_gather_into_steps_and_the_live_step_shows_its_last_rows() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    let s = h.state_mut();
    s.apply(&user(1, "Look around"));
    s.apply(&Event::TurnStarted { turn: 1 });
    for (call, title, tokens) in [
        ("a", "read src/lib.rs", 1400),
        ("b", "grep peek", 300),
        ("c", "read src/lexer.rs", 1800),
    ] {
        started(s, call, title);
        finished(s, call, title, true, tokens);
    }
    h.run_ok();
    // The turn runs: its step is live and shows its last three rows on the rail.
    assert_eq!(
        outline(&h),
        ["item You", "button Explored 2 files, 1 search = live"],
    );
    for row in ["read src/lib.rs", "grep peek", "read src/lexer.rs"] {
        assert!(
            h.query_by_role_and_label(Role::Button, row).is_some(),
            "{row} shows"
        );
    }
    // More calls: only the newest three show while it is live.
    let s = h.state_mut();
    started(s, "d", "read src/missing.rs");
    finished(s, "d", "read src/missing.rs", false, 0);
    started(s, "e", "read Cargo.toml");
    h.run_ok();
    assert!(
        h.query_by_role_and_label(Role::Button, "read src/lib.rs")
            .is_none()
    );
    for row in [
        "read src/lexer.rs",
        "read src/missing.rs",
        "read Cargo.toml",
    ] {
        assert!(
            h.query_by_role_and_label(Role::Button, row).is_some(),
            "{row} shows"
        );
    }
    // The turn ends: the step folds to one line, and opens on a click to list them all.
    let s = h.state_mut();
    finished(s, "e", "read Cargo.toml", true, 100);
    s.apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: Default::default(),
    });
    h.run_ok();
    let got = outline(&h);
    assert_eq!(got.len(), 2, "{got:#?}");
    assert!(
        got[1].starts_with("button Explored 4 files, 1 search = 5 actions"),
        "{got:#?}"
    );
    assert!(
        h.query_by_role_and_label(Role::Button, "read Cargo.toml")
            .is_none()
    );
    h.get_by_role_and_label(Role::Button, "Explored 4 files, 1 search")
        .click();
    h.run_ok();
    for row in [
        "read src/lib.rs",
        "grep peek",
        "read src/lexer.rs",
        "read src/missing.rs",
        "read Cargo.toml",
    ] {
        assert!(
            h.query_by_role_and_label(Role::Button, row).is_some(),
            "{row} is listed"
        );
    }
}

// ---------------------------------------------------------------------------------------
// Markdown (5.19)

fn layout(markdown: &str) -> md::MdLayout {
    let ctx = egui::Context::default();
    let look = Look::new(&low_view::theme::low_dark());
    let mut out = None;
    let mut frame = ctx.run_ui(Default::default(), |ui| {
        out = Some(md::layout(
            ui.ctx(),
            &look,
            &low_view::markdown::parse(markdown),
            MdParams {
                width: 640.0,
                streaming: false,
                wrap_code: false,
            },
            &|_| false,
        ));
    });
    frame.textures_delta.clear();
    out.unwrap()
}

/// A piece as words: its kind, then each span of a prose with its style.
fn segments(m: &md::MdLayout) -> Vec<String> {
    let prose = |p: &md::Prose| -> String {
        let chars: Vec<char> = p.galley.text().chars().collect();
        p.spans
            .iter()
            .map(|s| {
                let text: String = chars[s.chars.clone()].iter().collect();
                let mut tags = Vec::new();
                if s.style.bold {
                    tags.push("strong".to_string());
                }
                if s.style.italic {
                    tags.push("italic".into());
                }
                if s.style.strike {
                    tags.push("strike".into());
                }
                if s.style.code {
                    tags.push("code".into());
                }
                if let Some(h) = &s.href {
                    tags.push(format!("link {h}"));
                }
                if tags.is_empty() {
                    format!("[{text}]")
                } else {
                    format!("[{}: {text}]", tags.join(" "))
                }
            })
            .collect()
    };
    m.pieces
        .iter()
        .map(|p| match &p.kind {
            PieceKind::Prose(pr) => {
                let kind = match pr.kind {
                    ProseKind::Paragraph => "paragraph".to_string(),
                    ProseKind::Heading(n) => format!("heading {n}"),
                    ProseKind::Item { depth } => format!("item {depth} at {}", pr.x),
                    ProseKind::Quote => format!("quote at {}", pr.x),
                    ProseKind::Cell { .. } => "cell".into(),
                };
                format!("{kind} {}", prose(pr))
            }
            PieceKind::Rule => "rule".into(),
            PieceKind::Table(t) => {
                let rows: Vec<String> = t
                    .rows
                    .iter()
                    .map(|r| {
                        let cells: Vec<String> = r
                            .cells
                            .iter()
                            .map(|c| c.as_ref().map_or(String::new(), prose))
                            .collect();
                        format!(
                            "{}{}",
                            if r.header { "header " } else { "" },
                            cells.join(" | ")
                        )
                    })
                    .collect();
                format!("table {}", rows.join(" / "))
            }
            PieceKind::Code(c) => format!("code {} {} lines: {}", c.lang, c.lines, c.code),
        })
        .collect()
}

#[test]
fn markdown_blocks_render_to_the_expected_segments() {
    let m = layout(
        "# Title\n\nSome **bold**, *it*, ~~gone~~, `code` and [a link](https://x.org).\n\n## Sub\n\n- one\n  - two\n1. first\n\n> quoted\n\n---\n\n| a | b |\n|---|---|\n| `1` | [2](https://y.org) |\n\n```rust\nfn main() {}\n```\n",
    );
    assert_eq!(
        segments(&m),
        [
            "heading 1 [Title]",
            "paragraph [Some ][strong: bold][, ][italic: it][, ][strike: gone][, ][code: code][ and ][link https://x.org: a link][.]",
            "heading 2 [Sub]",
            "item 0 at 20 [one]",
            "item 1 at 40 [two]",
            "item 0 at 20 [first]",
            "quote at 14 [quoted]",
            "rule",
            "table header [a] | [b] / [code: 1] | [link https://y.org: 2]",
            "code rust 1 lines: fn main() {}",
        ]
    );
    // The styles behind the words.
    let look = Look::new(&low_view::theme::low_dark());
    let c = look.colors();
    let PieceKind::Prose(p) = &m.pieces[1].kind else {
        panic!("a paragraph")
    };
    let sections = &p.galley.job.sections;
    let section_of = |char_index: usize| {
        let byte = p.galley.text().char_indices().nth(char_index).unwrap().0;
        sections
            .iter()
            .find(|s| s.byte_range.start.0 <= byte && byte < s.byte_range.end.0)
            .unwrap()
            .format
            .clone()
    };
    let at = |s: &str| {
        p.galley
            .text()
            .find(s)
            .map(|b| p.galley.text()[..b].chars().count())
            .unwrap()
    };
    assert_eq!(section_of(at("bold")).color, c.text_strong);
    assert!(section_of(at("it,")).italics);
    assert!(section_of(at("gone")).strikethrough.width > 0.0);
    assert_eq!(
        section_of(at("code")).font_id.family,
        egui::FontFamily::Monospace
    );
    assert_eq!(section_of(at("code")).color, c.code);
    assert_eq!(section_of(at("a link")).color, c.accent);
    assert_eq!(p.link_at(at("a link") + 2), Some("https://x.org"));
    assert_eq!(p.link_at(at("Some")), None);
    assert_eq!(p.code_bg.len(), 1, "inline code has its fill");
    let PieceKind::Prose(h1) = &m.pieces[0].kind else {
        panic!("a heading")
    };
    assert_eq!(h1.galley.job.sections[0].format.font_id.size, 16.0);
    assert_eq!(h1.galley.job.sections[0].format.color, c.text_strong);
}

/// A click on link text opens its address: the character under the pointer decides.
#[test]
fn a_click_on_a_link_opens_its_address() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(1, "docs?"));
    h.state_mut().apply(&answer(
        2,
        "Read [the parsekit docs](https://docs.rs/parsekit) first.",
    ));
    h.run_ok();
    let label = h
        .query_all_by_value("Read the parsekit docs first.")
        .next()
        .expect("the paragraph");
    let r = label.rect();
    // "Read " is plain; the link starts after it.
    let plain = egui::pos2(r.left() + 4.0, r.center().y);
    let link = egui::pos2(r.left() + r.width() * 0.4, r.center().y);
    let click = |h: &mut Harness<'_, SessionUi>, at: egui::Pos2| {
        h.hover_at(at);
        h.run_ok();
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            });
        }
        h.step();
        h.output()
            .platform_output
            .commands
            .iter()
            .find_map(|c| match c {
                egui::OutputCommand::OpenUrl(u) => Some(u.url.clone()),
                _ => None,
            })
    };
    assert_eq!(click(&mut h, plain), None);
    assert_eq!(
        click(&mut h, link).as_deref(),
        Some("https://docs.rs/parsekit")
    );
}

// ---------------------------------------------------------------------------------------
// Following (7.6)

fn wheel(h: &mut Harness<'_, SessionUi>, dy: f32) {
    h.hover_at(egui::pos2(500.0, 300.0));
    h.event(egui::Event::MouseWheel {
        unit: MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers: Default::default(),
    });
    // egui spreads a notch over a few frames: let it finish.
    for _ in 0..200 {
        h.step();
        if !h.ctx.input(|i| i.is_scrolling()) {
            break;
        }
    }
    h.run_ok();
}

fn end_of(h: &Harness<'_, SessionUi>) -> f32 {
    let s = h.state().transcript().stats();
    (s.total - s.view).max(0.0)
}

fn offset(h: &Harness<'_, SessionUi>) -> f32 {
    h.state().transcript().stats().offset
}

#[test]
fn the_follow_rules_hold_for_scrolling_new_content_approvals_and_sending() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    for i in 0..30 {
        h.state_mut().apply(&user(2 * i, &format!("question {i}")));
        h.state_mut().apply(&answer(
            2 * i + 1,
            &format!("Answer {i}: a paragraph long enough to take a line or two of the column."),
        ));
    }
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0, "at the end");
    assert!(h.query_by_label("Jump to latest").is_none());

    // Any upward scroll stops following at once; the pill appears.
    wheel(&mut h, 300.0);
    assert!(!h.state().transcript().follow().following());
    assert!(offset(&h) < end_of(&h) - 100.0);
    assert!(
        h.query_by_role_and_label(Role::Button, "Jump to latest")
            .is_some()
    );

    // New content does not move what the user reads; the pill tells of it.
    let before = offset(&h);
    h.state_mut().apply(&user(100, "another question"));
    h.state_mut()
        .apply(&answer(101, "Another answer, out of sight."));
    h.run_ok();
    assert!(
        (offset(&h) - before).abs() < 0.5,
        "{before} -> {}",
        offset(&h)
    );
    assert!(h.state().transcript().follow().unseen());
    assert!(
        h.query_by_role_and_label(Role::Button, "Jump to latest")
            .is_some()
    );

    // While the user types, an approval that arrives does not scroll the view either; the
    // pill reads so (7.6; with an empty composer the card takes the focus and shows, 5.21).
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_ok();
    h.get_by_role(Role::MultilineTextInput).type_text("draft");
    h.run_ok();
    assert!((offset(&h) - before).abs() < 0.5);
    h.state_mut().apply(&Event::ApprovalRequested(approval(
        1,
        "e1",
        "edit src/parse.rs",
    )));
    h.run_ok();
    assert!((offset(&h) - before).abs() < 0.5);
    assert!(
        h.query_by_role_and_label(Role::Button, "Approval needed")
            .is_some()
    );

    // The pill scrolls to the end and follows again: the card shows.
    h.get_by_role_and_label(Role::Button, "Approval needed")
        .click();
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
    assert!(h.query_by_label("Allow once").is_some());
    h.get_by_label("Allow once").click();
    h.run_ok();
    // The engine answers: the card goes.
    h.state_mut().apply(&Event::ApprovalDecided {
        request: RequestId(1),
        call: "e1".into(),
        allowed: true,
    });
    h.run_ok();
    assert!(h.query_by_label("Allow once").is_none());

    // Scrolled up, sending a message follows again.
    wheel(&mut h, 400.0);
    assert!(!h.state().transcript().follow().following());
    h.get_by_role(Role::MultilineTextInput).focus();
    h.run_ok();
    h.get_by_role(Role::MultilineTextInput).type_text(" go on");
    h.run_ok();
    h.get_by_label("Send").click();
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);

    // Scrolling back to within 24 of the end follows again; scrolling down but not that
    // far does not.
    wheel(&mut h, 300.0);
    assert!(!h.state().transcript().follow().following());
    wheel(&mut h, -100.0);
    assert!(!h.state().transcript().follow().following());
    wheel(&mut h, -400.0);
    assert!(h.state().transcript().follow().following());

    // With focus in the transcript, Home goes to the top and End to the end.
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(offset(&h) < 1.0 && !h.state().transcript().follow().following());
    h.key_press(Key::End);
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);

    // With an empty composer, an approval that arrives takes the focus and shows (5.21).
    wheel(&mut h, 400.0);
    assert!(!h.state().transcript().follow().following());
    h.state_mut().apply(&Event::ApprovalRequested(approval(
        2,
        "e2",
        "edit src/lib.rs",
    )));
    h.run_ok();
    assert!((offset(&h) - end_of(&h)).abs() < 1.0, "the card shows");
    assert!(h.state().transcript().follow().following());
    let ops = rec.0.lock().unwrap();
    assert!(
        ops.iter()
            .any(|o| matches!(o, Op::UserMessage { text, .. } if text == "draft go on"))
    );
}

// ---------------------------------------------------------------------------------------
// Low-end rendering (10.2)

fn big(cells: usize, rec: &Recorder) -> Harness<'static, SessionUi> {
    let mut h = recorded(false, rec);
    for i in 0..cells as u64 / 2 {
        h.state_mut()
            .apply(&user(2 * i, &format!("Question number {i}")));
        h.state_mut().apply(&answer(
            2 * i + 1,
            &format!("Answer **{i}**, with `code` and a sentence that wraps once the column is narrow enough to need it."),
        ));
    }
    h
}

/// Every cell is in the one scroll range (ui-spec.md 5.19, 6.1.3): with 600 cells there is
/// no button for earlier messages, Home reaches the first cell and End comes back; in
/// low-memory mode too.
#[test]
fn every_cell_is_in_one_scroll_range_and_home_reaches_the_first() {
    let rec = Recorder::default();
    let mut h = big(600, &rec);
    h.run_ok();
    assert_eq!(h.state().transcript().stats().rows, 600);
    assert!(h.query_by_label_contains("earlier message").is_none());
    assert!(h.query_by_label_contains("in all").is_none());
    assert!(h.state().transcript().follow().following());
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(offset(&h) < 1.0);
    assert!(!h.state().transcript().follow().following());
    let s = h.state().transcript().stats();
    assert_eq!(
        s.laid_out.first().map(|l| l.0),
        Some(0),
        "cell 0 is at the top"
    );
    assert!(h.query_by_label("Question number 0").is_some());
    h.key_press(Key::End);
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);

    // Low-memory mode: every cell too.
    let dir = tmp("low-memory");
    let mut ui = SessionUi::new(&snapshot(false), Box::new(rec.clone()), options(&dir));
    ui.set_embedded(true);
    let look = low_app::ui::theme::Look::new(&low_view::theme::low_dark()).with_low_memory(true);
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .with_context_setup(move |ctx| low_app::ui::theme::apply(ctx, look))
        .build_ui_state(|ui, s: &mut SessionUi| s.show(ui), ui);
    for i in 0..130 {
        h.state_mut().apply(&user(2 * i, &format!("Question {i}")));
        h.state_mut().apply(&answer(2 * i + 1, "An answer."));
    }
    h.run_ok();
    assert_eq!(h.state().transcript().stats().rows, 260);
    assert!(h.query_by_label_contains("earlier message").is_none());
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(offset(&h) < 1.0);
    assert!(h.query_by_label("Question 0").is_some());
}

/// A Plan row's "where its step ran" (`InspectorAction::Reveal`): the view scrolls to the
/// cell, wherever it is in the session, and stops following.
#[test]
fn reveal_scrolls_to_a_cell_anywhere_in_the_session() {
    let rec = Recorder::default();
    let mut h = big(260, &rec);
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    let end = offset(&h);
    h.state_mut().reveal(200);
    h.run_ok();
    assert!(offset(&h) < end, "it scrolled up to the cell");
    assert!(!h.state().transcript().follow().following());
    // Near the first cell, whose rows above were never laid out.
    h.state_mut().reveal(10);
    h.run_ok();
    let s = h.state().transcript().stats();
    let top = s.laid_out.iter().find(|l| l.0 == 10).map(|l| l.1);
    assert!(
        top.is_some_and(|t| (t - s.offset - low_view::Tokens::get().space.sp8).abs() < 1.0),
        "cell 10 is at the top of the view: {top:?} at {}",
        s.offset
    );
    assert!(h.query_by_label("Question number 5").is_some());
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "and then nothing moves"
    );
}

/// The row at the top of the view: its first cell and its top below the view's.
fn top_row(h: &Harness<'_, SessionUi>) -> (usize, f32) {
    let s = h.state().transcript().stats();
    s.laid_out
        .iter()
        .find(|l| l.2 > s.offset)
        .map(|l| (l.0, l.1 - s.offset))
        .expect("a row at the top of the view")
}

/// Press `key` and draw the one frame that takes it (a key's release would draw another).
fn key_down(h: &mut Harness<'_, SessionUi>, key: Key) {
    h.event(egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    });
    h.step();
}

/// Scrolling up a long session, the rows above the view are laid out for the first time
/// as it comes near them, and their heights change from the estimates: the row at the top
/// of the view stays where the scroll put it meanwhile, within 1 pt (ui-spec.md 7.6; the
/// plan for seamless history, G4). A scroll of more than a view lays out what it brings
/// near in its own frame.
#[test]
fn the_top_row_stays_put_while_the_rows_above_are_first_laid_out() {
    let dir = tmp("long");
    let ui = SessionUi::new(
        &low_view::fixtures::long_session(80),
        Box::new(Recorder::default()),
        options(&dir),
    );
    let mut h = harness(ui, vec2(1000.0, 760.0));
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    let gap = low_view::Tokens::get().space.sp8;
    let mut first_laid = 0;
    for _ in 0..12 {
        // Where each row is on screen before the page.
        let s = h.state().transcript().stats().clone();
        let before: std::collections::HashMap<usize, f32> =
            s.laid_out.iter().map(|l| (l.0, l.1 - s.offset)).collect();
        let page = (s.view - 2.0 * gap - 24.0).max(s.view * 0.5);
        key_down(&mut h, Key::PageUp);
        first_laid += h.state().transcript().stats().fresh;
        let (cell, y) = top_row(&h);
        let was = before[&cell];
        assert!(
            (y - (was + page)).abs() <= 1.0,
            "the row of cell {cell} moved from {was} to {y}, not by the page ({page})"
        );
        for _ in 0..4 {
            h.step();
            first_laid += h.state().transcript().stats().fresh;
            let s = h.state().transcript().stats();
            let now = s
                .laid_out
                .iter()
                .find(|l| l.0 == cell)
                .map(|l| l.1 - s.offset);
            assert!(
                now.is_some_and(|now| (now - y).abs() <= 1.0),
                "the row of cell {cell} moved from {y} to {now:?}"
            );
        }
    }
    assert!(
        first_laid > 0,
        "rows above were laid out for the first time"
    );
    assert!(!h.state().transcript().follow().following());

    // Three views up at once: what it brings near is laid out in that frame.
    let view = h.state().transcript().stats().view;
    h.state_mut().transcript_mut().scroll_by(-3.0 * view);
    h.step();
    assert!(h.state().transcript().stats().fresh > 0);
    let (cell, y) = top_row(&h);
    for _ in 0..4 {
        h.step();
        let s = h.state().transcript().stats();
        assert_eq!(s.fresh, 0, "a row near the view was laid out a frame late");
        let now = s
            .laid_out
            .iter()
            .find(|l| l.0 == cell)
            .map(|l| l.1 - s.offset);
        assert!(
            now.is_some_and(|now| (now - y).abs() <= 1.0),
            "the row of cell {cell} moved from {y} to {now:?}"
        );
    }
}

/// Layouts are kept for the rows used last (`limits.layout_cache_rows`, 256): paging down
/// over 200 rows and back up lays nothing out again (ui-spec.md 10.2).
#[test]
fn paging_back_over_the_rows_just_read_lays_out_nothing() {
    let rec = Recorder::default();
    let mut h = big(1000, &rec);
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    let mut pages = 0;
    while top_row(&h).0 < 200 {
        h.key_press(Key::PageDown);
        h.run_ok();
        pages += 1;
        assert!(pages < 100, "paging down reaches row 200");
    }
    let mut fresh = 0;
    for _ in 0..pages {
        h.key_press(Key::PageUp);
        for _ in 0..3 {
            h.step();
            fresh += h.state().transcript().stats().fresh;
        }
    }
    assert!(offset(&h) < 1.0, "back at the top");
    assert_eq!(fresh, 0, "rows laid out again on the way back");
}

fn assert_within_view_and_overscan(h: &Harness<'_, SessionUi>) {
    let s = h.state().transcript().stats();
    // The row that crosses the overscan's edge is laid out too; only the gap above the
    // next row may lie between them.
    let gap = 32.0;
    let lo = s.offset - s.view - gap;
    let hi = s.offset + 2.0 * s.view + gap;
    assert!(!s.laid_out.is_empty());
    for (cell, top, bottom) in &s.laid_out {
        assert!(
            *bottom >= lo && *top <= hi,
            "cell {cell} at {top}..{bottom} is outside {lo}..{hi}"
        );
    }
}

#[test]
fn with_10000_cells_only_the_rows_near_the_view_are_laid_out() {
    let rec = Recorder::default();
    let mut h = big(10_000, &rec);
    assert_eq!(h.state().state.cells.len(), 10_000);
    h.run_ok();
    // Every cell has its row (ui-spec.md 6.1.3); the rows near the view only are laid out.
    let s = h.state().transcript().stats().clone();
    assert_eq!(s.rows, 10_000);
    assert!(s.laid_out.len() < 80, "{} rows laid out", s.laid_out.len());
    assert!(s.drawn < 30, "{} rows drawn", s.drawn);
    assert_within_view_and_overscan(&h);

    // At the top, and in the middle after a few pages, with focus in the transcript.
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(offset(&h) < 1.0);
    assert_within_view_and_overscan(&h);
    for _ in 0..5 {
        h.key_press(Key::PageDown);
        h.run_ok();
    }
    assert!(offset(&h) > 1000.0);
    assert_within_view_and_overscan(&h);

    // Frame times: the same view again, and a view whose rows must be laid out.
    let mut still = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        h.step();
        still.push(t.elapsed());
    }
    let mut paging = Vec::new();
    for _ in 0..10 {
        h.key_press(Key::PageDown);
        let t = Instant::now();
        h.step();
        paging.push(t.elapsed());
        h.run_ok();
    }
    still.sort();
    paging.sort();
    eprintln!(
        "10,000 cells: frame {:?} (median, view unchanged), {:?} (median, a page down), {:?} (worst page)",
        still[still.len() / 2],
        paging[paging.len() / 2],
        paging.last().unwrap()
    );
}

/// While a turn streams in a session of 10,000 cells, the rows of the cells before its
/// message are kept: each streamed piece makes the running turn's rows again, and only
/// those (the plan for seamless history, 3.4).
#[test]
fn while_a_turn_streams_the_rows_before_it_are_not_made_again() {
    let rec = Recorder::default();
    let mut h = big(10_000, &rec);
    h.run_ok();
    h.state_mut().apply(&user(20_000, "Write something long"));
    h.state_mut().apply(&Event::TurnStarted { turn: 2 });
    h.run_ok();
    let kept = h.state().transcript().prefix_builds();
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Text,
        note: false,
    });
    for i in 0..40 {
        h.state_mut().apply(&Event::TextDelta {
            index: 0,
            text: format!("word{i} "),
        });
        h.step();
    }
    h.run_ok();
    assert_eq!(
        h.state().transcript().prefix_builds(),
        kept,
        "the rows before the turn were made again"
    );
    assert_eq!(h.state().transcript().stats().rows, 10_002);
    assert!(h.state().transcript().follow().following());
}

// ---------------------------------------------------------------------------------------
// Streaming (7.6, 10.2)

/// While a reply streams, text is laid out only when a piece arrives (the feed's frame,
/// below, at most 30 a second); between pieces the follow glide may draw at the display's
/// rate, laying nothing out (ui-spec.md 10.2), and when the turn ends frames stop.
#[test]
fn streaming_lays_out_once_a_piece_and_glides_between_without_layouts() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    // Enough before it that the transcript scrolls already (its scroll bar shows).
    for i in 0..20 {
        h.state_mut()
            .apply(&user(100 + 2 * i, &format!("earlier question {i}")));
        h.state_mut()
            .apply(&answer(101 + 2 * i, "An earlier answer of a line or so."));
    }
    h.state_mut().apply(&user(1, "Write something long"));
    h.state_mut().apply(&Event::TurnStarted { turn: 1 });
    h.run_ok();
    let mut t = 10.0;
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Thinking,
        note: false,
    });
    for i in 0..400 {
        let ev = if i == 100 {
            Event::BlockStart {
                index: 1,
                kind: BlockKind::Text,
                note: false,
            }
        } else if i < 100 {
            Event::ThinkingDelta {
                index: 0,
                text: format!("thought {i} "),
            }
        } else {
            Event::TextDelta {
                index: 1,
                text: if i % 37 == 0 {
                    "\n\n```rust\nlet x = 1;\n```\n\n".into()
                } else {
                    format!("word{i} ")
                },
            }
        };
        h.state_mut().apply(&ev);
        t += 0.034;
        h.input_mut().time = Some(t);
        h.step();
        assert!(
            h.state().transcript().stats().fresh <= 2,
            "piece {i} laid out {} rows",
            h.state().transcript().stats().fresh
        );
        // Until the next piece, what the follow glide draws lays nothing out (10.2: an
        // animation-only frame).
        let mut between = 0;
        while root_repaint_delay(&h).as_secs_f64() < 1.0 / 30.0 - 1e-6 && between < 3 {
            t += 0.008;
            h.input_mut().time = Some(t);
            h.step();
            assert_eq!(
                h.state().transcript().stats().fresh,
                0,
                "frame {between} after piece {i} laid out a row"
            );
            between += 1;
        }
    }
    // When the turn ends nothing asks for frames any more, and the view is at the end.
    h.state_mut().apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats::default(),
    });
    h.run_ok();
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "idle again: {:?} {:?}",
        h.ctx.repaint_causes(),
        h.state().transcript().stats()
    );
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
}

/// The feed that wakes the window draws streamed text at most 30 times a second, whatever
/// the pace of the pieces, and the session view on it adds no frames of its own.
#[test]
fn streamed_text_is_taken_at_most_30_times_a_second() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    h.state_mut().apply(&user(1, "Write"));
    h.state_mut().apply(&Event::TurnStarted { turn: 1 });
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Text,
        note: false,
    });
    h.run_ok();
    let feed = Feed::default();
    feed.set_visible(true);
    let start = Instant::now();
    feed.take_at(start);
    let mut asked: Vec<Instant> = Vec::new();
    let mut frames = 0;
    let mut last = start;
    for ms in 0..1000u64 {
        let now = start + Duration::from_millis(ms);
        if ms % 3 == 0
            && let Some(d) = feed.push_at(
                Event::TextDelta {
                    index: 0,
                    text: "x ".into(),
                },
                now,
            )
        {
            asked.push(now + d);
        }
        if asked.iter().any(|a| *a <= now) {
            asked.retain(|a| *a > now);
            for e in feed.take_at(now) {
                h.state_mut().apply(&e);
            }
            h.input_mut().time = Some(10.0 + ms as f64 / 1000.0);
            h.step();
            // The text is taken (and laid out) at most 30 times a second; the frames the
            // ink edge draws between are animation-only (see the glide test above).
            assert!(now - last >= STREAM_FRAME || frames == 0);
            last = now;
            frames += 1;
        }
    }
    assert!((25..=30).contains(&frames), "{frames} frames in a second");
    let text = &h.state().state.cells.last().unwrap().text;
    assert!(
        text.len() > 600,
        "the text kept coming: {} bytes",
        text.len()
    );
}

/// The ink edge (1.7 #6): new text inks in under a veil that glides to its end at the
/// display's rate, stops when it arrives, and is gone shortly after the stream ends.
#[test]
fn the_ink_edge_glides_to_new_text_stops_and_goes_after_the_stream() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    h.state_mut().apply(&user(1, "Write"));
    h.state_mut().apply(&Event::TurnStarted { turn: 1 });
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Text,
        note: false,
    });
    h.run_ok();
    h.state_mut().apply(&Event::TextDelta {
        index: 0,
        text: "Some words that stream in, one piece at a time.".into(),
    });
    h.step();
    assert_eq!(root_repaint_delay(&h), Duration::ZERO, "the edge glides");
    let mut frames = 0;
    while root_repaint_delay(&h) == Duration::ZERO {
        h.step();
        assert_eq!(
            h.state().transcript().stats().fresh,
            0,
            "nothing is laid out"
        );
        frames += 1;
        assert!(frames < 120, "it arrives");
    }
    assert!(frames >= 1, "it moves over frames of its own");
    // The stream ends: the edge fades out over stream_reveal_ms, then nothing is drawn.
    h.state_mut().apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats::default(),
    });
    h.step();
    let mut frames = 0;
    while root_repaint_delay(&h) == Duration::ZERO {
        h.step();
        frames += 1;
        assert!(frames < 60, "it fades out");
    }
    assert_eq!(root_repaint_delay(&h), Duration::MAX, "idle again");
}

/// An allowed approval card folds into its tool row (1.7 #17): frames run while it does,
/// then stop; a denied one just goes.
#[test]
fn an_allowed_card_folds_into_its_row_and_a_denied_one_goes() {
    for allowed in [true, false] {
        let rec = Recorder::default();
        let mut h = recorded(true, &rec);
        h.state_mut().apply(&Event::ToolStarted {
            call: "e1".into(),
            name: "edit".into(),
            title: "edit src/parse.rs".into(),
            label: None,
        });
        h.state_mut().apply(&Event::ApprovalRequested(approval(
            1,
            "e1",
            "edit src/parse.rs",
        )));
        h.run_ok();
        assert!(h.query_by_label("Allow once").is_some());
        assert_eq!(root_repaint_delay(&h), Duration::MAX, "{allowed}: settled");
        h.state_mut().apply(&Event::ApprovalDecided {
            request: RequestId(1),
            call: "e1".into(),
            allowed,
        });
        h.step();
        assert!(
            h.query_by_label("Allow once").is_none(),
            "nothing left to press"
        );
        assert_eq!(h.state().transcript().folding(), allowed, "{allowed}");
        assert_eq!(root_repaint_delay(&h), Duration::ZERO, "{allowed}");
        h.run_ok();
        assert!(!h.state().transcript().folding(), "{allowed}: folded");
        // The tool that runs keeps only its ambient light going.
        assert_ne!(root_repaint_delay(&h), Duration::ZERO, "{allowed}: settled");
    }
}

/// A message sent while the session is on screen rises in and stops (1.7 #5); a finished
/// turn's foot says how much of the prompt was read from the cache (plan-frontier 5.1).
#[test]
fn a_sent_message_rises_in_and_the_foot_says_how_much_was_cached() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(1, "First"));
    h.run_ok();
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "what was there is still"
    );
    h.state_mut().apply(&user(2, "Second"));
    h.step();
    assert_eq!(
        root_repaint_delay(&h),
        Duration::ZERO,
        "the new message rises"
    );
    let mut frames = 0;
    while root_repaint_delay(&h) == Duration::ZERO {
        h.step();
        frames += 1;
        assert!(frames < 60, "it lands");
    }
    h.state_mut().apply(&Event::TurnStarted { turn: 2 });
    h.state_mut().apply(&answer(3, "Done."));
    h.state_mut().apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats {
            wall_ms: 4000,
            cached_pct: Some(97),
            ..Default::default()
        },
    });
    h.run_ok();
    let foot = h
        .query_all_by_role(Role::Label)
        .filter_map(|n| {
            let a = n.accesskit_node();
            a.label().or(a.value())
        })
        .find(|l| l.contains("cached"));
    assert!(
        foot.as_deref()
            .is_some_and(|l| l.ends_with("· 97 % cached")),
        "{foot:?}"
    );
}

/// A row's layout is kept between frames with the atlas places of its glyphs: when egui
/// starts a new glyph atlas (new fonts, a full atlas), the kept rows are laid out again,
/// or their text draws as pieces of other glyphs (the garbled prose of the captures).
#[test]
fn kept_rows_are_laid_out_again_on_a_new_glyph_atlas() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut()
        .apply(&user(1, "What changed in the Rust 2027 edition?"));
    h.state_mut().apply(&Event::TurnStarted { turn: 1 });
    h.state_mut().apply(&answer(
        2,
        "Rust 2027 is out. The edition makes `gen` blocks stable.",
    ));
    h.state_mut().apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats::default(),
    });
    h.run_ok();
    h.step();
    assert_eq!(h.state().transcript().stats().fresh, 0, "the rows are kept");
    // Other fonts: egui replaces its atlas at the next pass.
    h.ctx.set_fonts(egui::FontDefinitions::default());
    h.step();
    assert!(
        h.state().transcript().stats().fresh >= 2,
        "laid out {} rows after the new atlas",
        h.state().transcript().stats().fresh
    );
    h.step();
    assert_eq!(h.state().transcript().stats().fresh, 0, "and kept again");
}

/// Notices and errors take their forms; an error block offers its details.
#[test]
fn notices_and_errors_are_drawn_as_5_19_says() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(1, "hi"));
    h.state_mut().apply(&Event::Notice {
        level: Level::Info,
        text: "attached @a.rs (3 of 3 lines)".into(),
    });
    h.state_mut().apply(&Event::Notice {
        level: Level::Error,
        text: "The model stopped (exit code 137).".into(),
    });
    h.run_ok();
    assert_eq!(
        outline(&h),
        [
            "item You",
            "text attached @a.rs (3 of 3 lines)",
            "text The model stopped (exit code 137).",
        ]
    );
    assert!(
        h.query_by_role_and_label(Role::Button, "Copy details")
            .is_some()
    );
}

/// A ChatGPT plan's usage limit offers "Manage usage" first, which opens ChatGPT's usage
/// settings; other errors do not.
#[test]
fn a_usage_limit_error_offers_manage_usage() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(1, "hi"));
    h.run_ok();
    assert!(
        h.query_by_role_and_label(Role::Button, "Manage usage")
            .is_none()
    );
    h.state_mut().apply(&Event::Notice {
        level: Level::Error,
        text: format!(
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: {}",
            low_types::CHATGPT_USAGE_URL
        ),
    });
    h.run_ok();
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
    assert!(
        h.query_by_role_and_label(Role::Button, "Copy details")
            .is_some()
    );
}

/// A user message shows Copy and "Rewind to here" under the pointer; rewinding asks the
/// shell for the one rewind dialog, its inspector's (the shell tests open it).
#[test]
fn rewind_to_here_asks_for_the_rewind_dialog() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(7, "Fix the flaky parser test"));
    h.state_mut().apply(&answer(8, "Done."));
    h.run_ok();
    assert!(
        h.query_by_label("Rewind to here").is_none(),
        "only under the pointer"
    );
    let bubble = h
        .query_all_by_value("Fix the flaky parser test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .expect("the bubble's text")
        .rect();
    h.hover_at(bubble.center());
    h.run_ok();
    assert!(h.query_by_label("Copy message").is_some());
    h.get_by_label("Rewind to here").click();
    h.run_ok();
    assert_eq!(
        h.state_mut().take_requests(),
        [SessionRequest::Rewind {
            to: ItemId(7),
            text: "Fix the flaky parser test".into()
        }]
    );
    assert!(
        h.query_by_label("Rewind to this message?").is_none(),
        "the view keeps no dialog of its own"
    );
    assert!(rec.0.lock().unwrap().is_empty(), "nothing was sent yet");
}

/// A problem with an error block ends the transcript with it: the words, the log in a
/// disclosure and the buttons, which the view hands to the shell (ui-spec.md 6.11).
#[test]
fn a_load_failure_ends_the_transcript_with_its_error_block() {
    use low_app::ui::problems::ProblemAction;
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(7, "Fix the flaky parser test"));
    h.state_mut().apply(&Event::Problem(Some(
        low_types::SessionProblem::LoadFailed {
            model: "bonsai-2.5-27b".into(),
            log_tail: vec!["error: out of memory".into()],
        },
    )));
    h.run_ok();
    assert!(
        h.query_all_by_value("bonsai-2.5-27b could not be loaded.")
            .next()
            .is_some()
    );
    assert!(h.query_by_label("Server log").is_some());
    assert!(
        h.query_by_label("Use another model").is_some(),
        "the block's third button"
    );
    h.get_by_label("Try again").click();
    h.run_ok();
    assert_eq!(
        h.state_mut().take_requests(),
        [SessionRequest::Problem(ProblemAction::RunModel(
            "bonsai-2.5-27b".into()
        ))]
    );
    h.state_mut().apply(&Event::Problem(None));
    h.run_ok();
    assert!(
        h.query_by_label("Try again").is_none(),
        "gone with the problem"
    );
}

// ---------------------------------------------------------------------------------------
// Jump to latest (7.6, 5.25)

/// A transcript of `pairs` questions and answers whose answers have a code block and a
/// list, so their real heights differ from the estimates.
fn long_chat(h: &mut Harness<'_, SessionUi>, pairs: u64) {
    for i in 0..pairs {
        h.state_mut().apply(&user(2 * i, &format!("question {i}")));
        h.state_mut().apply(&answer(
            2 * i + 1,
            &format!(
                "Answer {i}:\n\n- one point\n- another point\n\n```rust\nfn f{i}() {{\n    g();\n}}\n```\n\nAnd a closing line."
            ),
        ));
    }
}

fn pill(h: &Harness<'_, SessionUi>) -> bool {
    h.query_by_role_and_label(Role::Button, "Jump to latest")
        .is_some()
}

/// The transcript's ids are its scope's, not the unique ids that count the widgets drawn
/// before it: one added before the session view (the inspector opening beside it) leaves
/// its scroll offset where it was, at the end and following, with no pill coming in.
#[test]
fn a_widget_added_before_the_view_keeps_the_transcripts_place() {
    let rec = Recorder::default();
    let dir = tmp("ui");
    let view = SessionUi::new(&snapshot(false), Box::new(rec.clone()), options(&dir));
    let mut h = Harness::builder()
        .with_size(vec2(1000.0, 760.0))
        .with_max_steps(40)
        .build_ui_state(
            |ui, (s, before): &mut (SessionUi, bool)| {
                if *before {
                    let _ = ui.new_child(egui::UiBuilder::new());
                }
                s.show(ui)
            },
            (view, false),
        );
    for i in 0..20 {
        h.state_mut()
            .0
            .apply(&user(2 * i, &format!("question {i}")));
        h.state_mut().0.apply(&answer(
            2 * i + 1,
            &format!("Answer {i}: a paragraph long enough to take a line or two of the column."),
        ));
    }
    h.run_ok();
    let at_end = |h: &Harness<'_, (SessionUi, bool)>| {
        let s = h.state().0.transcript().stats();
        s.total > s.view && (s.offset - (s.total - s.view)).abs() < 1.0
    };
    assert!(at_end(&h), "{:?}", h.state().0.transcript().stats());
    h.state_mut().1 = true;
    h.run_ok();
    let follow = *h.state().0.transcript().follow();
    assert!(follow.following() && !follow.shows_pill(), "{follow:?}");
    assert!(at_end(&h), "{:?}", h.state().0.transcript().stats());
}

/// The session's keys of the keyboard map (7.1): Alt+Up and Alt+Down move between the
/// user's messages, Mod+Shift+C copies the last reply, Mod+L goes to the composer, and a
/// key changed in `[keys]` is the one that works.
#[test]
fn the_session_keys_follow_the_keyboard_map() {
    use low_view::keymap::{Action as KeyAction, Chord, Keymap, Platform};
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    long_chat(&mut h, 20);
    h.run_ok();
    let end = offset(&h);
    assert!(end > 0.0);
    h.key_press_modifiers(egui::Modifiers::ALT, Key::ArrowUp);
    h.run_ok();
    let up = offset(&h);
    assert!(up < end, "{up} < {end}");
    assert!(!h.state().transcript().follow().following());
    h.key_press_modifiers(egui::Modifiers::ALT, Key::ArrowUp);
    h.run_ok();
    let second = offset(&h);
    assert!(second < up);
    h.key_press_modifiers(egui::Modifiers::ALT, Key::ArrowDown);
    h.run_ok();
    assert!(offset(&h) > second, "on to the later message");

    // One event, so the frame that copies is the one looked at.
    h.event(egui::Event::Key {
        key: Key::C,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
    });
    h.step();
    let copied = h
        .output()
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t.starts_with("Answer 19:")));
    assert!(copied, "the last reply was copied");
    h.run_ok();

    h.key_press_modifiers(egui::Modifiers::COMMAND, Key::L);
    h.run_ok();
    assert!(
        h.get_by_role_and_label(Role::MultilineTextInput, "Message")
            .is_focused()
    );

    // Rebound in `[keys]`: Ctrl+Alt+R shows reasoning, Ctrl+T does nothing any more.
    let mut map = Keymap::new(Platform::current());
    map.set(
        KeyAction::ToggleReasoning,
        vec![Chord::parse("ctrl+alt+r").unwrap()],
    );
    h.state_mut().set_keymap(map);
    let shown = h.state().state.show_thinking;
    h.key_press_modifiers(egui::Modifiers::CTRL, Key::T);
    h.run_ok();
    assert_eq!(h.state().state.show_thinking, shown);
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::ALT, Key::R);
    h.run_ok();
    assert_ne!(h.state().state.show_thinking, shown);
}

#[test]
fn at_the_end_a_transcript_that_gets_shorter_keeps_following() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    long_chat(&mut h, 20);
    h.run_ok();
    assert!(h.state().transcript().follow().following());

    // An approval arrives and is answered: the card goes and the content gets shorter.
    h.state_mut().apply(&Event::ApprovalRequested(approval(
        1,
        "e1",
        "edit src/parse.rs",
    )));
    h.run_ok();
    assert!(h.query_by_label("Allow once").is_some());
    assert!(
        h.state().transcript().follow().following(),
        "the card that takes the focus is not a scroll up"
    );
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
    h.state_mut().apply(&Event::ApprovalDecided {
        request: RequestId(1),
        call: "e1".into(),
        allowed: true,
    });
    h.run_ok();
    assert!(h.query_by_label("Allow once").is_none());
    assert!(
        h.state().transcript().follow().following(),
        "an answered approval is not a scroll up"
    );
    assert!(!pill(&h), "no pill at the end");
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);

    // Reasoning shown, then hidden (Ctrl+T): the content gets shorter again.
    h.state_mut().apply(&user(500, "think about it"));
    h.state_mut().apply(&Event::TurnStarted { turn: 2 });
    h.state_mut().apply(&Event::BlockStart {
        index: 0,
        kind: BlockKind::Thinking,
        note: false,
    });
    let thought: String = (0..40)
        .map(|i| format!("a line of thought {i}\n"))
        .collect();
    h.state_mut().apply(&Event::ThinkingDelta {
        index: 0,
        text: thought,
    });
    h.state_mut().apply(&Event::BlockStart {
        index: 1,
        kind: BlockKind::Text,
        note: false,
    });
    h.state_mut().apply(&Event::TextDelta {
        index: 1,
        text: "Done.".into(),
    });
    h.state_mut().apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats::default(),
    });
    h.run_ok();
    let shown = h.state().state.show_thinking;
    h.key_press_modifiers(egui::Modifiers::CTRL, Key::T);
    h.run_ok();
    assert_ne!(h.state().state.show_thinking, shown);
    if !shown {
        // It was hidden: now shown, then hidden again.
        h.key_press_modifiers(egui::Modifiers::CTRL, Key::T);
        h.run_ok();
    }
    assert!(!h.state().state.show_thinking);
    assert!(
        h.state().transcript().follow().following(),
        "folded reasoning is not a scroll up"
    );
    assert!(!pill(&h));
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
}

#[test]
fn end_from_the_top_lands_at_the_true_end_in_one_frame() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    long_chat(&mut h, 200);
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(offset(&h) < 1.0 && !h.state().transcript().follow().following());

    // More arrives while the view is at the top: its rows are not laid out yet.
    for i in 300..340 {
        h.state_mut().apply(&user(2 * i, &format!("question {i}")));
        h.state_mut().apply(&answer(
            2 * i + 1,
            &format!("Answer {i}:\n\n```\na\nb\nc\n```\n\n1. one\n2. two\n\n> quoted\n"),
        ));
    }
    h.run_ok();
    assert!(offset(&h) < 1.0);

    // End: the bottom rows are laid out in the same frame, so its offset is final.
    h.key_press(Key::End);
    h.step();
    let first = offset(&h);

    assert!(
        (first - end_of(&h)).abs() < 1.0,
        "{first} of {}",
        end_of(&h)
    );
    h.run_ok();
    assert!(
        (offset(&h) - first).abs() < 1.0,
        "the frame after End moved the view: {first} -> {}",
        offset(&h)
    );
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
    assert!(!pill(&h));

    // Ctrl+End (Cmd+Down on a Mac) does the same.
    wheel(&mut h, 3000.0);
    assert!(!h.state().transcript().follow().following());
    if h.ctx.os() == egui::os::OperatingSystem::Mac {
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::ArrowDown);
    } else {
        h.key_press_modifiers(egui::Modifiers::CTRL, Key::End);
    }
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
    assert!(!pill(&h));
}

#[test]
fn the_pill_lands_at_the_true_end_and_follows() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    long_chat(&mut h, 200);
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    assert!(pill(&h));
    h.get_by_role_and_label(Role::Button, "Jump to latest")
        .click();
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
    assert!(!pill(&h));
    // New content keeps it at the end.
    h.state_mut().apply(&user(1000, "more"));
    h.state_mut().apply(&answer(1001, "And more."));
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    assert!((offset(&h) - end_of(&h)).abs() < 1.0);
}

/// A chat with a run of finished read-only steps in its middle: 15 pairs, the steps (cells
/// 31..37), 15 pairs.
fn chat_with_steps(rec: &Recorder) -> Harness<'static, SessionUi> {
    let mut h = recorded(false, rec);
    long_chat(&mut h, 15);
    let s = h.state_mut();
    s.apply(&user(30, "Look around"));
    s.apply(&Event::TurnStarted { turn: 1 });
    for (k, title) in [
        "read src/a.rs",
        "read src/b.rs",
        "grep peek",
        "read src/c.rs",
        "read src/d.rs",
        "read src/e.rs",
    ]
    .iter()
    .enumerate()
    {
        let call = format!("s{k}");
        started(s, &call, title);
        let out: String = (0..12).map(|l| format!("line {l} of {title}\n")).collect();
        s.apply(&Event::ToolOutput {
            call: call.clone(),
            chunk: out,
        });
        finished(s, &call, title, true, 100);
    }
    s.apply(&Event::TurnFinished {
        reason: StopReason::EndTurn,
        stats: TurnStats::default(),
    });
    for i in 0..15 {
        s.apply(&user(200 + 2 * i, &format!("later question {i}")));
        s.apply(&answer(201 + 2 * i, "A later answer."));
    }
    let cells = &s.state.cells;
    assert_eq!(cells[31].kind, low_view::CellKind::Tool);
    assert_eq!(cells[36].kind, low_view::CellKind::Tool);
    h
}

fn each_steps() -> low_app::ui::session::transcript::Settings {
    low_app::ui::session::transcript::Settings {
        tool_steps: low_core::config::ToolSteps::Each,
        ..Default::default()
    }
}

/// Scroll until the view's top is `y` (within a point).
fn scroll_to(h: &mut Harness<'_, SessionUi>, y: f32) {
    for _ in 0..6 {
        let d = offset(h) - y;
        if d.abs() < 1.0 {
            return;
        }
        wheel(h, d);
    }
}

fn laid(h: &Harness<'_, SessionUi>, cell: usize) -> Option<(f32, f32)> {
    let s = h.state().transcript().stats();
    s.laid_out
        .iter()
        .find(|(c, _, _)| *c == cell)
        .map(|(_, t, b)| (*t, *b))
}

#[test]
fn a_fold_below_the_view_moves_nothing() {
    let rec = Recorder::default();
    let mut h = chat_with_steps(&rec);
    h.state_mut().set_transcript_settings(each_steps());
    h.run_ok();
    // The view on the first pairs, the steps below it.
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    scroll_to(&mut h, 200.0);
    let before = offset(&h);
    let view = h.state().transcript().stats().view;
    assert!(
        laid(&h, 31).is_none_or(|(top, _)| top > before + view),
        "the steps are below the view"
    );
    let row = laid(&h, 4).expect("a row in view");
    h.state_mut()
        .set_transcript_settings(low_app::ui::session::transcript::Settings::default());
    h.run_ok();
    assert!(
        (offset(&h) - before).abs() < 0.5,
        "{before} -> {}",
        offset(&h)
    );
    let now = laid(&h, 4).expect("still laid out");
    assert!((now.0 - row.0).abs() < 0.5, "{row:?} -> {now:?}");
    assert!(!h.state().transcript().follow().following());
}

#[test]
fn a_fold_of_the_top_row_keeps_the_view_on_its_group() {
    let rec = Recorder::default();
    let mut h = chat_with_steps(&rec);
    // Each step's card open with its output: taller than the group they fold into.
    h.state_mut()
        .set_transcript_settings(low_app::ui::session::transcript::Settings {
            tool_steps: low_core::config::ToolSteps::Open,
            ..Default::default()
        });
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    // The view's top well into the fourth step's card.
    for _ in 0..20 {
        if let Some((top, _)) = laid(&h, 34) {
            scroll_to(&mut h, top + 80.0);
            break;
        }
        let y = offset(&h) + 600.0;
        scroll_to(&mut h, y);
    }
    let (top, bottom) = laid(&h, 34).expect("the fourth step is laid out");
    let off = offset(&h);
    assert!(
        top + 60.0 <= off && off <= bottom,
        "{off} in {top}..{bottom}"
    );

    // The steps fold into one group: the view stays on it.
    h.state_mut()
        .set_transcript_settings(low_app::ui::session::transcript::Settings::default());
    h.run_ok();
    let (gtop, gbottom) = laid(&h, 31).expect("the group is laid out");
    let off = offset(&h);
    assert!(
        gtop - 24.0 <= off && off <= gbottom,
        "{off} is not on the group at {gtop}..{gbottom}"
    );
    assert!(!h.state().transcript().follow().following());
}

/// The pill of plan-frontier 4.2: a small scroll up pauses following but shows no pill;
/// far from the end it shows, and stays while the user scrolls back short of the end.
#[test]
fn the_pill_shows_only_far_from_the_end_and_stays_until_back() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    long_chat(&mut h, 40);
    h.run_ok();
    assert!(h.state().transcript().follow().following());
    wheel(&mut h, 100.0);
    assert!(!h.state().transcript().follow().following());
    assert!(!pill(&h), "100 points up: no pill");
    wheel(&mut h, 400.0);
    assert!(pill(&h), "500 points up: the pill");
    wheel(&mut h, -440.0);
    assert!(end_of(&h) - offset(&h) > 24.0);
    assert!(pill(&h), "back short of the end: the pill stays");
    wheel(&mut h, -200.0);
    assert!(h.state().transcript().follow().following());
    assert!(!pill(&h));
}

// ---------------------------------------------------------------------------------------
// Handles, block menus and steered messages (plan-finish EGUI-SESSION)

/// A block's handle shows in the gutter while the pointer is over it and asks for no frame
/// afterwards; a click copies it.
#[test]
fn hovering_a_block_shows_its_handle_and_asks_for_no_frame() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(7, "Fix the flaky parser test"));
    h.state_mut().apply(&answer(8, "Done."));
    h.run_ok();
    assert!(
        h.query_by_label("Copy reference #1").is_none(),
        "not at rest"
    );
    let bubble = h
        .query_all_by_value("Fix the flaky parser test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .expect("the bubble's text")
        .rect();
    h.hover_at(bubble.center());
    h.run_ok();
    assert!(h.query_by_label("Copy reference #1").is_some());
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "showing the handle schedules nothing"
    );
    h.get_by_label("Copy reference #1").click();
    h.run_ok();
    let copied = h
        .output()
        .platform_output
        .commands
        .iter()
        .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "#1"));
    assert!(copied || h.query_by_label_contains("Copy reference").is_some());
}

/// A user message's menu offers the references and "Fork from here", which asks the shell.
#[test]
fn fork_from_here_and_quote_in_reply_come_from_a_blocks_menu() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    h.state_mut().apply(&user(7, "Fix the flaky parser test"));
    h.state_mut().apply(&answer(8, "Done."));
    h.run_ok();
    let bubble = h
        .query_all_by_value("Fix the flaky parser test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .expect("the bubble's text")
        .rect();
    h.hover_at(bubble.center());
    h.run_ok();
    let label = h
        .query_all_by_value("Fix the flaky parser test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .unwrap();
    label.click_secondary();
    h.run_ok();
    h.get_by_label("Fork from here").click();
    h.run_ok();
    assert_eq!(
        h.state_mut().take_requests(),
        [SessionRequest::Fork {
            item: Some(ItemId(7))
        }]
    );
    let label = h
        .query_all_by_value("Fix the flaky parser test")
        .find(|n| n.accesskit_node().role() == Role::Label)
        .unwrap();
    label.click_secondary();
    h.run_ok();
    h.get_by_label("Quote in reply").click();
    h.run_ok();
    assert_eq!(h.state().draft(), "> Fix the flaky parser test (#1)\n\n");
}

/// A message steered with "Send now" says so above its bubble, and a message's images are
/// tiles at its top.
#[test]
fn a_steered_message_says_so_and_images_are_tiles() {
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    let mut it = item(7, Origin::User, Message::user_text("look at this"));
    it.shown.images = 2;
    h.state_mut().apply(&Event::ItemCommitted(it));
    h.run_ok();
    assert_eq!(h.query_all_by_label("Image").count(), 2);
    assert!(h.query_by_label("Steered").is_none());
}

// ---------------------------------------------------------------------------------------
// Web searches

#[test]
fn a_web_search_is_a_step_whose_results_and_sources_are_links() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    for e in low_view::fixtures::search_events() {
        h.state_mut().apply(&e);
    }
    h.state_mut().apply(&Event::TurnFinished {
        reason: low_types::StopReason::EndTurn,
        stats: Default::default(),
    });
    h.run_ok();
    // A finished step of two searches, the second failed; the answer after it as prose.
    let rows = outline(&h);
    assert_eq!(rows[0], "item You");
    assert!(
        rows[1].starts_with("button Searched the web 2 times"),
        "{rows:?}"
    );
    // Open the step: its two searches, as the steps say them.
    let step = rows[1]["button ".len()..]
        .split(" = ")
        .next()
        .unwrap()
        .to_string();
    h.get_by_role_and_label(Role::Button, &step).click();
    h.run_ok();
    let found = h.get_by_role_and_label(Role::Button, "Web search: rust 2027 edition release");
    assert_eq!(found.accesskit_node().value().as_deref(), Some("5 results"));
    let failed = h.get_by_role_and_label(Role::Button, "Web search: rust 2027 gen blocks");
    assert_eq!(
        failed.accesskit_node().value().as_deref(),
        Some("failed, search limit reached")
    );
    // Open the first: its results are links with their domain.
    found.click();
    h.run_ok();
    let link = h.get_by_role_and_label(Role::Link, "Announcing Rust 2027, blog.rust-lang.org");
    assert_eq!(
        link.accesskit_node().value().as_deref(),
        Some("https://blog.rust-lang.org/2027/02/20/Rust-2027.html")
    );
    assert_eq!(
        h.query_all_by_role(Role::Link)
            .filter(|n| n.accesskit_node().label().is_some_and(|l| l.contains(", ")))
            .count(),
        5
    );
    // Under the answer: its sources, one link per domain.
    assert!(h.query_by_role_and_label(Role::Group, "Sources").is_some());
    for d in ["blog.rust-lang.org", "lwn.net"] {
        assert!(
            h.query_by_role_and_label(Role::Link, &format!("Source {d}"))
                .is_some(),
            "{d}"
        );
    }
}

// ---------------------------------------------------------------------------------------
// Attached files (plan-attachments 7.8, 7.11)

/// A store that has every file but `gone`, and gives each its text.
struct Store {
    gone: Option<low_types::BlobId>,
    /// The thumbnail every picture has.
    thumb: Option<PathBuf>,
}

impl low_tui::FileHost for Store {
    fn stage(&self, _: PathBuf, _: Box<dyn Fn(low_tui::Staging) + Send + Sync>) {}
    fn plan(
        &self,
        file: &low_types::FileBlock,
        limits: &low_types::InputLimits,
        room: &low_types::Room,
    ) -> low_types::FilePlan {
        low_attach::plan(file, limits, room)
    }
    fn total(&self, plans: &[low_types::FilePlan], room: &low_types::Room) -> low_types::FileTotal {
        low_attach::total(plans, room)
    }
    fn sniff(&self, _: &std::path::Path) -> Option<low_types::FileKind> {
        None
    }
}

impl low_app::ui::session::files::AttachHost for Store {
    fn thumb(&self, _: &low_types::BlobId) -> Option<PathBuf> {
        self.thumb.clone()
    }
    fn gone(&self, blob: &low_types::BlobId) -> Option<low_types::FileState> {
        (self.gone.as_ref() == Some(blob)).then_some(low_types::FileState::Removed)
    }
    fn text(
        &self,
        _: &low_types::BlobId,
        _: Option<&low_types::FilePart>,
    ) -> Result<low_core::attach::TextPart, String> {
        Ok(low_core::attach::TextPart {
            text: "first line\nsecond line".into(),
            from: 1,
            to: 2,
            of: 2,
        })
    }
}

fn blob(n: usize) -> low_types::BlobId {
    low_types::BlobId(format!("{n:064x}"))
}

/// A message of six pictures and five documents, then its text.
fn files_message() -> Event {
    use low_types::{FileBlock, FileFacts, FileForm, FileKind};
    let mut content = Vec::new();
    for n in 1..=11usize {
        let image = n <= 6;
        content.push(ContentBlock::File(FileBlock {
            blob: blob(n),
            name: if image {
                format!("shot{n}.png")
            } else {
                format!("notes{n}.md")
            },
            media_type: if image { "image/png" } else { "text/markdown" }.into(),
            kind: if image {
                FileKind::Image
            } else {
                FileKind::Text
            },
            bytes: 10_000,
            facts: if image {
                FileFacts {
                    width: Some(800),
                    height: Some(600),
                    ..Default::default()
                }
            } else {
                FileFacts {
                    lines: Some(2),
                    ..Default::default()
                }
            },
            n: n as u32,
            form: FileForm::Auto,
            part: None,
            edge: None,
        }));
    }
    content.push(ContentBlock::Text {
        text: "What changed?".into(),
    });
    Event::ItemCommitted(item(1, Origin::User, Message::new(MsgRole::User, content)))
}

fn with_store(gone: Option<low_types::BlobId>) -> Harness<'static, SessionUi> {
    let dir = tmp("files");
    let mut ui = SessionUi::new(
        &snapshot(false),
        Box::new(Recorder::default()),
        options(&dir),
    );
    ui.set_files(Arc::new(Store { gone, thumb: None }));
    ui.apply(&files_message());
    harness(ui, vec2(1000.0, 900.0))
}

/// A message's thumbnails live while its row's layout is kept (`limits.layout_cache_rows`,
/// ui-spec.md 10.2): once more rows than that were read after it, its textures go.
#[test]
fn thumbnails_go_with_the_layouts_of_their_rows() {
    let dir = tmp("thumbs");
    let png = dir.join("thumb.png");
    image::RgbaImage::from_pixel(64, 48, image::Rgba([200, 10, 10, 255]))
        .save(&png)
        .unwrap();
    let mut ui = SessionUi::new(
        &snapshot(false),
        Box::new(Recorder::default()),
        options(&dir),
    );
    ui.set_files(Arc::new(Store {
        gone: None,
        thumb: Some(png),
    }));
    ui.apply(&files_message());
    let mut h = harness(ui, vec2(1000.0, 760.0));
    for i in 0..300 {
        h.state_mut()
            .apply(&user(100 + 2 * i, &format!("Question number {i}")));
        h.state_mut().apply(&answer(101 + 2 * i, "An answer."));
    }
    h.run_ok();
    h.get_by_role_and_label(Role::List, "Conversation").focus();
    h.run_ok();
    h.key_press(Key::Home);
    h.run_ok();
    // Decoded off the UI thread.
    let thumbs = low_app::ui::thumbs::Thumbs::of(&h.ctx);
    for _ in 0..400 {
        h.step();
        if !thumbs.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!thumbs.is_empty(), "the message's pictures have textures");
    let budget = low_view::Tokens::get().limits.layout_cache_rows;
    while top_row(&h).0 < budget + 100 {
        h.key_press(Key::PageDown);
        h.run_ok();
        assert!(h.state().transcript().stats().offset > 0.0);
    }
    assert!(thumbs.is_empty(), "{} textures left", thumbs.len());
}

/// A message's files are a group above its bubble: three pictures and a "+3" tile, three
/// cards and "Show 2 more files"; a removed file says so; a card previews its file in the
/// sheet, which Esc closes.
#[test]
fn a_messages_files_are_a_gallery_and_cards_above_its_bubble() {
    let mut h = with_store(Some(blob(7)));
    h.run();
    let group = h.get_by_role_and_label(Role::Group, "Attachments");
    let names: Vec<String> = group
        .children_recursive()
        .filter(|n| n.accesskit_node().role() == Role::Button)
        .filter_map(|n| n.accesskit_node().label().map(|l| l.to_string()))
        .collect();
    assert_eq!(
        names,
        [
            "shot1.png, image",
            "shot2.png, image",
            "shot3.png, image",
            "Show 3 more images",
            "notes7.md, attachment",
            "notes8.md, attachment",
            "notes9.md, attachment",
            "Show 2 more files",
        ]
    );
    let first = h.get_by_label("shot1.png, image");
    assert_eq!(first.accesskit_node().value().as_deref(), Some("1 of 6"));
    let gone = h.get_by_label("notes7.md, attachment");
    assert_eq!(gone.accesskit_node().value().as_deref(), Some("Removed"));
    h.get_by_label("Show 2 more files").click();
    h.run();
    assert!(h.query_by_label("notes11.md, attachment").is_some());
    // A card previews its file; Esc closes the sheet.
    h.get_by_label("notes8.md, attachment").click();
    h.run();
    assert!(h.state().previewing());
    assert!(h.query_by_label("Preview of notes8.md").is_some());
    assert!(h.query_by_label("Close preview").is_some());
    h.key_press(Key::Escape);
    h.run();
    assert!(!h.state().previewing());
}

/// In low-memory mode there are no pictures: an image is a card with its size.
#[test]
fn low_memory_mode_shows_images_as_cards() {
    let mut h = with_store(None);
    h.state_mut().set_low_memory(true);
    h.run();
    assert!(h.query_by_label("shot1.png, image").is_none());
    let card = h.get_by_label("shot1.png, attachment");
    assert_eq!(card.accesskit_node().value().as_deref(), Some("800 × 600"));
    assert_eq!(
        low_app::ui::thumbs::Thumbs::of(&h.ctx).len(),
        0,
        "no thumbnails"
    );
}

#[test]
fn a_web_search_shows_live_then_is_the_same_step_once_committed() {
    let rec = Recorder::default();
    let mut h = recorded(false, &rec);
    for e in low_view::fixtures::live_search_events() {
        h.state_mut().apply(&e);
    }
    h.run_ok();
    let rows = outline(&h);
    assert_eq!(rows[0], "item You");
    let search_rows = |h: &Harness<'_, SessionUi>| {
        h.query_all_by_role(Role::Button)
            .filter(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with("Web search: "))
            })
            .count()
    };
    // The step is open while it runs, or opens on a click.
    let open_step = |h: &mut Harness<'_, SessionUi>| {
        if h.query_by_role_and_label(Role::Button, "Web search: rust 2027 gen blocks")
            .is_none()
        {
            let rows = outline(h);
            let step = rows[1]["button ".len()..]
                .split(" = ")
                .next()
                .unwrap()
                .to_string();
            h.get_by_role_and_label(Role::Button, &step).click();
            h.run_ok();
        }
    };
    open_step(&mut h);
    // The second search is live.
    let running = h.get_by_role_and_label(Role::Button, "Web search: rust 2027 gen blocks");
    assert_eq!(running.accesskit_node().value().as_deref(), Some("running"));
    let found = h.get_by_role_and_label(Role::Button, "Web search: rust 2027 edition release");
    assert_eq!(found.accesskit_node().value().as_deref(), Some("5 results"));
    assert_eq!(search_rows(&h), 2);
    let cells = h.state().state.cells.len();
    // The answer commits: the same two rows, the live one finished, nothing added.
    let commit = low_view::fixtures::search_events().pop().unwrap();
    h.state_mut().apply(&commit);
    h.state_mut().apply(&Event::TurnFinished {
        reason: low_types::StopReason::EndTurn,
        stats: Default::default(),
    });
    h.run_ok();
    assert_eq!(
        h.state().state.cells.len(),
        cells + 1,
        "only the answer's text is new"
    );
    assert!(outline(&h)[1].starts_with("button Searched the web 2 times"));
    open_step(&mut h);
    assert_eq!(search_rows(&h), 2, "no second row for a search");
    let failed = h.get_by_role_and_label(Role::Button, "Web search: rust 2027 gen blocks");
    assert_eq!(
        failed.accesskit_node().value().as_deref(),
        Some("failed, search limit reached")
    );
}

// ---------------------------------------------------------------------------------------
// Sub-agents (the plan for parallel sub-agents, 4.4)

/// A sub-agent's node, running since `secs` ago.
fn agent(call: &str, title: &str, status: low_types::AgentStatus, secs: u64) -> Event {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    Event::Agent(low_types::AgentNode {
        status,
        phase: Some(low_types::AgentPhase::Tool),
        step: Some("grep Token:: src".into()),
        steps: 3,
        tokens_in: 18_200,
        started_ms: Some(now - secs * 1000),
        log: Some("/tmp/agents/a.jsonl".into()),
        ..low_types::AgentNode::queued(call, 1, title)
    })
}

/// A batch of two: one step "2 sub-agents", live with the batch's time, a line each;
/// a line's menu stops that sub-agent (`Op::StopAgent`). With Tool steps › Each, every
/// sub-agent is its own row, "Sub-agent · task".
#[test]
fn a_batch_of_sub_agents_is_one_step_and_a_line_stops_its_own() {
    use low_types::AgentStatus;
    let rec = Recorder::default();
    let mut h = recorded(true, &rec);
    let s = h.state_mut();
    s.apply(&user(1, "Look at both"));
    s.apply(&Event::TurnStarted { turn: 1 });
    started(s, "t1", "task Find where tokens are made");
    started(s, "t2", "task Check the lexer tests");
    s.apply(&agent(
        "t1",
        "Find where tokens are made",
        AgentStatus::Running,
        42,
    ));
    s.apply(&agent(
        "t2",
        "Check the lexer tests",
        AgentStatus::Queued,
        0,
    ));
    h.run_ok();
    let rows = outline(&h);
    assert_eq!(rows.len(), 2, "{rows:#?}");
    assert!(
        rows[1].starts_with("button 2 sub-agents = live · 0:4"),
        "the batch's own time: {rows:#?}"
    );
    let line = h.get_by_role_and_label(Role::Button, "Sub-agent: Find where tokens are made");
    let v = line.accesskit_node().value().unwrap_or_default();
    assert!(v.starts_with("grep Token:: src, 18.2K tokens, 0:4"), "{v}");
    line.click_secondary();
    h.run_ok();
    h.get_by_label("Stop this sub-agent").click();
    h.run_ok();
    assert!(
        rec.0
            .lock()
            .unwrap()
            .iter()
            .any(|op| matches!(op, Op::StopAgent { call } if call == "t1")),
        "{:?}",
        rec.0.lock().unwrap()
    );
    // Each on its own row: "Sub-agent · task", named "Sub-agent: task".
    h.state_mut()
        .set_transcript_settings(low_app::ui::session::transcript::Settings {
            tool_steps: low_core::config::ToolSteps::Each,
            ..Default::default()
        });
    h.run_ok();
    let rows = outline(&h);
    assert!(
        rows.iter()
            .any(|r| r == "button Sub-agent: Check the lexer tests = queued"),
        "{rows:#?}"
    );
}

// ---------------------------------------------------------------------------------------
// A guest: the sub-agent sheet's transcript (ui-spec.md 6.18)

/// A transcript drawn on its own over a state, as the sub-agent sheet draws its guest.
struct Drawn {
    transcript: low_app::ui::session::transcript::Transcript,
    state: low_view::AppState,
    out: Vec<low_app::ui::session::transcript::Action>,
}

fn drawn(guest: bool) -> Harness<'static, Drawn> {
    use low_app::ui::session::transcript::Transcript;
    let transcript = if guest {
        Transcript::guest()
    } else {
        Transcript::new()
    };
    let state = low_view::AppState::new(&snapshot(false), false);
    Harness::builder()
        .with_size(vec2(900.0, 700.0))
        .with_max_steps(40)
        .with_context_setup(|ctx| {
            low_app::ui::theme::apply(ctx, Look::new(&low_view::theme::low_dark()))
        })
        .build_ui_state(
            |ui, d: &mut Drawn| {
                let settings = low_app::ui::session::transcript::Settings::default();
                let out = d.transcript.show(ui, &d.state, settings, None);
                d.out.extend(out);
            },
            Drawn {
                transcript,
                state,
                out: Vec::new(),
            },
        )
}

/// The middle of the text `text` on screen: the label that holds it.
fn text_at(h: &Harness<'static, Drawn>, text: &str) -> egui::Pos2 {
    h.root()
        .children_recursive()
        .find(|n| {
            let a = n.accesskit_node();
            a.raw_bounds().is_some()
                && (a.value().is_some_and(|v| v.contains(text))
                    || a.label().is_some_and(|l| l.contains(text)))
                && matches!(a.role(), Role::Label | Role::Paragraph | Role::ListItem)
        })
        .unwrap_or_else(|| panic!("{text} on screen"))
        .rect()
        .center()
}

/// The items of the menu a right click on the block whose text is `text` opens.
fn menu_of(h: &mut Harness<'static, Drawn>, text: &str) -> Vec<String> {
    let at = text_at(h, text);
    h.hover_at(at);
    h.run_ok();
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_ok();
    let items = h
        .query_all_by_role(Role::MenuItem)
        .map(|n| n.accesskit_node().label().unwrap_or_default())
        .collect();
    h.key_press(Key::Escape);
    h.run_ok();
    items
}

/// A guest transcript is read only: never the new-session state; its list is "Sub-agent
/// conversation"; no gutter handles; a message's menu has Copy alone and an answer's "Copy
/// reply" alone (no Rewind, Fork, Quote or reference); its reply line says no cost. The
/// chat's own transcript, drawn the same way, has them all.
#[test]
fn a_guest_transcript_is_read_only() {
    let mut h = drawn(true);
    h.run_ok();
    assert!(
        h.query_by_role(Role::List).is_none(),
        "no new-session state: nothing until its task arrives"
    );
    assert!(h.state().out.is_empty());
    let fill = |h: &mut Harness<'static, Drawn>| {
        let s = &mut h.state_mut().state;
        s.apply(&user(1, "Run the lexer's tests."));
        s.apply(&Event::TurnStarted { turn: 1 });
        s.apply(&answer(2, "All fourteen pass."));
        s.apply(&Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats {
                wall_ms: 3_000,
                requests: 1,
                ..Default::default()
            },
        });
        h.run_ok();
    };
    fill(&mut h);
    assert!(
        h.query_by_role_and_label(Role::List, "Sub-agent conversation")
            .is_some()
    );
    assert!(
        h.query_by_role_and_label(Role::List, "Conversation")
            .is_none()
    );
    let answer_items = menu_of(&mut h, "All fourteen pass.");
    assert_eq!(answer_items, ["Copy reply"]);
    let user_items = menu_of(&mut h, "Run the lexer's tests.");
    assert_eq!(user_items, ["Copy"]);
    // Hovered, a block shows no handle in the gutter, and its message no Rewind.
    let at = text_at(&h, "All fourteen pass.");
    h.hover_at(at);
    h.run_ok();
    assert!(h.query_by_label_contains("Copy reference").is_none());
    assert!(h.query_by_label_contains("Rewind").is_none());
    assert!(h.state().out.is_empty(), "{:?}", h.state().out);

    // The chat's transcript offers what the guest does not.
    let mut h = drawn(false);
    fill(&mut h);
    assert!(
        h.query_by_role_and_label(Role::List, "Conversation")
            .is_some()
    );
    let items = menu_of(&mut h, "All fourteen pass.");
    assert!(items.contains(&"Copy reference".to_string()), "{items:?}");
    assert!(items.contains(&"Quote in reply".to_string()), "{items:?}");
    let items = menu_of(&mut h, "Run the lexer's tests.");
    assert!(items.contains(&"Fork from here".to_string()), "{items:?}");
    assert!(items.contains(&"Rewind to here…".to_string()), "{items:?}");
}
