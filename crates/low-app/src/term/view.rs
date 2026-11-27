//! [`TerminalView`]: the real TUI in an egui panel.

use super::grid::{self, CellSize, GridColors, Plan, Selection};
use super::input::{TermInput, map_event, wheel_lines};
use crate::session_ui::OpSink;
use egui::{FontId, Pos2, Rect, Sense, Stroke, Vec2};
use low_tui::{KeyCode, KeyEvent, KeyModifiers, TuiExit, TuiOptions, TuiSession};
use low_types::{Event, Snapshot};
use low_view::Phase;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, CellWidth};
use std::collections::HashMap;
use std::time::Duration;

/// Room for a 4K screen at a small font size.
const MAX_COLS: f32 = 1000.0;
const MAX_ROWS: f32 = 500.0;

/// Keys a focused terminal keeps, instead of letting egui move or drop the focus.
const KEEP_KEYS: egui::EventFilter = egui::EventFilter {
    tab: true,
    horizontal_arrows: true,
    vertical_arrows: true,
    escape: true,
};

/// One session shown through LOW's terminal interface, drawn by our own cell painter.
///
/// It owns a [`TuiSession`] and a ratatui [`Terminal`] on a [`TestBackend`] sized to the
/// panel in cells. The TUI draws into that buffer only when something changed (an event, a
/// key, the spinner while busy, a new size); every frame paints the last buffer. Keys go to
/// the TUI while the view has the keyboard focus; a mouse drag selects cells and Cmd+C
/// (Ctrl+C elsewhere) copies them. For screen readers the grid is one node whose value is
/// the visible text; the rich view is the accessible one.
///
/// # Switching a session between the rich view and the terminal view (F2)
///
/// The two views take the same engine session, so a switch works mid-turn and loses nothing
/// the engine knows. Keep one view per session on screen:
///
/// 1. Consume the switch before drawing the session, so the TUI never sees it:
///    `ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F2))` (also the
///    "Rich | Terminal" switch and the palette command). Consume every other shell shortcut
///    (Ctrl/Cmd+K, Ctrl+Tab, ...) before [`show`](Self::show) as well: a focused terminal
///    forwards every key it receives (Cmd chords on macOS excepted).
/// 2. Re-attach to the engine (`handle.attach().await`, or through the Host) for a fresh
///    `(snapshot, events)`, and replace the session's event receiver with the new one.
/// 3. Build the other view from the snapshot and drop the old one:
///    `TerminalView::new(&snapshot, tui_options, Box::new(handle.clone()))`, then
///    [`request_focus`](Self::request_focus); or `SessionUi::new(&snapshot,
///    Box::new(handle.clone()), gui_options)` to go back. [`TuiOptions`] takes the same
///    theme, themes folder, prefs and prefs file as `GuiOptions`, with `gui_available: true`
///    so `/gui` works.
/// 4. Each frame, [`apply`](Self::apply) the session's new events, call
///    [`show`](Self::show) in the central panel, then look at [`exit`](Self::exit):
///    [`TuiExit::SwitchToGui`] (the user typed `/gui` or `/tui`) switches back as in steps
///    2 and 3; [`TuiExit::Quit`] (Ctrl+D, `/quit`, Ctrl+C on an empty prompt) leaves the
///    terminal view too, since the session belongs to the app, not to the TUI.
///
/// Keeping both views alive and feeding both the same events also works, at the cost of a
/// second copy of the transcript.
pub struct TerminalView {
    session: TuiSession,
    terminal: Terminal<TestBackend>,
    sink: Box<dyn OpSink>,
    id: egui::Id,
    font_size: f32,
    cell: CellSize,
    /// Font size and pixels per point the cell size and glyph checks were made for.
    measured: Option<(f32, f32)>,
    /// Whether each non-ASCII symbol seen so far is drawn exactly one cell wide.
    fits: HashMap<String, bool>,
    /// The TUI must draw again.
    dirty: bool,
    renders: u64,
    /// What the last drawing shows, as text (the accessible value).
    text: String,
    /// The last drawing, ready to paint, and the colours it was planned with.
    plan: Option<(GridColors, Plan)>,
    selection: Option<Selection>,
    /// IME composition in progress, shown at the cursor.
    compose: String,
    /// Wheel movement not yet turned into scrolling, in lines.
    wheel: f32,
    /// When the spinner moves next (egui input time, in seconds).
    next_tick: f64,
    focus_pending: bool,
}

