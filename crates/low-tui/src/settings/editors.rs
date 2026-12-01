//! The editors the screen opens on an item (plan-tui-settings 2.9): the choice popup with
//! its filter, and the fields drawn on the row: number, text, path (with Tab completion),
//! secret (one dot a character, never the key), a form of several fields, and chord
//! capture.

use super::Chrome;
use super::shell::{cut, g};
use crate::style::Palette;
use crate::{KeyCode, KeyEvent, KeyModifiers};
use low_view::app::ApiKey;
use low_view::app::settings;
use low_view::app::terminal::{Editor, Field};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Borders, Clear, Paragraph};
use unicode_width::UnicodeWidthStr;

/// A line being typed, and where the caret is (a character index).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub text: String,
    pub at: usize,
}

impl Line {
    /// `text` with the caret at its end.
    pub fn new(text: &str) -> Line {
        Line {
            text: text.to_string(),
            at: text.chars().count(),
        }
    }

    fn byte(&self, at: usize) -> usize {
        self.text
            .char_indices()
            .nth(at)
            .map_or(self.text.len(), |(i, _)| i)
    }

    pub fn insert(&mut self, s: &str) {
        let b = self.byte(self.at);
        self.text.insert_str(b, s);
        self.at += s.chars().count();
    }

    /// The text before the caret and after it.
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.byte(self.at))
    }

    /// The editing keys every field shares: ← → Home End move; Backspace and Delete
    /// delete; Ctrl+U clears; Ctrl+W deletes a word. Returns whether the key was one.
    /// Characters are the caller's, which knows what the field takes.
    pub fn edit(&mut self, key: &KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let n = self.text.chars().count();
        match key.code {
            KeyCode::Left => self.at = self.at.saturating_sub(1),
            KeyCode::Right => self.at = (self.at + 1).min(n),
            KeyCode::Home => self.at = 0,
            KeyCode::End => self.at = n,
            KeyCode::Char('a') if ctrl => self.at = 0,
            KeyCode::Char('e') if ctrl => self.at = n,
            KeyCode::Backspace if self.at > 0 => {
                let (a, b) = (self.byte(self.at - 1), self.byte(self.at));
                self.text.replace_range(a..b, "");
                self.at -= 1;
            }
            KeyCode::Backspace => {}
            KeyCode::Delete if self.at < n => {
                let (a, b) = (self.byte(self.at), self.byte(self.at + 1));
                self.text.replace_range(a..b, "");
            }
            KeyCode::Delete => {}
            KeyCode::Char('u') if ctrl => *self = Line::default(),
            KeyCode::Char('w') if ctrl => {
                let chars: Vec<char> = self.text.chars().collect();
                let mut start = self.at;
                while start > 0 && chars[start - 1] == ' ' {
                    start -= 1;
                }
                while start > 0 && chars[start - 1] != ' ' {
                    start -= 1;
                }
                let (a, b) = (self.byte(start), self.byte(self.at));
                self.text.replace_range(a..b, "");
                self.at = start;
            }
            _ => return false,
        }
        true
    }
}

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

/// Tab in a path field: the text completed as far as the entries agree, and the names
/// when several fit. A completed folder ends in `/`; no escapes, since the field holds one
/// path.
pub(crate) fn complete(text: &str, cwd: &std::path::Path) -> (String, Vec<String>) {
    use crate::files::{PathCompletion, complete_path};
    let plain = |s: String| s.replace("\\ ", " ").trim_end_matches(' ').to_string();
    let word = text.replace(' ', "\\ ");
    match complete_path(&word, cwd) {
        PathCompletion::One(done) => (plain(done), Vec::new()),
        PathCompletion::Many(common, names) => {
            let common = plain(common);
            (
                if common.len() >= text.len() {
                    common
                } else {
                    text.to_string()
                },
                names,
            )
        }
        PathCompletion::Nothing => (text.to_string(), Vec::new()),
    }
}

/// The choices a filter leaves, as indices of the editor's list. Every word typed starts a
/// word of the label, as search matches.
pub(crate) fn shown(editor: &Editor, filter: &str) -> Vec<usize> {
    let Editor::Choice { choices, .. } = editor else {
        return Vec::new();
    };
    choices
        .iter()
        .enumerate()
        .filter(|(_, (label, _))| {
            filter.trim().is_empty()
                || settings::matches(label, filter)
                || label.to_lowercase().contains(&filter.trim().to_lowercase())
        })
        .map(|(i, _)| i)
        .collect()
}

