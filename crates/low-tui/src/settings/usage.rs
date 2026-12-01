//! Usage (plan-tui-settings 3.16): lane TUI-USAGE.
//!
//! The page's items, words and keys are `low_view::app::terminal`'s (its `usage` page),
//! every word `low_view::usage`'s; this lays them out: the range, the five tiles in a row,
//! "Not in the total", the chart in block characters with its cursor, "Where it went"
//! beside Cache health, "When you work", the table with its columns leaving as the terminal
//! narrows, and a session's requests with their waterfall. Prices is a box over the page.
//! Nothing here asks the host on a timer: the reducer asks on open, on a change and on F5.

use super::chart;
use super::shell::{cut, g};
use super::{AppHost, Chrome, Focus, Reply, Screen};
use crate::style::Palette;
use crate::{KeyCode, KeyEvent};
use low_types::UsageRecord;
use low_view::app::terminal::{self, Input, Item, Kind, Page};
use low_view::app::usage::UsageAction;
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as u, BarPart};
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

/// The `TerminalState::open` entries the page keeps (as `low_view`'s Usage page).
const SPAN: &str = "usage.span";
/// From this width "When you work" is drawn on the page.
const CALENDAR_W: u16 = 110;

fn get<'a>(s: &'a Screen, name: &str) -> Option<&'a str> {
    let lead = format!("{name}=");
    s.term.open.iter().find_map(|e| e.strip_prefix(&lead))
}

/// The screen is shown: ask for the summary (the reducer asks once per change).
pub(crate) fn open(s: &mut Screen, host: &dyn AppHost) {
    s.focus = Focus::Rows;
    if s.model.usage.summary.is_none() && !s.model.usage.loading {
        s.dispatch(
            UiAction::Usage(UsageAction::Open {
                range: None,
                session: None,
            }),
            host,
        );
    } else {
        s.model.route = low_view::app::Route::Usage;
    }
}

/// The parts Tab moves between, by the start of their items' ids.
fn part(id: &str) -> &str {
    match id.split(':').next().unwrap_or(id) {
        "range" | "import" | "!usage" => "range",
        "group" | "filters" | "row" | "more" => "table",
        p => p,
    }
}

/// Something the page waits for.
pub(crate) fn busy(s: &Screen) -> bool {
    let um = &s.model.usage;
    um.loading || um.import.is_some() || um.updating || um.records_loading
}

/// Usage asks nothing on a timer.
pub(crate) fn tick(s: &mut Screen, _host: &dyn AppHost) -> bool {
    busy(s)
}

/// A key the screen takes before the rows do; `None`: the usual handling.
pub(crate) fn key(s: &mut Screen, key: KeyEvent, host: &dyn AppHost) -> Option<Reply> {
    let items = s.items();
    s.settle(&items);
    let current = s.current(&items);
    match key.code {
        KeyCode::Esc => {
            let um = &s.model.usage;
            let undo = um.prices_open
                || um.session.is_some()
                || get(s, SPAN).is_some()
                || um.undo.is_some();
            if !undo {
                return Some(Reply::Close);
            }
            let item = current.unwrap_or_default();
            let step = terminal::input(&s.model, &mut s.term, &item, Input::Act('\u{1b}'));
            s.selected = None;
            Some(s.step_of(item, step, host))
        }
        KeyCode::F(5) => {
            s.dispatch(UiAction::Usage(UsageAction::Refresh), host);
            Some(Reply::Stay)
        }
        KeyCode::Left | KeyCode::Right => {
            let right = key.code == KeyCode::Right;
            let item = current?;
            if let Some(n) = item
                .id
                .strip_prefix("tile:")
                .and_then(|n| n.parse::<usize>().ok())
            {
                let next = if right {
                    (n + 1).min(4)
                } else {
                    n.saturating_sub(1)
                };
                s.selected = Some(format!("tile:{next}"));
            } else if item.id == "chart" {
                let arrow = if right { '→' } else { '←' };
                let step = terminal::input(&s.model, &mut s.term, &item, Input::Act(arrow));
                return Some(s.step_of(item, step, host));
            }
            Some(Reply::Stay)
        }
        KeyCode::Tab | KeyCode::BackTab => {
            let stops: Vec<&Item> = items.iter().filter(|i| i.selectable()).collect();
            let on = current.map(|c| part(&c.id).to_string()).unwrap_or_default();
            let mut parts: Vec<&str> = Vec::new();
            for i in &stops {
                let p = part(&i.id);
                if !parts.contains(&p) {
                    parts.push(p);
                }
            }
            let at = parts.iter().position(|p| *p == on).unwrap_or(0);
            let n = parts.len().max(1);
            let next = if key.code == KeyCode::Tab {
                (at + 1) % n
            } else {
                (at + n - 1) % n
            };
            if let Some(p) = parts.get(next) {
                s.selected = stops
                    .iter()
                    .find(|i| part(&i.id) == *p)
                    .map(|i| i.id.clone());
            }
            Some(Reply::Stay)
        }
        _ => None,
    }
}