impl TerminalView {
    /// `sender` receives the engine operations the TUI sends (an `EngineHandle` in the app).
    pub fn new(snapshot: &Snapshot, options: TuiOptions, sender: Box<dyn OpSink>) -> Self {
        let mut session = TuiSession::new(snapshot, options);
        // We draw the cells ourselves, so the theme's colours can be exact.
        session.set_truecolor(true);
        let Ok(terminal) = Terminal::new(TestBackend::new(80, 24));
        Self {
            session,
            terminal,
            sink: sender,
            id: egui::Id::unique(("low-terminal-view", snapshot.session.id.0.as_str())),
            font_size: 13.0,
            cell: CellSize {
                width: 8.0,
                height: 16.0,
            },
            measured: None,
            fits: HashMap::new(),
            dirty: true,
            renders: 0,
            text: String::new(),
            plan: None,
            selection: None,
            compose: String::new(),
            wheel: 0.0,
            next_tick: 0.0,
            focus_pending: true,
        }
    }

    /// An event from the engine.
    pub fn apply(&mut self, event: &Event) {
        self.session.apply(event);
        self.dirty = true;
    }

    /// Set once the user quit the TUI, or asked for the rich view (`/gui`).
    pub fn exit(&self) -> Option<TuiExit> {
        self.session.exit()
    }

    /// Take the keyboard focus on the next frame (after switching to this view).
    pub fn request_focus(&mut self) {
        self.focus_pending = true;
    }

    /// Text size in points (13 by default).
    pub fn set_font_size(&mut self, points: f32) {
        self.font_size = points.clamp(6.0, 48.0);
    }

    /// The terminal's size in cells: columns and rows.
    pub fn size(&self) -> (u16, u16) {
        let area = self.buffer().area;
        (area.width, area.height)
    }

    /// One cell's size in points, as measured on the last frame.
    pub fn cell_size(&self) -> CellSize {
        self.cell
    }

    /// The cells the TUI last drew.
    pub fn buffer(&self) -> &Buffer {
        self.terminal.backend().buffer()
    }

    /// The visible text: one line per row, without trailing spaces.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How many times the TUI has drawn (it should not while nothing changes).
    pub fn renders(&self) -> u64 {
        self.renders
    }

    pub fn session(&self) -> &TuiSession {
        &self.session
    }

