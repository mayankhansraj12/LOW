//! The frame around the pages: the header, the sections, the rules, the foot, the status
//! line and the key hints (plan-tui-settings 2.3), at three parts, two, and one column,
//! and the two lines that ask for a larger terminal.

use super::layout::{self, Parts};
use super::{Chrome, Focus, Popup, Screen, editors, inspect, list, popup};
use crate::mark::{self, Light};
use crate::style::Palette;
use crate::{KeyCode, KeyEvent, KeyModifiers};
use low_view::app::settings::{Scope, Section};
use low_view::app::terminal::{self, Editor, Item, Kind, Page};
use low_view::words;
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph};
use unicode_width::UnicodeWidthStr;

/// What the last draw put where, for the mouse.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Hits {
    pub rows: Vec<(Rect, String)>,
    pub nav: Vec<(Rect, usize)>,
    /// The rows part's height, for PgUp and PgDn.
    pub rows_height: u16,
    /// The parts, for the wheel: in one column they are the same.
    pub nav_part: Rect,
    pub rows_part: Rect,
    /// The search line.
    pub search: Option<Rect>,
    /// The scope chip in the header.
    pub scope: Option<Rect>,
    /// The downloads chip in the header.
    pub transfers: Option<Rect>,
    /// Each key hint and the key it presses.
    pub hints: Vec<(Rect, KeyEvent)>,
    /// The popup's box, its first choice's row, the choices skipped above it, and the rows
    /// of text it shows.
    pub popup: Option<Rect>,
    pub popup_first: Option<u16>,
    pub popup_skip: usize,
    pub popup_rows: u16,
}

impl Hits {
    pub fn row_at(&self, x: u16, y: u16) -> Option<String> {
        let at = Position::new(x, y);
        self.rows
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, id)| id.clone())
    }

    pub fn nav_at(&self, x: u16, y: u16) -> Option<usize> {
        let at = Position::new(x, y);
        self.nav
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, i)| *i)
    }

    pub fn hint_at(&self, x: u16, y: u16) -> Option<KeyEvent> {
        let at = Position::new(x, y);
        self.hints
            .iter()
            .find(|(r, _)| r.contains(at))
            .map(|(_, k)| *k)
    }
}

/// A glyph, or its ASCII form.
pub(crate) fn g(ascii: bool, uni: &'static str, asc: &'static str) -> &'static str {
    if ascii { asc } else { uni }
}

/// `text` with the screen's glyphs in their ASCII forms (plan 2.12): `●` `*`, `○` `o`,
/// `✓ ✗ ◆ ◌` `ok x ! ~`, `▾` `v`, `›` `>`, `…` `...`, rules `-` and `|`, bars `#` and `.`.
pub(crate) fn ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '●' | '•' | '■' => out.push('*'),
            '○' => out.push('o'),
            '✓' => out.push_str("ok"),
            '✗' => out.push('x'),
            '◆' => out.push('!'),
            '◌' => out.push('~'),
            '–' | '—' | '─' | '−' => out.push('-'),
            '·' => out.push('.'),
            '▾' => out.push('v'),
            '›' | '▸' | '→' | '▌' => out.push('>'),
            '‹' | '←' => out.push('<'),
            '…' => out.push_str("..."),
            '│' | '▏' | '▕' => out.push('|'),
            '↑' => out.push('^'),
            '↓' => out.push('v'),
            '█' | '▓' | '▒' => out.push('#'),
            '░' => out.push('.'),
            '▁' | '▂' | '▃' | '▄' | '▅' | '▆' | '▇' => out.push('#'),
            '×' => out.push('x'),
            '“' | '”' => out.push('"'),
            '’' => out.push('\''),
            c if (c as u32) >= 0x2800 && (c as u32) <= 0x28ff => out.push('='),
            c => out.push(c),
        }
    }
    out
}