/// The key hints on the last line.
pub(crate) fn hints(s: &Screen, ascii: bool) -> Vec<String> {
    let um = &s.model.usage;
    let arrows = g(ascii, "↑↓", "up/down");
    if um.prices_open {
        return vec![
            format!("{arrows} scroll"),
            format!("u {}", terminal_words::CHECK_PRICES),
            "Esc Close".into(),
        ];
    }
    if um.session.is_some() {
        return vec![
            format!("{arrows} move"),
            format!("c {}", words::COPY_RESUME),
            format!("e {}", words::SHOW_EARLIER),
            format!("x {}", words::EXPORT),
            "? keys".into(),
            format!("Esc {}", words::BACK_TO_USAGE),
        ];
    }
    vec![
        "Tab next part".into(),
        format!("{arrows} {} move", g(ascii, "←→", "left/right")),
        "Enter narrow or open".into(),
        "1–5 range".into(),
        "m metric".into(),
        "k stack".into(),
        "g group".into(),
        "f filters".into(),
        format!("x {}", words::EXPORT),
        format!("p {}", words::PRICES),
        "? keys".into(),
        "Esc back".into(),
    ]
}

/// Words of the terminal's Usage page that are not `low_view::words`.
mod terminal_words {
    pub const CHECK_PRICES: &str = "Check for latest prices";
}

// ---------------------------------------------------------------------------------------
// Drawing: the page as lines, each with the item it belongs to
// ---------------------------------------------------------------------------------------

/// One line of the page: its spans, and the item it belongs to (the selection keeps it in
/// view and the mouse picks it).
struct Row {
    spans: Vec<Span<'static>>,
    item: Option<String>,
}

struct Page_<'a> {
    rows: Vec<Row>,
    w: usize,
    ascii: bool,
    pal: &'a Palette,
    selected: Option<String>,
}

impl Page_<'_> {
    fn push(&mut self, item: Option<&str>, spans: Vec<Span<'static>>) {
        self.rows.push(Row {
            spans,
            item: item.map(str::to_string),
        });
    }

    fn blank(&mut self) {
        self.push(None, Vec::new());
    }

    fn text(&self, t: &str) -> String {
        if self.ascii {
            chart::ascii(t)
        } else {
            t.to_string()
        }
    }

    /// A line of plain text in a style, cut to the width.
    fn line(&mut self, item: Option<&str>, text: &str, style: Style) {
        let t = cut(&self.text(text), self.w, self.ascii);
        self.push(item, vec![Span::styled(t, style)]);
    }

    /// An item's line: `▌` and the selected style when it is the selection.
    fn item(&mut self, id: &str, text: &str, style: Style) {
        let on = self.selected.as_deref() == Some(id);
        let bar = if on { g(self.ascii, "▌", ">") } else { " " };
        let t = cut(&format!("{bar}{}", self.text(text)), self.w, self.ascii);
        let style = if on { self.pal.selected() } else { style };
        self.push(Some(id), vec![Span::styled(t, style)]);
    }

    /// `left` and `right` on one line, `right` against the end.
    fn ends(&mut self, id: Option<&str>, left: &str, right: &str, style: Style) {
        let on = id.is_some() && self.selected.as_deref() == id;
        let bar = if on { g(self.ascii, "▌", ">") } else { " " };
        let right = cut(&self.text(right), self.w.saturating_sub(4), self.ascii);
        let room = self.w.saturating_sub(right.width() + 2);
        let left = cut(
            &format!("{bar}{}", self.text(left)),
            room.max(1),
            self.ascii,
        );
        let pad = self.w.saturating_sub(left.width() + right.width() + 1);
        let style = if on { self.pal.selected() } else { style };
        self.push(
            id,
            vec![
                Span::styled(left, style),
                Span::styled(" ".repeat(pad), style),
                Span::styled(right, style),
            ],
        );
    }
}

fn find<'a>(items: &'a [Item], id: &str) -> Option<&'a Item> {
    items.iter().find(|i| i.id == id)
}

pub(crate) fn draw(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    if area.width < 4 || area.height == 0 {
        return;
    }
    let items = terminal::items(&s.model, &s.term, Page::Usage);
    // Prices is a box over the page.
    let (page_items, prices) = if s.model.usage.prices_open {
        s.model.usage.prices_open = false;
        let under = terminal::items(&s.model, &s.term, Page::Usage);
        s.model.usage.prices_open = true;
        (under, Some(items))
    } else {
        (items, None)
    };
    let mut p = Page_ {
        rows: Vec::new(),
        w: area.width as usize,
        ascii: chrome.ascii,
        pal,
        selected: if prices.is_some() {
            None
        } else {
            s.selected.clone()
        },
    };
    if s.model.usage.session.is_some() {
        session(&s.model, &page_items, &mut p, area.height);
    } else {
        page(s, &page_items, &mut p, area.height);
    }
    // The window keeps the selection in view.
    let h = area.height as usize;
    let sel = p
        .selected
        .as_ref()
        .and_then(|id| p.rows.iter().position(|r| r.item.as_deref() == Some(id)));
    if let Some(line) = sel {
        if line < s.top {
            s.top = line.saturating_sub(1);
        } else if line + 2 > s.top + h {
            s.top = (line + 2).saturating_sub(h);
        }
    }
    s.top = s.top.min(p.rows.len().saturating_sub(h));
    for (n, row) in p.rows.iter().skip(s.top).take(h).enumerate() {
        let rect = Rect::new(area.x, area.y + n as u16, area.width, 1);
        f.render_widget(Paragraph::new(Line::from(row.spans.clone())), rect);
        if let Some(id) = &row.item {
            s.hit.rows.push((rect, id.clone()));
            if p.selected.as_ref() == Some(id) && s.cursor.is_none() && s.popup.is_none() {
                s.cursor = Some((area.x, rect.y));
            }
        }
    }
    if let Some(items) = prices {
        prices_box(s, &items, f, area, pal, chrome);
    }
}

