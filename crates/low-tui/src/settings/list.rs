//! A page's items as lines (plan-tui-settings 2.6): the window that keeps the selected row
//! in view with one row of context, its "above" and "more" lines, the selection, and where
//! the terminal's cursor goes.

use super::shell::{cut, g, wrap};
use super::{Chrome, Popup, Screen, editors, widgets};
use crate::style::Palette;
use low_types::Level;
use low_view::app::terminal::Editor;
use low_view::app::terminal::{Item, Kind};
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// One drawn line: its text parts, and the item it belongs to (selected as one).
struct Row {
    item: Option<usize>,
    /// The label part and the right part (value, tag), and the mark.
    left: String,
    right: String,
    mark: &'static str,
    style: Style,
    /// The label's column, for the cursor.
    at: u16,
    /// A line drawn in its own colours (the theme preview), in place of the parts.
    rich: Vec<Span<'static>>,
    /// The caret's column in `right`, on a field's row.
    caret: Option<usize>,
}

/// The value as drawn: the words with the marks of its kind.
pub(crate) fn value(item: &Item, ascii: bool) -> String {
    let v = &item.value;
    match item.kind {
        Kind::Toggle(true) => format!("[x] {v}"),
        Kind::Toggle(false) => format!("[ ] {v}"),
        Kind::Choice => format!("{v} {}", g(ascii, "▾", "v")),
        Kind::Button if !v.is_empty() => format!("( {v} )"),
        Kind::Link if v.is_empty() => g(ascii, "›", ">").to_string(),
        Kind::Link => format!("{v} {}", g(ascii, "›", ">")),
        _ => v.clone(),
    }
}

/// The label as drawn: a radio's mark, "+ " before an add.
fn label(item: &Item, ascii: bool) -> String {
    match item.kind {
        Kind::Radio(true) => format!("{} {}", g(ascii, "(•)", "(*)"), item.label),
        Kind::Radio(false) => format!("( ) {}", item.label),
        Kind::AddEntry => format!("+ {}", item.label),
        _ => item.label.clone(),
    }
}

