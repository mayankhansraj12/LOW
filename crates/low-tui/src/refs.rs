//! `#` completion in the composer (plan-frontier 3.5): `#` after a space, or `#6` and
//! `#6.` anywhere, completes the handles of the conversation's turns, tool results and
//! attached files (`#6.f1`, plan-attachments 7.13).
//! `# ` at the start of a line stays "remember a note".

use low_view::state::{Cell, CellKind};

/// What Tab does with a handle being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Completion {
    /// Not a handle being typed.
    None,
    /// The one handle that fits: the composer's new text.
    One(String),
    /// Several fit: a note listing them, newest first.
    Many(String),
    /// Nothing fits.
    Nothing,
}

/// The most handles a note lists.
const LISTED: usize = 12;

/// Complete the handle that ends `text`, from `cells`' handles.
pub fn complete(text: &str, cells: &[Cell]) -> Completion {
    let start = text
        .rfind(char::is_whitespace)
        .map(|i| i + text[i..].chars().next().map_or(1, char::len_utf8))
        .unwrap_or(0);
    let word = &text[start..];
    let Some(digits) = word.strip_prefix('#') else {
        return Completion::None;
    };
    if !digits
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == 'f')
    {
        return Completion::None;
    }
    // A lone `#` completes only after a space: at the start it begins a note.
    if digits.is_empty() && start == 0 {
        return Completion::None;
    }
    let mut seen: Vec<(String, String)> = Vec::new();
    for c in cells.iter().rev() {
        // A message's files, last first, after the turns and calls that came later.
        for card in c.files.iter().rev() {
            let handle = card.handle.to_string();
            if handle[1..].starts_with(digits) && !seen.iter().any(|(s, _)| *s == handle) {
                seen.push((handle, short(&card.name)));
            }
        }
        let Some(h) = c.handle else { continue };
        let handle = h.to_string();
        if !handle[1..].starts_with(digits) {
            continue;
        }
        match seen.iter_mut().find(|(s, _)| *s == handle) {
            // A turn is named by the user's message, not its answer.
            Some(entry) if c.kind == CellKind::User => entry.1 = about(c),
            Some(_) => {}
            None => seen.push((handle, about(c))),
        }
    }
    match seen.len() {
        0 => Completion::Nothing,
        1 => Completion::One(format!("{}{} ", &text[..start], seen[0].0)),
        n => {
            let mut note: Vec<String> = seen
                .iter()
                .take(LISTED)
                .map(|(h, a)| {
                    if a.is_empty() {
                        h.clone()
                    } else {
                        format!("{h} {a}")
                    }
                })
                .collect();
            if n > LISTED {
                note.push(format!("and {} more", n - LISTED));
            }
            Completion::Many(note.join("  ·  "))
        }
    }
}

/// A few words of what a handle names, for the list.
fn about(c: &Cell) -> String {
    let words = match c.kind {
        CellKind::Tool => c.title.as_str(),
        _ => c.text.lines().next().unwrap_or(""),
    };
    short(words)
}

/// At most 32 characters of `words`.
fn short(words: &str) -> String {
    let words = words.trim();
    if words.chars().count() <= 32 {
        words.to_string()
    } else {
        let cut: String = words.chars().take(31).collect();
        format!("{}…", cut.trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::Handle;

    fn cell(kind: CellKind, handle: Handle, text: &str) -> Cell {
        let mut c = Cell::new(kind, text);
        if kind == CellKind::Tool {
            c.title = text.into();
        }
        c.handle = Some(handle);
        c
    }

    fn cells() -> Vec<Cell> {
        vec![
            cell(CellKind::User, Handle::turn(1), "read the parser"),
            cell(CellKind::Tool, Handle::call(1, 1), "read src/parser.rs"),
            cell(CellKind::Tool, Handle::call(1, 2), "grep fn parse"),
            cell(CellKind::Assistant, Handle::turn(1), "It parses."),
            cell(CellKind::User, Handle::turn(2), "and the lexer?"),
            cell(CellKind::Tool, Handle::call(2, 1), "read src/lexer.rs"),
        ]
    }

    #[test]
    fn a_handle_completes_from_the_cells() {
        let c = cells();
        assert_eq!(complete("see #2.", &c), Completion::One("see #2.1 ".into()));
        assert_eq!(
            complete("compare #1.1 with #2.1", &c),
            Completion::One("compare #1.1 with #2.1 ".into())
        );
        assert_eq!(
            complete("see #1", &c),
            Completion::Many(
                "#1 read the parser  ·  #1.2 grep fn parse  ·  #1.1 read src/parser.rs".into()
            )
        );
        let Completion::Many(all) = complete("see #", &c) else {
            panic!()
        };
        assert!(
            all.starts_with("#2.1 read src/lexer.rs  ·  #2 and the lexer?"),
            "{all}"
        );
        assert_eq!(complete("see #9", &c), Completion::Nothing);
    }

    #[test]
    fn a_note_and_other_words_are_left_alone() {
        let c = cells();
        assert_eq!(complete("#", &c), Completion::None, "the start of a note");
        assert_eq!(complete("# remember this", &c), Completion::None);
        assert_eq!(complete("issue #abc", &c), Completion::None);
        assert_eq!(complete("plain", &c), Completion::None);
        assert_eq!(complete("#2.", &c), Completion::One("#2.1 ".into()));
    }
}