/// Whether the choice popup filters as you type: asked for, or more than eight choices.
pub(crate) fn filters(editor: &Editor) -> bool {
    matches!(editor, Editor::Choice { filter, choices, .. } if *filter || choices.len() > 8)
}

/// What of a line shows in a field `room` cells wide (the caret's cell counted), scrolled
/// so the caret is in view: the text before the caret and after it, and whether each end
/// is cut (drawn as "…", one cell each).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub before: String,
    pub after: String,
    pub cut_left: bool,
    pub cut_right: bool,
}

pub(crate) fn window(line: &Line, room: usize) -> Window {
    use unicode_width::UnicodeWidthChar;
    let room = room.max(4);
    let (a, b) = line.split();
    if a.width() + 1 + b.width() <= room {
        return Window {
            before: a.into(),
            after: b.into(),
            cut_left: false,
            cut_right: false,
        };
    }
    // Before the caret: all of it when it fits with the caret and room for "…" on the
    // right, else its end after "…".
    let (before, cut_left) = if a.width() + 2 <= room {
        (a.to_string(), false)
    } else {
        let mut keep = Vec::new();
        let mut w = 0;
        for c in a.chars().rev() {
            let cw = c.width().unwrap_or(0);
            // "…", the caret, and "…" on the right when something follows.
            let spare = if b.is_empty() { 2 } else { 3 };
            if w + cw + spare > room {
                break;
            }
            keep.push(c);
            w += cw;
        }
        (keep.into_iter().rev().collect(), true)
    };
    let used = before.width() + 1 + usize::from(cut_left);
    let left = room.saturating_sub(used);
    let (after, cut_right) = if b.width() <= left {
        (b.to_string(), false)
    } else {
        let mut keep = String::new();
        let mut w = 0;
        for c in b.chars() {
            let cw = c.width().unwrap_or(0);
            if w + cw + 1 > left {
                break;
            }
            keep.push(c);
            w += cw;
        }
        (keep, true)
    };
    Window {
        before,
        after,
        cut_left,
        cut_right,
    }
}

/// A field on a row, at most `room` cells between its brackets (the caret's cell counted),
/// scrolled to the caret: its text, and the caret's column in it.
pub(crate) fn field_view(line: &Line, room: usize, ascii: bool) -> (String, usize) {
    let v = window(line, room);
    let more = g(ascii, "…", "~");
    let lead = if v.cut_left { more } else { "" };
    let tail = if v.cut_right { more } else { "" };
    let caret = 2 + lead.width() + v.before.width();
    (
        format!(
            "[ {lead}{}{}{}{tail} ]",
            v.before,
            g(ascii, "▏", "|"),
            v.after
        ),
        caret,
    )
}

/// A secret's field: one dot a character typed, never a character of the key.
pub(crate) fn dots(key: &ApiKey, width: usize, ascii: bool) -> String {
    let n = key.expose().chars().count();
    // Inside the brackets: the dots, the caret, and room to type.
    let inner = width.saturating_sub(4).clamp(4, 47);
    let shown = n.min(inner - 1);
    format!(
        "[ {}{}{} ]",
        g(ascii, "•", "*").repeat(shown),
        g(ascii, "▏", "|"),
        " ".repeat(inner - 1 - shown)
    )
}

/// What a form's field shows: dots for its secret, the text, or the placeholder.
pub(crate) fn form_value(field: &Field, line: &Line, secret: &ApiKey, ascii: bool) -> String {
    if field.secret {
        let n = secret.expose().chars().count();
        g(ascii, "•", "*").repeat(n)
    } else if line.text.is_empty() {
        field.placeholder.clone()
    } else {
        line.text.clone()
    }
}

