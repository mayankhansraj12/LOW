//! The terminal view, driven headlessly through its accessibility tree (no window, no GPU).
//! Run with `cargo test -p low-app --no-default-features`.

use egui::accesskit::Role;
use egui::{Event, Key, Modifiers, Pos2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use low_app::term::TuiOptions;
use low_app::{OpSink, TerminalView};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, TuiSession};
use low_types::{
    BlockKind, ContentBlock, ContextMeter, ItemId, Message, ModelRef, Op, Origin, PermissionMode,
    Role as MessageRole, SessionId, SessionInfo, SessionStats, Snapshot, StopReason, TokenCount,
    TranscriptItem, TurnStats,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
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
}

fn snapshot() -> Snapshot {
    Snapshot {
        session: SessionInfo {
            id: SessionId("terminal-test".into()),
            cwd: "/projects/demo".into(),
            title: None,
            created: "2026-11-27T10:00:00Z".into(),
        },
        items: Vec::new(),
        live: None,
        pending: Vec::new(),
        meter: ContextMeter {
            window: 32_768,
            used: 1_200,
            ..Default::default()
        },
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
        busy: false,
    }
}

fn options() -> TuiOptions {
    let dir = std::env::temp_dir().join(format!("low-app-term-test-{}", std::process::id()));
    TuiOptions {
        theme: low_view::theme::low_dark(),
        themes_dir: dir.join("themes"),
        prefs: Default::default(),
        prefs_file: dir.join("ui.toml"),
        auto_allowed: false,
        gui_available: true,
    }
}

fn harness(rec: &Recorder) -> Harness<'static, TerminalView> {
    let view = TerminalView::new(&snapshot(), options(), Box::new(rec.clone()));
    Harness::builder()
        .with_size(egui::vec2(900.0, 560.0))
        .build_ui_state(
            |ui, view: &mut TerminalView| {
                view.show(ui);
            },
            view,
        )
}

fn root_repaint_delay(h: &Harness<'_, TerminalView>) -> Duration {
    h.output()
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|v| v.repaint_delay)
        .unwrap_or(Duration::MAX)
}

/// What the engine says after the user's message: the turn, a reply, the new mode.
fn reply(text: &str, mode: PermissionMode) -> Vec<low_types::Event> {
    use low_types::Event as E;
    let item = |id, origin, message| TranscriptItem {
        id: ItemId(id),
        epoch: 0,
        turn: 1,
        origin,
        message,
        tokens: TokenCount::default(),
        shown: Default::default(),
    };
    vec![
        E::ModeChanged { mode },
        E::ItemCommitted(item(1, Origin::User, Message::user_text("fix the test"))),
        E::TurnStarted { turn: 1 },
        E::BlockStart {
            index: 0,
            kind: BlockKind::Text,
        },
        E::TextDelta {
            index: 0,
            text: text.into(),
        },
        E::ItemCommitted(item(
            2,
            Origin::Assistant,
            Message::new(
                MessageRole::Assistant,
                vec![ContentBlock::Text { text: text.into() }],
            ),
        )),
        E::TurnFinished {
            reason: StopReason::EndTurn,
            stats: TurnStats::default(),
        },
    ]
}

