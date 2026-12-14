//! Scrolling while a chat runs (plan 4.1, T1: "scrolling up makes the chat vanish").
//!
//! A [`TuiSession`] on a 100 x 30 test terminal is fed a long scripted session (three
//! turns, reasoning, 12 tool calls with output, 400 streamed lines) interleaved with the
//! user's input: the wheel, PgUp/PgDn, Ctrl+Up/Down, Up/Down, End, typing, sending and
//! resizes. A seeded generator picks the steps; after every draw it checks:
//!
//! - **I1** the body is never empty when there is at least a body's worth of lines;
//! - **I2** while not following, the top visible line does not move for events that only
//!   append below the window;
//! - **I3** the "lines below" label counts the lines under the window, so it grows by
//!   exactly what arrived;
//! - **I4** scrolling never changes what is typed, and Up/Down never lose a draft: Down
//!   past the newest history entry brings it back.

use low_tui::{
    KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind, TuiOptions, TuiSession, UiPrefs,
};
use low_types::{
    BlockKind, ContentBlock, ContextMeter, Event, ItemId, Message, ModelRef, Op, Origin,
    PermissionMode, Role, SessionId, SessionInfo, SessionStats, Snapshot, StopReason, TokenCount,
    ToolSummary, TranscriptItem, TurnStats,
};
use ratatui::{Terminal, backend::TestBackend};
use std::cell::RefCell;

fn snapshot() -> Snapshot {
    Snapshot {
        processes: Vec::new(),
        agents_off: None,
        agents: Vec::new(),
        inputs: None,
        profile: None,
        vision: None,
        session: SessionInfo {
            id: SessionId("scroll".into()),
            cwd: "/work/parser".into(),
            title: None,
            created: "now".into(),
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
        model: ModelRef::new("mock", "paced"),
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
    let dir = std::env::temp_dir().join(format!("low-tui-scroll-{}", std::process::id()));
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: UiPrefs::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
        gui_available: false,
        intro: false,
    }
}

fn item(id: u64, turn: u32, origin: Origin, message: Message) -> TranscriptItem {
    TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn,
        origin,
        message,
        tokens: TokenCount::default(),
        shown: Default::default(),
    }
}

/// The streamed lines of one answer: paragraphs, list items and a fenced code block, each
/// delta a whole line (as a model streams them, give or take).
fn answer_lines(turn: u32, n: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while out.len() < n {
        let k = out.len();
        let line = match i % 4 {
            0 => format!(
                "Turn {turn}, paragraph {k}: the parser reads tokens one at a time and keeps \
                 the position of each, so errors can say where they are.\n\n"
            ),
            1 => format!("- item {k} of the list, with `code` in it\n"),
            2 => format!("- item {k}, the second one\n\n"),
            _ => {
                out.push("```rust\n".to_string());
                for j in 0..4 {
                    if out.len() + 1 >= n {
                        break;
                    }
                    out.push(format!("let line_{k}_{j} = parse(input)?;\n"));
                }
                format!("```\n\nAfter the code, line {k}.\n\n")
            }
        };
        out.push(line);
        i += 1;
    }
    out.truncate(n);
    out
}