fn sp(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

/// `text` cut to `width` cells, with `…` when it was longer; in ASCII form when `ascii`.
pub(crate) fn cut(text: &str, width: usize, ascii: bool) -> String {
    let owned;
    let text = if ascii {
        owned = self::ascii(text);
        owned.as_str()
    } else {
        text
    };
    if text.width() <= width {
        return text.to_string();
    }
    let ell = g(ascii, "…", "...");
    let mut out = String::new();
    for c in text.chars() {
        let next = format!("{out}{c}");
        if next.width() + ell.width() > width {
            break;
        }
        out = next;
    }
    out + ell
}

/// `text` wrapped at word ends to `width` cells.
pub(crate) fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.width() + 1 + word.width() > width {
            out.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}

/// What a section holds, for the foot of the one-column list of sections.
fn about(page: Page) -> &'static str {
    match page {
        Page::Section(s) => match s {
            Section::General => "this terminal, tools, attached files, updates",
            Section::Appearance => "the theme, reasoning, motion",
            Section::Providers => "keys, sign-ins, the default model",
            Section::LocalModels => "llama-server, ports, memory, the models folder",
            Section::Permissions => "the mode, the sandbox, rules, folders",
            Section::Mcp => "servers, their tools and keys, limits",
            Section::Keybindings => "every shortcut, changed or captured",
            Section::Context => "compaction, memory files, the prompt cache",
            Section::Projects => "trust, pins, names, folders",
            Section::Advanced => "files, the engine, sub-agents, diagnostics",
            Section::About => "the version, the licence, the links",
        },
        Page::Hooks => "commands before and after tool calls",
        Page::Skills => "what the model may load, on or off",
        Page::DesktopApp => "what applies in the LOW app",
        Page::Models(_) => "local models: the library, the catalog, downloads",
        Page::Usage => "what requests cost, by day, model and session",
    }
}

/// Whether the sections are on screen as a page of their own (one column).
fn sections_page(s: &Screen, parts: Parts) -> bool {
    parts == Parts::One && s.focus == Focus::Nav
}

pub(crate) fn draw(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    s.cursor = None;
    s.hit = Hits::default();
    f.render_widget(Block::new().style(pal.base()), area);
    if layout::too_small(area) {
        too_small(s, f, area, pal, chrome);
        return;
    }
    let page = s.term.page;
    let fr = layout::frame(area, page.is_screen());
    s.hit.rows_height = fr.rows.height;
    s.hit.rows_part = fr.rows;
    s.hit.nav_part = if fr.nav.width > 0 { fr.nav } else { fr.rows };
    header(s, f, fr.header, fr.parts, pal, chrome);
    rules(f, &fr, pal, chrome);
    if fr.nav.width > 0 {
        nav(s, f, fr.nav, false, pal, chrome);
    }
    let items = s.items();
    s.settle(&items);
    let one_nav = sections_page(s, fr.parts);
    if one_nav {
        nav(s, f, fr.rows, true, pal, chrome);
    } else {
        match page {
            Page::Models(_) if s.focus != Focus::Search => {
                super::models::draw(s, f, fr.rows, pal, chrome)
            }
            Page::Usage if s.focus != Focus::Search => {
                super::usage::draw(s, f, fr.rows, pal, chrome)
            }
            _ => list::draw(s, &items, f, fr.rows, pal, chrome),
        }
    }
    let item = if one_nav { None } else { s.current(&items) };
    let detail = item.as_ref().map(|i| s.detail(i));
    if fr.inspector.width > 0
        && let Some(d) = &detail
    {
        let typing = typing(s);
        inspect::draw(d, typing, f, fr.inspector, pal, chrome);
    }
    foot(s, f, &fr, item.as_ref(), detail.as_ref(), pal, chrome);
    hints(s, f, fr.hints, fr.parts, item.as_ref(), pal, chrome);
    popups(s, f, fr.rows, pal, chrome);
}

/// The text of the field open on the selected row, and what is wrong with it, for the
/// inspector.
fn typing(s: &Screen) -> Option<(String, Option<String>)> {
    match &s.popup {
        Some(Popup::Field { line, editor, .. }) => Some((
            line.text.clone(),
            terminal::problem(editor, &line.text).filter(|_| !line.text.trim().is_empty()),
        )),
        _ => None,
    }
}

