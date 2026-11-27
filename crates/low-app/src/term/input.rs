//! egui input to terminal input: one pure function, tested as a table.
//!
//! | egui event | terminal input |
//! |---|---|
//! | `Text` of one character | that character as a key, no modifiers |
//! | `Text` of several characters, `Paste`, middle-click paste, IME commit | one paste |
//! | Enter, Esc, Tab, Backspace, Delete, Insert, Home, End, Page Up/Down, arrows, F1 to F35 | the same key, with Shift, Ctrl and Alt |
//! | Shift+Tab | BackTab with Shift, as terminals send it |
//! | Shift+Enter | Alt+Enter, the TUI's new-line key, so it works as in the rich view |
//! | Ctrl with a letter, digit, space or punctuation | that character with Ctrl (plus Alt or Shift when held) |
//! | a character key without Ctrl | nothing: the `Text` that follows carries the character, so Option+key on macOS still types `@` or `é` |
//! | Copy (Cmd+C on macOS, Ctrl+C elsewhere) | copy the selection; with nothing selected, Ctrl+C off macOS |
//! | Cut | copy the selection |
//! | any Cmd chord on macOS | nothing: those belong to the app |
//! | IME pre-edit | the composition, drawn at the cursor until it is committed |
//! | key releases and everything else | nothing |

use low_tui::{KeyCode, KeyEvent, KeyModifiers};

/// What one egui event means to the terminal view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermInput {
    /// A key press for the TUI.
    Key(KeyEvent),
    /// Text inserted in one go.
    Paste(String),
    /// Copy the selection. With nothing selected, `otherwise` (if any) goes to the TUI: off
    /// macOS the copy command is Ctrl+C, which the TUI uses to stop a turn.
    Copy { otherwise: Option<KeyEvent> },
    /// IME composition in progress (empty when it ends).
    Compose(String),
}

/// Map one egui event. `mac` says whether Cmd (not Ctrl) is the command key.
pub fn map_event(event: &egui::Event, mac: bool) -> Option<TermInput> {
    match event {
        egui::Event::Text(text) => {
            let mut chars = text.chars();
            match (chars.next(), chars.next()) {
                (None, _) => None,
                (Some(c), None) => char_key(c).map(TermInput::Key),
                _ => Some(TermInput::Paste(text.clone())),
            }
        }
        egui::Event::Paste(text) | egui::Event::MiddleClickPaste { text, .. } => {
            (!text.is_empty()).then(|| TermInput::Paste(text.clone()))
        }
        egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
            (!text.is_empty()).then(|| TermInput::Paste(text.clone()))
        }
        egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
            Some(TermInput::Compose(text.clone()))
        }
        egui::Event::Copy => Some(TermInput::Copy {
            otherwise: (!mac).then(|| KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        }),
        egui::Event::Cut => Some(TermInput::Copy { otherwise: None }),
        egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => map_key(*key, modifiers).map(TermInput::Key),
        _ => None,
    }
}

/// How many lines a wheel event scrolls up (negative: down). `line_height` converts points;
/// `page_lines` converts pages. Ctrl or Cmd with the wheel is zoom, not scrolling.
pub fn wheel_lines(event: &egui::Event, line_height: f32, page_lines: u16) -> f32 {
    match event {
        egui::Event::MouseWheel {
            unit,
            delta,
            modifiers,
            ..
        } if !modifiers.ctrl && !modifiers.command => match unit {
            egui::MouseWheelUnit::Point => delta.y / line_height.max(1.0),
            egui::MouseWheelUnit::Line => delta.y,
            egui::MouseWheelUnit::Page => delta.y * f32::from(page_lines),
        },
        _ => 0.0,
    }
}

fn char_key(c: char) -> Option<KeyEvent> {
    let code = match c {
        '\n' | '\r' => KeyCode::Enter,
        '\t' => KeyCode::Tab,
        c if c.is_control() => return None,
        c => KeyCode::Char(c),
    };
    Some(KeyEvent::new(code, KeyModifiers::NONE))
}

fn modifiers(m: &egui::Modifiers) -> KeyModifiers {
    let mut out = KeyModifiers::NONE;
    if m.shift {
        out |= KeyModifiers::SHIFT;
    }
    if m.ctrl {
        out |= KeyModifiers::CONTROL;
    }
    if m.alt {
        out |= KeyModifiers::ALT;
    }
    out
}

