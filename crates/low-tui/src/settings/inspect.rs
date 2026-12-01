//! The inspector at 100 columns and more, and the `i` box: everything about the selected
//! item, always in the same order (plan-tui-settings 2.6).

use super::Chrome;
use super::shell::{cut, wrap};
use crate::style::Palette;
use low_view::app::terminal::Detail;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::Paragraph;

/// The width of a fact's name: "Stored in  ".
const NAME: usize = 11;

/// The detail as lines of `width` cells: the title, the help, the facts, the letters and
/// the notes.
pub(crate) fn lines(d: &Detail, width: usize) -> Vec<String> {
    let mut out = vec![d.title.clone()];
    out.extend(wrap(&d.help, width));
    if !d.facts.is_empty() {
        out.push(String::new());
        for (name, value) in &d.facts {
            let room = width.saturating_sub(NAME).max(8);
            let mut parts = wrap(value, room).into_iter();
            out.push(format!("{name:<NAME$}{}", parts.next().unwrap_or_default()));
            out.extend(parts.map(|p| format!("{:NAME$}{p}", "")));
        }
    }
    if !d.acts.is_empty() {
        out.push(String::new());
        for a in &d.acts {
            out.push(format!("{}  {}", a.key, a.label));
        }
    }
    if !d.notes.is_empty() {
        out.push(String::new());
        for n in &d.notes {
            out.extend(wrap(n, width));
        }
    }
    out
}

pub(crate) fn draw(d: &Detail, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let w = area.width.saturating_sub(1) as usize;
    for (n, l) in lines(d, w).iter().take(area.height as usize).enumerate() {
        let style = if n == 0 {
            pal.text().add_modifier(Modifier::BOLD)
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
