//! [`TerminalView`]: the real TUI in an egui panel.

use super::grid::{self, CellSize, GridColors, Plan, Selection};
use super::input::{TermInput, map_event, wheel_lines};
use crate::session_ui::OpSink;
use egui::{FontId, Pos2, Rect, Sense, Stroke, Vec2};
use low_tui::{KeyEvent, TuiExit, TuiOptions, TuiSession};
use low_types::{Event, Snapshot};
use low_view::termgrid::{self, GridSize};
use low_view::{AppState, Phase, Theme};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::{Buffer, CellWidth};
use std::collections::HashMap;
use std::time::Duration;

/// The grid is drawn at most 25 times a second (ui-spec.md 6.2).
const DRAW_EVERY: f64 = 1.0 / 25.0;
/// A new size re-flows the terminal program at most 10 times a second while a drag lasts.
const RESIZE_EVERY: f64 = 1.0 / 10.0;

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
/// panel in cells: what fits 8 in from each side ([`termgrid::grid_size`]). The TUI draws
/// into that buffer only when something changed (an event, a key, the spinner while busy, a
/// new size), at most 25 times a second, and a new size is taken at most 10 times a second;
/// every frame paints the last buffer. Keys go to the TUI while the view has the keyboard
/// focus; a mouse drag selects cells and Cmd+C (Ctrl+C elsewhere) copies them. For screen
/// readers the grid is one node whose value is the visible text; the rich view is the
/// accessible one.
///
/// In the app, `ui::session::terminal` places it in the chat area and takes the app's
/// global keys first; the shell builds it from the rich view's state
/// ([`from_state`](Self::from_state)) and feeds both views the same events.
///
/// # Switching a session between the rich view and the terminal view (F2)
///
/// The two views take the same engine session, so a switch works mid-turn and loses nothing
/// the engine knows. The app keeps the rich view's `SessionUi` alive the whole time (the
/// inspector and the sidebar read its state) and adds this view beside it:
///
/// 1. Consume the switch and every other global key before drawing the session, so the TUI
///    never sees them: a focused terminal forwards every key it receives (Cmd chords on
///    macOS excepted).
/// 2. Build this view from a copy of the rich view's state,
///    `TerminalView::from_state(rich.state.clone(), tui_options, Box::new(handle.clone()))`,
///    carry the composer's draft over with [`set_draft`](Self::set_draft), and from then on
///    [`apply`](Self::apply) every event to both views. [`TuiOptions`] takes the same theme,
///    themes folder, prefs and prefs file as `GuiOptions`, with `gui_available: true` so
///    `/gui` works.
/// 3. Each frame, call [`show`](Self::show) in the chat area, then look at
///    [`exit`](Self::exit): [`TuiExit::SwitchToGui`] (the user typed `/gui` or `/tui`) and
///    [`TuiExit::Quit`] (Ctrl+D, `/quit`, Ctrl+C on an empty prompt) both return to the rich
///    view, since the session belongs to the app, not to the TUI.
/// 4. Going back, hand the [`draft`](Self::draft) to the composer and drop this view.
///
/// A window of its own ([`new`](Self::new)) takes a snapshot from an attach instead.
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
    /// When the TUI last drew, and when it last took a new size (egui input time).
    drawn_at: Option<f64>,
    resized_at: Option<f64>,
    /// Keys are left alone this frame (a menu over the grid has them).
    hold_keys: bool,
    /// Where the grid's top-left cell was painted last.
    origin: Pos2,
    /// Keyboard input the terminal program received: how much, and the last key.
    inputs: u64,
    last_key: Option<KeyEvent>,
    /// The launch animation is to start once the grid has its size ([`TuiOptions::intro`]).
    intro_due: bool,
    /// When the launch started (egui input time), while it plays.
    intro_start: Option<f64>,
    /// `ui.toml`, where a launch that played is noted.
    prefs_file: std::path::PathBuf,
}

impl TerminalView {
    /// `sender` receives the engine operations the TUI sends (an `EngineHandle` in the app).
    pub fn new(snapshot: &Snapshot, options: TuiOptions, sender: Box<dyn OpSink>) -> Self {
        let id = snapshot.session.id.0.as_str();
        let intro = (options.intro, options.prefs_file.clone());
        Self::with_session(TuiSession::new(snapshot, options), id, sender, intro)
    }

    /// The view of a session whose state another view holds: it takes over mid-turn, with
    /// no second attach. Apply the events that follow that state.
    pub fn from_state(state: AppState, options: TuiOptions, sender: Box<dyn OpSink>) -> Self {
        let id = state.session.id.0.clone();
        let intro = (options.intro, options.prefs_file.clone());
        Self::with_session(TuiSession::from_state(state, options), &id, sender, intro)
    }