/// The main page.
fn page(s: &Screen, items: &[Item], p: &mut Page_<'_>, height: u16) {
    let m = &s.model;
    let um = &m.usage;
    let pal = p.pal;
    if let Some(r) = find(items, "range") {
        let range = if p.w < 100 {
            r.value.replace("  ", " ")
        } else {
            r.value.clone()
        };
        p.ends(
            Some("range"),
            &r.label,
            &format!("{range}   ( {} )", words::EXPORT),
            pal.text().add_modifier(Modifier::BOLD),
        );
    }
    for item in items.iter().filter(|i| {
        matches!(
            i.id.as_str(),
            "import" | "!usage" | "loading" | "empty" | "empty.note"
        )
    }) {
        match item.kind {
            Kind::Progress(f) => {
                let bar = chart::hbar(f64::from(f.unwrap_or(0.0)), 20, p.ascii);
                p.item(
                    &item.id,
                    &format!(" {}  {bar}  x {}", item.label, words::CANCEL),
                    pal.text(),
                );
            }
            Kind::Banner(_) => {
                p.item(
                    &item.id,
                    &format!(" {} {}", g(p.ascii, "✗", "x"), item.label),
                    pal.error(),
                );
                p.line(None, "   F5 Try again", pal.muted());
            }
            _ => p.line(None, &format!(" {}", item.label), pal.muted()),
        }
    }
    let Some(sm) = &um.summary else {
        return;
    };
    if um.empty() {
        foot(items, p);
        return;
    }
    p.blank();
    tiles(m, items, p);
    // Not in the total.
    let classes: Vec<&Item> = items
        .iter()
        .filter(|i| i.id.starts_with("class:"))
        .collect();
    let lead = format!(" {}", words::NOT_IN_TOTAL);
    let pad = lead.width() + 3;
    for (n, c) in classes.iter().enumerate() {
        let head = if n == 0 { lead.clone() } else { String::new() };
        let text = format!("{head:<pad$}{} · {}", c.label, c.value);
        p.item(&c.id, &text[1..], pal.text());
    }
    if !classes.is_empty() {
        p.blank();
    }
    chart_part(s, sm, items, p, if height >= 34 { 6 } else { 4 });
    p.blank();
    where_and_cache(items, p);
    if let Some(c) = find(items, "calendar") {
        calendar(m, c, p);
    }
    p.blank();
    table(m, items, p);
    foot(items, p);
}

fn foot(items: &[Item], p: &mut Page_<'_>) {
    let pal = p.pal;
    if let Some(f) = find(items, "foot") {
        p.line(None, &format!(" {}", f.label), pal.muted());
    }
    if let Some(b) = find(items, "+prices") {
        p.item(
            "+prices",
            &format!("( {} )   O {}", b.value, words::OPEN_FOLDER),
            pal.text(),
        );
    }
}

/// The five tiles in a row; the chosen metric's has `▌` and a rule of `═` under it.
fn tiles(m: &AppModel, items: &[Item], p: &mut Page_<'_>) {
    let pal = p.pal;
    let tiles: Vec<&Item> = items.iter().filter(|i| i.id.starts_with("tile:")).collect();
    if tiles.is_empty() {
        return;
    }
    let sm = m.usage.summary.as_ref();
    let sparks: Vec<Vec<Option<f64>>> = sm
        .map(|s| u::tiles(s, m.usage.query.reprice).map(|t| t.spark).to_vec())
        .unwrap_or_default();
    let chosen = tiles.iter().position(|t| t.tag.is_some());
    // Under 60 columns: a line a tile.
    if p.w < 60 {
        for t in &tiles {
            p.item(&t.id, &format!("{:<8}{}", t.label, t.value), pal.text());
        }
        return;
    }
    let sep = g(p.ascii, "│", "|");
    let col = (p.w.saturating_sub(4 * 3)) / 5;
    let cell = |text: &str, w: usize| {
        let t = cut(text, w, p.ascii);
        let pad = w.saturating_sub(t.width());
        format!("{t}{}", " ".repeat(pad))
    };
    let selected = p.selected.clone();
    let wide = p.w >= 100;
    let mut lines: Vec<Vec<String>> = vec![Vec::new(); if wide { 5 } else { 2 }];
    for (n, t) in tiles.iter().enumerate() {
        let on = selected.as_deref() == Some(t.id.as_str());
        let mark = if on || chosen == Some(n) {
            g(p.ascii, "▌", ">")
        } else {
            " "
        };
        lines[0].push(cell(&format!("{mark}{}", t.label), col));
        lines[1].push(cell(&format!(" {}", p.text(&t.value)), col));
        if wide {
            let notes = wrap_notes(&t.lines, col.saturating_sub(1));
            lines[2].push(cell(
                &format!(" {}", notes.first().cloned().unwrap_or_default()),
                col,
            ));
            lines[3].push(cell(
                &format!(" {}", notes.get(1).cloned().unwrap_or_default()),
                col,
            ));
            let spark = sparks.get(n).filter(|v| u::spark_shown(v)).map(|v| {
                let vals: Vec<f64> = v.iter().map(|x| x.unwrap_or(0.0)).collect();
                chart::spark(&vals, vals.len().min(col.saturating_sub(2)), p.ascii)
            });
            lines[4].push(cell(&format!(" {}", spark.unwrap_or_default()), col));
        }
    }
    let joint = format!(" {sep} ");
    for (k, l) in lines.iter().enumerate() {
        let text = l.join(&joint);
        // The line of labels belongs to the tile selected, for the mouse and the window.
        let id = if k == 0 {
            selected.clone().filter(|s| s.starts_with("tile:"))
        } else {
            None
        };
        let style = if k == 0 {
            pal.text().add_modifier(Modifier::BOLD)
        } else if k == 1 {
            pal.text()
        } else {
            pal.muted()
        };
        let t = cut(&text, p.w, p.ascii);
        p.push(id.as_deref(), vec![Span::styled(t, style)]);
    }
    // The rule under the chosen tile, and at 80 columns its notes beside it.
    if let Some(c) = chosen {
        let x = c * (col + 3);
        let rule = g(p.ascii, "═", "=").repeat(col.clamp(4, 20));
        let mut text = format!("{}{rule}", " ".repeat(x + 1));
        if !wide && let Some(n) = tiles[c].lines.first() {
            text = format!(" {} {}", g(p.ascii, "═════", "====="), p.text(n));
        }
        p.line(None, &text, pal.accent());
    }
}