/// The scripted session: three turns, reasoning, 12 tool calls with output, 400 streamed
/// lines of answer.
fn script() -> Vec<Event> {
    let mut ev = Vec::new();
    let mut id = 1;
    let mut call = 0;
    for (turn, lines, tools) in [(1u32, 60usize, 6usize), (2, 100, 6), (3, 240, 0)] {
        ev.push(Event::ItemCommitted(item(
            id,
            turn,
            Origin::User,
            Message::user_text(format!("question {turn}: how does the parser recover?")),
        )));
        id += 1;
        ev.push(Event::TurnStarted { turn });
        ev.push(Event::BlockStart {
            index: 0,
            kind: BlockKind::Thinking,
            note: false,
        });
        for w in 0..30 {
            ev.push(Event::ThinkingDelta {
                index: 0,
                text: format!("considering step {w} of the recovery path. "),
            });
        }
        for _ in 0..tools {
            call += 1;
            let c = format!("c{call}");
            ev.push(Event::ToolStarted {
                call: c.clone(),
                name: "bash".into(),
                title: format!("bash cargo test -p parser case_{call}"),
                label: None,
            });
            for chunk in 0..10 {
                ev.push(Event::ToolOutput {
                    call: c.clone(),
                    chunk: format!(
                        "test case_{call}_{chunk}a ... ok\ntest case_{call}_{chunk}b ... ok\n"
                    ),
                });
            }
            ev.push(Event::ToolFinished {
                call: c.clone(),
                summary: ToolSummary {
                    ok: true,
                    title: format!("bash cargo test -p parser case_{call}"),
                    detail: Some("20 lines".into()),
                    tokens: 120,
                    ..Default::default()
                },
            });
        }
        ev.push(Event::BlockStart {
            index: 1,
            kind: BlockKind::Text,
            note: false,
        });
        let text = answer_lines(turn, lines);
        for l in &text {
            ev.push(Event::TextDelta {
                index: 1,
                text: l.clone(),
            });
        }
        ev.push(Event::ItemCommitted(item(
            id,
            turn,
            Origin::Assistant,
            Message::new(
                Role::Assistant,
                vec![ContentBlock::Text {
                    text: text.concat(),
                }],
            ),
        )));
        id += 1;
        ev.push(Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        });
    }
    ev
}

/// Events that only add lines at the end, or change the last cells.
fn appends(e: &Event) -> bool {
    matches!(
        e,
        Event::TextDelta { .. }
            | Event::ThinkingDelta { .. }
            | Event::ToolOutput { .. }
            | Event::ToolStarted { .. }
            | Event::BlockStart { .. }
            | Event::Notice { .. }
    ) || matches!(e, Event::ItemCommitted(i) if i.origin == Origin::User)
}

/// xorshift64*: no dependency, the same steps for a seed everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn ctrl(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::CONTROL)
}

fn wheel(kind: MouseEventKind) -> MouseEvent {
    MouseEvent {
        kind,
        column: 10,
        row: 10,
        modifiers: KeyModifiers::NONE,
    }
}