/// The screen as ratatui's `TestBackend` prints it, without the quotes and trailing blanks.
fn dump(backend: &TestBackend) -> String {
    backend
        .to_string()
        .lines()
        .map(|line| {
            let inner = line.strip_prefix('"').expect("a quoted row");
            let row = match inner.find("\" Hidden by multi-width symbols: ") {
                Some(end) => &inner[..end],
                None => inner.strip_suffix('"').expect("a quoted row"),
            };
            row.trim_end().to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

#[test]
fn typed_keys_reach_the_engine_and_the_grid_shows_the_tui() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    assert!(
        h.get_by_role(Role::Terminal).is_focused(),
        "the view takes the keyboard when shown"
    );

    // Typed one key at a time, as a keyboard does: each character arrives as `Text`.
    for c in "fix the test".chars() {
        h.event(Event::Text(c.to_string()));
    }
    h.key_press(Key::Enter);
    h.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    h.run();
    let ops = rec.ops();
    let mode = PermissionMode::Ask.next(false);
    assert!(
        matches!(&ops[..], [Op::UserMessage { text }, Op::SetMode { mode: m }]
            if text == "fix the test" && *m == mode),
        "{ops:?}"
    );

    let events = reply("Done: the **parser** test passes now.", mode);
    for e in &events {
        h.state_mut().apply(e);
    }
    h.run();

    // The same session, keys and events, drawn by the TUI into a plain TestBackend.
    let mut tui = TuiSession::new(&snapshot(), options());
    tui.set_truecolor(true);
    let none = |_: Op| {};
    for c in "fix the test".chars() {
        tui.on_key(press(KeyCode::Char(c), KeyModifiers::NONE), &none);
    }
    tui.on_key(press(KeyCode::Enter, KeyModifiers::NONE), &none);
    tui.on_key(press(KeyCode::BackTab, KeyModifiers::SHIFT), &none);
    for e in &events {
        tui.apply(e);
    }
    let (cols, rows) = h.state().size();
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    term.draw(|f| tui.draw(f)).unwrap();
    let expected = dump(term.backend());

    let shown = h
        .get_by_role(Role::Terminal)
        .value()
        .expect("the grid exposes its text");
    assert_eq!(shown, expected);
    assert_eq!(h.state().text(), expected);
    assert!(shown.contains("› fix the test"), "{shown}");
    assert!(
        shown.contains("● Done: the parser test passes now."),
        "{shown}"
    );
    assert!(shown.contains(mode.as_str()), "{shown}");
    // The IME candidate window is placed at the TUI's cursor.
    assert!(h.output().platform_output.ime.is_some());
}

#[test]
fn an_idle_view_neither_draws_nor_repaints() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    let frames = h.run();
    assert!(frames <= 4, "settled after {frames} frames");
    let renders = h.state().renders();
    assert_eq!(renders, 1, "one drawing for the first size");
    h.hover_at(Pos2::new(200.0, 200.0));
    h.hover_at(Pos2::new(300.0, 220.0));
    h.run();
    assert_eq!(
        h.state().renders(),
        renders,
        "moving the mouse does not draw"
    );
    assert_eq!(
        root_repaint_delay(&h),
        Duration::MAX,
        "no repaint scheduled"
    );
}

#[test]
fn a_busy_view_ticks_a_few_times_a_second() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    h.state_mut()
        .apply(&low_types::Event::TurnStarted { turn: 1 });
    h.run_steps(3);
    let delay = root_repaint_delay(&h);
    assert!(
        delay >= Duration::from_millis(50) && delay <= Duration::from_millis(250),
        "next frame in {delay:?}"
    );
    // Off macOS the copy shortcut is Ctrl+C: with nothing selected, it stops the turn.
    h.ctx.set_os(egui::os::OperatingSystem::Nix);
    h.event(Event::Copy);
    h.run_steps(1);
    assert!(rec.ops().contains(&Op::Interrupt), "{:?}", rec.ops());
}

#[test]
fn dragging_selects_cells_and_copy_puts_them_on_the_clipboard() {
    let rec = Recorder::default();
    let mut h = harness(&rec);
    h.run();
    let text = h.state().text().to_string();
    let (row, line) = text
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains("Welcome to LOW."))
        .expect("the welcome line");
    let col = line.find("Welcome").unwrap();
    let origin = h.state().origin();
    assert_eq!(
        origin - h.get_by_role(Role::Terminal).rect().min,
        egui::vec2(8.0, 8.0),
        "the grid sits 8 in from the area's edges"
    );
    let cell = h.state().cell_size();
    let at = |col: usize| {
        Pos2::new(
            origin.x + (col as f32 + 0.5) * cell.width,
            origin.y + (row as f32 + 0.5) * cell.height,
        )
    };
    h.drag_at(at(col));
    h.hover_at(at(col + 7));
    h.hover_at(at(col + 14));
    h.drop_at(at(col + 14));
    h.run();
    h.event(Event::Copy);
    h.step();
    let copied: Vec<&egui::OutputCommand> = h.output().platform_output.commands.iter().collect();
    assert!(
        copied
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t == "Welcome to LOW.")),
        "{copied:?}"
    );
    assert!(rec.ops().is_empty(), "copying sends nothing to the engine");
}

/// Draw frames past the grid's limits (25 drawings and 10 new sizes a second, in egui's
/// time, which a harness moves 1/60 s a frame).
fn settle<S>(h: &mut Harness<'_, S>) {
    h.run();
    for _ in 0..8 {
        h.step();
    }
    h.run();
}

// ---------------------------------------------------------------------------------------
// The grid's size (ui-spec.md 6.2; the function itself is table-tested in low-view)

#[test]
fn the_grid_is_what_fits_8_in_from_each_side_of_the_area() {
    for (w, h_) in [
        (900.0, 560.0),
        (640.0, 300.0),
        (1280.0, 900.0),
        (333.0, 211.0),
    ] {
        let rec = Recorder::default();
        let view = TerminalView::new(&snapshot(), options(), Box::new(rec.clone()));
        let mut h = Harness::builder()
            .with_size(egui::vec2(w, h_))
            .build_ui_state(
                |ui, view: &mut TerminalView| {
                    view.show(ui);
                },
                view,
            );
        settle(&mut h);
        let area = h.get_by_role(Role::Terminal).rect();
        let cell = h.state().cell_size();
        let want =
            low_view::termgrid::grid_size(area.width(), area.height(), cell.width, cell.height);
        assert_eq!(
            h.state().size(),
            (want.cols, want.rows),
            "{w} x {h_}: {area:?} with cells of {cell:?}"
        );
        let cols = ((area.width() - 16.0) / cell.width).floor() as u16;
        let rows = ((area.height() - 16.0) / cell.height).floor() as u16;
        assert_eq!(h.state().size(), (cols, rows), "floor((w - 16) / cell)");
        assert_eq!(h.state().origin(), area.min + egui::vec2(8.0, 8.0));
    }
}