fn wrap_notes(lines: &[String], w: usize) -> Vec<String> {
    let mut out = Vec::new();
    for l in lines {
        out.extend(super::shell::wrap(l, w.max(4)));
    }
    out
}

/// The chart: its title with the cursor's tip and the stacking, the bars, the dates.
fn chart_part(
    s: &Screen,
    sm: &low_types::UsageSummary,
    items: &[Item],
    p: &mut Page_<'_>,
    rows: usize,
) {
    let pal = p.pal;
    let um = &s.model.usage;
    let Some(item) = find(items, "chart") else {
        return;
    };
    let stack = item.tag.clone().unwrap_or_default();
    let left = format!("{}    {}", item.label, item.value);
    let right = format!("{}  {stack}", words::STACK_BY);
    p.ends(
        Some("chart"),
        &left,
        &right,
        pal.text().add_modifier(Modifier::BOLD),
    );
    let (series, unit) = u::chart_series(sm);
    let now = um.query.reprice;
    let st = um.query.series_by.is_some() && !sm.series_groups.is_empty();
    let stack_v = st.then_some(u::Stack {
        groups: &sm.series_groups,
        hidden: &um.hidden,
    });
    let parts: Vec<Vec<(BarPart, f64)>> = series
        .iter()
        .map(|pt| u::parts(pt, um.metric, now, stack_v.as_ref()))
        .collect();
    let max = parts
        .iter()
        .map(|ps| ps.iter().map(|(_, v)| v.max(0.0)).sum::<f64>())
        .fold(0.0, f64::max);
    let grid = u::gridlines(max, um.metric);
    let lw = grid.iter().map(|g| g.label.width()).max().unwrap_or(1) + 1;
    let cols = p.w.saturating_sub(lw + 4);
    let cells = columns(&parts, cols, rows, p.ascii);
    let cur = terminal_cursor(s);
    for (r, line) in cells.iter().enumerate() {
        let label = if r == 0 {
            grid[2].label.clone()
        } else if r == rows / 2 {
            grid[1].label.clone()
        } else {
            String::new()
        };
        let tick = if label.is_empty() {
            g(p.ascii, "│", "|")
        } else {
            g(p.ascii, "┤", "+")
        };
        let text = format!(" {label:>lw$} {tick}{line}", lw = lw - 1);
        p.push(
            None,
            vec![Span::styled(
                cut(&p.text(&text), p.w, p.ascii),
                pal.accent(),
            )],
        );
    }
    let axis = format!(
        " {:>lw$} {}{}",
        "0",
        g(p.ascii, "└", "+"),
        g(p.ascii, "─", "-").repeat(cols),
        lw = lw - 1
    );
    p.line(None, &axis, pal.border());
    // The dates, and the cursor's `▲` under its bar.
    let n = series.len().max(1);
    let slot = cols as f64 / n as f64;
    let step = u::date_step(n);
    let mut dates = vec![' '; cols + 2];
    fn put(dates: &mut [char], at: usize, text: &str) {
        for (k, c) in text.chars().enumerate() {
            if at + k < dates.len() {
                dates[at + k] = c;
            }
        }
    }
    for (i, pt) in series.iter().enumerate() {
        let mid = ((i as f64 + 0.5) * slot) as usize;
        if Some(i) == cur {
            put(&mut dates, mid.saturating_sub(1), g(p.ascii, "▲", "^"));
        }
        if i % step == 0 {
            let d = u::bar_date(&pt.key, unit);
            let at =
                mid.saturating_sub(d.width() / 2)
                    .max(if Some(i) == cur { mid + 1 } else { 0 });
            if at < dates.len()
                && (at == 0 || dates[at - 1] == ' ')
                && dates[at..].iter().take(d.width() + 1).all(|c| *c == ' ')
            {
                put(&mut dates, at, &d);
            }
        }
    }
    let dates: String = dates.into_iter().collect();
    p.line(
        None,
        &format!(" {:>lw$}  {}", "", dates.trim_end(), lw = lw - 1),
        pal.muted(),
    );
    for l in item.lines.iter().skip(1) {
        p.line(None, &format!(" {l}"), pal.muted());
    }
}