fn map_key(key: egui::Key, m: &egui::Modifiers) -> Option<KeyEvent> {
    use egui::Key as K;
    if m.mac_cmd {
        return None;
    }
    let mods = modifiers(m);
    let code = match key {
        K::Enter if m.shift && !m.ctrl => {
            return Some(KeyEvent::new(
                KeyCode::Enter,
                mods.difference(KeyModifiers::SHIFT) | KeyModifiers::ALT,
            ));
        }
        K::Tab if m.shift => KeyCode::BackTab,
        K::Enter => KeyCode::Enter,
        K::Escape => KeyCode::Esc,
        K::Tab => KeyCode::Tab,
        K::Backspace => KeyCode::Backspace,
        K::Delete => KeyCode::Delete,
        K::Insert => KeyCode::Insert,
        K::Home => KeyCode::Home,
        K::End => KeyCode::End,
        K::PageUp => KeyCode::PageUp,
        K::PageDown => KeyCode::PageDown,
        K::ArrowUp => KeyCode::Up,
        K::ArrowDown => KeyCode::Down,
        K::ArrowLeft => KeyCode::Left,
        K::ArrowRight => KeyCode::Right,
        key => match function_key(key) {
            Some(n) => KeyCode::F(n),
            // Plain characters arrive as `Text`; only chords are keys.
            None if m.ctrl => KeyCode::Char(chord_char(key)?),
            None => return None,
        },
    };
    Some(KeyEvent::new(code, mods))
}

/// F1 to F35.
fn function_key(key: egui::Key) -> Option<u8> {
    key.name()
        .strip_prefix('F')
        .filter(|n| !n.is_empty())
        .and_then(|n| n.parse().ok())
}