fn popups(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let anchor = |s: &Screen, id: &str| s.hit.rows.iter().find(|(_, i)| i == id).map(|(r, _)| r.y);
    let popup = s.popup.clone();
    match &popup {
        Some(Popup::Choice {
            item,
            editor,
            at,
            filter,
        }) => {
            let y = anchor(s, &item.id);
            let r = editors::draw_choice(f, area, y, editor, *at, filter, pal, chrome);
            s.hit.popup = Some(r.0);
            s.hit.popup_first = Some(r.1);
            s.hit.popup_skip = r.2;
        }
        Some(Popup::Confirm {
            item,
            confirm,
            verb,
        }) => {
            let y = anchor(s, &item.id);
            s.hit.popup = Some(popup::confirm(f, area, y, confirm, verb, pal, chrome));
        }
        Some(Popup::Text { title, lines, top }) => {
            let keys;
            let lines = if lines.is_empty() {
                keys = popup::keys_lines(area.width.saturating_sub(6) as usize, chrome.ascii);
                &keys
            } else {
                lines
            };
            let (r, room) = popup::text(f, area, title, lines, *top, pal, chrome);
            s.hit.popup = Some(r);
            s.hit.popup_rows = room as u16;
        }
        _ => {}
    }
    // A field's caret, for a screen reader.
    if let Some(Popup::Field { item, line, .. }) = &popup
        && let Some((r, _)) = s.hit.rows.iter().find(|(_, i)| *i == item.id)
    {
        let text = editors::field_text(line, chrome.ascii, true);
        let unit = match &popup {
            Some(Popup::Field {
                editor: Editor::Number { unit, .. },
                ..
            }) if !unit.is_empty() => unit.width() + 1,
            _ => 0,
        };
        let start = (r.x + r.width).saturating_sub((2 + unit + text.width()) as u16);
        let (a, _) = line.split();
        s.cursor = Some((start + 2 + a.width() as u16, r.y));
    }
}

/// Under 40 × 10: the header, then "Make the terminal larger" and how to leave.
fn too_small(s: &Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let w = area.width as usize;
    let light = if s.alone {
        ""
    } else {
        mark::light(Light::Idle, chrome.ascii)
    };
    let head = format!(" {}{light} low  {}", bars(chrome), words::SETTINGS);
    f.render_widget(
        Paragraph::new(cut(&head, w, chrome.ascii)).style(pal.text()),
        Rect::new(area.x, area.y, area.width, 1),
    );
    let leave = if s.alone {
        "Esc quits."
    } else {
        words::ESC_RETURNS
    };
    // "Make the terminal larger" on a line of its own when the rest fits on the next.
    let mut lines = match words::TOO_SMALL.split_once(" for ") {
        Some((a, b)) if b.width() + 4 <= w => vec![a.to_string(), format!("for {b}")],
        _ => wrap(words::TOO_SMALL, w.saturating_sub(4).max(8)),
    };
    lines.push(String::new());
    lines.extend(wrap(leave, w.saturating_sub(4).max(8)));
    let room = area.height.saturating_sub(1);
    let top = area.y + 1 + room.saturating_sub(lines.len() as u16) / 2;
    for (i, l) in lines.iter().enumerate() {
        let y = top + i as u16;
        if y >= area.y + area.height {
            break;
        }
        f.render_widget(
            Paragraph::new(cut(&format!("   {l}"), w, chrome.ascii)).style(pal.text()),
            Rect::new(area.x, y, area.width, 1),
        );
    }
}

fn bars(chrome: &Chrome) -> String {
    if chrome.ascii {
        mark::ASCII_BARS.to_string()
    } else {
        mark::bars(mark::CELLS)
    }
}

