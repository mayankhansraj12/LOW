//! The inspector at 100 columns and more, and the `i` box: everything about the selected
//! item, always in the same order (plan-tui-settings 2.6): the title, the help, what is
//! being typed and what is wrong with it, the facts, the letters, the notes.

use super::Chrome;
use super::shell::{cut, g, wrap};
use crate::style::Palette;
use low_view::app::terminal::Detail;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

/// The width of a fact's name: "Stored in  ".
const NAME: usize = 11;

/// The detail as lines of `width` cells: the title, the help, the facts, the letters and
/// the notes. A fact's value wraps; a line with no name (a file's key under "Stored in")
/// is cut instead, since it is one key.
pub(crate) fn lines(d: &Detail, width: usize) -> Vec<String> {
    lines_with(d, None, width, false)
}

fn lines_with(
    d: &Detail,
    typing: Option<(String, Option<String>)>,
    width: usize,
    ascii: bool,
) -> Vec<String> {
    let mut out = vec![d.title.clone()];
    out.extend(wrap(&d.help, width));
    if let Some((text, problem)) = typing {
        out.push(String::new());
        out.push(format!("{:<NAME$}{text}", "Typing"));
        if let Some(p) = problem {
            out.extend(wrap(&format!("{} {p}", g(ascii, "✗", "x")), width));
        }
    }
    if !d.facts.is_empty() {
        out.push(String::new());
        let room = width.saturating_sub(NAME).max(8);
        for (name, value) in &d.facts {
            if name.is_empty() {
                out.push(format!("{:NAME$}{}", "", cut(value, room, ascii)));
                continue;
            }
            let mut parts = wrap(value, room).into_iter();
            out.push(format!("{name:<NAME$}{}", parts.next().unwrap_or_default()));
            out.extend(parts.map(|p| format!("{:NAME$}{p}", "")));
        }
    }
    if !d.acts.is_empty() {
        out.push(String::new());
        let key_w = d
            .acts
            .iter()
            .map(|a| key(a.key).width())
            .max()
            .unwrap_or(1)
            .max(1);
        for a in &d.acts {
            let k = key(a.key);
            let pad = NAME.max(key_w + 2);
            let mut parts = wrap(&a.label, width.saturating_sub(pad).max(8)).into_iter();
            out.push(format!("{k:<pad$}{}", parts.next().unwrap_or_default()));
            out.extend(parts.map(|p| format!("{:pad$}{p}", "")));
        }
    }
    if !d.notes.is_empty() {
        for n in &d.notes {
            out.push(String::new());
            out.extend(wrap(n, width));
        }
    }
    out
}

/// How a letter is named: Enter, Space, or the letter.
fn key(c: char) -> String {
    match c {
        '\n' => "Enter".into(),
        ' ' => "Space".into(),
        c => c.to_string(),
    }
}

pub(crate) fn draw(
    d: &Detail,
    typing: Option<(String, Option<String>)>,
    f: &mut Frame,
    area: Rect,
    pal: &Palette,
    chrome: &Chrome,
) {
    let w = area.width.saturating_sub(1) as usize;
    let shown = lines_with(d, typing, w, chrome.ascii);
    for (n, l) in shown.iter().take(area.height as usize).enumerate() {
        let style = if n == 0 {
            pal.text().add_modifier(Modifier::BOLD)
        } else if l.starts_with('✗') || l.starts_with("x ") {
            pal.error()
        } else {
            pal.text()
        };
        let r = Rect::new(area.x, area.y + n as u16, area.width, 1);
        f.render_widget(
            Paragraph::new(format!(" {}", cut(l, w, chrome.ascii))).style(style),
            r,
        );
    }
}