fn terminal_cursor(s: &Screen) -> Option<usize> {
    let sm = s.model.usage.summary.as_ref()?;
    let (series, _) = u::chart_series(sm);
    let chosen = get(s, "usage.bar").and_then(|b| b.parse::<usize>().ok());
    // The item's value says which bar the page means; the screen finds it the same way.
    chosen.filter(|i| *i < series.len()).or_else(|| {
        let um = &s.model.usage;
        let vals: Vec<f64> = series
            .iter()
            .map(|p| u::point_value(p, um.metric, um.query.reprice))
            .collect();
        let best = vals.iter().enumerate().filter(|(_, v)| **v > 0.0).fold(
            None,
            |b: Option<(usize, f64)>, (i, v)| match b {
                Some((_, m)) if m >= *v => b,
                _ => Some((i, *v)),
            },
        );
        Some(best.map_or(series.len().saturating_sub(1), |(i, _)| i))
    })
}

/// The bars as rows of cells, top first: each bar's parts bottom up, a part a fill.
fn columns(parts: &[Vec<(BarPart, f64)>], cols: usize, rows: usize, ascii: bool) -> Vec<String> {
    let mut grid = vec![vec![" "; cols]; rows];
    if parts.is_empty() || cols == 0 {
        return grid.into_iter().map(|r| r.concat()).collect();
    }
    let sums: Vec<f64> = parts
        .iter()
        .map(|ps| ps.iter().map(|(_, v)| v.max(0.0)).sum())
        .collect();
    let max = sums.iter().copied().fold(0.0, f64::max);
    let slot = cols as f64 / parts.len() as f64;
    let w = chart::bar_cells(slot).min(cols);
    let single = parts
        .iter()
        .all(|ps| ps.iter().filter(|(_, v)| *v > 0.0).count() <= 1);
    for (i, ps) in parts.iter().enumerate() {
        if max <= 0.0 || sums[i] <= 0.0 {
            continue;
        }
        let start = (i as f64 * slot + (slot - w as f64) / 2.0).floor().max(0.0) as usize;
        let eighths = ((sums[i] / max) * (rows * 8) as f64).round().max(1.0) as u32;
        let col = chart::column(eighths, rows, ascii);
        // Which part a row is, by the middle of the row.
        let fill_of = |r: usize| {
            let at = (r as f64 + 0.5) * 8.0 / eighths as f64 * sums[i];
            let mut acc = 0.0;
            for (k, (_, v)) in ps.iter().enumerate() {
                acc += v.max(0.0);
                if at <= acc {
                    return chart::fill(k, ascii);
                }
            }
            chart::fill(ps.len().saturating_sub(1), ascii)
        };
        for (r, c) in col.iter().enumerate() {
            let glyph = if single || *c == " " { *c } else { fill_of(r) };
            let end = (start + w).min(cols);
            for cell in &mut grid[rows - 1 - r][start.min(end)..end] {
                *cell = glyph;
            }
        }
    }
    grid.into_iter().map(|r| r.concat()).collect()
}

/// "Where it went" beside Cache health at 100 columns and more; one above the other below.
fn where_and_cache(items: &[Item], p: &mut Page_<'_>) {
    let pal = p.pal;
    let rows: Vec<&Item> = items
        .iter()
        .filter(|i| i.id.starts_with("where:"))
        .collect();
    let cache = find(items, "cache");
    let total: f64 = 100.0;
    let bar_line = |p: &Page_<'_>, i: &Item, name_w: usize| {
        let share = i
            .value
            .rsplit(" · ")
            .next()
            .and_then(|v| v.trim_end_matches(" %").parse::<f64>().ok())
            .filter(|_| i.value.ends_with('%'))
            .unwrap_or(0.0);
        format!(
            "  {:<name_w$}  {}  {}",
            cut(&i.label, name_w, p.ascii),
            chart::hbar(share / total, 12, p.ascii),
            i.value
        )
    };
    if p.w >= 100 {
        let left_w = 50;
        let mut left: Vec<(Option<String>, String)> =
            vec![(None, format!(" {}", words::WHERE_IT_WENT))];
        for i in &rows {
            left.push((Some(i.id.clone()), bar_line(p, i, 15)));
        }
        let mut right: Vec<(Option<String>, String)> = Vec::new();
        if let Some(c) = cache {
            right.push((
                Some(c.id.clone()),
                format!(
                    " {}{:>w$}",
                    c.label,
                    format!("h {}", words::WHAT_IS_THIS),
                    w = p.w.saturating_sub(left_w + 3 + c.label.width() + 2)
                ),
            ));
            right.push((None, format!(" {}", c.value)));
            for l in &c.lines {
                right.push((None, format!(" {l}")));
            }
        }
        let n = left.len().max(right.len());
        let sep = g(p.ascii, "│", "|");
        for k in 0..n {
            let (lid, l) = left.get(k).cloned().unwrap_or((None, String::new()));
            let (rid, r) = right.get(k).cloned().unwrap_or((None, String::new()));
            let lsel = lid.is_some() && lid == p.selected;
            let rsel = rid.is_some() && rid == p.selected;
            let lt = cut(&p.text(&l), left_w, p.ascii);
            let lpad = left_w.saturating_sub(lt.width());
            let lstyle = if lsel {
                pal.selected()
            } else if k == 0 {
                pal.text().add_modifier(Modifier::BOLD)
            } else {
                pal.text()
            };
            let rstyle = if rsel {
                pal.selected()
            } else if k == 0 {
                pal.text().add_modifier(Modifier::BOLD)
            } else {
                pal.muted()
            };
            let rt = cut(&p.text(&r), p.w.saturating_sub(left_w + 2), p.ascii);
            let id = lid.or(rid);
            p.push(
                id.as_deref(),
                vec![
                    Span::styled(lt, lstyle),
                    Span::styled(" ".repeat(lpad), lstyle),
                    Span::styled(sep.to_string(), pal.border()),
                    Span::styled(rt, rstyle),
                ],
            );
        }
        return;
    }
    if let Some(first) = rows.first() {
        let more = rows.len().saturating_sub(1);
        let mut text = format!(
            "{}  {}",
            words::WHERE_IT_WENT,
            bar_line(p, first, 15).trim_start()
        );
        if more > 0 {
            text = format!("{text}   +{more}");
        }
        p.item(&first.id, &text, pal.text());
        for i in rows.iter().skip(1) {
            if p.selected.as_deref() == Some(i.id.as_str()) {
                let l = bar_line(p, i, 15);
                p.item(&i.id, &l, pal.text());
            }
        }
    }
    if let Some(c) = cache {
        let text = format!("{}  {}   h {}", c.label, c.value, words::WHAT_IS_THIS);
        p.item("cache", &text, pal.text());
    }
}

