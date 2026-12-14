//! The Agents screen (the plan for parallel sub-agents, 4.8): the session's sub-agents as a
//! tree, full screen, opened with Ctrl+G or `/agents` and closed with Esc or `q`. The rows
//! and the detail are `low_view::agents`' (the apps draw the same); this file lays them out
//! in the terminal's three layouts, draws their lines and glyphs (and the ASCII forms), and
//! reads the keys. The approval box is drawn over it and takes its keys first.
//!
//! `t` on a sub-agent's row, or Enter on its details page, shows its conversation as a page
//! over the screen ([`Page`], ui-spec.md 6.18's terminal page): its head from
//! `low_view::agents::sheet`, its transcript drawn by the chat's own renderer, the sheet's
//! words when there is none. Esc, `q` or ← go back to the tree.

use crate::app::View;
use crate::render::{Place, RenderCache};
use crate::style::Palette;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use low_types::{AgentCounts, AgentStatus};
use low_view::agents::{self as view, Detail, Glyph, Open, RowKind, SheetChip, TreeRow};
use low_view::{AppState, words};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// The detail's width beside the tree.
const DETAIL_W: u16 = 39;
/// The detail's rows under the tree.
const DETAIL_ROWS: u16 = 8;

/// What the last line says after `l`.
pub const COPIED_LOG: &str = "Copied the log's path.";

/// How the screen is laid out at a size (4.8's rules).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// 100 columns or more: the tree and the detail side by side (the detail 39 wide).
    #[default]
    Side,
    /// 60 to 99 columns: the detail under the tree, 8 rows.
    Stacked,
    /// Below 60 columns or 16 rows: the tree alone; Enter shows the details as a page.
    Alone,
}

impl Layout {
    /// The layout at `w` × `h`; `None` below 40 × 10.
    pub fn of(w: u16, h: u16) -> Option<Layout> {
        if w < 40 || h < 10 {
            None
        } else if w < 60 || h < 16 {
            Some(Layout::Alone)
        } else if w >= 100 {
            Some(Layout::Side)
        } else {
            Some(Layout::Stacked)
        }
    }
}

/// What a key on the screen asks of the chat around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Stay,
    /// Back to the chat.
    Close,
    /// `s`: stop this sub-agent (`Op::StopAgent`).
    Stop {
        call: String,
        task: String,
    },
    /// `c`: back to the chat with the transcript at this sub-agent's row.
    Chat(String),
    /// `l`: copy the log's path.
    Copy(String),
    /// `t`, or Enter on the details page: the sub-agent's conversation as a page over the
    /// screen (ui-spec.md 6.18); on the page, `[` and `]`: another sub-agent's.
    Transcript(String),
    /// Esc, `q` or ← on the page: back to the tree, on the same row.
    Back,
    /// Ctrl+C, as in the chat.
    CtrlC,
}

/// Where the screen was drawn, for the mouse.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Drawn {
    tree: Rect,
    detail: Rect,
    /// The screen row of each tree row shown, and its index.
    rows: Vec<(u16, usize)>,
}

/// The screen's own state: what is open and selected, and how far it scrolled. It lives
/// as long as the chat, so the screen opens again where it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agents {
    pub open: Open,
    /// The selected row's key.
    pub selected: Option<String>,
    /// The selected row's index when last seen, for a row that went away.
    index: usize,
    /// The tree's first row shown.
    top: usize,
    /// The detail's first line shown.
    detail_top: usize,
    /// The detail's lines and rows as last drawn (PgDn's step and its end).
    detail_lines: usize,
    detail_rows: usize,
    /// The tree alone: the selected row's details shown as a page.
    pub page: bool,
    /// The last line says this until the next key.
    pub said: Option<String>,
    layout: Layout,
    drawn: Drawn,
    /// A background command's output as a page over the screen (`o` on its row).
    pub output: Option<crate::procs::Output>,
    /// Ops the keys asked for that [`Act`] does not carry (stopping background commands):
    /// the chat sends them ([`Agents::take_ops`]).
    ops: Vec<low_types::Op>,
    /// When a background command's clock on the screen next turns, Unix ms, as last
    /// drawn; `None` while none runs there, when nothing needs a frame.
    next_due: Option<u64>,
}

impl Agents {
    /// The tree's rows now: the background commands' section first, then the turns.
    pub fn rows(&self, state: &AppState, now_ms: u64) -> Vec<TreeRow> {
        view::all_rows(&state.processes, &state.agents, &self.open, now_ms)
    }

    /// The ops the keys asked for since the last call (`Op::StopProcess`), for the chat to
    /// send.
    // Called from app.rs and lib.rs once the lead wires them (lane B2-UI).
    #[allow(dead_code)]
    pub fn take_ops(&mut self) -> Vec<low_types::Op> {
        std::mem::take(&mut self.ops)
    }

    /// A background command's time on the screen turned since it was drawn: draw again.
    /// Only while the screen is open (the caller knows) and one runs on it.
    // Called from app.rs and lib.rs once the lead wires them (lane B2-UI).
    #[allow(dead_code)]
    pub fn due(&self, now_ms: u64) -> bool {
        self.next_due.is_some_and(|at| now_ms >= at)
    }

    /// A background command's time shows on the screen: the chat ticks while it is open.
    // Called from app.rs and lib.rs once the lead wires them (lane B2-UI).
    #[allow(dead_code)]
    pub fn ticking(&self) -> bool {
        self.next_due.is_some()
    }

    /// The selected row's index in `rows`, choosing one when nothing (or a row that went
    /// away) was: the sub-agent that waits for the user, else the newest turn's first
    /// sub-agent. `None` when there are no rows.
    pub fn select(&mut self, rows: &[TreeRow]) -> Option<usize> {
        if rows.is_empty() {
            return None;
        }
        let at = match self.selected.as_deref() {
            Some(key) => rows
                .iter()
                .position(|r| r.key == key)
                .unwrap_or(self.index.min(rows.len() - 1)),
            None => rows
                .iter()
                .position(|r| r.kind == RowKind::Agent && r.glyph == Some(Glyph::Waiting))
                .or_else(|| rows.iter().position(|r| r.kind == RowKind::Agent))
                .or_else(|| rows.iter().position(|r| r.kind == RowKind::Process))
                .unwrap_or(0),
        };
        self.set(rows, at);
        Some(at)
    }

    fn set(&mut self, rows: &[TreeRow], at: usize) {
        if self.selected.as_deref() != Some(rows[at].key.as_str()) {
            self.detail_top = 0;
        }
        self.selected = Some(rows[at].key.clone());
        self.index = at;
    }

