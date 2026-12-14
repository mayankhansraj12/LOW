//! `low-app --self-test` (ui-spec.md 10.5, 12.4): what it runs and measures, apart from
//! the window. The `native` feature opens the window and feeds each frame to a
//! [`Driver`]; the tests drive the same screens headless.
//!
//! - A scripted model ([`serve`]) on 127.0.0.1 answers like an OpenAI-compatible server
//!   that reads the prompt for a while (`prompt_progress`) and then streams its reply word
//!   by word, so the reading updates and the redraws a second while streaming can be
//!   counted.
//! - The first session sends a message and the reply is read and streamed: the frames
//!   drawn in each phase give `read_updates_per_s` and `stream_redraws_per_s`.
//! - Then the workspace is held still for two seconds (the fields `idle_frames_2s`,
//!   `input_frames_2s` and `idle_causes`), and each case asked for with `--case` is put on
//!   screen ([`Case`]), settled, and held still for two seconds.
//! - Last, the palette and a toast are opened, and the shadows they cast are counted with
//!   the look in low-memory mode (`low_memory_shadows`, 0 to pass).
//! - `settle` opens and closes the inspector and brings the jump pill in and out (each
//!   with its motion), waits [`SETTLE`] (at least `settle_ms`) and holds still: frames
//!   must have stopped. The native window cannot move the pointer, so its hover step is the
//!   headless test's (`tests/selftest.rs`). `launch` plays the launch animation over the
//!   workspace, as a cold launch does ([`Shell::start_intro`]), and waits for it to end:
//!   `launch_ms` is how long it ran (at most `LAUNCH_MAX_MS`), `launch_live` what was
//!   still moving once it ended and the screen settled (0).
//! - `stream_layouts_per_s` counts the frames that laid out streamed text, apart from the
//!   frames the follow glide and the working indicator draw between them
//!   (`stream_redraws_per_s`, reported with no limit); `read_updates_per_s` counts the
//!   frames that showed a new reading value, apart from the indicator's.
//! - `agent_sheet` puts up the Agents tab's finished batch with its selected sub-agent's
//!   own log written under LOW_HOME ([`agent_log`]), opens the sub-agent sheet on it, holds
//!   it still for two seconds once its transcript arrived, and closes it.
//! - `history` opens a session of its own, puts the long session in its view
//!   ([`Screens::history`]), scrolls it up [`HISTORY_STEP`] a frame as the wheel would
//!   until its first cell is at the top, then jumps to the latest: the `history_` fields
//!   (every cell is in the one scroll range, so no frame shows a gap; the drift is how far
//!   the row at the top moved beyond the scroll asked for as rows above were first laid
//!   out; the frames' times while scrolling).

use crate::shell::Shell;
use crate::ui::session::transcript::FrameStats;
use crate::ui::theme;
use egui::Context;
use low_core::wiring::Target;
use low_types::{AppEvent, JobId, JobSpec, Level, ProjectId, SessionId, Snapshot, UnfinishedJob};
use low_view::app::review::ReviewAction;
use low_view::app::usage::UsageAction;
use low_view::app::{
    AppAction, InspectorTab, ModelsView, Outcome, PaletteAction, Route, SettingsSection, UiAction,
    ViewMode,
};
use low_view::selftest::{Case, CaseReport, IDLE_WINDOW_SECS, REVIEW_MOVE, Report};
use low_view::{AppState, CellKind, Phase};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How long the session may take to open, a turn to finish, and a case's screen to appear.
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
pub const TURN_TIMEOUT: Duration = Duration::from_secs(30);
pub const APPEAR_TIMEOUT: Duration = Duration::from_secs(10);
/// A screen is left to settle this long before it is held still.
pub const SETTLE: Duration = Duration::from_millis(500);
pub const IDLE_WINDOW: Duration = Duration::from_secs(IDLE_WINDOW_SECS as u64);
/// Frames this soon after input are counted as caused by it.
pub const AFTER_INPUT: Duration = Duration::from_millis(250);

/// The driver always asks for its next frame within [`IDLE_WINDOW`]. A window that draws
/// nothing for [`NUDGE_AFTER`] is brought to the front and asked again; one that draws
/// nothing for [`STALL_AFTER`] ends the run with a stalled line ([`Watch`]).
pub const NUDGE_AFTER: Duration = Duration::from_secs(5);
pub const STALL_AFTER: Duration = Duration::from_secs(30);

/// What the first session is asked.
pub const MESSAGE: &str = "Show me what LOW can draw.";

/// [`Case::History`]: the turns of the long session it scrolls, R10K
/// (`low_view::fixtures::long_session(1430)`, 10,010 cells: the plan for seamless
/// history, G4).
pub const HISTORY_TURNS: usize = 1430;
/// [`Case::History`]: how far each frame scrolls up, in points.
pub const HISTORY_STEP: f32 = 600.0;

/// What the scripted model answers, word by word.
pub const REPLY: &str = "## What LOW draws\n\nA reply with **bold**, *italic*, `code` and a list:\n\n- one\n- two\n  - nested\n\n```rust\nfn main() {\n    println!(\"hello from the self-test\");\n}\n```\n\n> A quote, to finish.";

// ---------------------------------------------------------------------------------------
// Attached files

/// Where the attach cases write their files.
fn attach_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("low-selftest-attach-{}", std::process::id()))
}