/// "When you work": 7 rows of weeks in five strengths, the months above.
fn calendar(m: &AppModel, item: &Item, p: &mut Page_<'_>) {
    let pal = p.pal;
    let um = &m.usage;
    p.blank();
    p.item(
        &item.id,
        &format!("{}   {}", item.label, item.value),
        pal.text().add_modifier(Modifier::BOLD),
    );
    let Some(sm) = &um.summary else { return };
    let Some(cal) = u::calendar(sm, um.metric, um.query.reprice) else {
        return;
    };
    let weeks = if p.w as u16 >= CALENDAR_W {
        cal.weeks as usize
    } else {
        26
    };
    let skip = cal.weeks as usize - weeks;
    let levels = if p.ascii {
        [" ", ".", ":", "=", "#"]
    } else {
        [" ", "░", "▒", "▓", "█"]
    };
    let mut months = vec![' '; weeks + 6];
    for (c, name) in &cal.months {
        let c = *c as usize;
        if c >= skip {
            for (k, ch) in name.chars().enumerate() {
                if c - skip + 5 + k < months.len() {
                    months[c - skip + 5 + k] = ch;
                }
            }
        }
    }
    p.line(None, &months.into_iter().collect::<String>(), pal.muted());
    for row in 0..7u8 {
        let mut line = String::from(match row {
            0 => " Mon ",
            2 => " Wed ",
            4 => " Fri ",
            _ => "     ",
        });
        for col in skip..cal.weeks as usize {
            let d = cal
                .days
                .iter()
                .find(|d| d.col as usize == col && d.row == row);
            line.push_str(levels[d.map_or(0, |d| d.level as usize).min(4)]);
        }
        p.line(None, &line, pal.accent());
    }
}

/// The table: its controls, its columns as the width allows, its rows.
fn table(m: &AppModel, items: &[Item], p: &mut Page_<'_>) {
    let pal = p.pal;
    let um = &m.usage;
    if let Some(gr) = find(items, "group") {
        let reprice = if um.query.reprice { "[x]" } else { "[ ]" };
        p.ends(
            Some("group"),
            &format!("{}  {}", gr.label, gr.value),
            &format!("{reprice} {}", words::CURRENT_PRICES),
            pal.text(),
        );
    }
    if let Some(f) = find(items, "filters") {
        let parts: Vec<&str> = f.value.split("   ").take(4).collect();
        let v = g(p.ascii, "▾", "v");
        let text = format!(
            "{:<9} {}",
            f.label,
            parts
                .iter()
                .map(|x| format!("{x} {v}"))
                .collect::<Vec<_>>()
                .join("   ")
        );
        p.item("filters", &text, pal.text());
    }
    let Some(sm) = &um.summary else { return };
    let w = p.w;
    let merged = w < 64;
    let show_time = w >= 90;
    let show_requests = w >= 76;
    let per_turn = w >= 110
        && sm
            .rows
            .iter()
            .any(|r| r.totals.turns.is_some_and(|n| n > 0));
    let mut heads: Vec<(&str, usize)> = Vec::new();
    if show_requests {
        heads.push(("Requests", 9));
    }
    if merged {
        heads.push((u::TOKENS_COLUMN, 22));
        heads.push(("Cached", 7));
    } else {
        heads.push(("Input", 12));
        heads.push(("Cached", 8));
        heads.push(("Output", 10));
    }
    if per_turn {
        heads.push((u::PER_TURN_COLUMN, 9));
    }
    if show_time {
        heads.push(("Time", 10));
    }
    heads.push(("Cost", 16));
    let fixed: usize = heads.iter().map(|(_, n)| n + 1).sum();
    let name_w = w.saturating_sub(fixed + 4).max(8);
    let mut head = format!("   {:<name_w$}", "Name");
    for (h, n) in &heads {
        head.push_str(&format!(" {h:>n$}"));
    }
    p.line(None, &head, pal.muted());
    let rows = um.rows();
    for r in rows {
        let id = format!("row:{}", r.key);
        let cells = u::row_cells(&r.totals, r.billing, um.query.reprice, merged);
        let cell = |c: &str| {
            cells
                .iter()
                .find(|x| x.column == c)
                .map(|x| x.text.clone())
                .unwrap_or_default()
        };
        let mut text = format!("  {:<name_w$}", cut(&r.label, name_w, p.ascii));
        for (h, n) in &heads {
            let v = match *h {
                "Per turn" => u::per_turn_cell(&r.totals),
                h => cell(h),
            };
            text.push_str(&format!(" {:>n$}", cut(&v, *n, p.ascii)));
        }
        if let Some(t) = find(items, &id).and_then(|i| i.tag.clone()) {
            text.push_str(&format!("  {t}"));
        }
        p.item(&id, &text, pal.text());
    }
    if find(items, "more").is_some() {
        p.item("more", &format!("  ( {} )", words::SHOW_MORE), pal.text());
    }
}