    /// A key, with the session's state at `now_ms`.
    pub fn key(&mut self, key: &KeyEvent, state: &AppState, now_ms: u64) -> Act {
        self.said = None;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            return Act::CtrlC;
        }
        // A background command's output over the screen takes the keys first.
        if let Some(out) = self.output.as_mut() {
            if key.code == KeyCode::Char('l')
                && let Some(log) = state.process(&out.id).and_then(|n| n.log.clone())
            {
                self.said = Some(COPIED_LOG.into());
                return Act::Copy(log);
            }
            if !out.key(key) {
                self.output = None;
            }
            return Act::Stay;
        }
        let rows = self.rows(state, now_ms);
        let at = self.select(&rows);
        let row = at.map(|i| &rows[i]);
        let detail = row.and_then(|r| view::detail(state, &r.key, now_ms));
        let proc_detail = row
            .and_then(|r| r.proc.as_deref())
            .and_then(|id| low_view::procs::detail(state, id, now_ms));
        let page = (self.detail_rows.max(2) - 1) as isize;
        let call = row.and_then(|r| r.call.clone());
        // A background command's keys (`s`, `o`, `c`, `y`, `l`), and `s` on the section.
        if let Some(r) = row
            && matches!(r.kind, RowKind::Process | RowKind::Section)
            && let Some(k) = crate::procs::key(key, r, state)
        {
            use crate::procs::Key;
            return match k {
                Key::Stop(ids, said) => {
                    self.ops
                        .extend(ids.into_iter().map(|id| low_types::Op::StopProcess { id }));
                    self.said = Some(said);
                    Act::Stay
                }
                Key::Output(id) => {
                    self.page = false;
                    self.output = Some(crate::procs::Output::new(id));
                    Act::Stay
                }
                Key::Copy(text, said) => {
                    self.said = Some(said.into());
                    Act::Copy(text)
                }
                Key::Chat(call) => Act::Chat(call),
            };
        }
        if self.page {
            match key.code {
                // Enter on the details page: the sub-agent's conversation; Esc on it goes
                // back to the tree.
                KeyCode::Enter if call.is_some() => {
                    self.page = false;
                    return Act::Transcript(call.unwrap_or_default());
                }
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left | KeyCode::Enter => {
                    self.page = false;
                    return Act::Stay;
                }
                KeyCode::Up | KeyCode::Char('k') => self.scroll_detail(-1),
                KeyCode::Down | KeyCode::Char('j') => self.scroll_detail(1),
                KeyCode::PageUp => self.scroll_detail(-page),
                KeyCode::PageDown => self.scroll_detail(page),
                _ => {}
            }
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') if !self.page => Act::Close,
            KeyCode::Up | KeyCode::Char('k') if !self.page => self.step(&rows, at, -1),
            KeyCode::Down | KeyCode::Char('j') if !self.page => self.step(&rows, at, 1),
            KeyCode::Home if !rows.is_empty() => {
                self.set(&rows, 0);
                Act::Stay
            }
            KeyCode::End if !rows.is_empty() => {
                self.set(&rows, rows.len() - 1);
                Act::Stay
            }
            KeyCode::Right if !self.page => self.open_or_child(&rows, at),
            KeyCode::Enter if !self.page => {
                // The tree alone: a row with details shows them as a page.
                if self.layout == Layout::Alone && (detail.is_some() || proc_detail.is_some()) {
                    self.page = true;
                    self.detail_top = 0;
                    return Act::Stay;
                }
                self.open_or_child(&rows, at)
            }
            KeyCode::Left if !self.page => self.close_or_parent(&rows, at),
            KeyCode::PageUp if !self.page => {
                self.scroll_detail(-page);
                Act::Stay
            }
            KeyCode::PageDown if !self.page => {
                self.scroll_detail(page);
                Act::Stay
            }
            KeyCode::Char('s') => match (row, &detail) {
                (Some(r), Some(d)) if d.can_stop => {
                    let call = r.call.clone().unwrap_or_default();
                    let task = state
                        .agents
                        .get(&call)
                        .map_or_else(|| d.title.clone(), |e| e.node.title.clone());
                    self.said = Some(words::fill(words::AGENT_STOPPED_SAID, &[("task", &task)]));
                    Act::Stop { call, task }
                }
                _ => Act::Stay,
            },
            KeyCode::Char('t') => match call {
                Some(call) => {
                    self.page = false;
                    Act::Transcript(call)
                }
                None => Act::Stay,
            },
            KeyCode::Char('c') => match call {
                Some(call) => Act::Chat(call),
                None => Act::Stay,
            },
            KeyCode::Char('l') => match detail.and_then(|d| d.log) {
                Some(log) => {
                    self.said = Some(COPIED_LOG.into());
                    Act::Copy(log)
                }
                None => Act::Stay,
            },
            _ => Act::Stay,
        }
    }

    fn scroll_detail(&mut self, by: isize) {
        let end = self.detail_lines.saturating_sub(self.detail_rows);
        self.detail_top = self.detail_top.saturating_add_signed(by).min(end);
    }

    fn step(&mut self, rows: &[TreeRow], at: Option<usize>, by: isize) -> Act {
        if let Some(i) = at {
            let to = i.saturating_add_signed(by).min(rows.len() - 1);
            self.set(rows, to);
        }
        Act::Stay
    }

    /// → or Enter: open a closed row; on an open one, go to its first child.
    fn open_or_child(&mut self, rows: &[TreeRow], at: Option<usize>) -> Act {
        let Some(i) = at else { return Act::Stay };
        let row = &rows[i];
        match row.open {
            Some(false) => self.open.set(row.key.clone(), true),
            Some(true) if rows.get(i + 1).is_some_and(|r| r.depth > row.depth) => {
                self.set(rows, i + 1)
            }
            // "… 9 earlier steps": shows them.
            None if row.kind == RowKind::Earlier => self.open.set(row.key.clone(), true),
            _ => {}
        }
        Act::Stay
    }

    /// ←: close an open row; on a closed one, go to its parent.
    fn close_or_parent(&mut self, rows: &[TreeRow], at: Option<usize>) -> Act {
        let Some(i) = at else { return Act::Stay };
        let row = &rows[i];
        if row.open == Some(true) {
            self.open.set(row.key.clone(), false);
        } else if let Some(p) = rows[..i].iter().rposition(|r| r.depth < row.depth) {
            self.set(rows, p);
        }
        Act::Stay
    }

    /// A wheel notch over the screen: the tree's selection moves, the detail scrolls.
    pub fn wheel(&mut self, column: u16, row: u16, down: bool, state: &AppState, now_ms: u64) {
        let at = Position::new(column, row);
        let by = if down { 1 } else { -1 };
        if let Some(out) = self.output.as_mut() {
            out.scroll(by * 3);
            return;
        }
        if self.page || self.drawn.detail.contains(at) {
            self.scroll_detail(by * 3);
        } else if self.drawn.tree.contains(at) {
            let rows = self.rows(state, now_ms);
            let i = self.select(&rows);
            self.step(&rows, i, by);
        }
    }

    /// A click: on a tree row, selects it.
    pub fn click(&mut self, column: u16, row: u16, state: &AppState, now_ms: u64) {
        if self.output.is_some()
            || self.page
            || !self.drawn.tree.contains(Position::new(column, row))
        {
            return;
        }
        let Some(&(_, i)) = self.drawn.rows.iter().find(|(y, _)| *y == row) else {
            return;
        };
        let rows = self.rows(state, now_ms);
        if i < rows.len() {
            self.set(&rows, i);
        }
    }
}

// ---------------------------------------------------------------------------------------
// The sub-agent's page (ui-spec.md 6.18, the terminal)

/// What the page shows of its sub-agent.
pub enum Shown {
    /// Asked for; the embedder has not answered yet.
    Opening,
    /// Its conversation: live, its events following, or read from its log.
    Transcript(Box<AppState>),
    /// Queued, or never started: nothing to show yet.
    NotStarted,
    /// Its log is gone.
    Missing,
}

/// What a page's places were found for: the state's generation, whether it was busy, how
/// many requests were pending, and the ASCII forms.
type PageKey = (u64, bool, usize, bool);

/// One sub-agent's conversation as a page over the Agents screen (`t` on its row, Enter on
/// its details): drawn by the chat's own renderer from the sub-agent's state, read-only,
/// following its end and holding its place when scrolled.
pub struct Page {
    /// The sub-agent's `task` call.
    pub call: String,
    pub shown: Shown,
    /// Its transcript's wrapped lines, as the chat's.
    pub cache: RenderCache,
    /// Its window: at the end, or held at a line of a cell.
    pub view: View,
    places: (Option<PageKey>, Vec<Place>),
    /// The width its lines were wrapped at and the rows of its window, as last drawn (0
    /// before the first draw).
    pub width: u16,
    pub height: u16,
    /// The node's status and log when the embedder answered "not started": once they
    /// change, the page asks again (a queued one attaches by itself when it starts).
    pub asked: Option<(AgentStatus, Option<String>)>,
    /// The node was live when last seen: its end is said once.
    pub was_live: bool,
}