/// The character a Ctrl chord sends, as terminals report it (letters in lower case).
fn chord_char(key: egui::Key) -> Option<char> {
    use egui::Key as K;
    let mut name = key.name().chars();
    if let (Some(c), None) = (name.next(), name.next())
        && c.is_ascii_alphanumeric()
    {
        return Some(c.to_ascii_lowercase());
    }
    Some(match key {
        K::Space => ' ',
        K::Minus => '-',
        K::Equals => '=',
        K::Plus => '+',
        K::OpenBracket => '[',
        K::CloseBracket => ']',
        K::Backslash => '\\',
        K::Semicolon => ';',
        K::Colon => ':',
        K::Quote => '\'',
        K::Backtick => '`',
        K::Comma => ',',
        K::Period => '.',
        K::Slash => '/',
        K::Questionmark => '?',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers};

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn k(code: KeyCode, mods: KeyModifiers) -> Option<TermInput> {
        Some(TermInput::Key(KeyEvent::new(code, mods)))
    }

    fn paste(s: &str) -> Option<TermInput> {
        Some(TermInput::Paste(s.into()))
    }

    const NO: KeyModifiers = KeyModifiers::NONE;
    const CTRL: KeyModifiers = KeyModifiers::CONTROL;
    const ALT: KeyModifiers = KeyModifiers::ALT;
    const SHIFT: KeyModifiers = KeyModifiers::SHIFT;

    /// What egui-winit reports for Ctrl on Windows and Linux: both `ctrl` and `command`.
    fn ctrl_other() -> Modifiers {
        Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        }
    }

    #[test]
    fn mapping_table() {
        let text = |s: &str| Event::Text(s.into());
        let shift_enter = Modifiers::SHIFT;
        let ctrl_alt = Modifiers {
            ctrl: true,
            alt: true,
            ..Modifiers::NONE
        };
        let rows: Vec<(Event, bool, Option<TermInput>)> = vec![
            // Typed text.
            (text("a"), false, k(KeyCode::Char('a'), NO)),
            (text("Ä"), true, k(KeyCode::Char('Ä'), NO)),
            (text("?"), false, k(KeyCode::Char('?'), NO)),
            (text("界"), false, k(KeyCode::Char('界'), NO)),
            (text("hello"), false, paste("hello")),
            (text(""), false, None),
            (text("\u{7}"), false, None),
            (text("\n"), false, k(KeyCode::Enter, NO)),
            // Clipboard and IME.
            (
                Event::Paste("two\nlines".into()),
                false,
                paste("two\nlines"),
            ),
            (Event::Paste(String::new()), false, None),
            (
                Event::MiddleClickPaste {
                    pos: egui::Pos2::ZERO,
                    text: "sel".into(),
                },
                false,
                paste("sel"),
            ),
            (
                Event::Ime(egui::ImeEvent::Commit("漢字".into())),
                false,
                paste("漢字"),
            ),
            (
                Event::Ime(egui::ImeEvent::Preedit {
                    text: "kan".into(),
                    active_range_chars: None,
                }),
                false,
                Some(TermInput::Compose("kan".into())),
            ),
            (
                Event::Copy,
                false,
                Some(TermInput::Copy {
                    otherwise: Some(KeyEvent::new(KeyCode::Char('c'), CTRL)),
                }),
            ),
            (Event::Copy, true, Some(TermInput::Copy { otherwise: None })),
            (Event::Cut, false, Some(TermInput::Copy { otherwise: None })),
            // Named keys.
            (
                press(Key::Enter, Modifiers::NONE),
                false,
                k(KeyCode::Enter, NO),
            ),
            (
                press(Key::Enter, Modifiers::ALT),
                true,
                k(KeyCode::Enter, ALT),
            ),
            (
                press(Key::Enter, shift_enter),
                false,
                k(KeyCode::Enter, ALT),
            ),
            (
                press(Key::Escape, Modifiers::NONE),
                false,
                k(KeyCode::Esc, NO),
            ),
            (press(Key::Tab, Modifiers::NONE), false, k(KeyCode::Tab, NO)),
            (
                press(Key::Tab, Modifiers::SHIFT),
                false,
                k(KeyCode::BackTab, SHIFT),
            ),
            (
                press(Key::Backspace, Modifiers::ALT),
                true,
                k(KeyCode::Backspace, ALT),
            ),
            (
                press(Key::Delete, Modifiers::NONE),
                false,
                k(KeyCode::Delete, NO),
            ),
            (
                press(Key::Home, Modifiers::NONE),
                false,
                k(KeyCode::Home, NO),
            ),
            (press(Key::End, Modifiers::NONE), false, k(KeyCode::End, NO)),
            (
                press(Key::PageUp, Modifiers::NONE),
                false,
                k(KeyCode::PageUp, NO),
            ),
            (
                press(Key::PageDown, Modifiers::NONE),
                false,
                k(KeyCode::PageDown, NO),
            ),
            (
                press(Key::ArrowUp, ctrl_other()),
                false,
                k(KeyCode::Up, CTRL),
            ),
            (
                press(Key::ArrowDown, Modifiers::NONE),
                false,
                k(KeyCode::Down, NO),
            ),
            (
                press(Key::ArrowLeft, Modifiers::ALT),
                true,
                k(KeyCode::Left, ALT),
            ),
            (
                press(Key::ArrowRight, Modifiers::NONE),
                false,
                k(KeyCode::Right, NO),
            ),
            (press(Key::F1, Modifiers::NONE), false, k(KeyCode::F(1), NO)),
            (
                press(Key::F12, Modifiers::SHIFT),
                false,
                k(KeyCode::F(12), SHIFT),
            ),
            // Chords.
            (
                press(Key::C, Modifiers::CTRL),
                true,
                k(KeyCode::Char('c'), CTRL),
            ),
            (
                press(Key::D, ctrl_other()),
                false,
                k(KeyCode::Char('d'), CTRL),
            ),
            (
                press(Key::T, ctrl_other()),
                false,
                k(KeyCode::Char('t'), CTRL),
            ),
            (
                press(Key::J, Modifiers::CTRL),
                true,
                k(KeyCode::Char('j'), CTRL),
            ),
            (
                press(Key::W, ctrl_alt),
                false,
                k(KeyCode::Char('w'), CTRL | ALT),
            ),
            (
                press(Key::Num1, Modifiers::CTRL),
                true,
                k(KeyCode::Char('1'), CTRL),
            ),
            (
                press(Key::Space, Modifiers::CTRL),
                true,
                k(KeyCode::Char(' '), CTRL),
            ),
            (
                press(Key::Slash, ctrl_other()),
                false,
                k(KeyCode::Char('/'), CTRL),
            ),
            // Characters without Ctrl come as `Text`.
            (press(Key::A, Modifiers::NONE), false, None),
            (press(Key::A, Modifiers::SHIFT), false, None),
            (press(Key::B, Modifiers::ALT), true, None),
            (press(Key::Space, Modifiers::NONE), false, None),
            // Cmd chords are the app's on macOS.
            (press(Key::K, Modifiers::MAC_CMD), true, None),
            (
                press(
                    Key::ArrowLeft,
                    Modifiers {
                        mac_cmd: true,
                        command: true,
                        ..Modifiers::NONE
                    },
                ),
                true,
                None,
            ),
            // Releases and pointer events.
            (
                Event::Key {
                    key: Key::Enter,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                },
                false,
                None,
            ),
            (Event::PointerMoved(egui::Pos2::ZERO), false, None),
            (Event::WindowFocused(true), false, None),
        ];
        for (i, (event, mac, want)) in rows.iter().enumerate() {
            assert_eq!(
                &map_event(event, *mac),
                want,
                "row {i}: {event:?} (mac: {mac})"
            );
        }
    }

    #[test]
    fn the_wheel_counts_lines() {
        let wheel = |unit, y, modifiers| Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers,
        };
        let none = Modifiers::NONE;
        assert_eq!(
            wheel_lines(&wheel(egui::MouseWheelUnit::Line, 3.0, none), 16.0, 20),
            3.0
        );
        assert_eq!(
            wheel_lines(&wheel(egui::MouseWheelUnit::Point, -32.0, none), 16.0, 20),
            -2.0
        );
        assert_eq!(
            wheel_lines(&wheel(egui::MouseWheelUnit::Page, 1.0, none), 16.0, 20),
            20.0
        );
        let zoom = wheel(egui::MouseWheelUnit::Line, 3.0, Modifiers::COMMAND);
        assert_eq!(wheel_lines(&zoom, 16.0, 20), 0.0);
        assert_eq!(wheel_lines(&Event::Copy, 16.0, 20), 0.0);
    }

    #[test]
    fn every_letter_chord_is_its_lower_case_letter() {
        for (key, c) in [
            (Key::A, 'a'),
            (Key::M, 'm'),
            (Key::Z, 'z'),
            (Key::Num0, '0'),
        ] {
            assert_eq!(chord_char(key), Some(c));
        }
        assert_eq!(chord_char(Key::Enter), None);
        assert_eq!(function_key(Key::F), None);
        assert_eq!(function_key(Key::F35), Some(35));
    }
}