fn header(s: &mut Screen, f: &mut Frame, area: Rect, parts: Parts, pal: &Palette, chrome: &Chrome) {
    let page = s.term.page;
    let sep = g(chrome.ascii, "›", ">");
    let crumb = if s.focus == Focus::Search && !s.query.trim().is_empty() {
        format!("{} {sep} search", words::SETTINGS)
    } else if sections_page(s, parts) {
        words::SETTINGS.to_string()
    } else if page.is_screen() {
        page.title().to_string()
    } else {
        format!("{} {sep} {}", words::SETTINGS, page.title())
    };
    let light = if chrome.waiting {
        Light::Waiting
    } else if chrome.busy {
        Light::Busy
    } else if chrome.failed {
        Light::Failed
    } else {
        Light::Idle
    };
    let mut left = vec![sp(" ", pal.text()), sp(bars(chrome), pal.text())];
    if chrome.session {
        let style = match light {
            Light::Idle => pal.muted(),
            Light::Busy => pal.accent(),
            Light::Waiting => pal.warning(),
            Light::Failed => pal.error(),
        };
        left.push(sp(mark::light(light, chrome.ascii), style));
    }
    left.push(sp(" low  ", pal.text().add_modifier(Modifier::BOLD)));
    left.push(sp(crumb, pal.text()));
    let st = &s.model.settings;
    let scope = match st.scope {
        Scope::ProjectLocal => words::SCOPE_LOCAL.to_string(),
        _ => words::SCOPE_USER.to_string(),
    };
    let mut right = Vec::new();
    // Downloads running, from anywhere: a click goes to the model manager's Activity.
    let transfers = s
        .model
        .models
        .transfers()
        .map(|(words, _)| format!("{} {words}   ", g(chrome.ascii, "↓", "v")));
    if let Some(t) = &transfers {
        right.push(sp(t.clone(), pal.accent()));
    }
    if !page.is_screen() {
        right.push(sp(scope, pal.muted()));
    }
    if chrome.session {
        right.push(sp("   ", pal.text()));
        right.push(sp(g(chrome.ascii, "●", "*"), pal.muted()));
        right.push(sp(format!(" {} ", chrome.mode), pal.text()));
    } else {
        right.push(sp(" ", pal.text()));
    }
    let lw: usize = left.iter().map(|s| s.content.width()).sum();
    let rw: usize = right.iter().map(|s| s.content.width()).sum();
    let w = area.width as usize;
    if lw + rw > w {
        // Too narrow for both: the breadcrumb is cut, the chips stay.
        let last = left
            .pop()
            .map(|s| s.content.to_string())
            .unwrap_or_default();
        let room = w.saturating_sub(lw - last.width() + rw);
        left.push(sp(cut(&last, room, chrome.ascii), pal.text()));
    }
    let used: usize = left.iter().chain(&right).map(|s| s.content.width()).sum();
    let pad = w.saturating_sub(used);
    let mut x = area.x + (used - rw + pad) as u16;
    if let Some(t) = &transfers {
        let tw = t.width() as u16;
        s.hit.transfers = Some(Rect::new(x, area.y, tw.min(area.width), 1));
        x += tw;
    }
    if !page.is_screen() {
        let i = usize::from(transfers.is_some());
        let sw = right[i].content.width() as u16;
        s.hit.scope = Some(Rect::new(x, area.y, sw.min(area.width), 1));
    }
    left.push(sp(" ".repeat(pad), pal.text()));
    left.extend(right);
    f.render_widget(Paragraph::new(Line::from(left)), area);
}

fn rules(f: &mut Frame, fr: &layout::Frame, pal: &Palette, chrome: &Chrome) {
    let h = g(chrome.ascii, "─", "-");
    let line = |at: Rect, joint: &str| {
        let mut out = String::new();
        for x in at.x..at.x + at.width {
            let split = (fr.nav.width > 0 && x == fr.nav.x + fr.nav.width)
                || (fr.inspector.width > 0 && x + 1 == fr.inspector.x);
            out.push_str(if split { joint } else { h });
        }
        out
    };
    let (top, bottom) = if chrome.ascii {
        ("+", "+")
    } else {
        ("┬", "┴")
    };
    f.render_widget(
        Paragraph::new(line(fr.top_rule, top)).style(pal.border()),
        fr.top_rule,
    );
    f.render_widget(
        Paragraph::new(line(fr.bottom_rule, bottom)).style(pal.border()),
        fr.bottom_rule,
    );
    let v = g(chrome.ascii, "│", "|");
    let mut seps = Vec::new();
    if fr.nav.width > 0 {
        seps.push(fr.nav.x + fr.nav.width);
    }
    if fr.inspector.width > 0 {
        seps.push(fr.inspector.x - 1);
    }
    for x in seps {
        for y in fr.rows.y..fr.rows.y + fr.rows.height {
            f.render_widget(Paragraph::new(v).style(pal.border()), Rect::new(x, y, 1, 1));
        }
    }
}

/// How many of the search's hits are on each page of `NAV`, while a search has words.
fn counts(s: &Screen) -> Option<Vec<usize>> {
    let q = s.query.trim();
    if q.is_empty() || s.focus != Focus::Search {
        return None;
    }
    let hits = terminal::search(&s.model, &s.term, q);
    Some(
        terminal::NAV
            .iter()
            .map(|p| hits.iter().filter(|h| h.page == *p).count())
            .collect(),
    )
}