impl Page {
    /// The page of `call`, opening; `live` whether its node is live now.
    pub fn new(call: String, live: bool) -> Self {
        Self {
            call,
            shown: Shown::Opening,
            cache: RenderCache::default(),
            view: View::FOLLOW,
            places: (None, Vec::new()),
            width: 0,
            height: 0,
            asked: None,
            was_live: live,
        }
    }

    /// Show `shown`, at its end. `asked` is the node's status and log now, kept when it is
    /// "not started".
    pub fn show(&mut self, shown: Shown, asked: Option<(AgentStatus, Option<String>)>) {
        self.asked = asked.filter(|_| matches!(shown, Shown::NotStarted));
        self.shown = shown;
        // Another state's cells: none of the lines wrapped before are its.
        self.cache.clear();
        self.places = (None, Vec::new());
        self.view = View::FOLLOW;
    }

    /// The sub-agent's state, once it has one.
    pub fn state(&self) -> Option<&AppState> {
        match &self.shown {
            Shown::Transcript(st) => Some(st),
            _ => None,
        }
    }

    /// Its sub-agent works now: the page moves without a key.
    pub fn busy(&self) -> bool {
        self.state().is_some_and(|st| st.busy)
    }

    /// The log `l` copies: the node's, unless it is gone.
    pub fn log(&self, node: Option<&low_types::AgentNode>) -> Option<String> {
        match self.shown {
            Shown::Missing => None,
            _ => node.and_then(|n| n.log.clone()),
        }
    }

    /// Bring the wrapped lines up to date at the width last drawn, the steps first.
    fn sync(&mut self, pal: &Palette, now_ms: u64, ascii: bool) {
        let Shown::Transcript(st) = &self.shown else {
            return;
        };
        let key = (st.generation, st.busy, st.pending.len(), ascii);
        if self.places.0 != Some(key) {
            let places = crate::render::places(
                &st.cells,
                &st.agents,
                &st.pending,
                st.busy,
                &st.todos,
                now_ms,
                ascii,
            );
            self.places = (Some(key), places);
        }
        self.cache
            .sync(&st.cells, &self.places.1, self.width, pal, st.show_thinking);
    }

    /// Move the window by `delta` lines (negative: toward older lines); reaching the end
    /// follows it again.
    pub fn scroll_by(&mut self, delta: i64, pal: &Palette, now_ms: u64, ascii: bool) {
        if self.state().is_none_or(|st| st.cells.is_empty()) || self.width == 0 {
            return;
        }
        self.sync(pal, now_ms, ascii);
        crate::app::scroll(&mut self.view, &self.cache, self.height as usize, delta);
    }
}

/// The sub-agents of `call`'s turn, in call order, and where `call` is among them.
pub fn turn_calls(state: &AppState, call: &str) -> (Option<usize>, Vec<String>) {
    let Some(turn) = state.agents.get(call).map(|e| e.node.turn) else {
        return (None, Vec::new());
    };
    let calls: Vec<String> = state
        .agents
        .of_turn(turn)
        .map(|e| e.node.call.clone())
        .collect();
    (calls.iter().position(|c| c == call), calls)
}

// ---------------------------------------------------------------------------------------
// Glyphs and words

/// A row's glyph and its colour; with `ascii`, `*`, `!`, `.`, `v`, `x`, `-` (4.8).
pub fn glyph(g: Glyph, ascii: bool, pal: &Palette) -> (&'static str, Style) {
    match (g, ascii) {
        (Glyph::Queued, false) => ("◷", pal.muted()),
        (Glyph::Queued, true) => (".", pal.muted()),
        (Glyph::Running, false) => ("●", pal.accent()),
        (Glyph::Running, true) => ("*", pal.accent()),
        (Glyph::Waiting, false) => ("◆", pal.warning()),
        (Glyph::Waiting, true) => ("!", pal.warning()),
        (Glyph::Done, false) => ("✓", pal.success_quiet()),
        (Glyph::Done, true) => ("v", pal.success_quiet()),
        (Glyph::Failed, false) => ("✗", pal.error_quiet()),
        (Glyph::Failed, true) => ("x", pal.error_quiet()),
        (Glyph::Stopped, false) => ("–", pal.muted()),
        (Glyph::Stopped, true) => ("-", pal.muted()),
        (Glyph::Spinner, false) => ("◌", pal.accent()),
        (Glyph::Spinner, true) => ("~", pal.accent()),
    }
}

/// Words as the terminal draws them: in ASCII (`LOW_ASCII=1`, a locale that is not UTF-8)
/// the dots, arrows, lines and ellipses become plain characters.
pub fn plain(text: &str, ascii: bool) -> String {
    if !ascii {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '·' => out.push('-'),
            '…' => out.push_str("..."),
            '×' => out.push('x'),
            '›' | '▸' | '→' | '▌' => out.push('>'),
            '‹' | '←' => out.push('<'),
            '↑' => out.push('^'),
            '↓' => out.push('v'),
            '▾' => out.push('v'),
            '─' | '–' | '—' => out.push('-'),
            '│' | '├' | '▍' => out.push('|'),
            '└' => out.push('`'),
            '┬' | '┴' | '┌' | '┐' | '┘' | '┼' => out.push('+'),
            // The transcript's marks, as the sub-agent's page draws them.
            '●' | '◉' => out.push('*'),
            '○' => out.push('o'),
            '◌' => out.push('~'),
            '◷' => out.push('.'),
            '◆' => out.push('!'),
            '✓' => out.push('v'),
            '✗' => out.push('x'),
            '∴' => out.push(':'),
            c if c.is_ascii() => out.push(c),
            _ => out.push('?'),
        }
    }
    out
}