/// The attach cases' files, written once: four pictures of different shapes and a text
/// file.
pub fn attach_files() -> std::io::Result<Vec<std::path::PathBuf>> {
    let dir = attach_dir();
    std::fs::create_dir_all(&dir)?;
    let mut out = Vec::new();
    for (k, (name, w, h)) in [
        ("screenshot.png", 1456u32, 819u32),
        ("diagram.png", 1200, 800),
        ("photo.png", 800, 1200),
        ("chart.png", 640, 480),
        ("sketch.png", 900, 900),
    ]
    .into_iter()
    .enumerate()
    {
        let path = dir.join(name);
        if !path.exists() {
            let img = image::RgbaImage::from_fn(w, h, |x, y| {
                let t = (x * 255 / w.max(1)) as u8;
                let u = (y * 255 / h.max(1)) as u8;
                image::Rgba([
                    (t / 2).wrapping_add(40 * k as u8),
                    u / 2 + 60,
                    160u8.wrapping_add(t / 4),
                    255,
                ])
            });
            img.save(&path).map_err(std::io::Error::other)?;
        }
        out.push(path);
    }
    let notes = dir.join("notes.md");
    if !notes.exists() {
        let text: String = (1..=212).map(|i| format!("- note {i}\n")).collect();
        std::fs::write(&notes, text)?;
    }
    out.insert(2, notes);
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Sub-agents

/// The agents case's selected sub-agent.
pub const AGENTS_SELECTED: &str = "selftest-agent-2";

/// A finished batch of three sub-agents in turn 1, each with its steps (so nothing is read
/// from a log): one done, one failed, one stopped at its step limit.
pub fn agents_batch() -> Vec<low_types::Event> {
    use low_types::{AgentLimit, AgentNode, AgentStatus, AgentStep, AgentStepState, Event};
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let node = |k: u32, title: &str, status, steps: u32| AgentNode {
        status,
        steps,
        actions: steps,
        tokens_in: 12_400 * u64::from(k),
        tokens_out: 310,
        cost_usd: Some(0.006),
        started_ms: Some(now - 60_000),
        ended_ms: Some(now - 20_000 + u64::from(k) * 1000),
        max_steps: Some(25),
        max_tokens: Some(300_000),
        ..AgentNode::queued(format!("selftest-agent-{k}"), 1, title)
    };
    let mut out = vec![
        Event::Agent(node(1, "Find where tokens are made", AgentStatus::Done, 3)),
        Event::Agent(node(2, "Check the lexer tests", AgentStatus::Done, 3)),
        Event::Agent(AgentNode {
            error: Some("the provider limited requests".into()),
            ..node(3, "Read the parser docs", AgentStatus::Failed, 3)
        }),
        Event::Agent(AgentNode {
            limit: Some(AgentLimit::Steps(25)),
            ..node(4, "Summarise the open issues", AgentStatus::Stopped, 3)
        }),
    ];
    for k in 1..=4u32 {
        for (j, title) in [
            "glob tests/**/*.rs",
            "read tests/lexer.rs:1-150",
            "bash cargo test lexer",
        ]
        .into_iter()
        .enumerate()
        {
            out.push(Event::AgentStep {
                call: format!("selftest-agent-{k}"),
                step: AgentStep {
                    id: format!("s{j}"),
                    title: title.into(),
                    label: None,
                    state: AgentStepState::Done,
                    detail: Some("6 files".into()),
                    at_ms: now - 50_000,
                    elapsed_ms: Some(100),
                },
            });
        }
    }
    out
}

/// [`Case::AgentSheet`]'s sub-agent's own log, as its engine writes one: its task, a
/// command it ran, and its report. Written under the test's `LOW_HOME`; the sheet reads it
/// (`low_core::subagent::watch`, `saved`).
pub fn agent_log(paths: &low_core::config::Paths) -> std::io::Result<std::path::PathBuf> {
    use low_core::session::{Record, SessionLog};
    use low_types::{
        ContentBlock, ItemId, Message, Origin, ResultPart, Role, ToolSummary, TranscriptItem,
        TurnStats,
    };
    let dir = paths.state.join("selftest").join("agents");
    let path = dir.join(format!("{AGENTS_SELECTED}.jsonl"));
    let _ = std::fs::remove_file(&path);
    let item = |id: u64, origin: Origin, message: Message| Record::Item {
        item: TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn: 1,
            origin,
            message,
            tokens: Default::default(),
            shown: Default::default(),
        },
    };
    let records = [
        Record::Session {
            shell: None,
            v: 1,
            id: SessionId(AGENTS_SELECTED.into()),
            cwd: dir.display().to_string(),
            created: "2026-12-04T09:00:00Z".into(),
            model: "mock/self-test".into(),
            low: env!("CARGO_PKG_VERSION").into(),
            profile: None,
            forked_from: None,
        },
        item(
            1,
            Origin::User,
            Message::user_text("Run the lexer's tests and say which fail and why."),
        ),
        item(
            2,
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![
                    ContentBlock::Text {
                        text: "I'll run the lexer's tests.".into(),
                    },
                    ContentBlock::ToolUse {
                        id: "c1".into(),
                        name: "bash".into(),
                        input: serde_json::json!({"command": "cargo test lexer"}),
                        raw: None,
                    },
                ],
            ),
        ),
        Record::Tool {
            item: ItemId(2),
            call: "c1".into(),
            summary: ToolSummary {
                ok: true,
                title: "bash cargo test lexer".into(),
                detail: Some("14 passed".into()),
                elapsed_ms: 2_100,
                ..Default::default()
            },
            label: None,
            agent: None,
        },
        item(
            3,
            Origin::ToolResults,
            Message::new(
                Role::User,
                vec![ContentBlock::ToolResult {
                    tool_use_id: "c1".into(),
                    content: vec![ResultPart::text("test result: ok. 14 passed; 0 failed")],
                    is_error: false,
                }],
            ),
        ),
        item(
            4,
            Origin::Assistant,
            Message::assistant_text("All 14 of the lexer's tests pass; none fails."),
        ),
        Record::Turn {
            stats: TurnStats::default(),
        },
    ];
    let mut log = SessionLog::open(&path)?;
    for r in &records {
        log.append(r)?;
    }
    Ok(path)
}

// ---------------------------------------------------------------------------------------
// The scripted model

/// How the scripted model answers one request: it reads for `read` (a progress chunk
/// every `read_every`), then streams [`REPLY`] over `stream` (repeated to fill it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub read: Duration,
    pub read_every: Duration,
    pub stream: Duration,
    pub word_every: Duration,
}

impl Pace {
    /// The first session's turn: long enough to count frames in each phase.
    pub const FIRST: Pace = Pace {
        read: Duration::from_millis(1_500),
        read_every: Duration::from_millis(40),
        stream: Duration::from_millis(2_000),
        word_every: Duration::from_millis(12),
    };
    /// Later turns (the background session's): they outlast its case's idle window.
    pub const LATER: Pace = Pace {
        read: Duration::from_millis(500),
        read_every: Duration::from_millis(40),
        stream: Duration::from_millis(6_000),
        word_every: Duration::from_millis(12),
    };
}

/// The SSE chunks of one answer and the pause before each.
pub fn script(pace: Pace) -> Vec<(Duration, String)> {
    let mut out = Vec::new();
    let reads = (pace.read.as_millis() / pace.read_every.as_millis().max(1)).max(1) as u32;
    let total = 8_100u32;
    for i in 1..=reads {
        let processed = total * i / reads;
        let ms = pace.read_every.as_secs_f64() * 1000.0 * f64::from(i);
        out.push((
            pace.read_every,
            serde_json::json!({
                "choices": [],
                "prompt_progress": {"processed": processed, "total": total, "cache": 0, "time_ms": ms},
            })
            .to_string(),
        ));
    }
    let words = (pace.stream.as_millis() / pace.word_every.as_millis().max(1)).max(1) as usize;
    let pieces: Vec<&str> = REPLY.split_inclusive([' ', '\n']).collect();
    for i in 0..words {
        // The reply, then again after a rule, as often as the time asks for.
        let piece = if i > 0 && i % pieces.len() == 0 {
            "\n\n---\n\n"
        } else {
            pieces[i % pieces.len()]
        };
        out.push((
            pace.word_every,
            serde_json::json!({"choices": [{"index": 0, "delta": {"content": piece}}]}).to_string(),
        ));
    }
    out.push((
        Duration::ZERO,
        serde_json::json!({
            "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": total, "completion_tokens": words},
        })
        .to_string(),
    ));
    out.push((Duration::ZERO, "[DONE]".into()));
    out
}

/// Start the scripted model on 127.0.0.1 and return its base URL. The first chat request
/// is answered at [`Pace::FIRST`], the others at [`Pace::LATER`]. It needs tokio's `net`
/// and `io-util`, which `low-core` turns on.
pub async fn serve() -> std::io::Result<String> {
    serve_with(Pace::FIRST, Pace::LATER).await
}