/// The sections: the search line, the fourteen sections, a rule, the two screens. `page`:
/// in one column, where they are a page of their own, each with `›`.
fn nav(s: &mut Screen, f: &mut Frame, area: Rect, page: bool, pal: &Palette, chrome: &Chrome) {
    let ascii = chrome.ascii;
    let w = area.width as usize;
    let mut y = area.y;
    let end = area.y + area.height;
    let lead = if page { "   " } else { " " };
    let search = if s.focus == Focus::Search || !s.query.is_empty() {
        let caret = if s.focus == Focus::Search {
            g(ascii, "▏", "|")
        } else {
            ""
        };
        format!("{lead}/ {}{caret}", s.query)
    } else {
        format!("{lead}/ {}", words::SEARCH_SETTINGS)
    };
    let search_style = if s.focus == Focus::Search {
        pal.text()
    } else {
        pal.muted()
    };
    let rect = Rect::new(area.x, y, area.width, 1);
    f.render_widget(
        Paragraph::new(cut(&search, w, ascii)).style(search_style),
        rect,
    );
    s.hit.search = Some(rect);
    if s.focus == Focus::Search {
        let x = area.x + (lead.len() + 2 + s.query.width()).min(w.saturating_sub(1)) as u16;
        s.cursor = Some((x, y));
    }
    y += 1;
    let counts = counts(s);
    // While searching, the bar marks the section of the hit under the cursor.
    let on_at = match &counts {
        Some(_) => s
            .selected
            .as_ref()
            .and_then(|id| super::search::hit(s, id))
            .and_then(|h| terminal::NAV.iter().position(|p| *p == h.page)),
        None => Some(s.nav_at),
    };
    // Lines: a section an entry, and the rule before the screens.
    let mut lines: Vec<Option<usize>> = Vec::new();
    for (i, p) in terminal::NAV.iter().enumerate() {
        if p.is_screen() && i > 0 && !terminal::NAV[i - 1].is_screen() {
            lines.push(None);
        }
        lines.push(Some(i));
    }
    let h = end.saturating_sub(y) as usize;
    let at_line = lines
        .iter()
        .position(|l| *l == Some(on_at.unwrap_or(s.nav_at)))
        .unwrap_or(0);
    if lines.len() <= h {
        s.nav_top = 0;
    } else {
        // Under 24 rows the sections scroll, with the "more" lines of the rows.
        let max_top = lines.len() - h;
        if at_line < s.nav_top + 1 {
            s.nav_top = at_line.saturating_sub(1);
        } else if at_line + 2 > s.nav_top + h {
            s.nav_top = (at_line + 2).saturating_sub(h);
        }
        s.nav_top = s.nav_top.min(max_top);
    }
    let above = s.nav_top;
    let below = lines.len().saturating_sub(s.nav_top + h);
    let bar = g(ascii, "▌", ">");
    for (n, l) in lines.iter().skip(s.nav_top).take(h).enumerate() {
        let rect = Rect::new(area.x, y, area.width, 1);
        if n == 0 && above > 0 {
            let t = format!("{lead}{} {} above", g(ascii, "↑", "^"), above + 1);
            f.render_widget(Paragraph::new(t).style(pal.muted()), rect);
            y += 1;
            continue;
        }
        if n + 1 == h && below > 0 {
            let t = format!("{lead}{} {} more", g(ascii, "↓", "v"), below + 1);
            f.render_widget(Paragraph::new(t).style(pal.muted()), rect);
            y += 1;
            continue;
        }
        let Some(i) = l else {
            let rule = format!(" {}", g(ascii, "─", "-").repeat(w.saturating_sub(2)));
            f.render_widget(Paragraph::new(rule).style(pal.border()), rect);
            y += 1;
            continue;
        };
        let i = *i;
        let p = terminal::NAV[i];
        let on = Some(i) == on_at;
        let count = counts.as_ref().map(|c| c[i]);
        let dim = count == Some(0);
        let name = if dim {
            format!("{} {}", g(ascii, "·", "."), p.title())
        } else {
            p.title().to_string()
        };
        let mark = if on { bar } else { " " };
        let left = if page {
            format!("{mark}  {name}")
        } else {
            format!("{mark} {name}")
        };
        let right = match count {
            Some(n) if n > 0 => format!("{n} "),
            _ if page => format!("{}  ", g(ascii, "›", ">")),
            _ => String::new(),
        };
        let pad = w.saturating_sub(left.width() + right.width());
        let text = format!("{left}{}{right}", " ".repeat(pad));
        let mut style = if dim { pal.muted() } else { pal.text() };
        if on && s.focus == Focus::Nav {
            style = pal.selected();
        } else if on {
            style = style.add_modifier(Modifier::BOLD);
        }
        f.render_widget(Paragraph::new(cut(&text, w, ascii)).style(style), rect);
        if on && s.focus == Focus::Nav {
            s.cursor = Some((area.x + if page { 3 } else { 2 }, y));
        }
        s.hit.nav.push((rect, i));
        y += 1;
    }
}

