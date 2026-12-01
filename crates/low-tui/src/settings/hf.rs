//! "Add a model from Hugging Face" (`low_view::app::hf`): a dialog over the model manager
//! with what it does, the address field, the address checked as it is typed, where to find
//! an address, and its keys. Enter looks the address up and the dialog stays open, saying
//! so, until the files are listed: then it closes onto Discover with the file table under
//! the search field, the Download button selected. A failed lookup says why in the dialog.
//!
//! The box is three quarters of the screen wide, at least 56 and at most 84 columns, never
//! wider than the screen; the field takes the box's width and scrolls sideways to keep the
//! caret in view, so a long link never pushes anything off the screen.

use super::editors::Line as Field;
use super::shell::{cut, g, wrap};
use super::{Chrome, Popup, Screen};
use crate::style::Palette;
use crate::{KeyCode, KeyEvent, KeyModifiers};
use low_view::app::hf::{self, HfCheck, HfTone};
use low_view::app::terminal::Page;
use low_view::app::{LOOKUP, ModelsAction, ModelsView, UiAction};
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

/// The box's width: three quarters of the screen, 58 to 84 columns, inside the screen.
pub(crate) fn width(screen: u16) -> u16 {
    let max = screen.saturating_sub(2);
    (screen * 3 / 4).clamp(58.min(max), 84.min(max))
}

/// The paste keys of terminals: the Mac's, and most others'.
const PASTE_KEYS: &str = "⌘V or Ctrl+Shift+V";

/// A key while the dialog is open.
pub(super) fn key(
    s: &mut Screen,
    mut line: Field,
    mut asked: bool,
    key: KeyEvent,
    host: &dyn super::AppHost,
) -> super::Reply {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Esc => return super::Reply::Stay,
        KeyCode::Enter => {
            let check = s.model.models.hf_check(&line.text);
            if let HfCheck::Found(a, n) = &check {
                let (a, n) = (a.clone(), *n);
                show(s, &a, n, host);
                return super::Reply::Stay;
            }
            if let Some(a) = check.address().filter(|_| check.can_look_up()) {
                let spec = a.spec.clone();
                s.popup = Some(Popup::Hf { line, asked: true });
                s.dispatch(UiAction::Models(ModelsAction::LookUp(spec)), host);
                settle(s, host);
                return super::Reply::Stay;
            }
        }
        KeyCode::Char(c) if !ctrl && !c.is_control() => {
            line.insert(&c.to_string());
            asked = false;
        }
        _ => {
            if line.edit(&key) {
                asked = false;
            }
        }
    }
    s.popup = Some(Popup::Hf { line, asked });
    super::Reply::Stay
}

/// After the host answered: the files of the address asked for are listed, so the dialog
/// gives way to them.
pub(super) fn settle(s: &mut Screen, host: &dyn super::AppHost) {
    let Some(Popup::Hf { line, asked: true }) = &s.popup else {
        return;
    };
    if let HfCheck::Found(a, n) = s.model.models.hf_check(&line.text) {
        show(s, &a, n, host);
    }
}

/// Close onto Discover with the address in the search field: its files, the Download
/// button of the one chosen selected.
fn show(s: &mut Screen, a: &hf::HfAddress, n: usize, host: &dyn super::AppHost) {
    s.popup = None;
    if s.term.page != Page::Models(ModelsView::Discover) {
        s.go(Page::Models(ModelsView::Discover), host);
    }
    let lead = "models.query=";
    s.term.open.retain(|e| !e.starts_with(lead));
    s.term.open.insert(format!("{lead}{}", a.spec));
    let items = s.items();
    let dl = format!("dl:{LOOKUP}");
    let first = format!("file:{LOOKUP}:0");
    s.selected = [dl, first]
        .into_iter()
        .find(|id| items.iter().any(|i| &i.id == id));
    s.status = Some(format!(
        "✓ {} in {}. {}",
        hf::files_words(n),
        a.repo,
        words::HF_PICK
    ));
}

/// The field, `room` cells wide between its brackets, scrolled to keep the caret in view
/// ([`super::editors::window`]): the spans, and the caret's column from the field's left
/// edge.
pub(crate) fn field_spans(
    line: &Field,
    room: usize,
    placeholder: &str,
    pal: &Palette,
    ascii: bool,
) -> (Vec<Span<'static>>, u16) {
    let more = g(ascii, "…", "~");
    let room = room.max(4);
    let v = super::editors::window(line, room);
    let text = super::editors::field_style(pal);
    let mut out = vec![Span::styled("[ ", pal.text())];
    if v.cut_left {
        out.push(Span::styled(more, pal.muted()));
    }
    let caret = 2 + usize::from(v.cut_left) + v.before.width();
    let mut used = caret - 2 + 1;
    out.push(Span::styled(v.before, text));
    out.push(Span::styled(g(ascii, "▏", "|"), pal.accent()));
    if line.text.is_empty() {
        let p = cut(placeholder, room.saturating_sub(used), ascii);
        used += p.width();
        out.push(Span::styled(p, pal.muted()));
    } else {
        used += v.after.width();
        out.push(Span::styled(v.after, text));
        if v.cut_right {
            used += 1;
            out.push(Span::styled(more, pal.muted()));
        }
    }
    out.push(Span::raw(" ".repeat(room.saturating_sub(used))));
    out.push(Span::styled(" ]", pal.text()));
    (out, caret as u16)
}