/// The choice popup: a box under the row (above it when there is no room), the title in
/// its top edge, the chosen one marked, "default" beside the default, a filter line on
/// top when it filters, and its keys at the foot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_choice(
    f: &mut Frame,
    area: Rect,
    anchor: Option<u16>,
    editor: &Editor,
    at: usize,
    filter: &Line,
    pal: &Palette,
    chrome: &Chrome,
) -> (Rect, u16, usize) {
    let Editor::Choice { title, choices, .. } = editor else {
        return (Rect::default(), 0, 0);
    };
    let ascii = chrome.ascii;
    let filtering = filters(editor);
    let list = shown(editor, &filter.text);
    let foot = format!(
        "{} move · Enter choose · Esc cancel",
        g(ascii, "↑↓", "up/down")
    );
    let label_w = choices.iter().map(|(l, _)| l.width()).max().unwrap_or(0);
    let note_w = choices
        .iter()
        .filter_map(|(_, n)| n.as_ref().map(|n| n.width() + 2))
        .max()
        .unwrap_or(0);
    let inner_w = (label_w + 8 + note_w.max(8))
        .max(foot.width())
        .max(title.width() + 4)
        .min(area.width.saturating_sub(2) as usize);
    let w = (inner_w + 2) as u16;
    let lines_room = area.height.saturating_sub(4 + u16::from(filtering)).max(1) as usize;
    let rows_n = list.len().clamp(1, lines_room);
    let h = (rows_n as u16 + 4 + u16::from(filtering)).min(area.height);
    let x = area.x + 14.min(area.width.saturating_sub(w));
    let y = match anchor {
        Some(ay) if ay + 1 + h <= area.y + area.height => ay + 1,
        Some(ay) if ay >= area.y + h => ay - h,
        _ => area.y + area.height.saturating_sub(h) / 2,
    };
    let r = Rect::new(x, y, w.min(area.width), h);
    f.render_widget(Clear, r);
    let edge = g(ascii, "─", "-");
    let block = Block::new()
        .borders(Borders::ALL)
        .title(format!("{edge} {title} "))
        .style(pal.surface())
        .border_style(pal.border());
    let inner = block.inner(r);
    f.render_widget(block, r);
    let mut y = inner.y;
    let line = |f: &mut Frame, y: u16, text: String, style| {
        if y < inner.y + inner.height {
            f.render_widget(
                Paragraph::new(cut(&text, inner.width as usize, ascii)).style(style),
                Rect::new(inner.x, y, inner.width, 1),
            );
        }
    };
    if filtering {
        line(
            f,
            y,
            format!(" / {}{}", filter.text, g(ascii, "▏", "|")),
            pal.text(),
        );
        y += 1;
    }
    if list.is_empty() {
        line(f, y, " No choice matches".into(), pal.muted());
    }
    let pos = list.iter().position(|i| *i == at).unwrap_or(0);
    let first = pos.saturating_sub(rows_n.saturating_sub(1));
    for (n, i) in list.iter().skip(first).take(rows_n).enumerate() {
        let (label, note) = &choices[*i];
        let dot = if *i == at {
            g(ascii, "(•)", "(*)")
        } else {
            "( )"
        };
        let note = note
            .as_ref()
            .map(|n| format!("{:pad$}{n}", "", pad = label_w - label.width() + 5))
            .unwrap_or_default();
        let style = if *i == at { pal.selected() } else { pal.text() };
        line(f, y + n as u16, format!(" {dot} {label}{note}"), style);
    }
    let foot_y = inner.y + inner.height.saturating_sub(1);
    line(f, foot_y, format!(" {foot}"), pal.muted());
    (r, y, first)
}

/// The lines of a secret field under its item: the field's name, the dots, the store's
/// sentence and the keys.
pub(crate) fn secret_lines(
    label: &str,
    help: &str,
    key: &ApiKey,
    width: usize,
    ascii: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    if !label.is_empty() {
        out.push(label.to_string());
    }
    out.push(dots(key, width, ascii));
    out.extend(super::shell::wrap(help, width));
    out.push(format!(
        "Enter {}   Esc {}",
        low_view::words::SAVE_AND_TEST,
        low_view::words::CANCEL
    ));
    out
}

/// A form's lines under its item: a field a line, "Label  [ value ]", the one with the
/// caret marked.
pub(crate) fn form_lines(
    fields: &[Field],
    lines: &[Line],
    secret: &ApiKey,
    at: usize,
    ascii: bool,
) -> Vec<String> {
    let label_w = fields.iter().map(|f| f.label.width()).max().unwrap_or(0);
    let mut out: Vec<String> = fields
        .iter()
        .zip(lines)
        .enumerate()
        .map(|(i, (field, line))| {
            let value = if i == at && !field.secret {
                let (a, b) = line.split();
                format!("{a}{}{b}", g(ascii, "▏", "|"))
            } else if i == at {
                format!(
                    "{}{}",
                    form_value(field, line, secret, ascii),
                    g(ascii, "▏", "|")
                )
            } else {
                form_value(field, line, secret, ascii)
            };
            format!(
                "{}{:pad$}  [ {value} ]",
                field.label,
                "",
                pad = label_w - field.label.width()
            )
        })
        .collect();
    out.push(format!(
        "Tab next field   Enter {}   Esc {}",
        low_view::words::SAVE,
        low_view::words::CANCEL
    ));
    out
}

/// The style of a field's text: bold, so the row being edited stands out without colour.
pub(crate) fn field_style(pal: &Palette) -> ratatui::style::Style {
    pal.text().add_modifier(Modifier::BOLD)
}