/// The status line and, without an inspector, the help and facts lines.
fn foot(
    s: &Screen,
    f: &mut Frame,
    fr: &layout::Frame,
    item: Option<&Item>,
    detail: Option<&terminal::Detail>,
    pal: &Palette,
    chrome: &Chrome,
) {
    let ascii = chrome.ascii;
    let w = fr.foot.width as usize;
    let line = |f: &mut Frame, i: u16, text: &str, style: Style| {
        if i < fr.foot.height {
            let r = Rect::new(fr.foot.x, fr.foot.y + i, fr.foot.width, 1);
            f.render_widget(Paragraph::new(cut(text, w, ascii)).style(style), r);
        }
    };
    // A line wider than the foot ends in "… i more", two cells from the edge.
    let more = |text: &str| {
        let tail = format!(" {}", words::I_MORE);
        if text.width() + 1 > w.saturating_sub(2) {
            let room = w.saturating_sub(1 + tail.width() + 2);
            format!(" {}{tail}", cut(text, room, ascii))
        } else {
            format!(" {text}")
        }
    };
    // The status line: what was just said, a field's problem, the session, a disabled
    // row's reason.
    let problem = match &s.popup {
        Some(Popup::Field { editor, line, .. }) if !line.text.trim().is_empty() => {
            terminal::problem(editor, &line.text)
        }
        _ => None,
    };
    let status = if let Some(p) = problem {
        Some((format!("{} {p}", g(ascii, "✗", "x")), pal.error()))
    } else if let Some(st) = &s.status {
        let style = if st.starts_with("Could not") || st.starts_with('✗') {
            pal.error()
        } else {
            pal.text()
        };
        let st = if st.starts_with("Could not") {
            format!("{} {st}", g(ascii, "✗", "x"))
        } else {
            st.clone()
        };
        Some((st, style))
    } else if let Some(n) = s.notice_text() {
        let style = if n.starts_with('✗') {
            pal.error()
        } else if n.starts_with('◆') {
            pal.warning()
        } else {
            pal.text()
        };
        Some((n, style))
    } else if fr.parts == Parts::Three
        && let Some(reason) = item.and_then(|i| i.disabled.as_ref())
    {
        Some((not_available(reason), pal.muted()))
    } else {
        None
    };
    if fr.parts == Parts::Three {
        if let Some((st, style)) = status {
            line(f, 0, &format!(" {st}"), style);
        }
        return;
    }
    if sections_page(s, fr.parts) {
        let p = terminal::NAV[s.nav_at];
        line(f, 0, &format!(" {}: {}", p.title(), about(p)), pal.muted());
        return;
    }
    let (help, facts) = match detail {
        Some(d) => {
            let (help, facts) = terminal::foot(d);
            let facts = if facts.is_empty() && !d.acts.is_empty() {
                d.acts
                    .iter()
                    .filter(|a| a.key != '\n')
                    .map(|a| format!("{} {}", key_name(a.key), a.label))
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else {
                facts
            };
            (help, facts)
        }
        None => (String::new(), String::new()),
    };
    let (first, first_style) = match (status, item.and_then(|i| i.disabled.as_ref())) {
        (Some((st, style)), _) => (more(&st), style),
        (None, Some(reason)) => (more(&not_available(reason)), pal.muted()),
        (None, None) => (more(&help), pal.muted()),
    };
    line(f, 0, &first, first_style);
    if fr.foot.height < 2 {
        return;
    }
    let changed = item.is_some_and(|i| i.marks.changed)
        && !facts.starts_with(g(false, "●", "*"))
        && detail.is_some_and(|d| d.facts.iter().any(|(n, _)| n == words::DEFAULT));
    let mark = if changed {
        format!("{} ", g(ascii, "●", "*"))
    } else {
        String::new()
    };
    if !facts.is_empty() {
        line(f, 1, &format!(" {mark}{facts}"), pal.muted());
    }
}

/// "Not available: {reason}", unless the reason says so already.
pub(crate) fn not_available(reason: &str) -> String {
    if reason.starts_with("Not available") {
        reason.to_string()
    } else {
        words::fill(words::NOT_AVAILABLE, &[("reason", reason)])
    }
}

/// How a key is named in the hints: Enter, Space, or the letter.
fn key_name(c: char) -> String {
    match c {
        '\n' => "Enter".into(),
        ' ' => "Space".into(),
        c => c.to_string(),
    }
}

/// A key hint: its words, the key a click presses, and how soon it is dropped when the
/// line is too narrow (0 never).
struct Hint {
    text: String,
    key: KeyEvent,
    drop: u8,
}

fn hint(text: impl Into<String>, code: KeyCode, drop: u8) -> Hint {
    Hint {
        text: text.into(),
        key: KeyEvent::new(code, KeyModifiers::NONE),
        drop,
    }
}

/// What Enter does on an item, in the hints.
fn enter_word(item: &Item, page: Page) -> Option<&'static str> {
    if item.disabled.is_some() {
        return None;
    }
    Some(match item.kind {
        Kind::Toggle(_) => "switch",
        Kind::Choice => "choose",
        Kind::Radio(_) if page == Page::Section(Section::Appearance) => "keep",
        Kind::Radio(_) => "choose",
        Kind::Number | Kind::TextValue | Kind::Path => "change",
        Kind::Secret | Kind::AddEntry => "add",
        Kind::Shortcut => "press keys",
        Kind::Button => "run",
        Kind::Link if item.id.contains("config") => "open in your editor",
        Kind::Link => "open",
        Kind::Block => "actions",
        Kind::Banner(_) if item.id == "!error" => "dismiss",
        _ => return None,
    })
}