fn rows_of(s: &Screen, items: &[Item], width: usize, pal: &Palette, ascii: bool) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let indent = match item.kind {
            Kind::Heading | Kind::Banner(_) => 1,
            _ => 3 + 2 * usize::from(item.depth),
        };
        match item.kind {
            Kind::Heading => {
                if !out.is_empty() {
                    out.push(blank());
                }
                out.push(Row {
                    item: None,
                    left: format!(" {}", item.label),
                    right: String::new(),
                    mark: "",
                    style: pal.text().add_modifier(Modifier::BOLD),
                    at: 1,
                    rich: Vec::new(),
                    caret: None,
                });
                continue;
            }
            Kind::Text => {
                for l in wrap(&item.label, width.saturating_sub(indent + 2)) {
                    out.push(Row {
                        item: None,
                        left: format!("{}{l}", " ".repeat(indent)),
                        right: String::new(),
                        mark: "",
                        style: pal.muted(),
                        at: 0,
                        rich: Vec::new(),
                        caret: None,
                    });
                }
                continue;
            }
            Kind::Banner(level) => {
                let (glyph, style) = match level {
                    // A file that does not parse is a warning's `!`; a write that failed `✗`.
                    Level::Error if item.id == "!parse" => ("!", pal.error()),
                    Level::Error => (g(ascii, "✗", "x"), pal.error()),
                    Level::Warn => ("!", pal.warning()),
                    Level::Info => ("i", pal.accent()),
                };
                let text = match item.id.as_str() {
                    "!error" => format!("{}   {DISMISS}", item.label),
                    "!parse" => match parse_line(&item.label) {
                        Some(n) => format!("{}   e opens config.toml at line {n}", item.label),
                        None => format!("{}   e opens config.toml", item.label),
                    },
                    _ => item.label.clone(),
                };
                for (n, l) in wrap(&text, width.saturating_sub(5)).into_iter().enumerate() {
                    out.push(Row {
                        item: (n == 0).then_some(i),
                        left: if n == 0 {
                            format!(" {glyph} {l}")
                        } else {
                            format!("   {l}")
                        },
                        right: String::new(),
                        mark: "",
                        style,
                        at: 3,
                        rich: Vec::new(),
                        caret: None,
                    });
                }
                out.push(blank());
                continue;
            }
            _ => {}
        }
        let mut right = value(item, ascii);
        let mut caret = None;
        let mut under: Vec<String> = Vec::new();
        match &s.popup {
            Some(Popup::Field {
                line,
                item: on,
                editor,
                pick: None,
            }) if on.id == item.id => {
                let unit = match editor {
                    Editor::Number { unit, .. } if !unit.is_empty() => format!(" {unit}"),
                    _ => String::new(),
                };
                // The field takes what the label leaves of the row, and scrolls inside it.
                let left_w = 2 + indent.saturating_sub(2) + label(item, ascii).width();
                let room = width
                    .saturating_sub(2 + left_w + 1 + 4 + unit.width())
                    .max(8);
                let (text, at) = editors::field_view(line, room, ascii);
                right = format!("{text}{unit}");
                caret = Some(at);
            }
            Some(Popup::Chord { item: on }) if on.id == item.id => {
                right = format!("{}…", words::PRESS_KEYS);
            }
            Some(Popup::Secret {
                item: on,
                help,
                key,
            }) if on.id == item.id => {
                under =
                    editors::secret_lines("", help, key, width.saturating_sub(indent + 3), ascii);
            }
            Some(Popup::Form {
                item: on,
                fields,
                lines,
                secret,
                at,
            }) if on.id == item.id => {
                under = editors::form_lines(fields, lines, secret, *at, ascii);
            }
            _ => {}
        }
        if let Kind::Progress(fill) = item.kind {
            let bar = match fill {
                Some(f) => format!("{} {:>3.0} %", widgets::bar(f, 10, ascii), f * 100.0),
                None => g(ascii, "◌", "~").to_string(),
            };
            right = if right.is_empty() {
                bar
            } else {
                format!("{bar}  {right}")
            };
        }
        if let Some(tag) = &item.tag {
            right = format!("{right}   {tag}");
        }
        // Typed text (a pasted link in a search) and a tag can be any length: cut them, so
        // the row's label stays.
        if caret.is_none() && (item.kind == Kind::TextValue || item.tag.is_some()) {
            let left_w = 2 + indent.saturating_sub(2) + label(item, ascii).width();
            let max = width.saturating_sub(2 + left_w + 1).max(8);
            if right.width() > max {
                right = cut(&right, max, ascii);
            }
        }
        let mark = if item.marks.failed {
            g(ascii, "✗", "x")
        } else if item.marks.pending {
            "~"
        } else if item.marks.changed {
            g(ascii, "●", "*")
        } else {
            ""
        };
        let style = if item.disabled.is_some() {
            pal.disabled()
        } else {
            pal.text()
        };
        let dot = if item.disabled.is_some() {
            g(ascii, "·", ".")
        } else {
            " "
        };
        let lead = format!(" {dot}{}", " ".repeat(indent.saturating_sub(2)));
        out.push(Row {
            item: Some(i),
            left: format!("{lead}{}", label(item, ascii)),
            right,
            mark,
            style,
            at: indent as u16,
            rich: Vec::new(),
            caret,
        });
        for l in &item.lines {
            out.push(Row {
                item: Some(i),
                left: format!("{}{l}", " ".repeat(indent + 2)),
                right: String::new(),
                mark: "",
                style: pal.muted(),
                at: 0,
                rich: Vec::new(),
                caret: None,
            });
        }
        for l in under {
            out.push(Row {
                item: Some(i),
                left: format!("{}{l}", " ".repeat(indent + 2)),
                right: String::new(),
                mark: "",
                style: editors::field_style(pal),
                at: 0,
                rich: Vec::new(),
                caret: None,
            });
        }
    }
    // Appearance: the theme under the cursor, drawn in its own colours under the list.
    if let Some(name) = s
        .selected
        .as_deref()
        .and_then(|id| id.strip_prefix("theme#"))
        && s.focus != super::Focus::Search
    {
        let theme = s
            .model
            .settings
            .themes
            .iter()
            .find(|t| t.name == name)
            .cloned()
            .or_else(|| low_view::theme::builtin(name));
        if let Some(theme) = theme {
            out.push(blank());
            for spans in widgets::preview(&theme, ascii) {
                let mut rich = vec![Span::raw("   ")];
                rich.extend(spans);
                out.push(Row { rich, ..blank() });
            }
        }
    }
    out
}

// Words kept in `low_view::words::NEW` (plan-tui-settings 4.4).
use low_view::words::DISMISS;