// ---------------------------------------------------------------------------------------
// A session's requests
// ---------------------------------------------------------------------------------------

fn session(m: &AppModel, items: &[Item], p: &mut Page_<'_>, _height: u16) {
    let pal = p.pal;
    let um = &m.usage;
    if let Some(b) = find(items, "back") {
        p.item(
            "back",
            &format!("{}    {}", b.label, b.value),
            pal.text().add_modifier(Modifier::BOLD),
        );
        for l in &b.lines {
            p.line(None, &format!("   {l}"), pal.muted());
        }
    }
    if let Some(r) = find(items, "resume") {
        let note = r.lines.first().cloned().unwrap_or_default();
        let text = if p.w >= 100 {
            format!("  ( {} )    {note}", r.value)
        } else {
            format!("  ( {} )", r.value)
        };
        p.item("resume", &text, pal.text());
    }
    p.blank();
    let Some(page) = &um.records else {
        if let Some(l) = find(items, "loading") {
            p.line(None, &format!(" {}", l.label), pal.muted());
        }
        return;
    };
    // The waterfall: a line a request, oldest first, a bar of four fills.
    let wf = find(items, "waterfall");
    let legend = if p.w >= 100 {
        [
            BarPart::Cached,
            BarPart::Fresh,
            BarPart::CacheWrite,
            BarPart::Output,
        ]
        .iter()
        .enumerate()
        .map(|(k, b)| format!("{} {}", chart::fill(k, p.ascii), b.label()))
        .chain(std::iter::once(format!("! {}", BarPart::Flag.label())))
        .collect::<Vec<_>>()
        .join("  ")
    } else {
        format!(
            "{} cached  {} uncached input  {} cache writes  {} output  ! missed",
            chart::fill(0, p.ascii),
            chart::fill(1, p.ascii),
            chart::fill(2, p.ascii),
            chart::fill(3, p.ascii)
        )
    };
    let title = wf.map(|w| w.label.clone()).unwrap_or_default();
    p.line(None, &format!(" {title:<10} {legend}"), pal.text());
    let shown = u::waterfall_records(&page.records);
    let max = shown.iter().map(|r| total(r)).max().unwrap_or(1).max(1);
    let time_w = if p.w >= 100 { 7 } else { 0 };
    let bar_w = p.w.saturating_sub(22 + time_w).max(4);
    for (n, r) in shown.iter().enumerate() {
        let u_ = &r.usage;
        let parts = [u_.cache_read, u_.input, u_.cache_write, u_.output];
        let width = ((total(r) as f64 / max as f64) * bar_w as f64)
            .round()
            .max(1.0) as usize;
        let cells = chart::shares(&parts, total(r), width);
        let mut bar = String::new();
        for (k, c) in cells.iter().enumerate() {
            bar.push_str(&chart::fill(k, p.ascii).repeat(*c));
        }
        let miss = if r.missed_cache() { "!" } else { " " };
        let cells_r = u::request_cells(r, m.clock.utc_offset);
        let time = if time_w > 0 {
            format!("{:<7}", cells_r.time)
        } else {
            String::new()
        };
        p.line(
            None,
            &format!(
                "  {miss}{:>2} {:<11}{time}{bar}",
                n + 1,
                cut(&cells_r.kind, 11, p.ascii)
            ),
            pal.accent(),
        );
    }
    if let Some(w) = wf {
        p.line(None, &format!("   {}", w.value), pal.muted());
    }
    p.blank();
    requests(m, &page.records, items, p);
    if find(items, "earlier").is_some() {
        p.item(
            "earlier",
            &format!("  ( {} )", words::SHOW_EARLIER),
            pal.text(),
        );
    }
}

fn total(r: &UsageRecord) -> u64 {
    let u_ = &r.usage;
    u_.cache_read + u_.input + u_.cache_write + u_.output
}