fn hints(
    s: &mut Screen,
    f: &mut Frame,
    area: Rect,
    parts: Parts,
    item: Option<&Item>,
    pal: &Palette,
    chrome: &Chrome,
) {
    let ascii = chrome.ascii;
    if s.popup.is_none() && s.term.page.is_screen() && s.focus != Focus::Search {
        let own = match s.term.page {
            Page::Models(_) => super::models::hints(s, ascii),
            Page::Usage => super::usage::hints(s, ascii),
            _ => Vec::new(),
        };
        if !own.is_empty() {
            let text = format!(" {}", own.join("  "));
            f.render_widget(
                Paragraph::new(cut(&text, area.width as usize, ascii)).style(pal.muted()),
                area,
            );
            return;
        }
    }
    let arrows = g(ascii, "↑↓", "up/down");
    let back = if s.alone { "Esc quit" } else { "Esc back" };
    let esc = |t: &str| hint(t, KeyCode::Esc, 0);
    let list: Vec<Hint> = match (&s.popup, s.focus) {
        (Some(Popup::Confirm { verb, .. }), _) => vec![
            hint(format!("y {verb}"), KeyCode::Char('y'), 0),
            esc("any other key cancels"),
        ],
        (Some(Popup::Field { editor, .. }), _) => {
            let mut v = vec![hint("Enter save", KeyCode::Enter, 0)];
            match editor {
                Editor::Number { .. } => {
                    v.push(hint(format!("{arrows} one more or less"), KeyCode::Up, 2));
                    v.push(hint("PgUp PgDn ten", KeyCode::PageUp, 3));
                }
                Editor::Path { .. } => v.push(hint("Tab complete", KeyCode::Tab, 1)),
                _ => v.push(hint("Ctrl+U clear", KeyCode::Null, 2)),
            }
            v.push(esc("Esc cancel"));
            v
        }
        (Some(Popup::Secret { .. }), _) => vec![
            hint(format!("Enter {}", words::SAVE_AND_TEST), KeyCode::Enter, 0),
            hint("Ctrl+U clear", KeyCode::Null, 2),
            esc("Esc back"),
        ],
        (Some(Popup::Form { .. }), _) => vec![
            hint("Tab next field", KeyCode::Tab, 1),
            hint("Enter save", KeyCode::Enter, 0),
            esc("Esc cancel"),
        ],
        (Some(Popup::Chord { .. }), _) => vec![
            hint("press the new keys", KeyCode::Null, 0),
            hint("Backspace no key", KeyCode::Backspace, 1),
            esc("Esc cancel"),
        ],
        (Some(Popup::Choice { editor, .. }), _) => {
            let mut v = Vec::new();
            if editors::filters(editor) {
                v.push(hint("type to filter", KeyCode::Null, 2));
            }
            v.push(hint(format!("{arrows} move"), KeyCode::Down, 1));
            v.push(hint("Enter choose", KeyCode::Enter, 0));
            v.push(esc("Esc cancel"));
            v
        }
        (Some(Popup::Text { .. }), _) => vec![esc(popup::ANY_KEY)],
        (None, Focus::Search) => vec![
            hint("type to filter", KeyCode::Null, 3),
            hint(format!("{arrows} move"), KeyCode::Down, 1),
            hint("Enter go to it", KeyCode::Enter, 0),
            hint("Ctrl+U clear", KeyCode::Null, 2),
            esc("Esc leave the search"),
        ],
        (None, Focus::Nav) if parts == Parts::One => vec![
            hint(format!("{arrows} move"), KeyCode::Down, 1),
            hint("Enter open", KeyCode::Enter, 0),
            hint("/ search", KeyCode::Char('/'), 3),
            hint("? keys", KeyCode::Char('?'), 2),
            esc(if s.alone { "Esc quit" } else { "Esc close" }),
        ],
        (None, _) => {
            let parse = s.model.settings.parse_error.as_ref();
            if let Some(e) = parse {
                let at = list::parse_line(e)
                    .map(|n| format!(" at line {n}"))
                    .unwrap_or_default();
                vec![
                    hint(format!("e open config.toml{at}"), KeyCode::Char('e'), 0),
                    hint("F5 read it again", KeyCode::F(5), 1),
                    esc(back),
                ]
            } else {
                rows_hints(s, item, parts, back, ascii)
            }
        }
    };
    // Drop the least needed until the line fits, two cells short of the edge.
    let room = (area.width as usize).saturating_sub(2);
    let mut list = list;
    let width = |l: &[Hint]| 1 + l.iter().map(|h| h.text.width() + 2).sum::<usize>() - 2;
    while width(&list) > room {
        let Some(worst) = list.iter().map(|h| h.drop).max().filter(|d| *d > 0) else {
            break;
        };
        let at = list.iter().rposition(|h| h.drop == worst).unwrap_or(0);
        list.remove(at);
    }
    let mut x = area.x + 1;
    let mut spans = vec![sp(" ", pal.muted())];
    for (i, h) in list.iter().enumerate() {
        if i > 0 {
            spans.push(sp("  ", pal.muted()));
            x += 2;
        }
        let t = cut(&h.text, room, ascii);
        let tw = t.width() as u16;
        if h.key.code != KeyCode::Null && x < area.x + area.width {
            let wd = tw.min(area.x + area.width - x);
            s.hit.hints.push((Rect::new(x, area.y, wd, 1), h.key));
        }
        x += tw;
        spans.push(sp(t, pal.muted()));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// The hints for the rows: move, what Enter does, the item's letters, reset, scope and
/// the file when the row is stored there, search, the keys and back.
fn rows_hints(s: &Screen, item: Option<&Item>, parts: Parts, back: &str, ascii: bool) -> Vec<Hint> {
    let arrows = g(ascii, "↑↓", "up/down");
    let page = s.term.page;
    let mut v = Vec::new();
    let preview = matches!(item.map(|i| i.kind), Some(Kind::Radio(_)))
        && page == Page::Section(Section::Appearance);
    v.push(hint(
        format!("{arrows} {}", if preview { "preview" } else { "move" }),
        KeyCode::Down,
        0,
    ));
    let loading = item.is_none();
    if let Some(item) = item {
        let row = item.row();
        let stored = (row.is_some_and(|r| r.key().is_some()) || item.id.starts_with("theme#"))
            && item.disabled.is_none();
        let in_config = row.is_some_and(|r| r.key().is_some());
        if let Some(w) = enter_word(item, page) {
            v.push(hint(format!("Enter {w}"), KeyCode::Enter, 0));
        }
        for a in item.acts.iter().filter(|a| a.key != '\n').take(4) {
            let code = KeyCode::Char(a.key);
            v.push(hint(format!("{} {}", key_name(a.key), a.label), code, 2));
        }
        if stored {
            v.push(hint("r reset", KeyCode::Char('r'), 1));
        }
        if in_config && parts != Parts::One {
            v.push(hint("s scope", KeyCode::Char('s'), 3));
            v.push(hint("e open config.toml", KeyCode::Char('e'), 3));
        }
    }
    if parts != Parts::One && !loading {
        v.push(hint("/ search", KeyCode::Char('/'), 4));
    }
    v.push(hint("? keys", KeyCode::Char('?'), 1));
    v.push(hint(back, KeyCode::Esc, 0));
    v
}
