//! The terminal view end to end (package R3): the real server on a `tokio::io::duplex`, a
//! scripted model, and a client that keeps the grid the way `docs/bridge-protocol.md`
//! section 10 says. The text of a full frame is the terminal interface as a `TestBackend`
//! draws it; input reaches the interface; frames stay at 25 a second and stop when nothing
//! happens; a resize sends a full frame; a stalled client gets the latest picture once; the
//! inspector's data keeps coming while the terminal view is open, and the rich view catches
//! up when it closes or when the terminal program ends.

mod common;

use common::{Client, Got, Home, Mirror, PATIENCE};
use low_bridge::mock::MockReply;
use low_bridge::wire::{CellKind, SessionState, TermFrame, TermRun};
use low_bridge::{Bridge, BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_tui::{TuiOptions, TuiSession, UiPrefs};
use low_types::SessionId;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, CellWidth};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio::time::Instant;

/// The client's copy of the grid.
#[derive(Debug, Default)]
struct Grid {
    cols: u16,
    rows: u16,
    cursor: Option<[u16; 2]>,
    seq: u64,
    lines: HashMap<u16, Vec<TermRun>>,
}

impl Grid {
    fn new(open: Value) -> Self {
        let mut g = Grid::default();
        g.apply(&serde_json::from_value(open).unwrap());
        g
    }

    /// Apply one frame as section 10 says.
    fn apply(&mut self, f: &TermFrame) {
        assert_eq!(f.seq, self.seq + 1, "frames arrive one by one: {f:?}");
        self.seq = f.seq;
        if f.full {
            self.lines.clear();
        }
        (self.cols, self.rows, self.cursor) = (f.cols, f.rows, f.cursor);
        for line in &f.lines {
            assert!(line.y < f.rows, "a row outside the grid: {line:?}");
            let mut end = 0;
            for run in &line.runs {
                assert!(run.x >= end, "runs overlap or go right to left: {line:?}");
                end = run.x + run.t.as_str().cell_width();
                assert!(end <= f.cols, "a run past the edge: {line:?}");
            }
            self.lines.insert(line.y, line.runs.clone());
        }
    }

    /// Each row's text: a run's characters from its column on, a wide one over two
    /// columns, a combining mark on the character before it.
    fn text(&self) -> Vec<String> {
        (0..self.rows)
            .map(|y| {
                let mut cells: Vec<Option<String>> = vec![Some(" ".into()); usize::from(self.cols)];
                for run in self.lines.get(&y).into_iter().flatten() {
                    let mut x = usize::from(run.x);
                    for c in run.t.chars() {
                        let w = usize::from(c.to_string().as_str().cell_width());
                        if w == 0 {
                            cells[x - 1].as_mut().unwrap().push(c);
                            continue;
                        }
                        cells[x] = Some(c.to_string());
                        for covered in cells.iter_mut().skip(x + 1).take(w - 1) {
                            *covered = None;
                        }
                        x += w;
                    }
                }
                let row: String = cells.into_iter().flatten().collect();
                row.trim_end().to_string()
            })
            .collect()
    }

    fn shows(&self, what: &str) -> bool {
        self.text().iter().any(|row| row.contains(what))
    }
}

/// Each row of a buffer as a terminal shows it: the cells a wide glyph covers are not
/// drawn.
fn screen_text(buf: &Buffer) -> Vec<String> {
    (0..buf.area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0;
            while x < buf.area.width {
                let cell = &buf[(x, y)];
                row.push_str(cell.symbol());
                x += cell.cell_width().max(1);
            }
            row.trim_end().to_string()
        })
        .collect()
}

fn is_frame(g: &Got) -> bool {
    g.method() == Some("term.frame")
}

fn frame_of(g: &Got) -> TermFrame {
    serde_json::from_value(g.msg["params"].clone()).unwrap()
}

/// Apply frames until `done(grid)` holds; returns how many it took.
async fn follow(c: &mut Client, grid: &mut Grid, done: impl Fn(&Grid) -> bool) -> usize {
    let mut n = 0;
    while !done(grid) {
        let got = c
            .wait_for(PATIENCE, is_frame)
            .await
            .unwrap_or_else(|| panic!("no frame; the grid shows {:#?}", grid.text()));
        grid.apply(&frame_of(&got));
        n += 1;
    }
    n
}

async fn key(c: &mut Client, id: &str, key: Value) {
    c.ok("term.input", json!({"id": id, "key": key})).await;
}