/// [`serve`], answering the first chat request at `first` and the others at `later`.
pub async fn serve_with(first: Pace, later: Pace) -> std::io::Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let url = format!("http://{}/v1", listener.local_addr()?);
    let chats = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let chats = chats.clone();
            tokio::spawn(async move {
                let _ = sock.set_nodelay(true);
                let mut req = Vec::new();
                let mut buf = [0u8; 8192];
                let head_end = loop {
                    if let Some(i) = req.windows(4).position(|w| w == b"\r\n\r\n") {
                        break i + 4;
                    }
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                };
                let head = String::from_utf8_lossy(&req[..head_end]).into_owned();
                let length = head
                    .lines()
                    .find_map(|l| {
                        let (k, v) = l.split_once(':')?;
                        k.trim()
                            .eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())?
                    })
                    .unwrap_or(0);
                while req.len() < head_end + length {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let path = head.split_whitespace().nth(1).unwrap_or("").to_string();
                if path.ends_with("/chat/completions") {
                    let pace = if chats.fetch_add(1, Ordering::SeqCst) == 0 {
                        first
                    } else {
                        later
                    };
                    let start = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncache-control: no-cache\r\nconnection: close\r\n\r\n";
                    if sock.write_all(start.as_bytes()).await.is_err() {
                        return;
                    }
                    for (wait, data) in script(pace) {
                        if !wait.is_zero() {
                            tokio::time::sleep(wait).await;
                        }
                        let chunk = format!("data: {data}\n\n");
                        if sock.write_all(chunk.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                } else {
                    let (status, body) = if path.ends_with("/models") {
                        ("200 OK", r#"{"data":[{"id":"self-test"}]}"#)
                    } else {
                        ("404 Not Found", r#"{"error":"not here"}"#)
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = sock.write_all(reply.as_bytes()).await;
                }
                let _ = sock.shutdown().await;
            });
        }
    });
    Ok(url)
}

/// The scripted model at `url` as a session's model.
pub fn target(url: &str) -> Target {
    use low_providers::openai_chat::{Dialect, OpenAiCompat};
    Target {
        provider: Arc::new(OpenAiCompat::new("mock", url, None, Dialect::Generic)),
        model: "self-test".into(),
        kind: low_types::ProviderKind::OpenAiCompat,
        label: "mock/self-test".into(),
        thinking: None,
        sampling: Default::default(),
        window: 32_768,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    }
}

// ---------------------------------------------------------------------------------------
// Counting

/// The shadows drawn in the frame so far: egui draws a shadow as a blurred rectangle.
pub fn count_shadows(ctx: &Context) -> u32 {
    fn count(shape: &egui::Shape) -> u32 {
        match shape {
            egui::Shape::Rect(r) => u32::from(r.blur_width > 0.0),
            egui::Shape::Vec(v) => v.iter().map(count).sum(),
            _ => 0,
        }
    }
    let layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    ctx.graphics(|g| {
        layers
            .iter()
            .filter_map(|l| g.get(*l))
            .flat_map(|list| list.all_entries())
            .map(|c| count(&c.shape))
            .sum()
    })
}

/// Frames drawn in a phase, and over how long. The frames of the phase's first step
/// (`settle`: a reading step, a streaming frame) are left out: they show the phase
/// beginning (the message, the new status, egui's second pass of a new layout), not the
/// progress whose rate is limited.
#[derive(Clone, Copy, Debug, Default)]
struct Rate {
    settle: Duration,
    began: Option<Instant>,
    frames: u32,
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Rate {
    fn new(settle: Duration) -> Rate {
        Rate {
            settle,
            ..Rate::default()
        }
    }

    fn frame(&mut self, now: Instant) {
        let began = *self.began.get_or_insert(now);
        if now - began < self.settle {
            return;
        }
        self.frames += 1;
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    /// Frames a second between the first frame and the last; `None` with fewer than two.
    fn per_second(&self) -> Option<f64> {
        let span = (self.last? - self.first?).as_secs_f64();
        (self.frames >= 2 && span > 0.0).then(|| f64::from(self.frames - 1) / span)
    }
}

/// One idle window's counts.
#[derive(Clone, Debug, Default)]
struct Window {
    idle: u32,
    input: u32,
    /// Frames the background session's state changes caused ([`Case::Background`]).
    allowed: u32,
    causes: BTreeMap<String, u32>,
    last_input: Option<Instant>,
}

impl Window {
    fn causes(&self) -> Vec<String> {
        self.causes
            .iter()
            .map(|(c, n)| format!("{c} x{n}"))
            .collect()
    }
}

/// Where a repaint was asked for, as `file:line reason`.
pub fn cause_name(c: &egui::RepaintCause) -> String {
    let file = c.file.rsplit(['/', '\\']).next().unwrap_or(c.file);
    format!("{file}:{} {}", c.line, c.reason).trim().to_string()
}

/// The wake-ups of the window's inbox: events from the host (a background session's state
/// changes among them) and from sessions.
pub fn from_the_inbox(c: &egui::RepaintCause) -> bool {
    c.file.ends_with("bus.rs")
}

/// The self-test's own repaint requests: the timers that end its settle and idle windows.
pub fn from_the_driver(c: &egui::RepaintCause) -> bool {
    c.file.ends_with("selftest.rs")
}

// ---------------------------------------------------------------------------------------
// The driver

/// What the run is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    /// Waiting for the first session to open.
    Opening(Instant),
    /// The first session's turn runs: frames are counted by phase.
    Turn(Instant),
    /// The workspace after the turn, settling, then held still.
    Settle(Next, Instant),
    Hold(Next, Instant),
    /// A case's screen is being put up; `step` counts what was done for it.
    Prepare {
        case: usize,
        since: Instant,
        step: u8,
    },
    /// The palette and a toast, counted with and without low-memory mode.
    Shadows {
        step: u8,
        frames: u8,
    },
    Done,
}

/// What a settled screen is held still for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Next {
    /// The workspace after the turn (the fields of the first self-test).
    Workspace,
    /// The case at this index of [`Driver::cases`].
    Case(usize),
}

/// The self-test, fed each frame of the window after the shell drew it.
pub struct Driver {
    process_start: Instant,
    renderer: String,
    cases: Vec<Case>,
    screens: Screens,
    memory: Box<dyn Fn() -> Option<f64>>,
    first_frame_ms: Option<f64>,
    frames: u32,
    frame_ms: Vec<f64>,
    stage: Stage,
    read: Rate,
    stream: Rate,
    layouts: Rate,
    /// The reading value last drawn.
    read_value: Option<u64>,
    memory_mb: Option<f64>,
    workspace: Window,
    window: Window,
    reports: Vec<CaseReport>,
    shadows: Option<u32>,
    low_memory_shadows: Option<u32>,
    sessions: usize,
    problem: Option<String>,
    line: Option<String>,
}

impl Driver {
    /// `memory` reads the process's memory in MB, when it can.
    pub fn new(
        process_start: Instant,
        renderer: &str,
        cases: Vec<Case>,
        project: ProjectId,
        memory: Box<dyn Fn() -> Option<f64>>,
    ) -> Driver {
        let mut screens = Screens::new(project);
        // The long session is built only for the history case: 10,000 cells would weigh on
        // every other case's memory.
        if cases.contains(&Case::History) {
            screens.history = Some(Arc::new(low_view::sample::long_session(HISTORY_TURNS)));
        }
        Driver {
            process_start,
            renderer: renderer.to_string(),
            cases,
            screens,
            memory,
            first_frame_ms: None,
            frames: 0,
            frame_ms: Vec::new(),
            stage: Stage::Opening(Instant::now()),
            read: Rate::new(crate::bus::read_frame()),
            stream: Rate::new(crate::bus::STREAM_FRAME),
            layouts: Rate::new(crate::bus::STREAM_FRAME),
            read_value: None,
            memory_mb: None,
            workspace: Window::default(),
            window: Window::default(),
            reports: Vec::new(),
            shadows: None,
            low_memory_shadows: None,
            sessions: 0,
            problem: None,
            line: None,
        }
    }

    /// The report's line, once the run is over.
    pub fn finished(&self) -> Option<&str> {
        self.line.as_deref()
    }

    /// Whether the window may close: the report is written.
    pub fn done(&self) -> bool {
        self.stage == Stage::Done
    }

    /// Where the run is, for the watchdog's line: a stage, or the case on screen.
    pub fn at(&self) -> String {
        match self.stage {
            Stage::Opening(_) => "opening".into(),
            Stage::Turn(_) => "turn".into(),
            Stage::Settle(Next::Workspace, _) | Stage::Hold(Next::Workspace, _) => {
                "workspace".into()
            }
            Stage::Settle(Next::Case(i), _)
            | Stage::Hold(Next::Case(i), _)
            | Stage::Prepare { case: i, .. } => self.cases[i].name().into(),
            Stage::Shadows { .. } => "shadows".into(),
            Stage::Done => "done".into(),
        }
    }

    /// Call after each frame with how long it took to build.
    pub fn after_frame(&mut self, shell: &mut Shell, ctx: &Context, took: Duration) {
        self.after_frame_at(shell, ctx, took, Instant::now());
    }

    pub fn after_frame_at(
        &mut self,
        shell: &mut Shell,
        ctx: &Context,
        took: Duration,
        now: Instant,
    ) {
        self.frames += 1;
        self.frame_ms.push(took.as_secs_f64() * 1000.0);
        self.screens.frame_ms = took.as_secs_f64() * 1000.0;
        if self.first_frame_ms.is_none() {
            self.first_frame_ms = Some((now - self.process_start).as_secs_f64() * 1000.0);
        }
        match self.stage {
            Stage::Opening(since) => {
                if let Some(id) = shell.model().active.clone()
                    && let Some(view) = shell.view(&id)
                {
                    view.send_user_text(MESSAGE);
                    self.screens.first = Some(id);
                    self.stage = Stage::Turn(now);
                    ctx.request_repaint();
                } else if now - since > OPEN_TIMEOUT {
                    self.stop("the session did not open", shell, ctx);
                }
            }
            Stage::Turn(since) => {
                let Some(view) = self.screens.first.clone().and_then(|id| shell.view(&id)) else {
                    return self.stop("the session closed", shell, ctx);
                };
                let s = &view.state;
                if s.busy && s.phase == Phase::Reading {
                    // A frame that drew a new reading value (the indicator draws others).
                    let value = s.reading.as_ref().map(|r| u64::from(r.processed));
                    if value.is_some() && value != self.read_value {
                        self.read.frame(now);
                    }
                    self.read_value = value;
                } else if s
                    .cells
                    .iter()
                    .any(|c| c.streaming && c.kind == CellKind::Assistant)
                {
                    self.stream.frame(now);
                    if view.transcript().stats().fresh > 0 {
                        self.layouts.frame(now);
                    }
                }
                if !s.busy && s.cells.iter().any(|c| c.kind == CellKind::Assistant) {
                    self.memory_mb = (self.memory)();
                    self.stage = Stage::Settle(Next::Workspace, now);
                    ctx.request_repaint_after(SETTLE);
                } else if now - since > TURN_TIMEOUT {
                    self.stop("the scripted turn did not finish", shell, ctx);
                }
            }
            Stage::Settle(next, since) => {
                if now - since >= SETTLE {
                    self.window = Window::default();
                    self.stage = Stage::Hold(next, now);
                    ctx.request_repaint_after(IDLE_WINDOW);
                } else {
                    ctx.request_repaint_after(SETTLE - (now - since));
                }
            }
            Stage::Hold(next, since) => {
                if now - since < IDLE_WINDOW {
                    self.count(ctx, now, next);
                    ctx.request_repaint_after(IDLE_WINDOW - (now - since));
                    return;
                }
                let window = std::mem::take(&mut self.window);
                match next {
                    Next::Workspace => {
                        self.workspace = window;
                        self.begin_case(0, now, ctx);
                    }
                    Next::Case(i) => {
                        let case = self.cases[i];
                        let mut problem = None;
                        if case == Case::Background
                            && !self
                                .screens
                                .background
                                .clone()
                                .and_then(|id| shell.view(&id))
                                .is_some_and(|v| v.state.busy)
                        {
                            problem = Some("the background turn ended before the window".into());
                        }
                        if case == Case::Launch {
                            let live = crate::ui::motion::Motion::last_live(ctx).count();
                            self.screens.launch_live = Some(live as u32);
                        }
                        if case == Case::History {
                            problem = self.screens.history_run.problem.clone();
                        }
                        if case == Case::AgentSheet {
                            problem = self.screens.agent_problem.clone();
                            // Its two idle seconds are over: it closes.
                            if let Some(view) =
                                self.screens.first.clone().and_then(|id| shell.view(&id))
                            {
                                if view.agent_sheet().is_none() && problem.is_none() {
                                    problem = Some("the sub-agent sheet was not open".into());
                                }
                                view.close_agent_sheet(ctx);
                            }
                        }
                        let mut report = CaseReport {
                            case: case.name().into(),
                            idle_2s: window.idle,
                            input_2s: window.input,
                            idle_causes: window.causes(),
                            problem,
                            ..Default::default()
                        };
                        if case == Case::Review {
                            self.screens.review_widths(&mut report, shell);
                        }
                        if case == Case::Attach {
                            let n = crate::ui::thumbs::Thumbs::of(ctx).len();
                            self.screens.thumb_textures = Some(n as u32);
                        }
                        self.reports.push(report);
                        self.begin_case(i + 1, now, ctx);
                    }
                }
            }
            Stage::Prepare { case, since, step } => {
                let c = self.cases[case];
                match self.screens.prepare(c, step, shell, ctx) {
                    Some(true) => {
                        self.stage = Stage::Settle(Next::Case(case), now);
                        ctx.request_repaint_after(SETTLE);
                    }
                    Some(false) => {
                        // The history case scrolls a step a frame, for as many frames as
                        // its session is long.
                        self.stage = Stage::Prepare {
                            case,
                            since,
                            step: step.saturating_add(1),
                        };
                        ctx.request_repaint();
                    }
                    None if now - since > APPEAR_TIMEOUT => {
                        self.reports.push(CaseReport {
                            case: c.name().into(),
                            problem: Some("the screen did not appear".into()),
                            ..Default::default()
                        });
                        self.begin_case(case + 1, now, ctx);
                    }
                    None => ctx.request_repaint_after(Duration::from_millis(20)),
                }
            }
            Stage::Shadows { step, frames } => self.shadows(step, frames, shell, ctx),
            Stage::Done => {}
        }
    }

    /// Count a frame of an idle window.
    fn count(&mut self, ctx: &Context, now: Instant, next: Next) {
        // Mouse movement and other input legitimately draw frames (and egui draws a few
        // more while the pointer comes to rest); only frames with no recent input and no
        // state change count against the idle budget.
        if ctx.input(|i| !i.raw.events.is_empty() || i.pointer.is_moving()) {
            self.window.last_input = Some(now);
        }
        if self
            .window
            .last_input
            .is_some_and(|t| now - t < AFTER_INPUT)
        {
            self.window.input += 1;
            return;
        }
        let causes = ctx.repaint_causes();
        let background = matches!(next, Next::Case(i) if self.cases[i] == Case::Background);
        // The driver's own timer (the end of the window) is among the causes egui lists
        // for any frame drawn while it waits; it is not what drew the frame.
        if background
            && causes.iter().any(from_the_inbox)
            && causes
                .iter()
                .all(|c| from_the_inbox(c) || from_the_driver(c))
        {
            self.window.allowed += 1;
            return;
        }
        self.window.idle += 1;
        for c in &causes {
            *self.window.causes.entry(cause_name(c)).or_default() += 1;
        }
    }

    fn begin_case(&mut self, case: usize, now: Instant, ctx: &Context) {
        self.stage = if case < self.cases.len() {
            Stage::Prepare {
                case,
                since: now,
                step: 0,
            }
        } else {
            Stage::Shadows { step: 0, frames: 0 }
        };
        ctx.request_repaint();
    }

    /// Open the palette and a toast, count their shadows, then again in low-memory mode.
    fn shadows(&mut self, step: u8, frames: u8, shell: &mut Shell, ctx: &Context) {
        // Each step is given a few frames: what opens is drawn in the frame after.
        const FRAMES: u8 = 3;
        let next = |d: &mut Driver, step| {
            d.stage = Stage::Shadows { step, frames: 0 };
            ctx.request_repaint();
        };
        if frames < FRAMES {
            self.stage = Stage::Shadows {
                step,
                frames: frames + 1,
            };
            if step == 0 && frames == 0 {
                if shell.model().route != Route::Workspace {
                    shell.dispatch(AppAction::Ui(UiAction::LeaveRoute));
                }
                shell.dispatch(AppAction::Host(AppEvent::Notice {
                    level: Level::Info,
                    text: "The self-test counts the shadows of this toast.".into(),
                }));
                shell.dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Open(None))));
            }
            ctx.request_repaint();
            return;
        }
        match step {
            0 => {
                self.shadows = Some(count_shadows(ctx));
                let look = (*theme::look_of(ctx)).clone();
                theme::apply(ctx, look.with_low_memory(true));
                next(self, 1);
            }
            _ => {
                self.low_memory_shadows = Some(count_shadows(ctx));
                let look = (*theme::look_of(ctx)).clone();
                theme::apply(ctx, look.with_low_memory(false));
                shell.dispatch(AppAction::Ui(UiAction::Palette(PaletteAction::Close)));
                self.finish(shell, ctx);
            }
        }
    }

    fn stop(&mut self, problem: &str, shell: &mut Shell, ctx: &Context) {
        self.problem = Some(problem.into());
        self.finish(shell, ctx);
    }

    fn finish(&mut self, shell: &mut Shell, ctx: &Context) {
        self.sessions = shell.view_count();
        self.line = Some(self.report_line());
        self.stage = Stage::Done;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The report: [`Report`]'s fields, then egui's own.
    pub fn report(&self) -> Report {
        let mut r = Report {
            ui: "egui".into(),
            ok: false,
            // Times are held to their limits in release builds only.
            debug: cfg!(debug_assertions),
            first_frame_ms: self.first_frame_ms.map(round1),
            memory_mb: self.memory_mb.map(round1),
            stream_redraws_per_s: self.stream.per_second().map(round1),
            stream_layouts_per_s: self.layouts.per_second().map(round1),
            read_updates_per_s: self.read.per_second().map(round1),
            low_memory_shadows: self.low_memory_shadows,
            frame_ms_p95: Some(round2(p95(&self.frame_ms))),
            // Without the launch case: no launch animation, nothing left live.
            launch_ms: Some(self.screens.launch_ms.map_or(0.0, round1)),
            launch_live: Some(self.screens.launch_live.unwrap_or(0)),
            // Measured by `tests/switch.rs`, not by the self-test's window.
            switch_ms: None,
            // The Mac keeps the last five session screens (L-04); egui keeps the views of
            // its open sessions.
            switch_back_ms: None,
            // Measured on the Mac; egui keeps the views of its open sessions.
            switch_cold_ms: None,
            switch_kept_ms: None,
            history_cells: None,
            history_drift_pt: None,
            // egui holds every cell: a row's shift as rows above are laid out is its drift.
            history_estimate_drift_pt: None,
            history_gap_frames: None,
            history_page_ms_p95: None,
            history_hitch_ms: None,
            // Markdown is laid out on the UI thread, a row at a time, near the view.
            history_cuts_main: None,
            // egui holds every cell from the start.
            history_preload_ms: None,
            thumb_textures: self.screens.thumb_textures,
            cases: self.reports.clone(),
            problem: self.problem.clone(),
        };
        self.screens.history_run.report(&mut r);
        if self.problem.is_none() {
            if r.stream_redraws_per_s.is_none() {
                r.problem = Some("no frame was drawn while the reply streamed".into());
            } else if self.shadows == Some(0) {
                r.problem = Some("the palette and the toast drew no shadow to count".into());
            }
        }
        r.settle();
        r
    }

    fn report_line(&self) -> String {
        let mut v = serde_json::to_value(self.report()).expect("a report serialises");
        let w = &self.workspace;
        let extra = serde_json::json!({
            "renderer": self.renderer,
            "rss_mb": round1(self.memory_mb.unwrap_or(0.0)),
            "idle_frames_2s": w.idle,
            "input_frames_2s": w.input,
            "frames": self.frames,
            "sessions": self.sessions,
            "shadows": self.shadows,
            "stream_frames": self.stream.frames,
            "layout_frames": self.layouts.frames,
            "read_frames": self.read.frames,
            "idle_causes": w.causes(),
            "history_first_frame_ms": self.screens.history_run.first_frame_ms.map(round2),
        });
        if let (Some(map), serde_json::Value::Object(more)) = (v.as_object_mut(), extra) {
            map.extend(more);
        }
        v.to_string()
    }
}