/// `text` cut to `width` columns, an ellipsis at the cut (`...` in ASCII).
pub fn cut(text: &str, width: usize, ascii: bool) -> String {
    if text.width() <= width {
        return text.to_string();
    }
    let ellipsis = if ascii { "..." } else { "…" };
    if width < ellipsis.width() {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w + ellipsis.width() > width {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push_str(ellipsis);
    out
}

/// The first letter in lower case, as the terminal's phases are: "thinking".
pub fn lower_first(text: &str) -> String {
    let mut cs = text.chars();
    match cs.next() {
        Some(c) => c.to_lowercase().chain(cs).collect(),
        None => String::new(),
    }
}

/// A log's path as the screen shows it: the home folder as `~`, and a long path's middle
/// as `…` ("~/.local/state/low/…/agents/20261202-1412-k3f9aq.jsonl").
pub fn short_path(path: &str) -> String {
    let home = std::env::home_dir().map(|h| h.display().to_string());
    let path = match home.as_deref().and_then(|h| path.strip_prefix(h)) {
        Some(rest) if rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    };
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() <= 6 {
        return path;
    }
    let mut out: Vec<&str> = parts[..4].to_vec();
    out.push("…");
    out.extend(&parts[parts.len() - 2..]);
    out.join("/")
}

/// A path broken after its slashes so each line fits `width`.
pub(crate) fn path_lines(path: &str, width: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for part in path.split_inclusive('/') {
        let last = lines.last_mut().expect("a line");
        if !last.is_empty() && last.width() + part.width() > width {
            lines.push(String::new());
        }
        let last = lines.last_mut().expect("a line");
        last.push_str(part);
    }
    lines
        .into_iter()
        .flat_map(|l| {
            if l.width() <= width {
                vec![l]
            } else {
                // One part longer than the width: cut it into pieces.
                let mut pieces = vec![String::new()];
                for c in l.chars() {
                    let p = pieces.last_mut().expect("a piece");
                    if p.width() + c.width().unwrap_or(0) > width {
                        pieces.push(String::new());
                    }
                    pieces.last_mut().expect("a piece").push(c);
                }
                pieces
            }
        })
        .collect()
}

/// The head's summary: what is live ("2 working · 1 waiting · 1 queued"), else how many
/// there were ("5 sub-agents in 2 turns").
pub fn summary(state: &AppState, ascii: bool) -> String {
    let c = AgentCounts::of(state.agents.iter().map(|e| &e.node));
    let n = |t: &str, n: u32| words::fill(t, &[("n", &n.to_string())]);
    if c.live() > 0 {
        let parts: Vec<String> = [
            (words::AGENTS_WORKING_N, c.working),
            (words::AGENTS_CHIP_WAITING, c.waiting),
            (words::AGENTS_QUEUED, c.queued),
            (words::AGENTS_RETRYING, c.retrying),
        ]
        .into_iter()
        .filter(|(_, k)| *k > 0)
        .map(|(t, k)| n(t, k))
        .collect();
        return parts.join(if ascii { ", " } else { " · " });
    }
    let total = c.total();
    if total == 0 {
        return crate::procs::summary(state);
    }
    let mut turns: Vec<u32> = state.agents.iter().map(|e| e.node.turn).collect();
    turns.sort_unstable();
    turns.dedup();
    match (total, turns.len()) {
        (0, _) => String::new(),
        (1, 1) => words::AGENT_IN_ONE_TURN.to_string(),
        (t, 1) => n(words::AGENTS_IN_ONE_TURN, t),
        (t, m) => words::fill(
            words::AGENTS_IN_TURNS,
            &[("n", &t.to_string()), ("m", &m.to_string())],
        ),
    }
}

/// A sub-agent row's words: what it does now, after its task, and the numbers at the
/// right, which are never cut ("grep Token:: src", "0:42 · 18.2K tok").
fn agent_parts(row: &TreeRow, state: &AppState) -> (String, String) {
    let Some(e) = row.call.as_deref().and_then(|c| state.agents.get(c)) else {
        return (row.doing.clone(), row.meta.clone());
    };
    let n = &e.node;
    let tok = format!("{} tok", low_view::format::tokens(n.tokens_in));
    let with_time = |right: String| match row.meta.is_empty() {
        true => right,
        false => format!("{} · {right}", row.meta),
    };
    match n.status {
        AgentStatus::Queued => (words::AGENT_QUEUED.to_string(), String::new()),
        AgentStatus::Running | AgentStatus::Waiting => {
            let what = row
                .doing
                .strip_suffix(&format!(" · {tok}"))
                .unwrap_or(&row.doing);
            (lower_first(what), with_time(tok))
        }
        AgentStatus::Done => (String::new(), {
            let mut right = row.doing.clone();
            if !row.meta.is_empty() {
                right += &format!(" · {}", row.meta);
            }
            right
        }),
        AgentStatus::Failed | AgentStatus::Stopped => match row.doing.split_once(" · ") {
            Some((head, why)) => (head.to_string(), why.to_string()),
            None => (row.doing.clone(), String::new()),
        },
    }
}

// ---------------------------------------------------------------------------------------
// Drawing

pub(crate) fn sp(text: impl Into<String>, style: Style, ascii: bool) -> Span<'static> {
    Span::styled(plain(&text.into(), ascii), style)
}

/// One line: `left` spans, then `right` at the right edge of `width`, at least a space
/// between; the left's last span (the quiet middle) and then the others are cut first.
pub(crate) fn spread(
    mut left: Vec<Span<'static>>,
    right: Option<Span<'static>>,
    width: usize,
    keep: usize,
    ascii: bool,
) -> Line<'static> {
    let right_w = right.as_ref().map_or(0, |r| r.content.width());
    let gap = usize::from(right_w > 0);
    let room = width.saturating_sub(right_w + gap);
    // Cut the spans after the first `keep` (the prefix and glyph) to fit `room`.
    let mut used = 0;
    let mut out = Vec::with_capacity(left.len() + 2);
    let mut full = true;
    for (k, span) in left.drain(..).enumerate() {
        let w = span.content.width();
        if !full {
            break;
        }
        if used + w <= room || k < keep {
            used += w;
            out.push(span);
            continue;
        }
        let text = cut(&span.content, room.saturating_sub(used), ascii);
        used += text.width();
        out.push(Span::styled(text, span.style));
        full = false;
    }
    if let Some(r) = right {
        out.push(Span::raw(
            " ".repeat(width.saturating_sub(used + right_w).max(gap)),
        ));
        out.push(r);
    }
    Line::from(out)
}

struct Ctx<'a> {
    state: &'a AppState,
    pal: &'a Palette,
    ascii: bool,
}

/// A tree row's line, `width` columns after the marker column.
fn row_line(c: &Ctx, row: &TreeRow, width: usize, selected: bool, alone: bool) -> Line<'static> {
    let (pal, ascii) = (c.pal, c.ascii);
    let marker = if selected {
        sp("▌", pal.accent(), ascii)
    } else {
        Span::raw(" ")
    };
    let line = pal.border_subtle();
    let title_style = if selected {
        pal.strong().add_modifier(Modifier::BOLD)
    } else {
        pal.text()
    };
    let mut left = vec![marker];
    let (middle, right) = match row.kind {
        RowKind::Turn | RowKind::Section => {
            let arrow = if row.open == Some(true) {
                "▾ "
            } else {
                "▸ "
            };
            left.push(sp(arrow, pal.muted(), ascii));
            left.push(sp(row.title.clone(), title_style, ascii));
            (String::new(), row.meta.clone())
        }
        RowKind::Agent | RowKind::Process => {
            let elbow = match (row.last, ascii) {
                (false, false) => "├─",
                (true, false) => "└─",
                (false, true) => "|-",
                (true, true) => "`-",
            };
            left.push(Span::styled(elbow, line));
            let (g, gs) = glyph(row.glyph.unwrap_or(Glyph::Queued), ascii, pal);
            left.push(Span::styled(g, gs));
            left.push(Span::raw(" "));
            let style = match (
                row.kind,
                row.proc.as_deref().and_then(|id| c.state.process(id)),
            ) {
                // A command with no label is its own title: drawn as code.
                (RowKind::Process, Some(n))
                    if n.label.as_deref().is_none_or(|l| l.trim().is_empty()) =>
                {
                    if selected {
                        pal.code().add_modifier(Modifier::BOLD)
                    } else {
                        pal.code()
                    }
                }
                _ => title_style,
            };
            left.push(sp(row.title.clone(), style, ascii));
            match row.kind {
                RowKind::Process => crate::procs::row_parts(row, c.state),
                _ => agent_parts(row, c.state),
            }
        }
        RowKind::Step | RowKind::Earlier => {
            let mut rails = String::new();
            for on in &row.rails {
                rails += match (on, ascii) {
                    (true, false) => "│  ",
                    (true, true) => "|  ",
                    (false, _) => "   ",
                };
            }
            rails += match (row.last, ascii) {
                (false, false) => "├ ",
                (true, false) => "└ ",
                (false, true) => "|- ",
                (true, true) => "`- ",
            };
            left.push(Span::styled(rails, line));
            if row.kind == RowKind::Earlier {
                // "Show 9 earlier steps" as the terminal says it: "… 9 earlier steps".
                let title = row.title.strip_prefix("Show ").unwrap_or(&row.title);
                left.push(sp(format!("… {title}"), pal.muted(), ascii));
                (String::new(), String::new())
            } else {
                let (g, gs) = glyph(row.glyph.unwrap_or(Glyph::Done), ascii, pal);
                left.push(Span::styled(format!("{g} "), gs));
                left.push(sp(row.title.clone(), title_style, ascii));
                (String::new(), row.doing.clone())
            }
        }
    };
    let keep = left.len() - 1;
    if !middle.is_empty() {
        left.push(sp(format!(" · {middle}"), pal.quiet(), ascii));
    }
    // The tree alone keeps the numbers' first part ("0:42", "2 sub-agents").
    let right = if alone {
        right.split(" · ").next().unwrap_or("").to_string()
    } else {
        right
    };
    let right = (!right.is_empty()).then(|| {
        let st = if row.glyph == Some(Glyph::Waiting) && row.kind == RowKind::Step {
            pal.warning()
        } else {
            pal.muted()
        };
        sp(right, st, ascii)
    });
    // The marker's column is not the row's.
    spread(left, right, width + 1, keep, ascii)
}