async fn paste(c: &mut Client, id: &str, text: &str) {
    c.ok("term.input", json!({"id": id, "paste": text})).await;
}

/// The most messages that arrived within any one second.
fn per_second(times: &[Instant]) -> usize {
    let mut best = 0;
    for (i, t) in times.iter().enumerate() {
        let n = times[i..]
            .iter()
            .take_while(|u| u.duration_since(*t) < Duration::from_secs(1))
            .count();
        best = best.max(n);
    }
    best
}

fn echo() -> MockReply {
    MockReply {
        echo: true,
        repeat: true,
        ..Default::default()
    }
}

fn done(m: &Mirror, cells: usize) -> bool {
    !m.state.status.busy
        && m.state.cells.len() == cells
        && m.state.cells.iter().all(|c| !c.streaming)
}

/// The cells without what changes with every attach.
fn plain_cells(state: &SessionState) -> Vec<Value> {
    state
        .cells
        .iter()
        .map(|c| {
            let mut v = serde_json::to_value(c).unwrap();
            let o = v.as_object_mut().unwrap();
            o.remove("version");
            o.remove("elapsed_ms");
            v
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_frame_is_the_terminal_interface_as_a_test_backend_draws_it() {
    let home = Home::new("term-text");
    let answer = "Use `digit1`:\n\n- **漢字** take two columns\n- so does 🦀, and e\u{301} one\n\n~~old~~ and [a link](https://example.com)";
    // A turn, saved in the session log.
    let mut c = Client::start(&home, MockScript::replies([MockReply::text(answer)]));
    c.hello().await;
    let (project, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok(
        "session.send",
        json!({"id": id, "text": "What does 漢字 mean?"}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 2)).await;
    c.shutdown().await;

    // The session resumed, through its terminal view.
    let mut c = Client::start(&home, MockScript::default());
    let resume = json!({"resume": {"project": project, "id": id}});
    c.ok("session.open", resume.clone()).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 90, "rows": 30}))
        .await;
    let frame: TermFrame = serde_json::from_value(open.clone()).unwrap();
    assert!(frame.full);
    assert_eq!((frame.seq, frame.cols, frame.rows), (1, 90, 30));
    c.shutdown().await;

    // The same session resumed again and drawn straight into a TestBackend.
    let (tx, _rx) = tokio::sync::mpsc::channel(256);
    let cfg = BridgeConfig {
        host: HostConfig::new(home.paths.clone()),
        mock: Some(MockScript::default()),
    };
    let bridge = Bridge::start(cfg, tx);
    let line = json!({"id": 1, "method": "session.open", "params": resume}).to_string();
    bridge.handle(&line).await;
    let engine = bridge.host().engine(&SessionId(id.clone())).unwrap();
    let (snap, _events) = engine.attach().await.unwrap();
    let paths = home.paths.clone();
    let theme = low_view::theme::low_dark();
    let mut tui = TuiSession::new(
        &snap,
        TuiOptions {
            theme,
            themes_dir: paths.themes_dir(),
            prefs: UiPrefs::default(),
            prefs_file: paths.state.join("ui.toml"),
            auto_allowed: false,
            gui_available: true,
            intro: false,
        },
    );
    tui.set_truecolor(true);
    let Ok(mut terminal) = Terminal::new(TestBackend::new(90, 30));
    let Ok(_) = terminal.draw(|f| tui.draw(f));
    let backend = terminal.backend();
    let want = screen_text(backend.buffer());
    let got = Grid::new(open).text();
    assert_eq!(got, want);
    let shown = want.join("\n");
    for what in [
        "› What does 漢字 mean?",
        "漢字 take two columns",
        "🦀",
        "e\u{301}",
    ] {
        assert!(shown.contains(what), "{what} in\n{shown}");
    }
    let at = backend.cursor_position();
    assert!(backend.cursor_visible());
    assert_eq!(frame.cursor, Some([at.x, at.y]));
    // Colours the theme gives the text and the background are left out; the user's
    // message has its own colour.
    let user_row = frame
        .lines
        .iter()
        .find(|l| l.runs.iter().any(|r| r.t.contains("What does")))
        .unwrap();
    let user = low_view::theme::low_dark().colors.user.hex();
    assert!(
        user_row
            .runs
            .iter()
            .all(|r| r.fg.as_deref() == Some(&user) && r.bg.is_none()),
        "{user_row:?}"
    );
    bridge.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_input_form_reaches_the_terminal_interface() {
    let home = Home::new("term-input");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    // Wide enough for the header to show the mode after the project's long temporary path.
    let open = c
        .ok("term.open", json!({"id": id, "cols": 200, "rows": 16}))
        .await;
    let mut g = Grid::new(open);
    // What the message box holds, after its left border.
    let typed = |g: &Grid, text: &str| g.text().iter().any(|r| r.starts_with(&format!("│{text}")));

    key(&mut c, &id, json!({"code": "char", "ch": "h", "mods": []})).await;
    c.ok("term.input", json!({"id": id, "text": "é"})).await;
    paste(&mut c, &id, "llo").await;
    c.ok("term.input", json!({"id": id, "text": "漢字"})).await;
    follow(&mut c, &mut g, |g| typed(g, "héllo漢字")).await;
    key(&mut c, &id, json!({"code": "backspace", "mods": []})).await;
    key(&mut c, &id, json!({"code": "home", "mods": []})).await;
    key(&mut c, &id, json!({"code": "delete", "mods": []})).await;
    key(&mut c, &id, json!({"code": "end", "mods": []})).await;
    key(&mut c, &id, json!({"code": "left", "mods": []})).await;
    key(&mut c, &id, json!({"code": "char", "ch": "!", "mods": []})).await;
    follow(&mut c, &mut g, |g| typed(g, "éllo!漢")).await;
    // Alt+Enter adds a line; Ctrl+U clears back to its start; Backspace joins it again.
    key(&mut c, &id, json!({"code": "enter", "mods": ["alt"]})).await;
    paste(&mut c, &id, "second").await;
    follow(&mut c, &mut g, |g| typed(g, "second")).await;
    key(
        &mut c,
        &id,
        json!({"code": "char", "ch": "u", "mods": ["ctrl"]}),
    )
    .await;
    key(&mut c, &id, json!({"code": "backspace", "mods": []})).await;
    follow(&mut c, &mut g, |g| {
        typed(g, "éllo!漢") && !g.shows("second")
    })
    .await;
    // F1 opens the help; any key closes it.
    key(&mut c, &id, json!({"code": "f", "n": 1, "mods": []})).await;
    follow(&mut c, &mut g, |g| g.shows("┌ Help")).await;
    key(&mut c, &id, json!({"code": "esc", "mods": []})).await;
    follow(&mut c, &mut g, |g| !g.shows("┌ Help")).await;
    // Shift+Tab changes the mode, through the engine.
    key(&mut c, &id, json!({"code": "back_tab", "mods": ["shift"]})).await;
    follow(&mut c, &mut g, |g| g.text()[0].contains("accept-edits")).await;
    // The wheel scrolls; Enter sends what was typed, and the answer arrives.
    c.ok("term.input", json!({"id": id, "scroll": 3})).await;
    c.ok("term.input", json!({"id": id, "scroll": -3})).await;
    key(&mut c, &id, json!({"code": "end", "mods": []})).await;
    key(&mut c, &id, json!({"code": "enter", "mods": []})).await;
    follow(&mut c, &mut g, |g| {
        g.text().iter().filter(|r| r.contains("éllo!漢")).count() >= 2
    })
    .await;

    // What is not input.
    for bad in [
        json!({"id": id, "key": {"code": "char", "mods": []}}),
        json!({"id": id, "key": {"code": "char", "ch": "ab", "mods": []}}),
        json!({"id": id, "key": {"code": "f", "n": 36, "mods": []}}),
        json!({"id": id, "key": {"code": "hyper", "mods": []}}),
        json!({"id": id, "key": {"code": "enter", "mods": ["cmd"]}}),
    ] {
        let (kind, _) = c.fails("term.input", bad.clone()).await;
        assert_eq!(kind, "bad_params", "{bad}");
    }
    for size in [
        json!([0, 24]),
        json!([80, 0]),
        json!([1001, 24]),
        json!([80, 501]),
    ] {
        let (kind, msg) = c
            .fails(
                "term.resize",
                json!({"id": id, "cols": size[0], "rows": size[1]}),
            )
            .await;
        assert_eq!(kind, "bad_params", "{size}");
        assert_eq!(msg, "term.resize: cols must be 1 to 1000 and rows 1 to 500");
    }
    let (kind, _) = c
        .fails(
            "term.open",
            json!({"id": "20250101-0000-zzzzzz", "cols": 80, "rows": 24}),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    c.ok("term.close", json!({"id": id})).await;
    c.ok("term.close", json!({"id": id})).await; // not an error
    let (kind, msg) = c.fails("term.input", json!({"id": id, "paste": "x"})).await;
    assert_eq!(kind, "not_attached");
    assert_eq!(
        msg,
        format!("session {id} has no terminal view open (term.open first)")
    );
    let (kind, _) = c
        .fails("term.resize", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    assert_eq!(kind, "not_attached");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn frames_stay_at_25_a_second_while_streaming_and_stop_when_idle() {
    let home = Home::new("term-rate");
    let pieces: Vec<String> = (0..2000).map(|i| format!("w{i} ")).collect();
    let reply = MockReply {
        text: pieces,
        delay_ms: 1,
        ..Default::default()
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 100, "rows": 30}))
        .await;
    let mut g = Grid::new(open);
    let started = Instant::now();
    c.ok("session.send", json!({"id": id, "text": "go"})).await;
    // The answer's end is on screen and the turn is over.
    let idle = "Enter send · Alt+Enter newline";
    follow(&mut c, &mut g, |g| g.shows("w1999") && g.shows(idle)).await;
    let took = started.elapsed();
    let times: Vec<Instant> = c.log.iter().filter(|g| is_frame(g)).map(|g| g.at).collect();
    let most = per_second(&times);
    eprintln!(
        "2000 deltas over {took:?}: {} frames, at most {most} in one second",
        times.len()
    );
    // The host draws at least 40 ms apart; these are arrival times, so one frame of slack
    // for a delivery that came late next to one that did not.
    assert!(most <= 26, "{most} frames in one second");
    assert!(
        times.len() >= 10,
        "the stream shows: {} frames",
        times.len()
    );
    // Nothing happens: nothing is sent.
    let quiet = c.drain(Duration::from_millis(1500)).await;
    let frames = quiet.iter().filter(|g| is_frame(g)).count();
    eprintln!("idle for 1.5 s: {frames} frames");
    assert_eq!(frames, 0, "idle frames: {quiet:?}");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resize_sends_a_full_frame_of_the_new_size() {
    let home = Home::new("term-resize");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    let mut g = Grid::new(open);
    assert_eq!(g.text().len(), 24);
    for (cols, rows) in [(100, 30), (40, 10), (24, 9)] {
        c.ok("term.resize", json!({"id": id, "cols": cols, "rows": rows}))
            .await;
        let got = c.wait_for(PATIENCE, is_frame).await.expect("a frame");
        let f = frame_of(&got);
        assert!(f.full, "{f:?}");
        assert_eq!((f.cols, f.rows), (cols, rows));
        g.apply(&f);
        assert_eq!(g.text().len(), usize::from(rows));
        assert!(
            g.text()
                .iter()
                .all(|r| r.chars().count() <= usize::from(cols))
        );
        let [x, y] = g.cursor.expect("the cursor shows");
        assert!(x < cols && y < rows);
    }
    // Opening again starts over: a new full frame, numbered from 1.
    let again = c
        .ok("term.open", json!({"id": id, "cols": 50, "rows": 12}))
        .await;
    assert_eq!(
        (again["seq"].as_u64(), again["full"].as_bool()),
        (Some(1), Some(true))
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stalled_client_gets_the_latest_picture_once_not_a_backlog() {
    let home = Home::new("term-stall");
    let pieces: Vec<String> = (0..2000).map(|i| format!("w{i} ")).collect();
    let reply = MockReply {
        text: pieces,
        delay_ms: 1,
        ..Default::default()
    };
    // A small pipe, so the host's writer blocks soon after the client stops reading.
    let mut c = Client::start_with(&home.paths, MockScript::replies([reply]), 4096);
    c.hello().await;
    let proj = home.folder("proj");
    let (_, id) = c.new_session(&proj).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 100, "rows": 30}))
        .await;
    let mut g = Grid::new(open);
    c.reading(false);
    let send = c
        .send("session.send", json!({"id": id, "text": "go"}))
        .await;
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&proj))
        .join(format!("{id}.jsonl"));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !std::fs::read_to_string(&log).is_ok_and(|t| t.contains(r#"{"t":"turn""#)) {
        assert!(Instant::now() < deadline, "the turn never ended");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    c.reading(true);
    c.reply(send).await.unwrap();
    let idle = "Enter send · Alt+Enter newline";
    follow(&mut c, &mut g, |g| g.shows("w1999") && g.shows(idle)).await;
    let frames = c.log.iter().filter(|g| is_frame(g)).count();
    eprintln!("a client stalled for the whole stream received {frames} frames");
    assert!(frames < 20, "{frames} frames");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_inspector_stays_live_in_terminal_mode_and_the_cells_catch_up() {
    let home = Home::new("term-inspector");
    let proj = home.folder("proj");
    std::fs::write(proj.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    let script = MockScript::replies([
        MockReply::tool(
            "todo",
            json!({"todos": [{"text": "Change two", "status": "done"}]}),
        ),
        MockReply::tool("read", json!({"path": "notes.txt"})),
        MockReply::tool(
            "edit",
            json!({"path": "notes.txt", "old": "two", "new": "2"}),
        ),
        MockReply::text("Changed `two` to `2`."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&proj).await;
    let mut m = c.attach(&id, 200).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 100, "rows": 30}))
        .await;
    let mut g = Grid::new(open);
    let from = c.log.len();

    // The message is typed and answered in the terminal program.
    paste(&mut c, &id, "fix notes.txt").await;
    key(&mut c, &id, json!({"code": "enter", "mods": []})).await;
    c.follow(&mut m, |m| !m.state.pending.is_empty()).await;
    assert_eq!(m.state.todos.len(), 1, "{:?}", m.state.todos);
    assert!(m.state.status.busy);
    follow(&mut c, &mut g, |g| g.shows("Allow edit notes.txt?")).await;
    key(&mut c, &id, json!({"code": "char", "ch": "y", "mods": []})).await;
    c.follow(&mut m, |m| {
        !m.state.status.busy && m.state.pending.is_empty() && !m.state.changes.is_empty()
    })
    .await;
    follow(&mut c, &mut g, |g| g.shows("Changed two to 2.")).await;
    assert_eq!(m.state.changes[0].path, "notes.txt");
    assert_eq!(
        std::fs::read_to_string(proj.join("notes.txt")).unwrap(),
        "one\n2\nthree\n"
    );
    // Status, pending, todos and changes came; cells did not.
    let updates: Vec<&Got> = c.log[from..]
        .iter()
        .filter(|g| g.method() == Some("session.update"))
        .collect();
    for u in &updates {
        let p = &u.msg["params"];
        assert_eq!(p["cells"], json!([]), "a cell patch in terminal mode: {p}");
        assert!(p.get("truncate").is_none(), "{p}");
    }
    let has = |field: &str| updates.iter().any(|u| u.msg["params"].get(field).is_some());
    for field in ["status", "pending", "todos", "changes"] {
        assert!(has(field), "no {field} in terminal mode");
    }
    assert!(m.state.cells.is_empty(), "{:?}", m.state.cells);

    // Back to the rich view: one update brings the cells to what the host holds.
    let before = m.updates;
    c.ok("term.close", json!({"id": id})).await;
    c.follow(&mut m, |m| m.state.cells.len() == 5).await;
    assert_eq!(m.updates, before + 1, "one catch-up update");
    assert_eq!(
        m.kinds(),
        [
            CellKind::User,
            CellKind::Tool,
            CellKind::Tool,
            CellKind::Tool,
            CellKind::Assistant
        ]
    );
    assert_eq!(m.plain(4), "Changed two to 2.");
    let page = c
        .ok("session.cells", json!({"id": id, "before": 5, "limit": 5}))
        .await;
    let held = SessionState {
        cells: serde_json::from_value(page["cells"].clone()).unwrap(),
        ..m.state.clone()
    };
    assert_eq!(plain_cells(&m.state), plain_cells(&held));
    let more = c.drain(Duration::from_millis(200)).await;
    assert!(
        more.iter().all(|g| g.method() != Some("session.update")),
        "{more:?}"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rich_view_attached_while_the_terminal_is_open_holds_its_cells_too() {
    let home = Home::new("term-attach");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    c.ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "hello there"}))
        .await;
    c.follow(&mut m, |m| m.state.status.last_turn.is_some())
        .await;
    assert!(m.state.cells.is_empty());
    c.ok("term.close", json!({"id": id})).await;
    c.follow(&mut m, |m| done(m, 2)).await;
    assert_eq!(m.plain(1), "hello there");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn when_the_terminal_program_ends_the_app_is_told_and_the_rich_view_resumes() {
    let home = Home::new("term-exit");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    c.ok("session.send", json!({"id": id, "text": "hi"})).await;
    c.follow(&mut m, |m| m.state.status.last_turn.is_some())
        .await;
    assert!(m.state.cells.is_empty());

    // `/gui`, typed in the terminal program.
    paste(&mut c, &id, "/gui").await;
    key(&mut c, &id, json!({"code": "enter", "mods": []})).await;
    let exit = c
        .wait_for(PATIENCE, |g| g.method() == Some("term.exit"))
        .await
        .expect("term.exit");
    assert_eq!(
        exit.msg,
        json!({"method": "term.exit", "params": {"id": id, "reason": "gui"}})
    );
    c.follow(&mut m, |m| done(m, 2)).await;
    let (kind, _) = c.fails("term.input", json!({"id": id, "paste": "x"})).await;
    assert_eq!(kind, "not_attached");

    // Ctrl+D on an empty prompt quits it.
    c.ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    key(
        &mut c,
        &id,
        json!({"code": "char", "ch": "d", "mods": ["ctrl"]}),
    )
    .await;
    let exit = c
        .wait_for(PATIENCE, |g| g.method() == Some("term.exit"))
        .await
        .expect("term.exit");
    assert_eq!(exit.msg["params"]["reason"], "quit");
    // The session lives on.
    c.ok("session.send", json!({"id": id, "text": "still here"}))
        .await;
    c.follow(&mut m, |m| done(m, 4)).await;

    // Closing the session ends its terminal view.
    c.ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    c.ok("session.close", json!({"id": id})).await;
    let deadline = Instant::now() + PATIENCE;
    loop {
        match c.call("term.input", json!({"id": id, "paste": "x"})).await {
            Err(e) if e["kind"] == "not_attached" => break,
            _ => assert!(Instant::now() < deadline, "the view outlived its session"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hidden_window_gets_no_frames_then_one_catch_up() {
    let home = Home::new("term-hidden");
    let reply = MockReply {
        chunk: Some(2),
        delay_ms: 20,
        ..MockReply::text("streaming while nobody looks")
    };
    let mut c = Client::start(&home, MockScript::replies([reply]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    let mut g = Grid::new(open);
    c.ok("ui.visible", json!({"visible": false})).await;
    c.ok("session.send", json!({"id": id, "text": "go"})).await;
    let finished = c
        .wait_for(PATIENCE, |g| {
            g.method() == Some("app.event") && g.msg["params"]["data"]["status"] == "finished"
        })
        .await;
    assert!(finished.is_some(), "status events keep coming while hidden");
    let quiet = c.drain(Duration::from_millis(300)).await;
    assert!(
        quiet.iter().all(|g| !is_frame(g)),
        "no frame while hidden: {quiet:?}"
    );
    c.ok("ui.visible", json!({"visible": true})).await;
    let n = follow(&mut c, &mut g, |g| g.shows("streaming while nobody looks")).await;
    assert_eq!(n, 1, "one catch-up frame");
    let more = c.drain(Duration::from_millis(300)).await;
    assert!(more.iter().all(|g| !is_frame(g)), "{more:?}");
    c.shutdown().await;
}

/// `/mode allow-all` in the terminal view: the confirmation in the grid, `y` keeps it
/// through the host for the session's project, and the engine takes the mode.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn allow_everything_is_confirmed_through_the_host() {
    let home = Home::new("term-allow-all");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (project, id) = c.new_session(&home.folder("proj")).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 200, "rows": 30}))
        .await;
    let mut g = Grid::new(open);
    paste(&mut c, &id, "/mode allow-all").await;
    key(&mut c, &id, json!({"code": "enter", "mods": []})).await;
    follow(&mut c, &mut g, |g| g.shows("Allow everything in proj?")).await;
    let info = c
        .ok("permissions.allow_all_info", json!({"project": project}))
        .await;
    assert_eq!(info["acked"], false);
    key(&mut c, &id, json!({"code": "char", "ch": "y", "mods": []})).await;
    // The header's mode chip, on one of the header's rows (the mark may take several); the
    // sandbox chip may follow it.
    follow(&mut c, &mut g, |g| {
        g.text().iter().take(4).any(|r| r.contains("ALLOW ALL"))
    })
    .await;
    let info = c
        .ok("permissions.allow_all_info", json!({"project": project}))
        .await;
    assert_eq!(info["acked"], true);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attach_in_the_terminal_view_stages_into_the_hosts_store() {
    let home = Home::new("term-files");
    let notes = home.write("Desktop/notes.md", "# Q3\nnorth grew to 19\n");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 120, "rows": 30}))
        .await;
    let mut g = Grid::new(open);
    paste(&mut c, &id, &format!("/attach {}", notes.display())).await;
    key(&mut c, &id, json!({"code": "enter", "mods": []})).await;
    // The tray's line, once the command has left the message box.
    follow(&mut c, &mut g, |g| {
        g.shows("notes.md") && !g.shows("/attach ")
    })
    .await;
    assert!(!g.shows("cannot attach"), "{:#?}", g.text());
    // The tray names the file while it is read; the store has it once it is staged.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let usage = c.ok("attach.usage", json!({})).await;
        if usage["files"] == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "never staged: {usage}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    c.shutdown().await;
}

/// The terminal view has no settings area here: `/settings`, `/config` and `/models` answer
/// `term.input` with the app's page to open, in `session.send`'s shape (plan-tui-settings
/// 5.7); any other input answers `{}`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn settings_and_models_in_the_terminal_view_ask_the_app_for_its_pages() {
    let home = Home::new("term-links");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    c.ok("term.open", json!({"id": id, "cols": 80, "rows": 24}))
        .await;
    let enter = json!({"id": id, "key": {"code": "enter", "mods": []}});
    for (line, want) in [
        (
            "/settings prov",
            json!({"action": "settings", "arg": "providers"}),
        ),
        ("/config", json!({"action": "settings"})),
        (
            "/settings cache",
            json!({"action": "settings", "arg": "cache"}),
        ),
        ("/models", json!({"action": "models"})),
    ] {
        let typed = c.ok("term.input", json!({"id": id, "paste": line})).await;
        assert_eq!(typed, json!({}), "{line}");
        assert_eq!(c.ok("term.input", enter.clone()).await, want, "{line}");
    }
    // The rich view's composer answers the same.
    let sent = c
        .ok("session.send", json!({"id": id, "text": "/settings prov"}))
        .await;
    assert_eq!(sent, json!({"action": "settings", "arg": "prov"}));
    let sent = c
        .ok("session.send", json!({"id": id, "text": "/models"}))
        .await;
    assert_eq!(sent, json!({"action": "models"}));
    c.shutdown().await;
}

/// The terminal's launch (ui-spec.md 6.14) in the app's terminal view: `term.open` with
/// `intro` plays it when `[ui] intro` says it is due, once a host run, and frames follow
/// until the interface is back; without `intro` the interface comes at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_launch_plays_once_when_the_app_offers_it() {
    if std::env::var("LOW_INTRO").is_ok() {
        return;
    }
    let home = Home::new("term-intro");
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = |intro: bool| {
        let mut p = json!({"id": id, "cols": 80, "rows": 24});
        if intro {
            p["intro"] = json!(true);
        }
        p
    };
    // Not offered: the interface.
    let plain = Grid::new(c.ok("term.open", open(false)).await).text();
    c.ok("term.close", json!({"id": id})).await;
    let ui_toml = home.paths.state.join("ui.toml");
    assert!(!ui_toml.exists());

    // Offered: the launch, then frames until the interface is back, then none.
    let mut g = Grid::new(c.ok("term.open", open(true)).await);
    assert_ne!(g.text(), plain, "the launch's first frame");
    // Frames until it has ended (a launch is two seconds), then the interface, and none.
    let mut frames = 0;
    while let Some(f) = c.wait_for(Duration::from_millis(500), is_frame).await {
        g.apply(&frame_of(&f));
        frames += 1;
        assert!(frames < 200, "it never ends");
    }
    assert!(frames > 10, "it played: {frames} frames");
    assert_eq!(g.text(), plain);
    let seen = std::fs::read_to_string(&ui_toml).unwrap();
    assert!(seen.contains("intro_seen"), "{seen}");
    c.ok("term.close", json!({"id": id})).await;

    // Once a host run.
    let again = Grid::new(c.ok("term.open", open(true)).await).text();
    assert_eq!(again, plain);
    c.ok("term.close", json!({"id": id})).await;
    c.shutdown().await;

    // `[ui] intro = "once"`: seen for this version, so not in the next run.
    let config = home.paths.config.join("config.toml");
    std::fs::create_dir_all(&home.paths.config).unwrap();
    std::fs::write(&config, "[ui]\nintro = \"once\"\n").unwrap();
    let mut c = Client::start(&home, MockScript::replies([echo()]));
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    let open = json!({"id": id, "cols": 80, "rows": 24, "intro": true});
    assert_eq!(Grid::new(c.ok("term.open", open).await).text(), plain);
    c.shutdown().await;

    // A key skips it, or a click (`[ui] intro = "always"`, the default): the view goes
    // quiet at once.
    std::fs::write(&config, "[ui]\nintro = \"always\"\n").unwrap();
    for skip in [
        json!({"key": {"code": "esc", "mods": []}}),
        json!({"click": [3, 4]}),
    ] {
        let mut c = Client::start(&home, MockScript::replies([echo()]));
        c.hello().await;
        let (_, id) = c.new_session(&home.folder("proj")).await;
        let open = json!({"id": id, "cols": 80, "rows": 24, "intro": true});
        let mut g = Grid::new(c.ok("term.open", open).await);
        let first = g.text();
        let mut input = skip.clone();
        input["id"] = json!(id);
        c.ok("term.input", input).await;
        while let Some(f) = c.wait_for(Duration::from_millis(300), is_frame).await {
            g.apply(&frame_of(&f));
        }
        assert_ne!(g.text(), first, "{skip}: the interface");
        let idle = c.wait_for(Duration::from_millis(500), is_frame).await;
        assert!(idle.is_none(), "{skip}: still playing: {idle:?}");
        c.shutdown().await;
    }
}

/// A row of the Agents screen's page head: "Agents › {task}" ("Agents > " in ASCII).
fn page_of(g: &Grid, task: &str) -> bool {
    g.text().iter().any(|row| {
        row.contains(&format!("Agents › {task}")) || row.contains(&format!("Agents > {task}"))
    })
}

/// The Agents screen's page of a sub-agent in the terminal view (ui-spec.md 6.18): `t` on
/// its row opens it, a running one's answer streams in from its own engine, Esc goes back
/// to the tree, and once it ended its page comes from its log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_terminal_view_shows_a_sub_agents_page_for_t_and_goes_back_on_esc() {
    const PROMPT: &str = "Read the notes, then report.";
    const TASK: &str = "Read the notes";
    let home = Home::new("term-agent-page");
    let mut report = MockReply::text("Report: the notes hold one word, quokka.").for_prompt(PROMPT);
    // Long enough to open its page while it waits for the model.
    report.wait_ms = 2500;
    let script = MockScript::replies([
        report,
        MockReply {
            tools: vec![low_bridge::mock::MockTool {
                name: "task".into(),
                input: json!({"description": TASK, "prompt": PROMPT}),
                id: Some("toolu_01".into()),
            }],
            ..Default::default()
        },
        MockReply::text("The sub-agent reported."),
    ]);
    let mut c = Client::start(&home, script);
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("proj")).await;
    // The rich view says when the sub-agent ends (its nodes go on while the terminal is
    // open).
    let mut m = c.attach(&id, 200).await;
    let open = c
        .ok("term.open", json!({"id": id, "cols": 120, "rows": 40}))
        .await;
    let mut g = Grid::new(open);
    c.ok("session.send", json!({"id": id, "text": "Read the notes"}))
        .await;
    let ctrl_g = json!({"code": "char", "ch": "g", "mods": ["ctrl"]});
    let t = json!({"code": "char", "ch": "t", "mods": []});
    let esc = json!({"code": "esc", "mods": []});

    // It runs: its row on the Agents screen, then its page, its task first.
    follow(&mut c, &mut g, |g| g.shows(TASK)).await;
    key(&mut c, &id, ctrl_g).await;
    follow(&mut c, &mut g, |g| g.shows("t transcript")).await;
    key(&mut c, &id, t.clone()).await;
    follow(&mut c, &mut g, |g| page_of(g, TASK) && g.shows(PROMPT)).await;
    assert!(
        !g.shows("quokka"),
        "it has not answered yet: {:#?}",
        g.text()
    );
    // Its answer arrives through its own engine.
    follow(&mut c, &mut g, |g| g.shows("quokka")).await;
    assert!(page_of(&g, TASK), "{:#?}", g.text());

    // Esc: back to the tree.
    key(&mut c, &id, esc.clone()).await;
    follow(&mut c, &mut g, |g| {
        !page_of(g, TASK) && g.shows("t transcript")
    })
    .await;

    // Ended: its page from its log.
    loop {
        let got = c
            .wait_for(PATIENCE, |g| {
                g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
            })
            .await
            .expect("an update for the session");
        let u: low_bridge::wire::SessionUpdate =
            serde_json::from_value(got.msg["params"].clone()).unwrap();
        m.apply(&u);
        let done =
            u.agents.iter().flatten().any(|n| {
                n.node.call == "toolu_01" && n.node.status == low_types::AgentStatus::Done
            });
        if done {
            break;
        }
    }
    key(&mut c, &id, t).await;
    follow(&mut c, &mut g, |g| page_of(g, TASK) && g.shows("quokka")).await;
    key(&mut c, &id, esc).await;
    follow(&mut c, &mut g, |g| {
        !page_of(g, TASK) && g.shows("t transcript")
    })
    .await;
    c.shutdown().await;
}