/// The sessions the cases' screens are made of, and how each screen is put up.
#[derive(Clone, Debug)]
pub struct Screens {
    /// The project the sessions are in.
    pub project: ProjectId,
    /// The session that ran the first turn: the one on screen.
    pub first: Option<SessionId>,
    /// The session [`Case::Background`] runs a turn in.
    pub background: Option<SessionId>,
    /// When [`Case::Launch`] started the launch animation.
    pub launch_started: Option<Instant>,
    /// Thumbnail textures alive at the end of [`Case::Attach`].
    pub thumb_textures: Option<u32>,
    /// How long it ran, in milliseconds, once it ended.
    pub launch_ms: Option<f64>,
    /// What was still live once the launch case's screen had settled.
    pub launch_live: Option<u32>,
    /// [`Case::Review`]: the inspector's width before its edge moved, and how far the move
    /// took it.
    pub review_from: Option<f32>,
    pub review_moved: Option<f32>,
    /// [`Case::History`]: the long session it puts in a view of its own. Without one the
    /// case says so; the tests give a shorter one.
    pub history: Option<Arc<Snapshot>>,
    /// What [`Case::History`] did and measured.
    pub history_run: HistoryRun,
    /// How long the frame just drawn took to build, in milliseconds (the driver's).
    pub frame_ms: f64,
    /// [`Case::AgentSheet`]: what kept its sub-agent's log from being written.
    pub agent_problem: Option<String>,
}