/// The detail of the selected row as lines `width` wide: beside the tree or as a page
/// (`compact` false), or in the 8 rows under it (`compact`).
fn detail_lines(
    c: &Ctx,
    row: &TreeRow,
    d: Option<&Detail>,
    width: usize,
    compact: bool,
) -> Vec<Line<'static>> {
    let (pal, ascii) = (c.pal, c.ascii);
    let mut out: Vec<Line<'static>> = Vec::new();
    let head_style = pal.strong().add_modifier(Modifier::BOLD);
    let Some(d) = d else {
        // A turn, or "… earlier steps": its title and what its row says.
        let mut first = vec![Span::raw(" "), sp(row.title.clone(), head_style, ascii)];
        let meta = match row.kind {
            RowKind::Turn | RowKind::Section => row.meta.clone(),
            _ => String::new(),
        };
        if compact && !meta.is_empty() {
            out.push(spread(
                first,
                Some(sp(meta, pal.muted(), ascii)),
                width,
                2,
                ascii,
            ));
        } else {
            out.push(Line::from(std::mem::take(&mut first)));
            if !meta.is_empty() {
                out.push(Line::from(sp(format!("   {meta}"), pal.muted(), ascii)));
            }
        }
        return out;
    };
    let (g, gs) = glyph(d.glyph, ascii, pal);
    let status = d
        .facts
        .first()
        .filter(|(label, _)| label == words::FACT_STATUS)
        .map(|(_, v)| lower_first(v));
    let facts: Vec<&(String, String)> = d
        .facts
        .iter()
        .filter(|(label, _)| label != words::FACT_STATUS)
        // While it is live the output is a few hundred tokens: the frames leave it out.
        .filter(|(label, _)| !(d.facts_head == words::SO_FAR && label == words::FACT_OUTPUT))
        .collect();
    let first = vec![
        Span::raw(" "),
        Span::styled(format!("{g} "), gs),
        sp(d.title.clone(), head_style, ascii),
    ];
    let text = |t: &str, st: Style| sp(t.to_string(), st, ascii);
    // A paragraph under a heading, with `lead` before its first line (and as much space
    // before the others).
    let para = |out: &mut Vec<Line<'static>>, lead: &str, body: &str, st: Style, max: usize| {
        let pad = " ".repeat(lead.width());
        let mut lines = crate::render::wrap(
            vec![text(body.trim(), st)],
            width,
            vec![text(lead, pal.muted())],
            vec![Span::raw(pad)],
        );
        if max > 0 && lines.len() > max {
            lines.truncate(max);
            if let Some(last) = lines.last_mut() {
                last.spans.push(text(" …", pal.muted()));
            }
        }
        out.extend(lines);
    };
    let limits = &low_view::tokens::Tokens::get().limits;
    if compact {
        out.push(spread(
            first,
            status.map(|s| sp(s, pal.muted(), ascii)),
            width,
            2,
            ascii,
        ));
        if let Some((_, needs)) = &d.needs {
            let needs = needs.replacen(" · ", ": ", 1);
            para(&mut out, "   ", &needs, pal.warning(), 0);
        }
        if let Some(task) = &d.task {
            para(
                &mut out,
                &format!("   {}: ", words::TASK),
                task,
                pal.text(),
                limits.agent_task_lines,
            );
        }
        if let Some(f) = &d.failure {
            para(&mut out, "   ", f, pal.error_quiet(), 0);
        }
        if let Some(n) = &d.notice {
            para(&mut out, "   ", n, pal.muted(), 0);
        }
        if let Some(report) = &d.report {
            para(
                &mut out,
                &format!("   {}: ", words::REPORT),
                report,
                pal.text(),
                limits.agent_report_lines,
            );
        }
        if !facts.is_empty() {
            let joined: Vec<String> = facts
                .iter()
                .enumerate()
                .map(|(i, (l, v))| match i {
                    0 => format!("{l} {v}"),
                    _ => format!("{} {v}", lower_first(l)),
                })
                .collect();
            para(&mut out, "   ", &joined.join(" · "), pal.muted(), 0);
        }
        if let Some(log) = &d.log {
            para(&mut out, "   Log ", &short_path(log), pal.muted(), 0);
        }
        return out;
    }
    out.push(Line::from(first));
    if let Some(s) = status {
        para(&mut out, "   ", &s, pal.muted(), 0);
    }
    let heading = |out: &mut Vec<Line<'static>>, h: &str, st: Style| {
        out.push(Line::from(""));
        out.push(Line::from(vec![Span::raw(" "), text(h, st)]));
    };
    if let Some((_, needs)) = &d.needs {
        let (h, what) = needs.split_once(" · ").unwrap_or((needs.as_str(), ""));
        heading(&mut out, h, pal.warning().add_modifier(Modifier::BOLD));
        if !what.is_empty() {
            para(&mut out, "   ", what, pal.text(), 0);
        }
    }
    let bold = pal.text().add_modifier(Modifier::BOLD);
    if let Some(task) = &d.task {
        heading(&mut out, words::TASK, bold);
        para(&mut out, "   ", task, pal.text(), limits.agent_task_lines);
    }
    if let Some(report) = &d.report {
        heading(&mut out, words::REPORT, bold);
        para(
            &mut out,
            "   ",
            report,
            pal.text(),
            limits.agent_report_lines,
        );
    }
    if let Some(f) = &d.failure {
        out.push(Line::from(""));
        para(&mut out, " ", f, pal.error_quiet(), 0);
    }
    if let Some(n) = &d.notice {
        out.push(Line::from(""));
        para(&mut out, " ", n, pal.muted(), 0);
    }
    if !facts.is_empty() {
        if d.facts_head.is_empty() {
            out.push(Line::from(""));
        } else {
            heading(&mut out, &d.facts_head, bold);
        }
        for (label, value) in facts {
            let lead = format!("   {label}");
            if lead.width() + 1 + value.width() <= width {
                out.push(spread(
                    vec![text(&lead, pal.muted())],
                    Some(text(value, pal.text())),
                    width,
                    1,
                    ascii,
                ));
            } else {
                out.push(Line::from(text(&lead, pal.muted())));
                para(&mut out, "     ", value, pal.text(), 0);
            }
        }
    }
    if let Some(log) = &d.log {
        heading(&mut out, "Log", bold);
        for l in path_lines(&short_path(log), width.saturating_sub(3).max(8)) {
            out.push(Line::from(vec![Span::raw("   "), text(&l, pal.muted())]));
        }
    }
    out
}

/// The last line's key hints for the selected row: `s` only for a live sub-agent.
fn hints(
    row: Option<&TreeRow>,
    d: Option<&Detail>,
    (pd, state): (Option<&low_view::procs::ProcDetail>, &AppState),
    layout: Layout,
    page: bool,
    more: bool,
) -> Vec<(&'static str, &'static str)> {
    // (long, short) forms.
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    let alone = layout == Layout::Alone;
    let procs = row.is_some_and(|r| matches!(r.kind, RowKind::Process | RowKind::Section));
    let call = row.is_some_and(|r| r.call.is_some());
    if page {
        out.push(("PgUp PgDn scroll", "PgUp PgDn"));
        if call {
            out.push(("Enter transcript", "Enter transcript"));
        }
    } else if row.is_some() {
        out.push(("↑↓ move", "↑↓ move"));
        let opens = row.is_some_and(|r| r.open.is_some() || r.kind == RowKind::Earlier);
        if alone && (d.is_some() || pd.is_some()) {
            out.push(("Enter details", "Enter details"));
        } else if opens {
            out.push(("→← open, close", "→← open, close"));
        }
        // The tree alone reaches it by Enter's details; `t` works there too.
        if call && !alone {
            out.push(("t transcript", "t transcript"));
        }
    }
    if procs {
        let stop_all = low_view::procs::running(&state.processes) >= 2;
        out.extend(crate::procs::hints(pd, stop_all, alone));
    }
    if d.is_some_and(|d| d.can_stop) {
        out.push(("s stop this sub-agent", "s stop"));
    }
    if call {
        out.push(("c show in chat", "c chat"));
    }
    if d.is_some_and(|d| d.log.is_some()) && !alone {
        out.push(("l copy the log's path", "l log path"));
    }
    if more && !page && !alone {
        let report = d.is_some_and(|d| d.report.is_some());
        out.push(if report {
            ("PgDn the report", "PgDn the report")
        } else {
            ("PgDn more", "PgDn more")
        });
    }
    out.push(("Esc back", "Esc back"));
    out
}