fn rows(term: &Terminal<TestBackend>) -> Vec<String> {
    let buf = term.backend().buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

/// The number in the "↓ 42 lines below" label, if the body shows one.
fn label(body: &[String]) -> Option<usize> {
    body.iter().find_map(|r| {
        let at = r.find("↓ ")?;
        let rest = &r[at + "↓ ".len()..];
        let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        let words = &rest[n.len()..];
        (words.starts_with(" lines below") || words.starts_with(" line below"))
            .then(|| n.parse().ok())?
    })
}

#[derive(Debug)]
enum Step {
    Event,
    Wheel(bool),
    Page(bool),
    CtrlArrow(bool),
    Arrow(bool),
    End,
    Type,
    Send,
    Resize,
}

fn pick(rng: &mut Rng) -> Step {
    let up = rng.below(3) != 0; // reading back is what goes wrong
    match rng.below(100) {
        0..45 => Step::Event,
        45..57 => Step::Wheel(up),
        57..62 => Step::Page(up),
        62..67 => Step::CtrlArrow(up),
        67..79 => Step::Arrow(up),
        79..84 => Step::End,
        84..91 => Step::Type,
        91..93 => Step::Send,
        _ => Step::Resize,
    }
}

struct Run {
    tui: TuiSession,
    term: Terminal<TestBackend>,
    sent: RefCell<Vec<Op>>,
    /// What the user typed last and has not sent.
    typed: String,
    /// What was sent, oldest first (the history Up walks).
    history: Vec<String>,
    words: usize,
}

impl Run {
    fn new() -> Self {
        Self {
            tui: TuiSession::new(&snapshot(), options()),
            term: Terminal::new(TestBackend::new(100, 30)).unwrap(),
            sent: RefCell::new(Vec::new()),
            typed: String::new(),
            history: Vec::new(),
            words: 0,
        }
    }

    fn draw(&mut self) -> Vec<String> {
        let tui = &mut self.tui;
        self.term.draw(|f| tui.draw(f)).unwrap();
        rows(&self.term)
    }

    fn key(&mut self, k: KeyEvent) {
        let sent = &self.sent;
        let sink = |op: Op| sent.borrow_mut().push(op);
        self.tui.on_key(k, &sink);
    }

    fn mouse(&mut self, m: MouseEvent) {
        let sent = &self.sent;
        let sink = |op: Op| sent.borrow_mut().push(op);
        self.tui.on_mouse(m, &sink);
    }

    /// Down until the history walk is over: the draft must be back.
    fn restore(&mut self, ctx: &str) {
        for _ in 0..self.history.len() + 2 {
            self.key(key(KeyCode::Down));
        }
        assert_eq!(
            self.tui.draft(),
            self.typed,
            "I4: Down past the newest entry brings the draft back ({ctx})"
        );
    }
}

fn fuzz(seed: u64, steps: usize) {
    let script = script();
    let mut rng = Rng(seed);
    let mut run = Run::new();
    let mut next = 0usize;
    let mut before = run.draw();
    let mut view = run.tui.transcript_view();
    // How often the conditional checks ran, so a change to the mix cannot skip them.
    let (mut held, mut labelled) = (0, 0);
    for n in 0..steps {
        let step = pick(&mut rng);
        let ctx = format!("seed {seed}, step {n}: {step:?}");
        let draft = run.tui.draft();
        let mut appended = false;
        match step {
            Step::Event => {
                let e = &script[next % script.len()];
                next += 1;
                appended = appends(e);
                run.tui.apply(e);
            }
            Step::Wheel(up) => run.mouse(wheel(if up {
                MouseEventKind::ScrollUp
            } else {
                MouseEventKind::ScrollDown
            })),
            Step::Page(up) => run.key(key(if up {
                KeyCode::PageUp
            } else {
                KeyCode::PageDown
            })),
            Step::CtrlArrow(up) => run.key(ctrl(if up { KeyCode::Up } else { KeyCode::Down })),
            Step::Arrow(up) => {
                run.key(key(if up { KeyCode::Up } else { KeyCode::Down }));
                // I4: Up/Down show the draft or a sent message, and Down brings the
                // draft back.
                let d = run.tui.draft();
                assert!(
                    d == run.typed || run.history.contains(&d),
                    "I4: Up/Down showed neither the draft nor history ({ctx}): {d:?}"
                );
                if rng.below(4) == 0 {
                    run.restore(&ctx);
                }
            }
            Step::End => run.key(key(KeyCode::End)),
            Step::Type => {
                run.words += 1;
                for c in format!(" word{}", run.words).chars() {
                    run.key(key(KeyCode::Char(c)));
                }
                run.typed = run.tui.draft();
            }
            Step::Send => {
                let text = run.tui.draft();
                run.key(key(KeyCode::Enter));
                if !text.is_empty() {
                    if run.history.last() != Some(&text) && !text.trim().is_empty() {
                        run.history.push(text);
                    }
                    run.typed.clear();
                }
            }
            Step::Resize => {
                let w = 60 + rng.below(80) as u16;
                let h = 14 + rng.below(30) as u16;
                run.term.backend_mut().resize(w, h);
            }
        }
        let after = run.draw();
        let now = run.tui.transcript_view();
        let area = now.area;
        let body: Vec<String> = after[area.y as usize..(area.y + area.height) as usize].to_vec();
        let h = area.height as usize;

        // I1: a body's worth of lines fills the body.
        if now.total >= h && h > 0 {
            assert!(
                now.top + h <= now.total,
                "I1: the window runs past the end ({ctx}): {now:?}"
            );
            assert!(
                body.iter().any(|r| !r.trim().is_empty()),
                "I1: the body is empty ({ctx}): {now:?}\n{}",
                after.join("\n")
            );
        }

        // I3: the label counts the lines under the window.
        if now.following {
            assert_eq!(now.below, 0, "following shows the end ({ctx})");
        } else {
            labelled += 1;
            assert_eq!(
                label(&body),
                Some(now.below),
                "I3: the label says how many lines are below ({ctx}): {now:?}\n{}",
                body.join("\n")
            );
        }

        // I2: appending below the window moves nothing in it.
        let same_size = matches!(step, Step::Event);
        if same_size && appended && !view.following && view.below >= 8 && view.area == area {
            held += 1;
            assert!(
                !now.following,
                "I2: still scrolled up ({ctx}): {:?}\nbefore {view:?}\nafter {now:?}",
                script[(next - 1) % script.len()]
            );
            assert_eq!(now.top, view.top, "I2: the window moved ({ctx})");
            assert_eq!(
                after[area.y as usize], before[area.y as usize],
                "I2: the top line changed ({ctx})"
            );
            // Signed: a live step folds when the answer starts, so what is below can
            // shrink as well as grow.
            assert_eq!(
                now.below as i64 - view.below as i64,
                now.total as i64 - view.total as i64,
                "I3: the label changes by what changed below ({ctx})"
            );
        }

        // I4: scrolling leaves what is typed alone; Up/Down never lose it.
        match step {
            Step::Wheel(_) | Step::Page(_) | Step::CtrlArrow(_) | Step::End | Step::Resize => {
                assert_eq!(
                    run.tui.draft(),
                    draft,
                    "I4: scrolling changed the draft ({ctx})"
                )
            }
            Step::Event => assert_eq!(run.tui.draft(), draft, "I4: an event changed the draft"),
            Step::Arrow(_) | Step::Type | Step::Send => {}
        }

        // The wheel up with more than a screen to read leaves the end.
        if matches!(step, Step::Wheel(true)) && view.total > h + 6 && view.area == area {
            assert!(!now.following, "the wheel scrolled up ({ctx}): {now:?}");
        }

        before = after;
        view = now;
    }
    assert!(
        held >= 50 && labelled >= 200,
        "seed {seed}: I2 ran {held} times, I3 {labelled}"
    );
}

#[test]
fn scroll_fuzz_keeps_the_view_the_label_and_the_draft() {
    for seed in [0x5eed_0001, 0x5eed_0002, 0x0dd_ba11, 0xfeed_f00d] {
        fuzz(seed, 2000);
    }
}

/// The literal report: a long answer streams, the user scrolls up a few notches to read,
/// and what they read stays put while the answer goes on below.
#[test]
fn scroll_up_while_streaming_holds_still() {
    let mut run = Run::new();
    let script = script();
    let mut events = script.iter();
    // Forty lines into the third turn's answer.
    let (mut finished, mut lines) = (0, 0);
    for e in events.by_ref() {
        run.tui.apply(e);
        match e {
            Event::TurnFinished { .. } => finished += 1,
            Event::TextDelta { .. } if finished == 2 => lines += 1,
            _ => {}
        }
        if lines == 40 {
            break;
        }
    }
    assert_eq!(lines, 40);
    run.draw();
    run.typed = "half a thought".into();
    run.tui.set_draft("half a thought");
    for _ in 0..3 {
        run.mouse(wheel(MouseEventKind::ScrollUp));
    }
    let first = run.draw();
    let v = run.tui.transcript_view();
    assert!(!v.following);
    assert_eq!(v.below, 9, "three notches of three lines");
    let top = first[v.area.y as usize].clone();
    for e in events
        .by_ref()
        .take_while(|e| matches!(e, Event::TextDelta { .. }))
        .take(30)
    {
        run.tui.apply(e);
    }
    let later = run.draw();
    let w = run.tui.transcript_view();
    assert_eq!(later[w.area.y as usize], top, "what is read does not move");
    assert_eq!(w.top, v.top);
    assert!(w.below > v.below, "the label counts what arrived");
    assert_eq!(label(&later[w.area.y as usize..]), Some(w.below));
    assert_eq!(run.tui.draft(), "half a thought");
    // The wheel as arrows (alternate scroll): an empty or a typed box, the draft survives.
    for _ in 0..5 {
        run.key(key(KeyCode::Up));
    }
    run.restore("arrows after the wheel");
    // End follows again.
    run.tui.set_draft("");
    run.key(key(KeyCode::End));
    run.draw();
    assert!(run.tui.transcript_view().following);
}

/// R5K as a resumed session: the terminal's history is the whole transcript (plan 3.5).
fn long_run(turns: usize, width: u16) -> Run {
    let mut snap = snapshot();
    snap.items = low_view::fixtures::long_session(turns).items;
    Run {
        tui: TuiSession::new(&snap, options()),
        term: Terminal::new(TestBackend::new(width, 30)).unwrap(),
        sent: RefCell::new(Vec::new()),
        typed: String::new(),
        history: Vec::new(),
        words: 0,
    }
}

/// PgUp from the end of R5K reaches the first cell, End comes back, and a held view stays
/// on its (cell, line) while a turn streams.
#[test]
fn page_up_from_the_end_of_a_long_session_reaches_cell_zero_and_end_returns() {
    let mut run = long_run(715, 120);
    run.draw();
    let end = run.tui.transcript_view();
    assert!(end.following && end.total > 5000, "{end:?}");
    let mut pages = 0;
    loop {
        run.key(key(KeyCode::PageUp));
        run.draw();
        pages += 1;
        let v = run.tui.transcript_view();
        if v.top == 0 {
            assert_eq!(v.anchor.map(|a| a.0), Some(0), "the first cell is held");
            break;
        }
        assert!(pages < end.total, "PgUp stopped moving: {v:?}");
    }
    assert!(!run.tui.transcript_view().following);
    // Held at the top while a turn streams: the anchor does not move.
    let held = run.tui.transcript_view();
    let top_row = rows(&run.term)[held.area.y as usize].clone();
    for e in &script()[..30] {
        run.tui.apply(e);
    }
    let after = run.draw();
    let now = run.tui.transcript_view();
    assert_eq!(now.anchor, held.anchor);
    assert_eq!(now.top, held.top);
    assert_eq!(after[now.area.y as usize], top_row);
    // Mid-way too: back a few pages from the end, stream, same (cell, line).
    run.key(key(KeyCode::End));
    run.draw();
    assert!(run.tui.transcript_view().following);
    for _ in 0..40 {
        run.key(key(KeyCode::PageUp));
    }
    run.draw();
    let mid = run.tui.transcript_view();
    assert!(!mid.following && mid.anchor.is_some());
    for e in &script()[30..90] {
        run.tui.apply(e);
    }
    run.draw();
    assert_eq!(run.tui.transcript_view().anchor, mid.anchor);
    run.key(key(KeyCode::End));
    run.draw();
    let back = run.tui.transcript_view();
    assert!(back.following && back.below == 0, "{back:?}");
}

/// G5: the first draw of R5K at 120 columns (it wraps every cell) and the draws after it,
/// paging from the end to the top. `cargo test -p low-tui --profile perf --test scroll --
/// --ignored --nocapture`.
#[test]
#[ignore = "perf: run with --profile perf"]
fn perf_first_draw_and_paging_on_r5k() {
    use std::time::Instant;
    let mut run = long_run(715, 120);
    let t = Instant::now();
    run.draw();
    let first = t.elapsed();
    let total = run.tui.transcript_view().total;
    let mut times = Vec::new();
    loop {
        run.key(key(KeyCode::PageUp));
        let t = Instant::now();
        run.draw();
        times.push(t.elapsed());
        if run.tui.transcript_view().top == 0 || times.len() > total {
            break;
        }
    }
    times.sort();
    let p = |q: f64| times[((times.len() - 1) as f64 * q) as usize];
    println!(
        "R5K 120 cols: {total} lines, first draw {first:?}; {} paged draws: median {:?}, p95 {:?}, max {:?}",
        times.len(),
        p(0.5),
        p(0.95),
        times[times.len() - 1]
    );
    assert!(p(0.95).as_millis() < 4, "G5: later draws at most 4 ms");
}