/// What [`Case::History`] did and measured.
#[derive(Clone, Debug, Default)]
pub struct HistoryRun {
    /// The session whose view holds the long session.
    pub session: Option<SessionId>,
    pub cells: usize,
    /// The first frame that drew it, at its end.
    pub first_frame_ms: Option<f64>,
    /// The frames that scrolled, in milliseconds.
    pub frame_ms: Vec<f64>,
    /// The most the row at the top of the view moved beyond the scroll, in points.
    pub drift_pt: f64,
    /// The row at the top before the last scroll: its first cell, its top below the
    /// view's.
    pub top: Option<(usize, f32)>,
    /// The first cell was at the top of the view, and the latest was asked for.
    pub reached_top: bool,
    pub problem: Option<String>,
}

impl HistoryRun {
    /// The report's `history_` fields, once the case ran.
    pub fn report(&self, r: &mut Report) {
        if self.session.is_none() || self.problem.is_some() {
            return;
        }
        r.history_cells = Some(self.cells as u32);
        r.history_drift_pt = Some(round1(self.drift_pt));
        // Every cell is in the one scroll range: the first one held is the session's
        // first, and no frame shows a gap above it.
        r.history_gap_frames = Some(0);
        // A frame scrolls and lays out the rows it brings near the view: a page's time.
        r.history_page_ms_p95 = (!self.frame_ms.is_empty()).then(|| round2(p95(&self.frame_ms)));
        r.history_hitch_ms = self.frame_ms.iter().copied().reduce(f64::max).map(round1);
    }