/// One line of the box: its spans and how much it is needed (0: always shown).
struct Row {
    spans: Vec<Span<'static>>,
    drop: u8,
    field: bool,
}

fn row(text: String, style: Style, drop: u8) -> Row {
    Row {
        spans: vec![Span::styled(text, style)],
        drop,
        field: false,
    }
}

/// The dialog over the screen `area` but its last row (the keys), centred; the cursor on
/// the field's caret.
pub(super) fn draw(s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, chrome: &Chrome) {
    let Some(Popup::Hf { line, .. }) = s.popup.clone() else {
        return;
    };
    let ascii = chrome.ascii;
    let area = Rect {
        height: area.height.saturating_sub(1),
        ..area
    };
    let w = width(area.width);
    if w < 12 || area.height < 5 {
        return;
    }
    // Inside the border, a column of space each side.
    let tw = usize::from(w) - 4;
    let check = s.model.models.hf_check(&line.text);
    let mut rows: Vec<Row> = Vec::new();
    for l in wrap(words::HF_WHAT, tw) {
        rows.push(row(l, pal.text(), 0));
    }
    rows.push(row(String::new(), pal.text(), 3));
    rows.push(row(words::HF_FIELD.into(), pal.muted(), 4));
    let (spans, _) = field_spans(&line, tw - 4, words::HF_PLACEHOLDER, pal, ascii);
    rows.push(Row {
        spans,
        drop: 0,
        field: true,
    });
    let status = match check {
        HfCheck::Empty => (
            words::fill(words::HF_PASTE, &[("keys", PASTE_KEYS)]),
            pal.muted(),
        ),
        ref c => {
            let style = match c.tone() {
                HfTone::Muted => pal.muted(),
                HfTone::Good => pal.success(),
                HfTone::Busy => pal.accent(),
                HfTone::Problem => pal.error(),
            };
            let mut text = c.line();
            if ascii {
                text = text.replace('✓', "ok").replace('…', "...");
            }
            if c.tone() == HfTone::Busy {
                text = format!("{} {text}", g(ascii, "◌", "~"));
            }
            (text, style)
        }
    };
    for (i, l) in wrap(&status.0, tw).into_iter().enumerate() {
        rows.push(row(l, status.1, if i == 0 { 0 } else { 1 }));
    }
    rows.push(row(String::new(), pal.text(), 2));
    for l in wrap(words::HF_WHERE, tw) {
        rows.push(row(l, pal.text(), 1));
    }
    rows.push(row(format!("{}:", words::HF_FOR_EXAMPLE), pal.muted(), 5));
    let indent = if words::HF_EXAMPLE_LINK.width() + 2 <= tw {
        "  "
    } else {
        ""
    };
    for ex in [words::HF_EXAMPLE_LINK, words::HF_EXAMPLE_NAME] {
        rows.push(row(
            format!("{indent}{}", cut(ex, tw, ascii)),
            pal.muted(),
            2,
        ));
    }
    for l in wrap(words::HF_GGUF_ONLY, tw) {
        rows.push(row(l, pal.muted(), 1));
    }
    rows.push(row(String::new(), pal.text(), 3));
    let sep = g(ascii, " · ", " - ");
    let look = if check.can_look_up() {
        pal.strong()
    } else {
        pal.muted()
    };
    rows.push(Row {
        spans: vec![
            Span::styled(format!("Enter {}", words::LOOK_UP), look),
            Span::styled(sep, pal.muted()),
            Span::styled(format!("Esc {}", words::CANCEL), pal.text()),
            Span::styled(sep, pal.muted()),
            Span::styled("Ctrl+U clear", pal.muted()),
        ],
        drop: 0,
        field: false,
    });
    // The least needed lines go first until the box fits the screen.
    let room = usize::from(area.height.saturating_sub(2));
    while rows.len() > room {
        let Some(worst) = rows.iter().map(|r| r.drop).max().filter(|d| *d > 0) else {
            break;
        };
        if let Some(at) = rows.iter().rposition(|r| r.drop == worst) {
            rows.remove(at);
        }
    }
    rows.truncate(room);
    let h = rows.len() as u16 + 2;
    let r = Rect::new(
        area.x + (area.width - w) / 2,
        area.y + area.height.saturating_sub(h) / 2,
        w,
        h,
    );
    f.render_widget(Clear, r);
    let edge = g(ascii, "─", "-");
    let title = cut(words::HF_TITLE, usize::from(w).saturating_sub(5), ascii);
    let block = Block::new()
        .borders(Borders::ALL)
        .title(format!("{edge} {title} "))
        .style(pal.surface())
        .border_style(pal.border());
    let inner = block.inner(r);
    f.render_widget(block, r);
    for (i, rw) in rows.into_iter().enumerate() {
        let y = inner.y + i as u16;
        let at = Rect::new(inner.x + 1, y, inner.width.saturating_sub(2), 1);
        if rw.field {
            let (spans, caret) = field_spans(&line, tw - 4, words::HF_PLACEHOLDER, pal, ascii);
            f.render_widget(Paragraph::new(Line::from(spans)), at);
            s.cursor = Some((at.x + caret, y));
        } else {
            f.render_widget(Paragraph::new(Line::from(rw.spans)), at);
        }
    }
    s.hit.popup = Some(r);
}