    /// The user's `[keys]` and commands for a session in `cwd`, from the files in `paths`
    /// (`TuiSession::configure`). Until then the view has the default keys and no commands.
    pub fn configure(&mut self, paths: &low_core::config::Paths, cwd: &std::path::Path) {
        self.session.configure(paths, cwd);
    }

    fn with_session(
        mut session: TuiSession,
        id: &str,
        sender: Box<dyn OpSink>,
        (intro_due, prefs_file): (bool, std::path::PathBuf),
    ) -> Self {
        // We draw the cells ourselves, so the theme's colours can be exact.
        session.set_truecolor(true);
        let Ok(terminal) = Terminal::new(TestBackend::new(80, 24));
        Self {
            session,
            terminal,
            sink: sender,
            id: egui::Id::unique(("low-terminal-view", id)),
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
            drawn_at: None,
            resized_at: None,
            hold_keys: false,
            origin: Pos2::ZERO,
            inputs: 0,
            last_key: None,
            intro_due,
            intro_start: None,
            prefs_file,
        }
    }

    /// Where `/mode allow-all`'s confirmation goes: the host, which keeps it for the
    /// project and lets the project's sessions take the mode ([`HostAllowAll`]).
    pub fn set_allow_all(&mut self, hook: Box<dyn low_tui::AllowAll>) {
        self.session.set_allow_all(hook);
    }