    /// The row at the top of the view: its first cell, its top below the view's.
    fn top_row(stats: &FrameStats) -> Option<(usize, f32)> {
        stats
            .laid_out
            .iter()
            .find(|l| l.2 > stats.offset)
            .map(|l| (l.0, l.1 - stats.offset))
    }

    /// After a frame that drew the view, scrolled by [`HISTORY_STEP`] or not: how far the
    /// row at the top moved beyond the scroll. `true` once the first cell is at the top.
    fn measure(&mut self, stats: &FrameStats) -> bool {
        // Not at the top, where the step is cut short: the row moved by the step.
        if let Some((cell, y)) = self.top
            && stats.offset > 0.5
            && let Some(l) = stats.laid_out.iter().find(|l| l.0 == cell)
        {
            let moved = (l.1 - stats.offset) - y;
            self.drift_pt = self.drift_pt.max((moved - HISTORY_STEP).abs() as f64);
        }
        self.top = Self::top_row(stats);
        stats.offset <= 0.5 && stats.laid_out.first().is_some_and(|l| l.0 == 0)
    }
}

impl Screens {
    pub fn new(project: ProjectId) -> Screens {
        Screens {
            project,
            first: None,
            background: None,
            launch_started: None,
            thumb_textures: None,
            launch_ms: None,
            launch_live: None,
            review_from: None,
            review_moved: None,
            history: None,
            history_run: HistoryRun::default(),
            frame_ms: 0.0,
            agent_problem: None,
        }
    }

    /// The review case's widths: the range the inspector may take, its width now, and how
    /// far moving its edge by [`REVIEW_MOVE`] took it.
    fn review_widths(&self, report: &mut CaseReport, shell: &mut Shell) {
        use low_view::app::clamp_width;
        use low_view::group::Pane;
        report.inspector_min = Some(f64::from(clamp_width(Pane::Inspector, 0.0)));
        report.inspector_max = Some(f64::from(clamp_width(Pane::Inspector, f32::MAX)));
        report.inspector_w = Some(f64::from(shell.model().layout.inspector.width));
        report.inspector_moved = self.review_moved.map(f64::from);
    }