/// The requests in `REQUEST_COLUMNS`: columns with no value leave, and as the width
/// narrows Retries, Reasoning, Speed, First token and Took go, in that order.
fn requests(m: &AppModel, records: &[UsageRecord], items: &[Item], p: &mut Page_<'_>) {
    let pal = p.pal;
    let cells: Vec<u::RequestCells> = records
        .iter()
        .map(|r| u::request_cells(r, m.clock.utc_offset))
        .collect();
    let widths: Vec<(&str, usize)> = u::REQUEST_COLUMNS
        .iter()
        .map(|c| {
            let w = cells
                .iter()
                .map(|x| {
                    x.by_column()
                        .iter()
                        .find(|(k, _)| k == c)
                        .map_or(0, |(_, v)| v.width())
                })
                .max()
                .unwrap_or(0);
            (*c, w.max(c.width()))
        })
        .filter(|(c, _)| {
            cells
                .iter()
                .any(|x| x.by_column().iter().any(|(k, v)| k == c && !v.is_empty()))
        })
        .collect();
    let mut cols = widths;
    for drop in ["Retries", "Reasoning", "Speed", "First token", "Took"] {
        let need: usize = cols.iter().map(|(_, w)| w + 2).sum::<usize>() + 3;
        if need <= p.w {
            break;
        }
        cols.retain(|(c, _)| *c != drop);
    }
    let left = |c: &str| matches!(c, "Time" | "Kind" | "Model");
    let fmt_row = |vals: &dyn Fn(&str) -> String| {
        let mut s = String::from("  ");
        for (c, w) in &cols {
            let v = vals(c);
            if left(c) {
                s.push_str(&format!(" {v:<w$} "));
            } else {
                s.push_str(&format!(" {v:>w$} "));
            }
        }
        s
    };
    p.line(None, &fmt_row(&|c: &str| c.to_string()), pal.muted());
    for (n, x) in cells.iter().enumerate() {
        let id = format!("req:{n}");
        let text = fmt_row(&|c: &str| {
            x.by_column()
                .iter()
                .find(|(k, _)| *k == c)
                .map(|(_, v)| v.to_string())
                .unwrap_or_default()
        });
        let _ = items;
        p.item(&id, &text, pal.text());
    }
}

// ---------------------------------------------------------------------------------------
// Prices
// ---------------------------------------------------------------------------------------

fn prices_box(
    s: &mut Screen,
    items: &[Item],
    f: &mut Frame,
    area: Rect,
    pal: &Palette,
    chrome: &Chrome,
) {
    let a = chrome.ascii;
    let w = area.width.saturating_sub(4).min(64);
    let h = area.height.saturating_sub(2).clamp(3, 22);
    let r = Rect::new(
        area.x + area.width.saturating_sub(w) / 2,
        area.y + area.height.saturating_sub(h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    let block = Block::new()
        .borders(Borders::ALL)
        .title(format!(" {} ", words::PRICES.trim_end_matches('…')))
        .style(pal.surface())
        .border_style(pal.border());
    let inner = block.inner(r);
    f.render_widget(block, r);
    let iw = inner.width as usize;
    let mut lines: Vec<(Option<String>, String, Style)> = Vec::new();
    for item in items {
        match item.id.as_str() {
            "prices.head" | "loading" => {
                lines.push((None, item.label.clone(), pal.text()));
                lines.push((None, String::new(), pal.text()));
            }
            id if id.starts_with("problem:") => lines.push((
                Some(item.id.clone()),
                format!("! {}", item.label),
                pal.warning(),
            )),
            id if id.starts_with("price:") => {
                lines.push((Some(item.id.clone()), item.label.clone(), pal.text()));
                for l in &item.lines {
                    lines.push((None, format!("  {l}"), pal.muted()));
                }
            }
            "update" => {
                lines.push((None, String::new(), pal.text()));
                let mut t = format!("( {} )", item.value);
                if let Some(d) = &item.disabled {
                    t = format!("{t}   {d}");
                }
                let style = if item.disabled.is_some() {
                    pal.disabled()
                } else {
                    pal.text()
                };
                lines.push((Some(item.id.clone()), t, style));
                for l in &item.lines {
                    lines.push((None, l.clone(), pal.muted()));
                }
                lines.push((None, String::new(), pal.text()));
                lines.push((
                    None,
                    format!(
                        "{} scroll · u {} · Esc Close",
                        g(a, "↑↓", "up/down"),
                        terminal_words::CHECK_PRICES
                    ),
                    pal.muted(),
                ));
            }
            _ => {}
        }
    }
    // Keep the selected row in view.
    let ih = inner.height as usize;
    let sel = s
        .selected
        .as_ref()
        .and_then(|id| lines.iter().position(|(i, _, _)| i.as_ref() == Some(id)))
        .unwrap_or(0);
    let top = sel.saturating_sub(ih.saturating_sub(3));
    for (n, (id, text, style)) in lines.iter().skip(top).take(ih).enumerate() {
        let on = id.is_some() && *id == s.selected;
        let t = if a { chart::ascii(text) } else { text.clone() };
        let rect = Rect::new(inner.x, inner.y + n as u16, inner.width, 1);
        let style = if on { pal.selected() } else { *style };
        f.render_widget(
            Paragraph::new(cut(&format!(" {t}"), iw, a)).style(style),
            rect,
        );
        if let Some(id) = id {
            s.hit.rows.push((rect, id.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_columns_fill_their_cells_with_a_fill_a_part() {
        let parts = vec![
            vec![(BarPart::Group(0), 2.0), (BarPart::Group(1), 2.0)],
            vec![(BarPart::Group(0), 1.0)],
        ];
        let c = columns(&parts, 10, 4, false);
        assert_eq!(c.len(), 4);
        assert!(c.iter().all(|r| r.width() == 10));
        let all = c.concat();
        assert!(all.contains('█') && all.contains('▓'), "{c:#?}");
        let ascii = columns(&parts, 10, 4, true).concat();
        assert!(ascii.contains('#') && ascii.contains('='), "{ascii}");
    }
}
