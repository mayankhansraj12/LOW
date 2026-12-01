//! Boxes over the rows (plan-tui-settings 2.9): a confirmation (`y` confirms, any other key
//! cancels), the keys of the screen, and a box of long text that scrolls (a log, the
//! diagnostics, everything about a row).

use super::Chrome;
use super::shell::{cut, g, wrap};
use crate::style::Palette;
use low_view::app::terminal::Confirm;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

/// The keys of the screen, for `?` and F1: a key and what it does, then the marks.
pub(crate) const KEYS: &[(&str, &str)] = &[
    ("↑ ↓  PgUp PgDn  Home End", "move"),
    ("→ or Enter", "open a section, change a row"),
    ("← or Esc", "back: popup, page, list, chat"),
    ("Tab  Shift+Tab", "next and previous part"),
    ("[  ]", "previous and next section"),
    ("Space", "switch a toggle"),
    ("r", "reset the row to its default"),
    ("s", "scope: yours, the project's for you alone"),
    ("e", "open the file in your editor"),
    ("i", "everything about the row"),
    ("/", "search every setting"),
    ("F5", "read everything again"),
    ("q", "close Settings"),
];

/// The marks, after the keys.
pub(crate) const MARKS: &[(&str, &str)] = &[
    ("●", "changed from the default"),
    ("·", "cannot be changed here (the foot says why)"),
    ("~", "being saved"),
    ("✗", "not saved (the foot says why)"),
];

/// The title of the keys' box.
pub(crate) const KEYS_TITLE: &str = "Keys in Settings";

/// What any key does in a box of text.
pub(crate) const ANY_KEY: &str = "any key closes";

/// The keys' box as lines, `width` cells wide.
pub(crate) fn keys_lines(width: usize, ascii: bool) -> Vec<String> {
    let col: usize = 27;
    let mut out: Vec<String> = KEYS
        .iter()
        .map(|(k, what)| {
            let k = if ascii {
                k.replace("↑ ↓", "up down")
                    .replace('→', "right")
                    .replace('←', "left")
            } else {
                k.to_string()
            };
            let pad = col.saturating_sub(k.width()).max(1);
            cut(&format!("{k}{:pad$}{what}", ""), width, ascii)
        })
        .collect();
    out.push(String::new());
    out.push("Marks".into());
    for (m, what) in MARKS {
        let m = match *m {
            "●" => g(ascii, "●", "*"),
            "·" => g(ascii, "·", "."),
            "✗" => g(ascii, "✗", "x"),
            other => other,
        };
        out.push(cut(&format!("{m}  {what}"), width, ascii));
    }
    out
}

/// A box with the title in its top edge, at `r`; returns its inside.
fn boxed(f: &mut Frame, r: Rect, title: &str, pal: &Palette, ascii: bool) -> Rect {
    f.render_widget(Clear, r);
    let mut block = Block::new()
        .borders(Borders::ALL)
        .style(pal.surface())
        .border_style(pal.border());
    if !title.is_empty() {
        let edge = g(ascii, "─", "-");
        let room = r.width.saturating_sub(5) as usize;
        block = block.title(format!("{edge} {} ", cut(title, room, ascii)));
    }
    let inner = block.inner(r);
    f.render_widget(block, r);
    inner
}

/// The confirmation: a box near the row it is about (`anchor`), the question in its top
/// edge, what happens inside, then `y {verb}` and "any other key cancels".
pub(crate) fn confirm(
    f: &mut Frame,
    area: Rect,
    anchor: Option<u16>,
    c: &Confirm,
    verb: &str,
    pal: &Palette,
    chrome: &Chrome,
) -> Rect {
    let ascii = chrome.ascii;
    let keys = format!("y {verb}      any other key cancels");
    let max = area.width.saturating_sub(4).min(60) as usize;
    let detail = c
        .detail
        .as_ref()
        .map(|d| wrap(d, max.saturating_sub(2)))
        .unwrap_or_default();
    let inner_w = detail
        .iter()
        .map(|l| l.width() + 1)
        .chain([keys.width() + 2, c.question.width() + 4])
        .max()
        .unwrap_or(20)
        .min(max);
    let w = inner_w as u16 + 2;
    let h = (detail.len() as u16 + 4).min(area.height);
    let x = area.x + 7.min(area.width.saturating_sub(w));
    // Under the row, past the block's first line under it; else above the row.
    let y = match anchor {
        Some(ay) if ay + 3 + h <= area.y + area.height => ay + 3,
        Some(ay) if ay + 1 + h <= area.y + area.height => ay + 1,
        Some(ay) if ay >= area.y + h => ay - h,
        _ => area.y + area.height.saturating_sub(h) / 2,
    };
    let r = Rect::new(x, y, w.min(area.width), h);
    let inner = boxed(f, r, &c.question, pal, ascii);
    let mut lines = detail;
    lines.push(String::new());
    lines.push(keys);
    for (i, l) in lines.iter().enumerate().take(inner.height as usize) {
        let style = if i + 1 == lines.len() {
            pal.text().add_modifier(Modifier::BOLD)
        } else {
            pal.text()
        };
        f.render_widget(
            Paragraph::new(cut(&format!(" {l}"), inner.width as usize, ascii)).style(style),
            Rect::new(inner.x, inner.y + i as u16, inner.width, 1),
        );
    }
    r
}

/// A box of text over the rows: its lines from `top`, and "any key closes" at its foot
/// (with "↑ ↓ scroll" when it is longer than the box). Returns the box and the lines it
/// shows, for PgUp and PgDn.
pub(crate) fn text(
    f: &mut Frame,
    area: Rect,
    title: &str,
    lines: &[String],
    top: usize,
    pal: &Palette,
    chrome: &Chrome,
) -> (Rect, usize) {
    let ascii = chrome.ascii;
    let longest = lines.iter().map(|l| l.width() + 2).max().unwrap_or(10);
    let w = (longest.max(title.width() + 6).max(30) as u16 + 2).min(area.width.saturating_sub(1));
    let h = (lines.len() as u16 + 4).min(area.height);
    let r = Rect::new(
        area.x + area.width.saturating_sub(w).div_ceil(2),
        area.y + area.height.saturating_sub(h) / 2,
        w,
        h,
    );
    let inner = boxed(f, r, title, pal, ascii);
    let room = inner.height.saturating_sub(2) as usize;
    let top = top.min(lines.len().saturating_sub(room));
    for (i, l) in lines.iter().skip(top).take(room).enumerate() {
        f.render_widget(
            Paragraph::new(cut(&format!(" {l}"), inner.width as usize, ascii)).style(pal.text()),
            Rect::new(inner.x, inner.y + i as u16, inner.width, 1),
        );
    }
    let foot = if lines.len() > room {
        format!(
            " {} scroll · {}",
            g(ascii, "↑↓", "up/down"),
            ANY_KEY.replace("any key", "any other key")
        )
    } else {
        format!(" {ANY_KEY}")
    };
    if inner.height > 0 {
        f.render_widget(
            Paragraph::new(cut(&foot, inner.width as usize, ascii)).style(pal.muted()),
            Rect::new(inner.x, inner.y + inner.height - 1, inner.width, 1),
        );
    }
    (r, room)
}