    /// What stages and plans the files `/attach` and pasted paths bring (plan-attachments
    /// 7.13): the host's store. Its reports are taken on the view's frames.
    pub fn set_files(&mut self, host: std::sync::Arc<dyn low_tui::FileHost>) {
        self.session.set_files(host);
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

    /// The grid's widget id (its focus, its context menu).
    pub fn id(&self) -> egui::Id {
        self.id
    }

    /// Whether the grid has the keyboard focus.
    pub fn has_focus(&self, ctx: &egui::Context) -> bool {
        ctx.memory(|m| m.has_focus(self.id))
    }

    /// Leave the next frame's keys alone even with the focus (a menu over the grid has
    /// them).
    pub fn hold_keys(&mut self) {
        self.hold_keys = true;
    }

    /// The cell size for the current font, measured again when the font or the screen's
    /// scale changed.
    pub fn measure(&mut self, ctx: &egui::Context) -> CellSize {
        let measured = (self.font_size, ctx.pixels_per_point());
        if self.measured != Some(measured) {
            let font = FontId::monospace(self.font_size);
            self.cell = ctx.fonts_mut(|f| CellSize::measure(f, &font));
            self.fits.clear();
            self.plan = None;
            self.measured = Some(measured);
        }
        self.cell
    }

    /// The cells that fit in an area at the last measured cell size.
    pub fn grid_for(&self, area: Rect) -> GridSize {
        termgrid::grid_size(
            area.width(),
            area.height(),
            self.cell.width,
            self.cell.height,
        )
    }

    /// Where the grid's top-left cell was painted on the last frame.
    pub fn origin(&self) -> Pos2 {
        self.origin
    }

    /// The text typed in the terminal program's message box and not sent.
    pub fn draft(&self) -> String {
        self.session.draft()
    }

    /// Put a draft carried over from the rich view in the message box.
    pub fn set_draft(&mut self, text: &str) {
        self.session.set_draft(text);
        self.dirty = true;
    }

    /// The theme the terminal program draws with (`/theme` changes it).
    pub fn theme(&self) -> &Theme {
        self.session.theme()
    }

    /// Whether cells are selected.
    pub fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    /// Select every cell of the grid.
    pub fn select_all(&mut self) {
        let (cols, rows) = self.size();
        self.selection = Some(Selection {
            anchor: (0, 0),
            head: (cols.saturating_sub(1), rows.saturating_sub(1)),
        });
        self.plan = None;
    }

    /// Put the selected cells' text on the clipboard; `false` with nothing selected.
    pub fn copy_selection(&self, ctx: &egui::Context) -> bool {
        let Some(selection) = self.selection else {
            return false;
        };
        let text = grid::selected_text(self.buffer(), &selection);
        if !text.is_empty() {
            ctx.copy_text(text);
        }
        true
    }

    /// Text for the message box as one paste (a drop, the context menu's Paste).
    pub fn paste(&mut self, text: &str) {
        self.handle(TermInput::Paste(text.to_string()), None);
    }

    /// How much keyboard input reached the terminal program (keys, pastes, compositions).
    pub fn inputs(&self) -> u64 {
        self.inputs
    }

    /// The last key the terminal program received from the keyboard.
    pub fn last_key(&self) -> Option<KeyEvent> {
        self.last_key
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

    /// The app's pages the terminal program asked for since the last call: with no
    /// settings area of its own here, `/settings`, `/config`, `/models` and the keymap's
    /// Settings, Model manager and Usage ask for the app's (plan-tui-settings 2.2, 5.7).
    /// Its other requests come only from a settings area, which this view never opens.
    pub fn take_links(&mut self) -> Vec<low_tui::Link> {
        let mut links = Vec::new();
        while let Some(r) = self.session.take_request() {
            if let low_tui::Request::Link(link) = r {
                links.push(link);
            }
        }
        links
    }

    /// Draw the view into all the space `ui` has left, the grid 8 in from each side, and
    /// handle its input.
    pub fn show(&mut self, ui: &mut egui::Ui) -> egui::Response {
        let ctx = ui.ctx().clone();
        let font = FontId::monospace(self.font_size);
        let cell = self.measure(&ctx);
        let area = ui.available_rect_before_wrap();
        ui.advance_cursor_after_rect(area);
        let response = ui.interact(area, self.id, Sense::click_and_drag());
        let rect = area.shrink(termgrid::pad());
        let origin = rect.min;
        self.origin = origin;
        let now = ctx.input(|i| i.time);

        let grid = self.grid_for(area);
        let (cols, rows) = (grid.cols.max(1), grid.rows.max(1));
        if (cols, rows) != self.size() {
            match self.resized_at.map(|t| RESIZE_EVERY - (now - t)) {
                // A drag goes on: the next size is taken when the time is up.
                Some(wait) if wait > 0.0 => {
                    ctx.request_repaint_after(Duration::from_secs_f64(wait));
                }
                _ => {
                    self.terminal.backend_mut().resize(cols, rows);
                    self.resized_at = Some(now);
                    self.selection = None;
                    self.dirty = true;
                    // The launch goes on at the new size (the panel settling, a drag),
                    // from where it was; a size too small for it ends it.
                    if self.intro_start.is_some() {
                        self.next_tick = now;
                        if !self.session.start_intro(cols, rows) {
                            self.end_intro();
                        }
                    }
                }
            }
        }
        if self.intro_due && (cols, rows) == self.size() {
            self.start_intro(cols, rows, now);
        }

        if std::mem::take(&mut self.focus_pending) || response.clicked() || response.drag_started()
        {
            response.request_focus();
        }
        let focused = response.has_focus();
        let hold = std::mem::take(&mut self.hold_keys);
        if focused {
            ui.memory_mut(|m| m.set_focus_lock_filter(self.id, KEEP_KEYS));
            if !hold {
                let mac = ctx.os() == egui::os::OperatingSystem::Mac;
                for event in ui.input(|i| i.events.clone()) {
                    if let Some(input) = map_event(&event, mac) {
                        self.inputs += 1;
                        self.handle(input, Some(&ctx));
                    }
                }
            }
        } else {
            self.compose.clear();
        }
        self.mouse(ui, &response, origin);
        self.tick(&ctx);
        // What staging `/attach`'s files reported (their reports ask for this frame).
        if self.session.poll_files() {
            self.dirty = true;
        }
        if self.dirty {
            match self.drawn_at.map(|t| DRAW_EVERY - (now - t)) {
                Some(wait) if wait > 0.0 => {
                    ctx.request_repaint_after(Duration::from_secs_f64(wait));
                }
                _ => {
                    self.render();
                    self.drawn_at = Some(now);
                }
            }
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
        ui.painter_at(area).rect_filled(area, 0.0, colors.bg);
        let painter = ui.painter_at(rect);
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
            let mut info = egui::WidgetInfo::labeled(
                egui::Role::Terminal,
                true,
                crate::ui::a11y::names::TERMINAL_VIEW,
            );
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

    fn handle(&mut self, input: TermInput, ctx: Option<&egui::Context>) {
        match input {
            TermInput::Key(key) => {
                self.last_key = Some(key);
                self.key(key);
            }
            TermInput::Paste(text) => {
                self.compose.clear();
                self.clear_selection();
                self.session.on_paste(&text);
                self.dirty = true;
            }
            TermInput::Copy { otherwise } => {
                let copied = ctx.is_some_and(|ctx| self.copy_selection(ctx));
                if !copied && let Some(key) = otherwise {
                    self.last_key = Some(key);
                    self.key(key);
                }
            }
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
        // A click or the wheel ends the launch, and does nothing else.
        if self.session.intro_live()
            && (response.clicked()
                || response.drag_started()
                || (response.hovered()
                    && ui.input(|i| {
                        i.events
                            .iter()
                            .any(|e| matches!(e, egui::Event::MouseWheel { .. }))
                    })))
        {
            self.end_intro();
            return;
        }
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

        // The wheel scrolls the transcript three lines a step (`TuiSession::on_scroll`, plan
        // 4.1): never the message box.
        if response.hovered() {
            let lines: f32 = ui.input(|i| {
                i.events
                    .iter()
                    .map(|e| wheel_lines(e, cell.height, rows))
                    .sum()
            });
            self.wheel += lines;
            while self.wheel.abs() >= 3.0 {
                let step = 3.0 * self.wheel.signum();
                self.wheel -= step;
                // Wheel lines are positive upward; `on_scroll` is positive toward the end.
                self.session.on_scroll(-(step as i32));
                self.dirty = true;
            }
        }
    }

    /// Whether a terminal view shown now plays the launch animation (ui-spec.md 6.14):
    /// `[ui] intro` with `ui.toml`'s `intro_seen`; never with `LOW_INTRO=0` or reduced
    /// motion (`still`: the app's reduce motion, `[app] motion = "reduced"`, low-memory
    /// mode). The shell asks once an app run, for the first terminal view it shows; the
    /// view checks the grid's size itself.
    pub fn intro_due(
        setting: low_types::IntroSetting,
        prefs: &low_view::UiPrefs,
        still: bool,
    ) -> bool {
        let off = std::env::var("LOW_INTRO").is_ok_and(|v| v.trim() == "0");
        !off && !still && prefs.intro_due(setting, env!("CARGO_PKG_VERSION"))
    }

    /// Whether the launch animation plays.
    pub fn intro_live(&self) -> bool {
        self.session.intro_live()
    }

    /// Start the launch animation once, for the grid's first size (ui-spec.md 6.14: the
    /// whole launch from 64 x 20, the mini form from 40 x 12, else none), and note in
    /// `ui.toml` that it played.
    fn start_intro(&mut self, cols: u16, rows: u16, now: f64) {
        self.intro_due = false;
        if self.session.start_intro(cols, rows) {
            self.intro_start = Some(now);
            self.next_tick = now;
            self.dirty = true;
            let _ = low_view::UiPrefs::mark_intro_seen(&self.prefs_file, env!("CARGO_PKG_VERSION"));
        }
    }

    /// End the launch at once (a click, the wheel): the next drawing is the interface.
    fn end_intro(&mut self) {
        if self.intro_start.take().is_some() || self.session.intro_live() {
            self.session.end_intro();
            self.dirty = true;
        }
    }

    /// Move the launch on while it plays, at its own frame rate (drawn at most 25 times a
    /// second); once it ends, the next drawing is the interface and nothing ticks.
    fn tick_intro(&mut self, ctx: &egui::Context) -> bool {
        let Some(start) = self.intro_start else {
            return false;
        };
        let now = ctx.input(|i| i.time);
        if !self.session.intro_live() {
            // A key ended it.
            self.intro_start = None;
            self.dirty = true;
            return false;
        }
        if now >= self.next_tick {
            let live = self
                .session
                .intro_at(Duration::from_secs_f64((now - start).max(0.0)));
            self.dirty = true;
            if !live {
                self.intro_start = None;
                return false;
            }
            let every = self
                .session
                .intro_interval()
                .unwrap_or(Duration::from_millis(33));
            self.next_tick = now + every.as_secs_f64();
        }
        ctx.request_repaint_after(Duration::from_secs_f64((self.next_tick - now).max(0.001)));
        true
    }

    /// Move the spinner while a turn runs, and the header's sheen once the launch has
    /// docked: a few frames a second, fewer while a local model reads (that can take
    /// minutes), none at all when idle.
    fn tick(&mut self, ctx: &egui::Context) {
        if self.tick_intro(ctx) {
            return;
        }
        let state = self.session.state();
        if !state.busy && !self.session.animating() {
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

/// The host behind a terminal view's Allow everything confirmation (as the bridge's
/// `HostAllowAll`): its project is the one whose folder is the session's.
/// `ui/session/terminal.rs` installs it with [`TerminalView::set_allow_all`] when it builds
/// a view, from the host `shell.rs` hands it.
pub struct HostAllowAll {
    pub host: low_core::host::Host,
    pub cwd: std::path::PathBuf,
}

impl HostAllowAll {
    fn project(&self) -> Result<low_types::ProjectId, String> {
        let canonical = low_types::fs::canonicalize(&self.cwd).ok();
        self.host
            .projects()
            .into_iter()
            .find(|p| {
                p.path == self.cwd
                    || (canonical.is_some()
                        && low_types::fs::canonicalize(&p.path).ok() == canonical)
            })
            .map(|p| p.id)
            .ok_or_else(|| "this session's project is not in the app's list".to_string())
    }
}

impl low_tui::AllowAll for HostAllowAll {
    fn info(&self) -> Result<low_types::AllowAllInfo, String> {
        self.host
            .allow_all_info(&self.project()?)
            .map_err(|e| e.to_string())
    }

    fn confirm(&self) -> Result<(), String> {
        self.host
            .ack_allow_all(&self.project()?)
            .map_err(|e| e.to_string())
    }
}
