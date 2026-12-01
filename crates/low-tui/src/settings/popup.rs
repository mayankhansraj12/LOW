//! Boxes over the rows (plan-tui-settings 2.9): a confirmation (`y` confirms, any other key
//! cancels) and a box of text. TUI-CORE adds a block's actions and a scrolling log.

use super::Chrome;
use super::shell::{cut, wrap};
use crate::style::Palette;
use low_view::app::terminal::Confirm;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

fn boxed(f: &mut Frame, area: Rect, title: &str, lines: &[String], pal: &Palette) -> Rect {
    let w = area.width.saturating_sub(4).min(64);
    let h = (lines.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + area.width.saturating_sub(w) / 2,
        area.y + area.height.saturating_sub(h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    let mut block = Block::new()
        .borders(Borders::ALL)
        .style(pal.surface())
        .border_style(pal.border());
    if !title.is_empty() {
        block = block.title(format!(" {title} "));
    }
    let inner = block.inner(r);
    f.render_widget(block, r);
    inner
}

pub(crate) fn confirm(f: &mut Frame, area: Rect, c: &Confirm, pal: &Palette, chrome: &Chrome) {
    let width = area.width.saturating_sub(8).min(60) as usize;
    let mut lines = wrap(&c.question, width);
    if let Some(d) = &c.detail {
        lines.extend(wrap(d, width));
    }
    lines.push(String::new());
    lines.push("y yes · any other key cancels".into());
    let inner = boxed(f, area, "", &lines, pal);
    for (i, l) in lines.iter().enumerate().take(inner.height as usize) {
        let style = if i == 0 {
            pal.text().add_modifier(Modifier::BOLD)
        } else {
            pal.text()
        };
        f.render_widget(
            Paragraph::new(cut(&format!(" {l}"), inner.width as usize, chrome.ascii)).style(style),
            Rect::new(inner.x, inner.y + i as u16, inner.width, 1),
        );
    }
}

pub(crate) fn text(f: &mut Frame, area: Rect, title: &str, lines: &[String], pal: &Palette) {
    let inner = boxed(f, area, title, lines, pal);
    for (i, l) in lines.iter().enumerate().take(inner.height as usize) {
        f.render_widget(
            Paragraph::new(format!(" {l}")).style(pal.text()),
            Rect::new(inner.x, inner.y + i as u16, inner.width, 1),
        );
    }
}
