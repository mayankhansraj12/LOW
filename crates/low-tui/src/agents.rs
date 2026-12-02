//! The Agents screen (the plan for parallel sub-agents, 4.8): the session's sub-agents as a
//! tree, full screen, opened with Ctrl+G or `/agents` and closed with Esc or `q`. The rows
//! and the detail are `low_view::agents`' (the apps draw the same); this file lays them out
//! in the terminal's three layouts, draws their lines and glyphs (and the ASCII forms), and
//! reads the keys. The approval box is drawn over it and takes its keys first.

use crate::style::Palette;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use low_types::{AgentCounts, AgentStatus};
use low_view::agents::{self as view, Detail, Glyph, Open, RowKind, TreeRow};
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
}

impl Agents {
    /// The tree's rows now.
    pub fn rows(&self, state: &AppState, now_ms: u64) -> Vec<TreeRow> {
        view::tree(&state.agents, &self.open, now_ms)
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
        let rows = self.rows(state, now_ms);
        let at = self.select(&rows);
        let row = at.map(|i| &rows[i]);
        let detail = row.and_then(|r| view::detail(state, &r.key, now_ms));
        let page = (self.detail_rows.max(2) - 1) as isize;
        if self.page {
            match key.code {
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
                if self.layout == Layout::Alone && detail.is_some() {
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
            KeyCode::Char('c') => match row.and_then(|r| r.call.clone()) {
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
        if self.page || !self.drawn.tree.contains(Position::new(column, row)) {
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
            '│' => out.push('|'),
            '┬' | '┴' => out.push('+'),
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
fn path_lines(path: &str, width: usize) -> Vec<String> {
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

fn sp(text: impl Into<String>, style: Style, ascii: bool) -> Span<'static> {
    Span::styled(plain(&text.into(), ascii), style)
}

/// One line: `left` spans, then `right` at the right edge of `width`, at least a space
/// between; the left's last span (the quiet middle) and then the others are cut first.
fn spread(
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
        RowKind::Turn => {
            let arrow = if row.open == Some(true) {
                "▾ "
            } else {
                "▸ "
            };
            left.push(sp(arrow, pal.muted(), ascii));
            left.push(sp(row.title.clone(), title_style, ascii));
            (String::new(), row.meta.clone())
        }
        RowKind::Agent => {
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
            left.push(sp(row.title.clone(), title_style, ascii));
            agent_parts(row, c.state)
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
            RowKind::Turn => row.meta.clone(),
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
    layout: Layout,
    page: bool,
    more: bool,
) -> Vec<(&'static str, &'static str)> {
    // (long, short) forms.
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    let alone = layout == Layout::Alone;
    if page {
        out.push(("PgUp PgDn scroll", "PgUp PgDn scroll"));
    } else if row.is_some() {
        out.push(("↑↓ move", "↑↓ move"));
        let opens = row.is_some_and(|r| r.open.is_some() || r.kind == RowKind::Earlier);
        if alone && d.is_some() {
            out.push(("Enter details", "Enter details"));
        } else if opens {
            out.push(("→← open, close", "→← open, close"));
        }
    }
    if d.is_some_and(|d| d.can_stop) {
        out.push(("s stop this sub-agent", "s stop"));
    }
    if row.is_some_and(|r| r.call.is_some()) {
        out.push(("c show in chat", "c chat"));
    }
    if d.is_some_and(|d| d.log.is_some()) && !alone {
        out.push(("l copy the log's path", "l copy the log's path"));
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

/// The hints as one line `width` wide: the long forms, then `s`'s short one, and in the
/// tree alone the short ones; cut at the end when they still do not fit.
fn hints_line(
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
        // Too small: the one sentence, over as many lines as it needs.
        let lines = crate::render::wrap(
            vec![sp(words::TUI_AGENTS_SMALL, pal.text(), ascii)],
            (w as usize).saturating_sub(1),
            vec![Span::raw(" ")],
            vec![Span::raw(" ")],
        );
        f.render_widget(Paragraph::new(lines), area);
        screen.drawn = Drawn::default();
        return;
    };
    screen.layout = layout;
    if layout != Layout::Alone {
        screen.page = false;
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
        let lines = detail_lines(&c, row, detail.as_ref(), dw, compact);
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
            &hints(Some(row), detail.as_ref(), layout, page, more),
            width,
            layout == Layout::Alone,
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
