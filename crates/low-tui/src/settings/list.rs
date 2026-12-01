//! A page's items as lines (plan-tui-settings 2.6): the window that keeps the selected row
//! in view with one row of context, its "above" and "more" lines, the selection, and where
//! the terminal's cursor goes.

use super::shell::{cut, g, wrap};
use super::{Chrome, Popup, Screen};
use crate::style::Palette;
use low_types::Level;
use low_view::app::terminal::{Item, Kind};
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
                });
                continue;
            }
            Kind::Text => {
                for l in wrap(&item.label, width.saturating_sub(indent + 1)) {
                    out.push(Row {
                        item: None,
                        left: format!("{}{l}", " ".repeat(indent)),
                        right: String::new(),
                        mark: "",
                        style: pal.muted(),
                        at: 0,
                    });
                }
                continue;
            }
            Kind::Banner(level) => {
                let (glyph, style) = match level {
                    Level::Error => (g(ascii, "✗", "x"), pal.error()),
                    Level::Warn => ("!", pal.warning()),
                    Level::Info => (g(ascii, "◆", "!"), pal.accent()),
                };
                for (n, l) in wrap(&item.label, width.saturating_sub(4))
                    .into_iter()
                    .enumerate()
                {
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
                    });
                }
                out.push(blank());
                continue;
            }
            _ => {}
        }
        let mut right = value(item, ascii);
        if let Some(Popup::Field { text, item: on, .. }) = &s.popup
            && on.id == item.id
        {
            right = format!("[ {text}{} ]", g(ascii, "▏", "|"));
        }
        if let Some(tag) = &item.tag {
            right = format!("{right}   {tag}");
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
        });
        for l in &item.lines {
            out.push(Row {
                item: Some(i),
                left: format!("{}{l}", " ".repeat(indent + 2)),
                right: String::new(),
                mark: "",
                style: pal.muted(),
                at: 0,
            });
        }
    }
    out
}

fn blank() -> Row {
    Row {
        item: None,
        left: String::new(),
        right: String::new(),
        mark: "",
        style: Style::new(),
        at: 0,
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
    // The selected item's first line stays in view, with one row of context.
    if let Some(sel) = selected
        && let Some(line) = rows.iter().position(|r| r.item == Some(sel))
    {
        if line < s.top + 1 {
            s.top = line.saturating_sub(1);
        } else if line + 2 > s.top + h {
            s.top = (line + 2).saturating_sub(h);
        }
    }
    s.top = s.top.min(rows.len().saturating_sub(h.min(rows.len())));
    let above = s.top;
    let below = rows.len().saturating_sub(s.top + h);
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
        let on = row.item.is_some() && row.item == selected;
        let first = on && rows.iter().position(|r| r.item == row.item) == Some(s.top + n);
        let mut left = row.left.clone();
        if first {
            left.replace_range(0..left.chars().next().map_or(0, char::len_utf8), bar);
        }
        let mark_w = 2;
        let right_w = row.right.width();
        let room = w.saturating_sub(mark_w);
        let left = cut(&left, room.saturating_sub(right_w + 1).max(1), chrome.ascii);
        let pad = room.saturating_sub(left.width() + right_w);
        let right = cut(&row.right, room.saturating_sub(left.width()), chrome.ascii);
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
    }
}