    /// Draw the view into all the space `ui` has left, and handle its input.
    pub fn show(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let ctx = ui.ctx().clone();
        let font = FontId::monospace(self.font_size);
        let measured = (self.font_size, ctx.pixels_per_point());
        if self.measured != Some(measured) {
            self.cell = ctx.fonts_mut(|f| CellSize::measure(f, &font));
            self.fits.clear();
            self.plan = None;
            self.measured = Some(measured);
        }
        let cell = self.cell;
        let rect = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(rect);
        let response = ui.interact(rect, self.id, Sense::click_and_drag());
        let origin = rect.min;

        // Bounded, in case the panel is not (inside a scroll area, say).
        let cols = ((rect.width() / cell.width).floor().clamp(1.0, MAX_COLS) as u16).max(1);
        let rows = ((rect.height() / cell.height).floor().clamp(1.0, MAX_ROWS) as u16).max(1);
        if (cols, rows) != self.size() {
            self.terminal.backend_mut().resize(cols, rows);
            self.selection = None;
            self.dirty = true;
        }

        if std::mem::take(&mut self.focus_pending) || response.clicked() || response.drag_started()
        {
            response.request_focus();
        }
        let focused = response.has_focus();
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(self.id, KEEP_KEYS));
            let mac = ctx.os() == egui::os::OperatingSystem::Mac;
            for event in ui.input(|i| i.events.clone()) {
                if let Some(input) = map_event(&event, mac) {
                    self.handle(input, &ctx);
                }
            }
        } else {
            self.compose.clear();
        }
        self.mouse(ui, &response, origin);
        self.tick(&ctx);
        if self.dirty {
            self.render();
        }

        let colors = GridColors::from_theme(self.session.theme());
        if !matches!(&self.plan, Some((c, _)) if *c == colors) {
            let buf = self.terminal.backend().buffer();
            let fits = &mut self.fits;
            let selection = self.selection;
            let plan = ctx.fonts_mut(|f| {
                grid::plan(buf, &colors, selection.as_ref(), &mut |symbol| {
                    if let Some(&fits) = fits.get(symbol) {
                        return fits;
                    }
                    let answer = grid::fits_one_cell(f, &font, cell.width, symbol);
                    fits.insert(symbol.to_string(), answer);
                    answer
                })
            });
            self.plan = Some((colors, plan));
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, colors.bg);
        if let Some((_, plan)) = &self.plan {
            grid::paint(&painter, origin, cell, &font, plan);
        }
        let cursor = self.paint_cursor(&painter, origin, &font, &colors, focused);
        if focused {
            let at = cursor.unwrap_or_else(|| cell.rect(origin, 0, 0, 1));
            if !self.compose.is_empty() {
                let galley = painter.layout_no_wrap(self.compose.clone(), font.clone(), colors.fg);
                let size = Vec2::new(galley.size().x.max(at.width()), cell.height);
                let shown = Rect::from_min_size(at.min, size);
                painter.rect_filled(shown, 0.0, colors.bg);
                painter.galley(shown.min, galley, colors.fg);
                painter.hline(
                    shown.x_range(),
                    shown.bottom() - 1.0,
                    Stroke::new(1.0, colors.fg),
                );
            }
            let to_screen = ctx
                .layer_transform_to_global(ui.layer_id())
                .unwrap_or_default();
            ctx.output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Terminal,
                    rect: to_screen * rect,
                    cursor_rect: to_screen * at,
                    should_interrupt_composition: false,
                });
            });
        }
        let text = &self.text;
        response.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::Role::Terminal, true, "Terminal");
            info.current_text_value = Some(text.clone());
            info
        });
        response
    }

    fn render(&mut self) {
        let session = &mut self.session;
        let Ok(_) = self.terminal.draw(|frame| session.draw(frame));
        self.text = grid::buffer_text(self.terminal.backend().buffer());
        self.renders += 1;
        self.plan = None;
        self.dirty = false;
    }

    fn handle(&mut self, input: TermInput, ctx: &egui::Context) {
        match input {
            TermInput::Key(key) => self.key(key),
            TermInput::Paste(text) => {
                self.compose.clear();
                self.clear_selection();
                self.session.on_paste(&text);
                self.dirty = true;
            }
            TermInput::Copy { otherwise } => match self.selection {
                Some(selection) => {
                    let text = grid::selected_text(self.buffer(), &selection);
                    if !text.is_empty() {
                        ctx.copy_text(text);
                    }
                }
                None => {
                    if let Some(key) = otherwise {
                        self.key(key);
                    }
                }
            },
            TermInput::Compose(text) => self.compose = text,
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let sink = &self.sink;
        self.session.on_key(key, &|op| sink.send(op));
        self.clear_selection();
        self.dirty = true;
    }

    fn clear_selection(&mut self) {
        if self.selection.take().is_some() {
            self.plan = None;
        }
    }

    /// Selection with the mouse, and the wheel.
    fn mouse(&mut self, ui: &egui::Ui, response: &egui::Response, origin: Pos2) {
        let cell = self.cell;
        let (cols, rows) = self.size();
        let at = |pos: Pos2| {
            let col = ((pos.x - origin.x) / cell.width).floor();
            let row = ((pos.y - origin.y) / cell.height).floor();
            (
                col.clamp(0.0, f32::from(cols - 1)) as u16,
                row.clamp(0.0, f32::from(rows - 1)) as u16,
            )
        };
        let before = self.selection;
        if response.drag_started() {
            if let Some(start) = ui.input(|i| i.pointer.press_origin()) {
                let c = at(start);
                self.selection = Some(Selection { anchor: c, head: c });
            }
        } else if response.dragged()
            && let (Some(selection), Some(pos)) =
                (self.selection.as_mut(), response.interact_pointer_pos())
        {
            selection.head = at(pos);
        }
        if let Some(pos) = response.interact_pointer_pos() {
            let (col, row) = at(pos);
            if response.triple_clicked() {
                self.selection = Some(Selection {
                    anchor: (0, row),
                    head: (cols - 1, row),
                });
            } else if response.double_clicked() {
                self.selection = grid::word_at(self.buffer(), (col, row));
            } else if response.clicked() {
                self.selection = None;
            }
        }
        if self.selection != before {
            self.plan = None;
        }

        // The wheel scrolls the transcript three lines a step, like Ctrl+Up and Ctrl+Down.
        if response.hovered() {
            let lines: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| wheel_lines(e, cell.height, rows))
                    .sum()
            });
            self.wheel += lines;
            while self.wheel.abs() >= 3.0 {
                let code = if self.wheel > 0.0 {
                    KeyCode::Up
                } else {
                    KeyCode::Down
                };
                self.wheel -= 3.0 * self.wheel.signum();
                self.key(KeyEvent::new(code, KeyModifiers::CONTROL));
            }
        }
    }

    /// Move the spinner while a turn runs: a few frames a second, fewer while a local model
    /// reads (that can take minutes), none at all when idle.
    fn tick(&mut self, ctx: &egui::Context) {
        let state = self.session.state();
        if !state.busy {
            return;
        }
        let period = if state.phase == Phase::Reading {
            0.25
        } else {
            0.125
        };
        let now = ctx.input(|i| i.time);
        if now >= self.next_tick {
            if self.session.tick() {
                self.dirty = true;
            }
            self.next_tick = now + period;
        }
        ctx.request_repaint_after(Duration::from_secs_f64((self.next_tick - now).max(0.001)));
    }

    /// Draw the TUI's cursor and return its rectangle: a block when focused (the character
    /// under it in the cell's background colour), an outline when not.
    fn paint_cursor(
        &self,
        painter: &egui::Painter,
        origin: Pos2,
        font: &FontId,
        colors: &GridColors,
        focused: bool,
    ) -> Option<Rect> {
        let backend = self.terminal.backend();
        let pos = backend.cursor_position();
        let buf = backend.buffer();
        if !backend.cursor_visible() || !buf.area.contains(pos) {
            return None;
        }
        let cell = &buf[(pos.x, pos.y)];
        let cols = cell.cell_width().max(1);
        let rect = self.cell.rect(origin, pos.x, pos.y, cols);
        if focused {
            painter.rect_filled(rect, 0.0, colors.cursor);
            let symbol = cell.symbol();
            if !symbol.trim().is_empty() {
                let (_, bg) = grid::cell_colors(cell, colors);
                let run = grid::Run::glyph(pos.x, pos.y, cols, symbol, bg);
                grid::paint_run(painter, origin, self.cell, font, &run);
            }
        } else {
            painter.rect_stroke(
                rect.shrink(0.5),
                0.0,
                Stroke::new(1.0, colors.cursor),
                egui::StrokeKind::Inside,
            );
        }
        Some(rect)
    }
}