    /// Put up `case`'s screen, a step a frame: `Some(true)` once it is there, `Some(false)`
    /// when this step is done and the next is due, `None` while waiting.
    pub fn prepare(
        &mut self,
        case: Case,
        step: u8,
        shell: &mut Shell,
        ctx: &Context,
    ) -> Option<bool> {
        let first = self.first.clone()?;
        // What the screen is now, read before anything is asked of the shell.
        let model = shell.model();
        let on_workspace = model.route == Route::Workspace;
        let active = model.active.clone();
        let shows_first = on_workspace && active.as_ref() == Some(&first);
        let first_view = model.view(&first);
        let on_models = matches!(model.route, Route::Models(_));
        let on_settings = matches!(model.route, Route::Settings(_));
        // The Usage page is up once its summary came and no import runs (its end asks
        // again).
        let u = &model.usage;
        let usage_up =
            model.route == Route::Usage && u.summary.is_some() && !u.loading && u.import.is_none();
        let downloads = model.models.downloads.len();
        let agents_shown = model.inspector_shown() == Some(InspectorTab::Agents);
        match (case, step) {
            (
                Case::Workspace
                | Case::Terminal
                | Case::Background
                | Case::Settle
                | Case::Review
                | Case::Launch
                | Case::Attach
                | Case::AttachDrop
                | Case::Agents
                | Case::AgentSheet
                | Case::History,
                0,
            ) => {
                if !on_workspace {
                    shell.dispatch(AppAction::Ui(UiAction::LeaveRoute));
                }
                // The history case leaves its own session on screen.
                if active.as_ref() != Some(&first) {
                    shell.dispatch(AppAction::Ui(UiAction::SelectSession {
                        project: self.project.clone(),
                        id: first.clone(),
                    }));
                }
                let view = if case == Case::Terminal {
                    ViewMode::Terminal
                } else {
                    ViewMode::Rich
                };
                shell.dispatch(AppAction::Ui(UiAction::SetView {
                    id: first.clone(),
                    view,
                }));
                if case == Case::Background {
                    shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(
                        self.project.clone(),
                    ))));
                }
                if case == Case::Settle {
                    // Things move: the inspector opens and the pill comes in; both go on the
                    // next step.
                    shell.dispatch(AppAction::Ui(UiAction::ToggleInspector));
                    crate::ui::session::transcript::preview_pill(ctx, true);
                }
                if case == Case::Review {
                    shell.dispatch(AppAction::Ui(UiAction::ShowInspector(InspectorTab::Review)));
                }
                Some(false)
            }
            // The edge moves by REVIEW_MOVE, then back, and review mode comes and goes.
            (Case::Review, 1) => {
                let from = model.layout.inspector.width;
                self.review_from = Some(from);
                shell.dispatch(AppAction::Ui(UiAction::InspectorWidth(
                    from + REVIEW_MOVE as f32,
                )));
                Some(false)
            }
            (Case::Review, 2) => {
                let from = self.review_from?;
                self.review_moved = Some(model.layout.inspector.width - from);
                shell.dispatch(AppAction::Ui(UiAction::InspectorWidth(from)));
                shell.dispatch(AppAction::Ui(UiAction::Review(ReviewAction::Mode(true))));
                Some(false)
            }
            (Case::Review, 3) => {
                // Review mode shows, its motion ended, before it is left: leaving at once
                // would turn the inspector's slide round mid-way, past the settle time.
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                shell.dispatch(AppAction::Ui(UiAction::Review(ReviewAction::Mode(false))));
                Some(false)
            }
            (Case::Settle, 1) => {
                shell.dispatch(AppAction::Ui(UiAction::ToggleInspector));
                crate::ui::session::transcript::preview_pill(ctx, false);
                Some(false)
            }
            // The launch animation over the workspace, as at a cold launch, to its end.
            (Case::Launch, 2..) => {
                if shell.intro_live() {
                    return None;
                }
                let started = self.launch_started?;
                self.launch_ms = Some(started.elapsed().as_secs_f64() * 1000.0);
                Some(true)
            }
            (Case::Settle | Case::Review | Case::Launch, _) => {
                // The background case's turn may still be running: its events would count
                // as idle frames here, so these cases wait for it to end.
                let background_done = self
                    .background
                    .clone()
                    .and_then(|id| shell.view(&id))
                    .is_none_or(|v| !v.state.busy);
                let ready = shows_first && first_view == ViewMode::Rich && background_done;
                // Review mode's comings and goings slide the inspector: its idle window
                // starts once they have ended.
                if case == Case::Review && crate::ui::motion::Motion::last_live(ctx).transitions > 0
                {
                    return None;
                }
                if case == Case::Launch {
                    ready.then_some(())?;
                    shell.start_intro();
                    self.launch_started = Some(Instant::now());
                    return Some(false);
                }
                ready.then_some(true)
            }
            // A finished batch of three in the first session, the Agents tab open on it
            // and its second sub-agent selected (plan-parallel-agents 6.5). The sheet's
            // case gives that sub-agent a log of its own in LOW_HOME.
            (Case::Agents | Case::AgentSheet, 1) => {
                (shows_first && first_view == ViewMode::Rich).then_some(())?;
                let log = match case {
                    Case::AgentSheet => match agent_log(shell.host().paths()) {
                        Ok(path) => Some(path.display().to_string()),
                        Err(e) => {
                            self.agent_problem = Some(format!("the sub-agent's log: {e}"));
                            None
                        }
                    },
                    _ => None,
                };
                let view = shell.view(&first)?;
                if view.state.agents.is_empty() {
                    for e in agents_batch() {
                        view.apply(&e);
                    }
                }
                if let Some(log) = log
                    && let Some(e) = view.state.agents.get(AGENTS_SELECTED)
                {
                    let node = low_types::AgentNode {
                        log: Some(log),
                        ..e.node.clone()
                    };
                    view.apply(&low_types::Event::Agent(node));
                }
                let agents = view.state.agents.clone();
                shell
                    .inspector(&first)?
                    .agents
                    .select(&agents, &format!("agent/{AGENTS_SELECTED}"));
                shell.dispatch(AppAction::Ui(UiAction::ShowInspector(InspectorTab::Agents)));
                Some(false)
            }
            // The sheet opens on it ("Open transcript"), once the tab is up.
            (Case::AgentSheet, 2) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                (shows_first && first_view == ViewMode::Rich && agents_shown).then_some(())?;
                shell.view(&first)?.open_agent(ctx, AGENTS_SELECTED);
                Some(false)
            }
            // Its transcript (or what stands in) arrived and its arrival ended.
            (Case::AgentSheet, _) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                let sheet = shell.view(&first)?.agent_sheet()?;
                sheet.answered().then_some(true)
            }
            (Case::Agents, _) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                (shows_first && first_view == ViewMode::Rich && agents_shown).then_some(true)
            }
            // A session of its own, the long session in its view (the first session's
            // stays as the other cases need it).
            (Case::History, 1) => {
                (shows_first && first_view == ViewMode::Rich).then_some(())?;
                if self.history.is_none() {
                    self.history_run.problem = Some("no long session was given to scroll".into());
                    return Some(true);
                }
                shell.dispatch(AppAction::Ui(UiAction::NewSession(Some(
                    self.project.clone(),
                ))));
                Some(false)
            }
            (Case::History, 2) => {
                let id = active.filter(|id| *id != first)?;
                let mut long = (*self.history.clone()?).clone();
                let view = shell.view(&id)?;
                long.session = view.state.session.clone();
                view.state = AppState::new(&long, view.state.show_thinking);
                self.history_run = HistoryRun {
                    session: Some(id),
                    cells: view.state.cells.len(),
                    ..Default::default()
                };
                Some(false)
            }
            // A step a frame: up by HISTORY_STEP until the first cell is at the top, then
            // to the latest, until the view follows the end again.
            (Case::History, _) => {
                let frame_ms = self.frame_ms;
                let run = &mut self.history_run;
                let view = shell.view(run.session.as_ref()?)?;
                if run.first_frame_ms.is_none() {
                    // The frame that first drew it, at its end.
                    run.first_frame_ms = Some(frame_ms);
                    return Some(false);
                }
                if run.top.is_none() {
                    // The scroll starts once the view has glided to the end.
                    if view.transcript().gliding() {
                        return Some(false);
                    }
                    run.measure(view.transcript().stats());
                } else {
                    run.frame_ms.push(frame_ms);
                    if run.reached_top {
                        let t = view.transcript();
                        return Some(t.follow().following() && !t.gliding());
                    }
                    if run.measure(view.transcript().stats()) {
                        run.reached_top = true;
                        view.transcript_mut().jump();
                        return Some(false);
                    }
                }
                view.transcript_mut().scroll_by(-HISTORY_STEP);
                Some(false)
            }
            (Case::Workspace, _) => {
                shell.view(&first)?.focus_composer(ctx);
                (shows_first && first_view == ViewMode::Rich).then_some(true)
            }
            // A drag of two files enters the chat area: the composer is outlined and says
            // what a drop would do. Once its fade has ended, the drag leaves; frames must
            // stop within `settle_ms` of that.
            (Case::AttachDrop, 1) => {
                (shows_first && first_view == ViewMode::Rich).then_some(())?;
                let dir = attach_dir();
                let paths = vec![Some(dir.join("shot.png")), Some(dir.join("report.pdf"))];
                shell.view(&first)?.hold_drag(Some(paths));
                Some(false)
            }
            (Case::AttachDrop, 2) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                shell.view(&first)?.hold_drag(None);
                Some(false)
            }
            (Case::AttachDrop, _) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                (shows_first && first_view == ViewMode::Rich).then_some(true)
            }
            // A tray of three files and a sent message's gallery: six files written here
            // and staged by the host's store as a pick would be; once read and planned,
            // five pictures and the notes go into the transcript as a message of the
            // user's, and three stay in the tray. Then the screen is held still.
            (Case::Attach, 1) => {
                (shows_first && first_view == ViewMode::Rich).then_some(())?;
                let paths = attach_files().ok()?;
                shell.view(&first)?.attach_paths(ctx, &paths);
                Some(false)
            }
            (Case::Attach, 2) => {
                let view = shell.view(&first)?;
                let tray = view.tray();
                let ready = tray.len() == 6 && tray.files.iter().all(|f| f.plan.is_some());
                ready.then_some(())?;
                let blocks: Vec<low_types::FileBlock> = tray
                    .files
                    .iter()
                    .enumerate()
                    .filter_map(|(i, f)| f.block(i as u32 + 1))
                    .collect();
                let gone: Vec<u64> = tray.files[3..].iter().map(|f| f.token).collect();
                let mut content: Vec<low_types::ContentBlock> = blocks
                    .into_iter()
                    .map(low_types::ContentBlock::File)
                    .collect();
                content.push(low_types::ContentBlock::Text {
                    text: "What changed between these?".into(),
                });
                let item = low_types::TranscriptItem {
                    id: low_types::ItemId(90_000),
                    epoch: 0,
                    turn: 90,
                    origin: low_types::Origin::User,
                    message: low_types::Message::new(low_types::Role::User, content),
                    tokens: Default::default(),
                    shown: Default::default(),
                };
                view.apply(&low_types::Event::ItemCommitted(item));
                view.drop_from_tray(&gone);
                Some(false)
            }
            (Case::Attach, _) => {
                if crate::ui::motion::Motion::last_live(ctx).transitions > 0 {
                    return None;
                }
                (shows_first && first_view == ViewMode::Rich).then_some(true)
            }
            (Case::Terminal, _) => {
                (shows_first && first_view == ViewMode::Terminal).then_some(true)
            }
            (Case::Background, 1) => {
                // The new session opened: it is asked something, and the first one shown.
                let id = active.filter(|id| *id != first)?;
                shell.view(&id)?.send_user_text(MESSAGE);
                self.background = Some(id);
                shell.dispatch(AppAction::Ui(UiAction::SelectSession {
                    project: self.project.clone(),
                    id: first,
                }));
                Some(false)
            }
            (Case::Background, _) => {
                let other = self.background.clone()?;
                (shows_first && shell.view(&other)?.state.busy).then_some(true)
            }
            (Case::Models, 0) => {
                shell.dispatch(AppAction::Ui(UiAction::OpenModels(ModelsView::Activity)));
                Some(false)
            }
            (Case::Models, 1) => {
                on_models.then_some(())?;
                // A download an earlier run paused, as the host lists it.
                shell.dispatch(AppAction::Done(Outcome::Unfinished(
                    vec![paused_download()],
                )));
                Some(false)
            }
            (Case::Models, _) => (on_models && downloads > 0).then_some(true),
            (Case::Settings, 0) => {
                shell.dispatch(AppAction::Ui(UiAction::OpenSettings(
                    SettingsSection::General,
                )));
                Some(false)
            }
            (Case::Settings, _) => on_settings.then_some(true),
            (Case::Usage, 0) => {
                shell.dispatch(AppAction::Ui(UiAction::Usage(UsageAction::Open {
                    range: None,
                    session: None,
                })));
                Some(false)
            }
            (Case::Usage, _) => usage_up.then_some(true),
        }
    }
}

