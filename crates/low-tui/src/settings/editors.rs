//! The editors the screen opens on an item (plan-tui-settings 2.9): the choice popup, and
//! the number, text and path fields drawn on the row. TUI-CORE adds the secret field, the
//! form, chord capture, Tab completion of paths and the popup's filter.

use super::Chrome;
use super::shell::{cut, g};
use crate::KeyCode;
use crate::style::Palette;
use low_view::app::terminal::Editor;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};

/// Whether a field takes the typed character: digits for a number (and one `.` for
/// seconds), anything for text.
pub(crate) fn takes(editor: &Editor, c: char) -> bool {
    match editor {
        Editor::Number { float, .. } => c.is_ascii_digit() || (*float && c == '.'),
        Editor::Choice { .. } | Editor::Chord => false,
        _ => !c.is_control(),
    }
}

/// ↑ ↓ one more or less, PgUp PgDn ten, within the range.
pub(crate) fn nudge(editor: &Editor, text: &mut String, code: KeyCode) {
    let Editor::Number {
        min, max, float, ..
    } = editor
    else {
        return;
    };
    let by = match code {
        KeyCode::Up => 1.0,
        KeyCode::Down => -1.0,
        KeyCode::PageUp => 10.0,
        KeyCode::PageDown => -10.0,
        _ => return,
    };
    let now: f64 = text.trim().parse().unwrap_or(*min as f64);
    let next = (now + by).clamp(*min as f64, *max as f64);
    *text = if *float && next.fract() != 0.0 {
        next.to_string()
    } else {
        (next as i64).to_string()
    };
}

/// The choice popup: a box over the rows, the chosen one marked, "default" beside the
/// default.
pub(crate) fn draw_choice(
    f: &mut Frame,
    area: Rect,
    editor: &Editor,
    at: usize,
    pal: &Palette,
    chrome: &Chrome,
) {
    let Editor::Choice { title, choices, .. } = editor else {
        return;
    };
    let w = choices
        .iter()
        .map(|(l, n)| l.chars().count() + n.as_ref().map_or(0, |n| n.len() + 2) + 6)
        .chain([title.chars().count() + 4])
        .max()
        .unwrap_or(10)
        .min(area.width as usize) as u16;
    let h = (choices.len() as u16 + 2).min(area.height);
    let r = Rect::new(
        area.x + area.width.saturating_sub(w) / 2,
        area.y + area.height.saturating_sub(h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    let block = Block::new()
        .borders(Borders::ALL)
        .title(format!(" {title} "))
        .style(pal.surface())
        .border_style(pal.border());
    let inner = block.inner(r);
    f.render_widget(block, r);
    for (i, (label, note)) in choices.iter().enumerate().take(inner.height as usize) {
        let dot = if i == at {
            g(chrome.ascii, "(•)", "(*)")
        } else {
            "( )"
        };
        let note = note.as_ref().map(|n| format!("  {n}")).unwrap_or_default();
        let text = cut(
            &format!(" {dot} {label}{note}"),
            inner.width as usize,
            chrome.ascii,
        );
        let style = if i == at { pal.selected() } else { pal.text() };
        f.render_widget(
            Paragraph::new(text).style(style),
            Rect::new(inner.x, inner.y + i as u16, inner.width, 1),
        );
    }
}
