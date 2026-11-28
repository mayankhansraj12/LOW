//! Settings › Keybindings (ui-spec.md 6.4), with `widgets::ShortcutField`: a search field,
//! then the keyboard map of 7.1 (`low_view::keymap`) grouped as there, each action's chord
//! in a capture field and an `undo` button on rows that differ from the default. A chord
//! another action uses is the field's error state, "Used by …", with "Replace". The chords
//! are the app's own keymap, so a change applies at once.

use super::{Page, gap, lit, small, subheading};
use crate::ui::icons::Icon;
use crate::ui::palette::{chord_of, keys_of, shortcut};
use crate::ui::widgets::{
    Button, Card, IconButton, Keycap, Keys, SettingsRow, ShortcutField, TextField,
};
use egui::Ui;
use low_view::app::settings::{SettingsAction, group_note, is_family};
use low_view::keymap::{Action, Group};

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
    for group in Group::ALL {
        let actions = p.s.keybindings.visible(&p.model.keymap, group);
        if actions.is_empty() && group_note(group).is_none() {
            continue;
        }
        subheading(ui, group.title());
        if let Some(note) = group_note(group) {
            small(ui, note);
        }
        if !actions.is_empty() {
            Card::new().show(ui, |ui| {
                for (i, a) in actions.iter().enumerate() {
                    if i > 0 {
                        Card::separator(ui);
                    }
                    let id = format!("shortcut.{}", a.name());
                    lit(ui, p.lit(&id), |ui| shortcut_row(ui, p, *a));
                }
            });
        }
        gap(ui);
    }
    if ui.add(Button::new("Reset all…").ghost().danger()).clicked() {
        p.send(SettingsAction::ResetAllShortcuts);
    }
}

fn shortcut_row(ui: &mut Ui, p: &mut Page, action: Action) {
    let keymap = &p.model.keymap;
    let platform = keymap.platform();
    let kb = &p.s.keybindings;
    if is_family(action) {
        let chords = keymap.chords(action);
        SettingsRow::new(action.title()).show(ui, |ui| {
            if let (Some(a), Some(b)) = (chords.first(), chords.last()) {
                let text = format!(
                    "{} … {}",
                    keys_of(*a, platform).text(),
                    keys_of(*b, platform).text()
                );
                ui.add(Keycap::new(Keys::words(&[text.as_str()])));
            }
        });
        return;
    }
    let before = kb.shown(keymap, action).and_then(shortcut);
    let mut value = before;
    let conflict = kb
        .conflict
        .filter(|c| c.action == action)
        .map(|c| c.used_by.title());
    let changed = kb.is_changed(keymap, action);
    let mut replace = false;
    let mut reset = false;
    SettingsRow::new(action.title()).show(ui, |ui| {
        if changed
            && ui
                .add(IconButton::new(Icon::Undo, format!("Reset {}", action.title())).small())
                .clicked()
        {
            reset = true;
        }
        ui.vertical(|ui| {
            ui.set_max_width(220.0);
            ui.add(
                ShortcutField::new(&mut value, format!("{} shortcut", action.title()))
                    .conflict(conflict, &mut replace),
            );
        });
    });
    if value != before {
        let chord = value.and_then(|v| chord_of(v.logical_key, v.modifiers, platform));
        // A key a chord cannot name is not taken.
        if value.is_none() || chord.is_some() {
            p.send(SettingsAction::Capture { action, chord });
        }
    }
    if replace {
        p.send(SettingsAction::ReplaceShortcut);
    }
    if reset {
        p.send(SettingsAction::ResetShortcut(action));
    }
}