/// The line a parse error names ("… at line 14, column 9 …").
pub(crate) fn parse_line(error: &str) -> Option<u32> {
    let rest = &error[error.find("line ")? + 5..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// The first row drawn, so that the selected item's lines and a row of context on each
/// side are in view, below the "above" line and over the "more" line.
fn window(rows: &[Row], selected: Option<usize>, top: usize, h: usize) -> usize {
    let n = rows.len();
    if n <= h {
        return 0;
    }
    let max_top = n - h;
    let mut top = top.min(max_top);
    if let Some(sel) = selected
        && let Some(first) = rows.iter().position(|r| r.item == Some(sel))
    {
        let last = rows
            .iter()
            .rposition(|r| r.item == Some(sel))
            .unwrap_or(first);
        // What shows between the two marker lines when both are there.
        let shown = |top: usize| {
            let lo = if top > 0 { top + 1 } else { top };
            let hi = if top + h < n { top + h - 1 } else { top + h };
            (lo, hi)
        };
        let (lo, _) = shown(top);
        if first < lo + 1 {
            top = first.saturating_sub(2).min(max_top);
            if top == 1 {
                top = 0;
            }
        }
        let want_last = (last + 1).min(n - 1);
        let (_, hi) = shown(top);
        if want_last >= hi {
            // Move down until the item and its context are above the "more" line.
            while top < max_top && shown(top).1 <= want_last {
                top += 1;
            }
            // Never past the item's first line.
            while top > 0 && shown(top).0 > first.saturating_sub(1) {
                top -= 1;
            }
        }
    }
    top
}

fn blank() -> Row {
    Row {
        item: None,
        left: String::new(),
        right: String::new(),
        mark: "",
        style: Style::new(),
        at: 0,
        rich: Vec::new(),
        caret: None,
    }
}

pub(crate) fn draw(
    s: &mut Screen,
    items: &[Item],
    f: &mut Frame,
    area: Rect,
    pal: &Palette,
    chrome: &Chrome,
) {
    let w = area.width as usize;
    let h = area.height as usize;
    if w < 4 || h == 0 {
        return;
    }
    let rows = rows_of(s, items, w, pal, chrome.ascii);
    let selected = s
        .selected
        .as_ref()
        .and_then(|id| items.iter().position(|i| &i.id == id));
    let rows_focus = s.focus != super::Focus::Nav;
    // The selected item stays in view with one row of context; the first and last rows
    // say what is hidden ("↑ 6 above", "↓ 12 more") when something is, so they count as
    // hidden too.
    s.top = window(&rows, selected, s.top, h);
    let above = if s.top > 0 { s.top + 1 } else { 0 };
    let below = rows.len().saturating_sub(s.top + h);
    let below = if below > 0 { below + 1 } else { 0 };
    let bar = g(chrome.ascii, "▌", ">");
    for (n, row) in rows.iter().skip(s.top).take(h).enumerate() {
        let y = area.y + n as u16;
        let rect = Rect::new(area.x, y, area.width, 1);
        if n == 0 && above > 0 {
            let t = format!("   {} {above} above", g(chrome.ascii, "↑", "^"));
            f.render_widget(Paragraph::new(t).style(pal.muted()), rect);
            continue;
        }
        if n + 1 == h && below > 0 {
            let t = format!("   {} {below} more", g(chrome.ascii, "↓", "v"));
            f.render_widget(Paragraph::new(t).style(pal.muted()), rect);
            continue;
        }
        if !row.rich.is_empty() {
            f.render_widget(Paragraph::new(Line::from(row.rich.clone())), rect);
            continue;
        }
        let on = row.item.is_some() && row.item == selected;
        let first = on && rows.iter().position(|r| r.item == row.item) == Some(s.top + n);
        let mut left = row.left.clone();
        if first {
            left.replace_range(0..left.chars().next().map_or(0, char::len_utf8), bar);
        }
        let mark_w = 2;
        let right_w = row.right.width();
        let room = w.saturating_sub(mark_w);
        // A line with nothing at its right may run to the mark's column.
        let left_room = if right_w == 0 && row.mark.is_empty() {
            w.saturating_sub(1)
        } else {
            room.saturating_sub(right_w + 1)
        };
        let left = cut(&left, left_room.max(1), chrome.ascii);
        let left_w = left.width();
        let pad = room.saturating_sub(left_w + right_w);
        let right = cut(&row.right, room.saturating_sub(left_w), chrome.ascii);
        let mark = format!("{:>2}", row.mark);
        let style = if first && rows_focus {
            pal.selected()
        } else {
            row.style
        };
        let line = Line::from(vec![
            Span::styled(left, style),
            Span::styled(" ".repeat(pad), style),
            Span::styled(right, style),
            Span::styled(mark, pal.accent()),
        ]);
        f.render_widget(Paragraph::new(line), rect);
        if let Some(i) = row.item {
            s.hit.rows.push((rect, items[i].id.clone()));
        }
        if first && rows_focus && s.popup.is_none() {
            s.cursor = Some((area.x + row.at, y));
        }
        // A field's caret, for a screen reader.
        if let Some(c) = row.caret {
            s.cursor = Some((area.x + (left_w + pad + c) as u16, y));
        }
    }
}