/// A download an earlier run left paused, for the model manager's case.
pub fn paused_download() -> UnfinishedJob {
    UnfinishedJob {
        id: JobId(9_001),
        spec: JobSpec::Pull {
            spec: "ibm-granite/granite-4.2-8b-GGUF".into(),
            file: None,
        },
        title: "ibm-granite/granite-4.2-8b-GGUF: granite-4.2-8b-Q4_K_M.gguf".into(),
        done: 1_200_000_000,
        total: 4_900_000_000,
        error: None,
        updated: 0,
    }
}

// ---------------------------------------------------------------------------------------
// The watchdog

/// What the watchdog makes of the time since the driver last saw a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    Fine,
    /// No frame for [`NUDGE_AFTER`]: bring the window to the front and ask for a frame.
    Nudge,
    /// No frame for [`STALL_AFTER`]: print [`stalled_line`] and end the run.
    Stalled {
        at: String,
        seconds: f64,
    },
}

/// The time of the driver's last frame and where the run was, kept for a thread that
/// watches it: a window the system stops drawing (covered, on another desktop) must not
/// hang the self-test without a word.
#[derive(Clone, Debug)]
pub struct Watch {
    last: Instant,
    at: String,
    nudged: bool,
}

impl Watch {
    pub fn new(now: Instant) -> Watch {
        Watch {
            last: now,
            at: "opening".into(),
            nudged: false,
        }
    }

    /// A frame reached the driver, which is now `at`.
    pub fn progress(&mut self, now: Instant, at: String) {
        self.last = now;
        self.at = at;
        self.nudged = false;
    }

    pub fn check(&mut self, now: Instant) -> Verdict {
        let quiet = now.saturating_duration_since(self.last);
        if quiet >= STALL_AFTER {
            Verdict::Stalled {
                at: self.at.clone(),
                seconds: round1(quiet.as_secs_f64()),
            }
        } else if quiet >= NUDGE_AFTER && !self.nudged {
            self.nudged = true;
            Verdict::Nudge
        } else {
            Verdict::Fine
        }
    }
}

/// The line a stalled run prints instead of its report.
pub fn stalled_line(at: &str, seconds: f64) -> String {
    serde_json::json!({
        "ui": "egui",
        "ok": false,
        "stalled": true,
        "case": at,
        "seconds": seconds,
        "problem": format!("the window drew no frame for {seconds} s"),
    })
    .to_string()
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub fn p95(v: &[f64]) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    s[((s.len() as f64 * 0.95) as usize).min(s.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_reads_then_streams_and_finishes() {
        let s = script(Pace::FIRST);
        let reads = s
            .iter()
            .filter(|(_, d)| d.contains("prompt_progress"))
            .count();
        assert_eq!(reads, 37);
        let took: Duration = s.iter().map(|(w, _)| *w).sum();
        assert!(took >= Duration::from_millis(3_400), "{took:?}");
        assert!(
            s[reads].1.contains("content"),
            "the reply follows the reading"
        );
        assert_eq!(s.last().unwrap().1, "[DONE]");
        assert!(s[s.len() - 2].1.contains("finish_reason"));
        let text: String = s
            .iter()
            .filter_map(|(_, d)| serde_json::from_str::<serde_json::Value>(d).ok())
            .filter_map(|v| {
                v["choices"][0]["delta"]["content"]
                    .as_str()
                    .map(String::from)
            })
            .collect();
        assert!(text.starts_with(REPLY), "{text}");
    }

    #[test]
    fn a_screen_settles_for_at_least_the_motion_tokens_settle_time() {
        let settle_ms = low_view::Tokens::get().motion.settle_ms;
        assert!(SETTLE >= Duration::from_millis(u64::from(settle_ms)));
    }

    #[test]
    fn the_watchdog_nudges_once_then_calls_a_quiet_window_stalled() {
        let t = Instant::now();
        let mut w = Watch::new(t);
        assert_eq!(w.check(t + IDLE_WINDOW), Verdict::Fine);
        assert_eq!(w.check(t + NUDGE_AFTER), Verdict::Nudge);
        assert_eq!(w.check(t + NUDGE_AFTER * 2), Verdict::Fine);
        w.progress(t + NUDGE_AFTER * 2, "settings".into());
        assert_eq!(w.check(t + NUDGE_AFTER * 3), Verdict::Nudge);
        let late = t + NUDGE_AFTER * 2 + STALL_AFTER;
        assert_eq!(
            w.check(late),
            Verdict::Stalled {
                at: "settings".into(),
                seconds: STALL_AFTER.as_secs_f64()
            }
        );
        let line: serde_json::Value =
            serde_json::from_str(&stalled_line("settings", 30.0)).unwrap();
        assert_eq!(line["ok"], false);
        assert_eq!(line["stalled"], true);
        assert_eq!(line["case"], "settings");
        assert!(NUDGE_AFTER > IDLE_WINDOW + SETTLE);
    }

    #[test]
    fn a_rate_counts_frames_between_the_first_and_the_last() {
        let t = Instant::now();
        let mut r = Rate::default();
        assert_eq!(r.per_second(), None);
        r.frame(t);
        assert_eq!(r.per_second(), None);
        for i in 1..=10 {
            r.frame(t + Duration::from_millis(100 * i));
        }
        assert!((r.per_second().unwrap() - 10.0).abs() < 1e-9);
        // The frames of the first step are the phase beginning: not counted.
        let mut r = Rate::new(Duration::from_millis(250));
        for ms in [0, 8, 12, 40] {
            r.frame(t + Duration::from_millis(ms));
        }
        assert_eq!(r.per_second(), None);
        for i in 1..=4 {
            r.frame(t + Duration::from_millis(250 * i));
        }
        assert!((r.per_second().unwrap() - 4.0).abs() < 1e-9);
    }
}