/// The hints as one line `width` wide: the long forms, then `s`'s short one, then all the
/// short ones (at once in the tree alone); cut at the end when they still do not fit.
pub(crate) fn hints_line(
    list: &[(&'static str, &'static str)],
    width: usize,
    alone: bool,
    pal: &Palette,
    ascii: bool,
) -> Line<'static> {
    let join = |short: &dyn Fn(&str) -> bool| {
        let parts: Vec<&str> = list
            .iter()
            .map(|(l, s)| if short(l) { *s } else { *l })
            .collect();
        format!(" {}", parts.join("  "))
    };
    let mut text = if alone {
        join(&|_| true)
    } else {
        join(&|_| false)
    };
    if text.width() > width {
        text = join(&|l| l.starts_with("s ") || alone);
    }
    if text.width() > width {
        text = join(&|_| true);
    }
    let text = plain(&text, ascii);
    Line::from(Span::styled(cut(&text, width, ascii), pal.muted()))
}

/// The rule across the screen, with the join of the line between the tree and the detail.
fn rule(
    width: u16,
    join: Option<(u16, &'static str)>,
    pal: &Palette,
    ascii: bool,
) -> Line<'static> {
    let mut text: Vec<char> = "─".repeat(width as usize).chars().collect();
    if let Some((x, j)) = join
        && let Some(c) = text.get_mut(x as usize)
    {
        *c = j.chars().next().unwrap_or('─');
    }
    let text: String = text.into_iter().collect();
    Line::from(Span::styled(plain(&text, ascii), pal.border()))
}

/// The tree's rows from `top` that fit `h` lines, with "↑ 6 above" and "↓ 8 more" when it
/// scrolls: (top, rows shown, above, below).
fn window(n: usize, h: usize, sel: usize, top: usize) -> (usize, usize, bool, bool) {
    if n <= h {
        return (0, n, false, false);
    }
    let mut top = top.min(sel).min(n - 1);
    loop {
        let above = top > 0;
        let room = h.saturating_sub(usize::from(above));
        let below = top + room < n;
        let room = room.saturating_sub(usize::from(below)).max(1);
        if sel >= top + room && top + 1 < n {
            top += 1;
            continue;
        }
        return (top, room, above, below);
    }
}

/// The screen, in `area`, for the session in `state` at `now_ms`.
pub fn draw(
    f: &mut Frame,
    area: Rect,
    screen: &mut Agents,
    state: &AppState,
    pal: &Palette,
    ascii: bool,
    now_ms: u64,
) {
    f.render_widget(Block::new().style(pal.base()), area);
    let c = Ctx { state, pal, ascii };
    let (w, h) = (area.width, area.height);
    let Some(layout) = Layout::of(w, h) else {
        too_small(f, area, pal, ascii);
        screen.drawn = Drawn::default();
        return;
    };
    screen.layout = layout;
    if layout != Layout::Alone {
        screen.page = false;
    }
    // A background command's clock turns once a second while one runs on the screen.
    let section_open = screen.open.is_open(low_view::procs::SECTION_KEY, true);
    screen.next_due = match &screen.output {
        Some(out) => state
            .process(&out.id)
            .filter(|n| n.running())
            .and_then(|n| low_view::procs::next_tick_ms(std::slice::from_ref(n), now_ms)),
        None if section_open => low_view::procs::next_tick_ms(&state.processes, now_ms),
        None => None,
    }
    .map(|ms| now_ms + ms);
    // A background command's output, as a page over the screen.
    if let Some(out) = screen.output.as_mut() {
        crate::procs::draw_output(
            f,
            area,
            out,
            state,
            screen.said.as_deref(),
            pal,
            ascii,
            now_ms,
        );
        screen.drawn = Drawn::default();
        return;
    }
    let at_y = |y: u16| Rect {
        x: area.x,
        y: area.y + y,
        width: w,
        height: 1,
    };
    let line_at = |f: &mut Frame, y: u16, line: Line<'static>| {
        f.render_widget(Paragraph::new(line), at_y(y));
    };
    // The head: "Agents · the session's title", the summary at the right.
    let title = state.session.title.clone().unwrap_or_default();
    let sum = summary(state, ascii);
    let head = |with_title: bool| {
        let mut spans = vec![
            Span::raw(" "),
            Span::styled(words::AGENTS, pal.accent().add_modifier(Modifier::BOLD)),
        ];
        if with_title && !title.is_empty() {
            spans.push(sp(format!(" · {title}"), pal.text(), ascii));
        }
        spans
    };
    let width = w as usize;
    let room = |spans: &[Span]| spans.iter().map(|s| s.content.width()).sum::<usize>();
    let with_title = room(&head(true)) + 2 + sum.width() <= width;
    let right = (!sum.is_empty()).then(|| sp(sum.clone(), pal.muted(), ascii));
    line_at(f, 0, spread(head(with_title), right, width, 2, ascii));

    let rows = screen.rows(state, now_ms);
    if rows.is_empty() {
        // Nothing to show (4.9): the two lines, none yet or why the model is not offered
        // sub-agents, and the way back.
        let (title, line) = view::empty_words(state.agents_off);
        let mut lines = vec![
            Line::from(""),
            Line::from(vec![
                Span::raw("   "),
                Span::styled(title, pal.strong().add_modifier(Modifier::BOLD)),
            ]),
        ];
        lines.extend(crate::render::wrap(
            vec![sp(line, pal.muted(), ascii)],
            width,
            vec![Span::raw("   ")],
            vec![Span::raw("   ")],
        ));
        f.render_widget(
            Paragraph::new(lines),
            Rect {
                y: area.y + 1,
                height: h - 2,
                ..area
            },
        );
        let said = screen.said.clone().unwrap_or_else(|| "Esc back".into());
        line_at(
            f,
            h - 1,
            Line::from(Span::styled(
                cut(&plain(&format!(" {said}"), ascii), width, ascii),
                pal.muted(),
            )),
        );
        screen.drawn = Drawn::default();
        return;
    }
    let sel = screen.select(&rows).unwrap_or(0);
    let row = &rows[sel];
    let detail = view::detail(state, &row.key, now_ms);
    let proc_detail = row
        .proc
        .as_deref()
        .and_then(|id| low_view::procs::detail(state, id, now_ms));

    // The parts: the tree, the detail, the rules between them.
    let split = w.saturating_sub(DETAIL_W + 1);
    let (tree, detail_area) = match layout {
        Layout::Side => (
            Rect::new(area.x, area.y + 2, split, h - 4),
            Rect::new(area.x + split + 1, area.y + 2, DETAIL_W, h - 4),
        ),
        Layout::Stacked => {
            let tree_h = h - 5 - DETAIL_ROWS;
            (
                Rect::new(area.x, area.y + 2, w, tree_h),
                Rect::new(area.x, area.y + 3 + tree_h, w, DETAIL_ROWS),
            )
        }
        Layout::Alone => (
            Rect::new(area.x, area.y + 2, w, h - 4),
            Rect::new(area.x, area.y + 2, w, h - 4),
        ),
    };
    let join = |j| (layout == Layout::Side).then_some((split, j));
    line_at(f, 1, rule(w, join("┬"), pal, ascii));
    line_at(f, h - 2, rule(w, join("┴"), pal, ascii));
    if layout == Layout::Stacked {
        line_at(f, 2 + tree.height, rule(w, None, pal, ascii));
    }
    if layout == Layout::Side {
        let bar = plain("│", ascii);
        for y in tree.y..tree.bottom() {
            f.render_widget(
                Paragraph::new(Span::styled(bar.clone(), pal.border())),
                Rect::new(area.x + split, y, 1, 1),
            );
        }
    }

    // The detail: beside, under, or as the page.
    let page = layout == Layout::Alone && screen.page;
    let mut more = false;
    if layout != Layout::Alone || page {
        let (dw, compact) = match layout {
            // A column of space at its right, as the tree has before the line.
            Layout::Side => (DETAIL_W as usize - 1, false),
            Layout::Stacked => (width, true),
            Layout::Alone => (width, false),
        };
        let lines = match &proc_detail {
            Some(d) => crate::procs::detail_lines(d, dw, compact, pal, ascii),
            None => detail_lines(&c, row, detail.as_ref(), dw, compact),
        };
        let rows_h = detail_area.height as usize;
        screen.detail_lines = lines.len();
        screen.detail_rows = rows_h;
        screen.detail_top = screen.detail_top.min(lines.len().saturating_sub(rows_h));
        more = screen.detail_top + rows_h < lines.len();
        let shown: Vec<Line<'static>> = lines
            .into_iter()
            .skip(screen.detail_top)
            .take(rows_h)
            .collect();
        f.render_widget(Paragraph::new(shown), detail_area);
    }

    // The tree.
    let mut drawn_rows = Vec::new();
    if !page {
        let content = match layout {
            Layout::Side => split as usize - 2,
            _ => width - 1,
        };
        let (top, count, above, below) = window(rows.len(), tree.height as usize, sel, screen.top);
        screen.top = top;
        let mut y = tree.y;
        if above {
            let n = top;
            f.render_widget(
                Paragraph::new(sp(format!("   ↑ {n} above"), pal.muted(), ascii)),
                Rect::new(tree.x, y, tree.width, 1),
            );
            y += 1;
        }
        for (i, r) in rows.iter().enumerate().skip(top).take(count) {
            let line = row_line(&c, r, content, i == sel, layout == Layout::Alone);
            f.render_widget(Paragraph::new(line), Rect::new(tree.x, y, tree.width, 1));
            drawn_rows.push((y, i));
            y += 1;
        }
        if below {
            let n = rows.len() - top - count;
            f.render_widget(
                Paragraph::new(sp(format!("   ↓ {n} more"), pal.muted(), ascii)),
                Rect::new(tree.x, y, tree.width, 1),
            );
        }
    }
    screen.drawn = Drawn {
        tree: if page { Rect::default() } else { tree },
        detail: if layout == Layout::Alone && !page {
            Rect::default()
        } else {
            detail_area
        },
        rows: drawn_rows,
    };

    // The last line: what a key just did, else the keys of where the cursor is.
    let last = match &screen.said {
        Some(said) => Line::from(Span::styled(
            cut(&plain(&format!(" {said}"), ascii), width, ascii),
            pal.text(),
        )),
        None => hints_line(
            &hints(
                Some(row),
                detail.as_ref(),
                (proc_detail.as_ref(), state),
                layout,
                page,
                more,
            ),
            width,
            layout == Layout::Alone,
            pal,
            ascii,
        ),
    };
    line_at(f, h - 1, last);
}

