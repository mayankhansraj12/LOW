//! Settings › Keybindings (ui-spec.md 6.4), with `widgets::ShortcutField`: a search field,
//! then the keyboard map of 7.1 grouped as there, each action's chord in a capture field
//! and an `undo` button on rows that differ from the default. A chord another action uses
//! is the field's error state, "Used by …", with "Replace".
//!
//! Chords are kept as text (`ctrl+shift+k`); this file turns them into egui's shortcuts and
//! back.

use super::{Page, gap, lit, small, subheading};
use crate::ui::icons::Icon;
use crate::ui::widgets::{
    Button, Card, IconButton, Keycap, Keys, SettingsRow, ShortcutField, TextField,
};
use egui::{Key, KeyboardShortcut, Modifiers, Ui};
use low_view::app::settings::{Platform, SettingsAction, Shortcut, ShortcutGroup};

pub fn show(ui: &mut Ui, p: &mut Page) {
    let kb = &p.s.keybindings;
    let mut q = kb.query.clone();
    ui.add(
        TextField::new(&mut q, "Search shortcuts")
            .search()
            .placeholder("Search shortcuts"),
    );
    if q != kb.query {
        p.send(SettingsAction::ShortcutSearch(q));
    }
    gap(ui);
    for group in ShortcutGroup::ALL {
        let shortcuts = p.s.keybindings.visible(group);
        if shortcuts.is_empty() && group.note().is_none() {
            continue;
        }
        subheading(ui, group.title());
        if let Some(note) = group.note() {
            small(ui, note);
        }
        if !shortcuts.is_empty() {
            Card::new().show(ui, |ui| {
                for (i, s) in shortcuts.iter().enumerate() {
                    if i > 0 {
                        Card::separator(ui);
                    }
                    let id = format!("shortcut.{}", s.action);
                    lit(ui, p.lit(&id), |ui| shortcut_row(ui, p, s));
                }
            });
        }
        gap(ui);
    }
    if ui.add(Button::new("Reset all…").ghost().danger()).clicked() {
        p.send(SettingsAction::ResetAllShortcuts);
    }
}

fn shortcut_row(ui: &mut Ui, p: &mut Page, s: &Shortcut) {
    let kb = &p.s.keybindings;
    let platform = kb.platform;
    if s.family {
        let first = s
            .defaults(platform)
            .first()
            .and_then(|c| shortcut_of(c, platform));
        let last = s
            .defaults(platform)
            .last()
            .and_then(|c| shortcut_of(c, platform));
        SettingsRow::new(s.title).show(ui, |ui| {
            if let (Some(a), Some(b)) = (first, last) {
                let text = format!("{} … {}", Keys::from(a).text(), Keys::from(b).text());
                ui.add(Keycap::new(Keys::words(&[text.as_str()])));
            }
        });
        return;
    }
    let shown = kb.shown(s.action);
    let before = shown.as_deref().and_then(|c| shortcut_of(c, platform));
    let mut value = before;
    let conflict = kb
        .conflict
        .as_ref()
        .filter(|c| c.action == s.action)
        .map(|c| c.used_by.title);
    let changed = kb.is_changed(s.action);
    let mut replace = false;
    let mut reset = false;
    SettingsRow::new(s.title).show(ui, |ui| {
        if changed
            && ui
                .add(IconButton::new(Icon::Undo, format!("Reset {}", s.title)).small())
                .clicked()
        {
            reset = true;
        }
        ui.vertical(|ui| {
            ui.set_max_width(220.0);
            ui.add(
                ShortcutField::new(&mut value, format!("{} shortcut", s.title))
                    .conflict(conflict, &mut replace),
            );
        });
    });
    if value != before {
        p.send(SettingsAction::Capture {
            action: s.action.to_string(),
            chord: value.map(|v| chord_of(v, platform)),
        });
    }
    if replace {
        p.send(SettingsAction::ReplaceShortcut);
    }
    if reset {
        p.send(SettingsAction::ResetShortcut(s.action.to_string()));
    }
}

/// A chord's key as egui names it.
fn key_of(name: &str) -> Option<Key> {
    let name = match name {
        "esc" => "Escape",
        "enter" => "Enter",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "delete" => "Delete",
        "space" => "Space",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "pageup" => "PageUp",
        "pagedown" => "PageDown",
        "home" => "Home",
        "end" => "End",
        other => {
            if let Some(n) = other.strip_prefix('f')
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
            {
                return Key::from_name(&other.to_uppercase());
            }
            other
        }
    };
    Key::from_name(name)
}

/// A chord (`ctrl+shift+k`) as an egui shortcut on `platform`: `cmd` is the Command key on
/// macOS; elsewhere `ctrl` is the platform's command modifier.
pub fn shortcut_of(chord: &str, platform: Platform) -> Option<KeyboardShortcut> {
    let mut parts: Vec<&str> = chord.split('+').collect();
    let key = if chord.ends_with("++") {
        parts.truncate(parts.len().saturating_sub(2));
        Key::Plus
    } else {
        key_of(parts.pop()?)?
    };
    let mut m = Modifiers::NONE;
    for part in parts {
        match (part, platform) {
            ("ctrl", Platform::Mac) => m.ctrl = true,
            ("ctrl", Platform::Other) => {
                m.ctrl = true;
                m.command = true;
            }
            ("alt", _) => m.alt = true,
            ("shift", _) => m.shift = true,
            ("cmd", Platform::Mac) => {
                m.mac_cmd = true;
                m.command = true;
            }
            ("cmd", Platform::Other) => {
                m.ctrl = true;
                m.command = true;
            }
            _ => return None,
        }
    }
    Some(KeyboardShortcut::new(m, key))
}

/// An egui shortcut as a chord on `platform`.
pub fn chord_of(s: KeyboardShortcut, platform: Platform) -> String {
    let m = s.modifiers;
    let mut parts: Vec<&str> = Vec::new();
    let (ctrl, cmd) = match platform {
        Platform::Mac => (m.ctrl, m.mac_cmd || (m.command && !m.ctrl)),
        Platform::Other => (m.ctrl || m.command, false),
    };
    if ctrl {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if cmd {
        parts.push("cmd");
    }
    let key = match s.logical_key {
        Key::Escape => "esc".to_string(),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Backspace => "backspace".into(),
        Key::Delete => "delete".into(),
        Key::Space => "space".into(),
        Key::ArrowUp => "up".into(),
        Key::ArrowDown => "down".into(),
        Key::ArrowLeft => "left".into(),
        Key::ArrowRight => "right".into(),
        Key::PageUp => "pageup".into(),
        Key::PageDown => "pagedown".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
        // egui writes the minus key as U+2212; chords use the ASCII hyphen.
        Key::Minus => "-".into(),
        k => k.symbol_or_name().to_lowercase(),
    };
    let mut out = parts.join("+");
    if !out.is_empty() {
        out.push('+');
    }
    out.push_str(&key);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::app::settings::SHORTCUTS;

    #[test]
    fn every_default_chord_turns_into_a_shortcut_and_back() {
        for platform in [Platform::Mac, Platform::Other] {
            for s in SHORTCUTS {
                for chord in s.defaults(platform) {
                    let k = shortcut_of(chord, platform)
                        .unwrap_or_else(|| panic!("{chord} on {platform:?}"));
                    assert_eq!(chord_of(k, platform), *chord, "{platform:?}");
                }
            }
        }
    }
}