/// Below 40 × 10: the one sentence, over as many lines as it needs.
fn too_small(f: &mut Frame, area: Rect, pal: &Palette, ascii: bool) {
    let lines = crate::render::wrap(
        vec![sp(words::TUI_AGENTS_SMALL, pal.text(), ascii)],
        (area.width as usize).saturating_sub(1),
        vec![Span::raw(" ")],
        vec![Span::raw(" ")],
    );
    f.render_widget(Paragraph::new(lines), area);
}

/// The page's head: "Agents › {task}", where it is among its turn's sub-agents ("2 of 3"),
/// and at the right its chip with the sheet's facts ("● live · 0:42 · 12 of 25 steps ·
/// 18.2K of 300K tok"), fewer of them as the width shrinks; the task is cut first.
fn page_head(
    c: &Ctx,
    node: Option<&low_types::AgentNode>,
    call: &str,
    pos: Option<(usize, usize)>,
    width: usize,
    now_ms: u64,
) -> Line<'static> {
    use view::Fact;
    let (pal, ascii) = (c.pal, c.ascii);
    let head = node.map(|n| view::sheet(n, Some(&c.state.model), now_ms));
    let title = head.as_ref().map_or(call.to_string(), |h| h.title.clone());
    let prefix = vec![
        Span::raw(" "),
        Span::styled(words::AGENTS, pal.accent().add_modifier(Modifier::BOLD)),
        sp(" › ", pal.muted(), ascii),
    ];
    let pos = pos.filter(|(_, n)| *n > 1).map(|(i, n)| {
        let at = words::fill(
            words::N_OF_M,
            &[("n", &(i + 1).to_string()), ("m", &n.to_string())],
        );
        sp(format!("   {at}"), pal.muted(), ascii)
    });
    // The right: the chip, then the facts that fit (all; the time, steps and reason; the
    // time and reason; none), or nothing at all.
    let rights: Vec<Vec<Span<'static>>> = match &head {
        None => vec![Vec::new()],
        Some(h) => {
            let (g, gs) = glyph(h.glyph, ascii, pal);
            let chip_style = match h.chip {
                SheetChip::Live => pal.accent(),
                SheetChip::NeedsApproval => pal.warning(),
                _ => pal.muted(),
            };
            let chip = vec![
                Span::styled(g, gs),
                Span::raw(" "),
                sp(lower_first(h.chip.label()), chip_style, ascii),
            ];
            let facts = |keep: &dyn Fn(Fact) -> bool| -> Vec<Span<'static>> {
                let parts: Vec<&str> = h
                    .facts
                    .iter()
                    .filter(|(f, _)| keep(*f))
                    .map(|(_, t)| t.as_str())
                    .collect();
                let mut out = chip.clone();
                if !parts.is_empty() {
                    out.push(sp(format!(" · {}", parts.join(" · ")), pal.muted(), ascii));
                }
                out
            };
            vec![
                facts(&|f| !matches!(f, Fact::Turn | Fact::Model)),
                facts(&|f| matches!(f, Fact::Time | Fact::Steps | Fact::Reason)),
                facts(&|f| matches!(f, Fact::Time | Fact::Reason)),
                chip.clone(),
                Vec::new(),
            ]
        }
    };
    let w = |spans: &[Span]| spans.iter().map(|s| s.content.width()).sum::<usize>();
    let prefix_w = w(&prefix);
    let pos_w = pos.as_ref().map_or(0, |p| p.content.width());
    let title_w = plain(&title, ascii).width();
    let fixed = |right: &[Span]| prefix_w + pos_w + w(right) + if right.is_empty() { 0 } else { 2 };
    let right = rights
        .iter()
        .find(|r| fixed(r) + title_w.min(16) <= width)
        .cloned()
        .unwrap_or_default();
    let room = width.saturating_sub(fixed(&right));
    let mut spans = prefix;
    spans.push(Span::styled(
        cut(&plain(&title, ascii), room, ascii),
        pal.strong().add_modifier(Modifier::BOLD),
    ));
    spans.extend(pos);
    if !right.is_empty() {
        let used = w(&spans);
        spans.push(Span::raw(
            " ".repeat(width.saturating_sub(used + w(&right)).max(2)),
        ));
        spans.extend(right);
    }
    Line::from(spans)
}

/// The page's keys for where it is: scrolling a transcript (`None`: there is none), the
/// latest while held, the turn's other sub-agents, `s` while live, `c`, `l` while it has a
/// log, the way back.
fn page_hints(
    following: Option<bool>,
    others: bool,
    live: bool,
    log: bool,
) -> Vec<(&'static str, &'static str)> {
    let mut out = Vec::new();
    if let Some(following) = following {
        out.push(("↑↓ PgUp PgDn scroll", "↑↓ scroll"));
        if !following {
            out.push(("End latest", "End latest"));
        }
    }
    if others {
        out.push(("[ ] other sub-agents", "[ ] others"));
    }
    if live {
        out.push(("s stop this sub-agent", "s stop"));
    }
    out.push(("c show in chat", "c chat"));
    if log {
        out.push(("l copy the log's path", "l log path"));
    }
    out.push(("Esc back", "Esc back"));
    out
}

/// The sub-agent's page in `area`: its head, its transcript (or the sheet's words for it),
/// and the last line: what a key just did (`said`), else the keys.
#[allow(clippy::too_many_arguments)]
pub fn draw_page(
    f: &mut Frame,
    area: Rect,
    page: &mut Page,
    state: &AppState,
    said: Option<&str>,
    pal: &Palette,
    ascii: bool,
    now_ms: u64,
) {
    f.render_widget(Block::new().style(pal.base()), area);
    let (w, h) = (area.width, area.height);
    if Layout::of(w, h).is_none() {
        too_small(f, area, pal, ascii);
        return;
    }
    let c = Ctx { state, pal, ascii };
    let width = w as usize;
    let line_at = |f: &mut Frame, y: u16, line: Line<'static>| {
        f.render_widget(Paragraph::new(line), Rect::new(area.x, area.y + y, w, 1));
    };
    let node = state.agents.get(&page.call).map(|e| &e.node);
    let (at, calls) = turn_calls(state, &page.call);
    let pos = at.map(|i| (i, calls.len()));
    line_at(f, 0, page_head(&c, node, &page.call, pos, width, now_ms));
    line_at(f, 1, rule(w, None, pal, ascii));
    line_at(f, h - 2, rule(w, None, pal, ascii));
    // The body, a column in from the edge as the head's words are.
    let body = Rect::new(area.x + 1, area.y + 2, w - 1, h - 4);
    let notice = match &page.shown {
        Shown::Transcript(_) => None,
        Shown::Opening => Some((None, words::SHEET_LOADING.to_string(), String::new())),
        Shown::NotStarted => Some(match node.and_then(|n| view::sheet_notice(n, false)) {
            Some(n) => (n.glyph, n.title, n.line),
            // Not started and not queued: its answer is on the way.
            None => (None, words::SHEET_LOADING.to_string(), String::new()),
        }),
        Shown::Missing => Some(match node.and_then(|n| view::sheet_notice(n, true)) {
            Some(n) => (n.glyph, n.title, n.line),
            None => (None, words::SHEET_LOG_GONE.to_string(), String::new()),
        }),
    };
    match notice {
        Some((g, title, line)) => {
            let loading = matches!(page.shown, Shown::Opening) || title == words::SHEET_LOADING;
            let title_style = if loading {
                pal.muted()
            } else {
                pal.strong().add_modifier(Modifier::BOLD)
            };
            let mut lead = vec![Span::raw("  ")];
            if let Some(g) = g {
                let (g, gs) = glyph(g, ascii, pal);
                lead.push(Span::styled(format!("{g} "), gs));
            }
            let mut lines = vec![Line::from("")];
            lines.extend(crate::render::wrap(
                vec![sp(title, title_style, ascii)],
                width.saturating_sub(2),
                lead.clone(),
                vec![Span::raw(
                    " ".repeat(lead.iter().map(|s| s.content.width()).sum()),
                )],
            ));
            if !line.is_empty() {
                lines.extend(crate::render::wrap(
                    vec![sp(line, pal.muted(), ascii)],
                    width.saturating_sub(2),
                    vec![Span::raw("  ")],
                    vec![Span::raw("  ")],
                ));
            }
            f.render_widget(Paragraph::new(lines), body);
        }
        None => {
            page.width = body.width.saturating_sub(1);
            page.height = body.height;
            page.sync(pal, now_ms, ascii);
            let rows = body.height as usize;
            let total = page.cache.total();
            let top = crate::app::window_top(&mut page.view, &page.cache, rows);
            let mut lines = page.cache.lines(top, rows);
            let shown = lines.len();
            if ascii {
                for l in &mut lines {
                    for s in &mut l.spans {
                        s.content = plain(&s.content, true).into();
                    }
                }
            }
            f.render_widget(Paragraph::new(lines), body);
            if !page.view.follow {
                // Its own "lines below": End follows the end again.
                let label = plain(&crate::render::below_label(total - top - shown), ascii);
                let lw = (label.width() as u16).min(body.width);
                let r = Rect {
                    x: body.x + body.width.saturating_sub(lw + 1),
                    y: body.y + body.height.saturating_sub(1),
                    width: lw,
                    height: body.height.min(1),
                };
                f.render_widget(
                    Paragraph::new(Span::styled(
                        label,
                        pal.accent().add_modifier(Modifier::REVERSED),
                    )),
                    r,
                );
            }
        }
    }
    let following = page.state().map(|_| page.view.follow);
    let live = node.is_some_and(|n| n.status.is_live());
    let last = match said {
        Some(said) => Line::from(Span::styled(
            cut(&plain(&format!(" {said}"), ascii), width, ascii),
            pal.text(),
        )),
        None => hints_line(
            &page_hints(following, calls.len() > 1, live, page.log(node).is_some()),
            width,
            false,
            pal,
            ascii,
        ),
    };
    line_at(f, h - 1, last);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_by_size() {
        assert_eq!(Layout::of(39, 24), None);
        assert_eq!(Layout::of(80, 9), None);
        assert_eq!(Layout::of(40, 10), Some(Layout::Alone));
        assert_eq!(Layout::of(56, 16), Some(Layout::Alone));
        assert_eq!(Layout::of(120, 15), Some(Layout::Alone));
        assert_eq!(Layout::of(60, 16), Some(Layout::Stacked));
        assert_eq!(Layout::of(99, 24), Some(Layout::Stacked));
        assert_eq!(Layout::of(100, 24), Some(Layout::Side));
    }

    #[test]
    fn words_in_ascii_and_cut() {
        assert_eq!(
            plain("2 working · 1 waiting", true),
            "2 working - 1 waiting"
        );
        assert_eq!(plain("↑↓ move  →← open", true), "^v move  >< open");
        assert_eq!(
            cut("Check the lexer tests · failed", 24, false),
            "Check the lexer tests ·…"
        );
        assert_eq!(
            cut("Check the lexer tests - failed", 24, true),
            "Check the lexer tests..."
        );
        assert_eq!(cut("short", 24, true), "short");
        assert_eq!(lower_first("Thinking"), "thinking");
    }

    #[test]
    fn a_long_log_path_keeps_its_ends() {
        assert_eq!(
            short_path("/x/.local/state/low/sessions/a/b/agents/20261202-1412-k3f9aq.jsonl"),
            "/x/.local/state/…/agents/20261202-1412-k3f9aq.jsonl"
        );
        assert_eq!(short_path("/tmp/a.jsonl"), "/tmp/a.jsonl");
        let lines = path_lines("~/.local/state/low/…/agents/20261202-1412-k3f9aq.jsonl", 36);
        assert_eq!(
            lines,
            vec!["~/.local/state/low/…/agents/", "20261202-1412-k3f9aq.jsonl"]
        );
    }

    #[test]
    fn the_window_keeps_the_selection_in_sight_and_says_what_is_hidden() {
        assert_eq!(window(5, 10, 4, 0), (0, 5, false, false));
        // 30 rows in 10 lines, the 20th selected: rows above and below are counted.
        let (top, count, above, below) = window(30, 10, 20, 0);
        assert!(above && below);
        assert!(top <= 20 && 20 < top + count, "{top} {count}");
        assert_eq!(count, 8);
        // At the end, only "above".
        let (top, count, above, below) = window(30, 10, 29, 0);
        assert!(above && !below);
        assert_eq!(top + count, 30);
    }
}
