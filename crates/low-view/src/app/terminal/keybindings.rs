//! Settings › Keybindings (plan-tui-settings 3.9): "Search shortcuts" and Show (This
//! terminal or All), the keyboard map's groups with one row an action, capture (Enter takes
//! the next chord), a conflict and Replace, a typed chord (`t`) for chords a terminal cannot
//! send, `r` on one, "Reset all…", and the two notes on chords a terminal may not pass.
//!
//! The chords are the app's [`crate::keymap::Keymap`] (`AppModel::keymap`), changed through
//! the reducer's `Capture`, `ReplaceShortcut` and `ResetShortcut`, which write `[keys]`.

use super::providers::text;
use super::rows::{self, confirm};
use super::{
    Act, Detail, Does, Editor, Input, Item, Kind, Marks, Page, Step, TerminalState, layout,
};
use crate::app::action::UiAction;
use crate::app::model::AppModel;
use crate::app::settings::{self, Applies, Section, SettingsAction as A};
use crate::keymap::{Action, Chord, Group, Key};
use crate::words;

/// The actions the terminal interface takes from the keymap: the six of the chat, and
/// Settings, Model manager and Usage.
pub const TERMINAL_ACTIONS: [Action; 9] = [
    Action::Settings,
    Action::Models,
    Action::Usage,
    Action::Shortcuts,
    Action::StopTurn,
    Action::CycleMode,
    Action::ToggleReasoning,
    Action::ToggleLastTool,
    Action::JumpToLatest,
];

/// Where Show is on All rather than This terminal, in [`TerminalState::open`].
const SHOW_ALL: &str = "keys#all";

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Keybindings));
    rows::page(m, t, groups, |slot| own(m, t, slot))
}

fn own(m: &AppModel, t: &TerminalState, slot: &str) -> Option<Vec<Item>> {
    let kb = &m.settings.keybindings;
    let all = t.open.contains(SHOW_ALL);
    match slot {
        "+search" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::TextValue,
            label: words::SEARCH_SHORTCUTS.into(),
            value: kb.query.clone(),
            ..Item::default()
        }]),
        "+show" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Choice,
            label: words::SHOW_FILTER.into(),
            value: if all {
                words::ALL.into()
            } else {
                words::THIS_TERMINAL.into()
            },
            ..Item::default()
        }]),
        "+shortcuts" => Some(shortcuts(m, all)),
        "+reset-all" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Button,
            label: words::RESET_ALL.into(),
            value: words::RESET_ALL.into(),
            ..Item::default()
        }]),
        _ => None,
    }
}

/// The groups of the keyboard map, each with its heading, its note and its actions.
fn shortcuts(m: &AppModel, all: bool) -> Vec<Item> {
    let kb = &m.settings.keybindings;
    let mut out = Vec::new();
    for group in Group::ALL {
        let actions: Vec<Action> = kb
            .visible(&m.keymap, group)
            .into_iter()
            .filter(|a| all || TERMINAL_ACTIONS.contains(a))
            .collect();
        let note = settings::group_note(group).filter(|_| all && kb.query.trim().is_empty());
        if actions.is_empty() && note.is_none() {
            continue;
        }
        out.push(Item {
            id: format!("#keys.{}", group.title()),
            kind: Kind::Heading,
            label: group.title().into(),
            ..Item::default()
        });
        if let Some(n) = note {
            out.push(text(&format!("keys.{}#note", group.title()), n));
        }
        for a in actions {
            out.push(shortcut(m, a));
        }
    }
    out
}

/// Chords as keycaps show them: `Ctrl+T`, `Shift+Tab`, `End`.
pub fn keycap(c: &Chord) -> String {
    let m = c.mods;
    let mut parts: Vec<String> = [
        (m.cmd, "Cmd"),
        (m.ctrl, "Ctrl"),
        (m.alt, "Alt"),
        (m.shift, "Shift"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, name)| name.to_string())
    .collect();
    let key = c.key.wire();
    parts.push(match key.as_str() {
        "page_up" => "PgUp".into(),
        "page_down" => "PgDn".into(),
        k if k.chars().count() == 1 => k.to_uppercase(),
        k => {
            let mut cs = k.chars();
            cs.next()
                .map(|f| f.to_uppercase().chain(cs).collect())
                .unwrap_or_default()
        }
    });
    parts.join("+")
}

fn keycaps(chords: &[Chord]) -> String {
    chords.iter().map(keycap).collect::<Vec<_>>().join("  ")
}

fn shortcut_id(a: Action) -> String {
    format!("key.{}", a.name())
}

fn action_of(id: &str) -> Option<Action> {
    Action::from_name(id.strip_prefix("key.")?)
}

fn shortcut(m: &AppModel, a: Action) -> Item {
    let kb = &m.settings.keybindings;
    let chords = m.keymap.chords(a);
    // "Session 1 to 9 in the sidebar" is a family, shown as it is.
    if settings::is_family(a) {
        let value = match (chords.first(), chords.last()) {
            (Some(f), Some(l)) if chords.len() > 1 => format!("{} … {}", keycap(f), keycap(l)),
            _ => keycaps(chords),
        };
        return Item {
            id: shortcut_id(a),
            kind: Kind::Fact,
            label: a.title().into(),
            value,
            ..Item::default()
        };
    }
    let conflict = kb.conflict.filter(|c| c.action == a);
    let value = match conflict {
        Some(c) => keycap(&c.chord),
        None => keycaps(chords),
    };
    let mut lines = Vec::new();
    if let Some(c) = conflict {
        lines.push(words::fill(words::USED_BY, &[("title", c.used_by.title())]));
    }
    let mut acts = vec![Act::new('t', words::TYPE_A_CHORD, Does::Run)];
    if conflict.is_some() {
        acts.insert(
            0,
            Act::new(super::providers::ENTER, words::REPLACE, Does::Run),
        );
    }
    Item {
        id: shortcut_id(a),
        kind: Kind::Shortcut,
        label: a.title().into(),
        value,
        lines,
        marks: Marks {
            changed: kb.is_changed(&m.keymap, a),
            pending: m.settings.pending_on("keys"),
            failed: conflict.is_some(),
            ..Marks::default()
        },
        acts,
        ..Item::default()
    }
}

/// Whether a chord is one a terminal may not pass on: Ctrl with punctuation, or Ctrl+Shift
/// with a letter. A rule of thumb, not verified by terminal.
fn may_not_arrive(c: &Chord) -> bool {
    match c.key {
        Key::Char(ch) if c.mods.ctrl => {
            (!ch.is_alphanumeric() && ch != ' ') || (c.mods.shift && ch.is_alphabetic())
        }
        _ => false,
    }
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        ..Detail::default()
    };
    match item.id.as_str() {
        "+search" => d.help = "Finds a shortcut by what it does, its name or its keys.".into(),
        "+show" => {
            d.help = format!(
                "{}: the {} actions the terminal interface takes from the keyboard map. {}: \
                 every action, as the apps list them.",
                words::THIS_TERMINAL,
                TERMINAL_ACTIONS.len(),
                words::ALL
            );
            d.facts.push((
                words::CHOICES.into(),
                format!("{} · {}", words::THIS_TERMINAL, words::ALL),
            ));
        }
        "+reset-all" => d.help = words::RESET_SHORTCUTS_DETAIL.into(),
        _ => {}
    }
    let Some(a) = action_of(&item.id) else {
        return d;
    };
    d.help = a.name().into();
    let platform = m.keymap.platform();
    let defaults = a.defaults(platform);
    let chords = m.keymap.chords(a);
    d.facts.push((words::VALUE.into(), item.value.clone()));
    d.facts.push((
        words::DEFAULT.into(),
        if defaults.is_empty() {
            words::NONE.into()
        } else {
            keycaps(&defaults)
        },
    ));
    d.facts
        .push((words::STORED_IN.into(), super::scope_file(m).1.to_string()));
    d.facts
        .push((String::new(), format!("[keys] \"{}\"", a.name())));
    d.facts.push((
        words::APPLIES.into(),
        format!("{}, in the terminal and both apps", Applies::Now.words()),
    ));
    d.notes.extend(item.lines.iter().cloned());
    if chords.iter().any(|c| c.mods.cmd) {
        d.notes.push(words::NO_COMMAND_KEY.into());
    }
    if chords.iter().any(may_not_arrive) {
        d.notes.push(words::CHORD_MAY_NOT_ARRIVE.into());
    }
    if item.marks.changed {
        d.notes
            .insert(0, format!("● {} · {}", words::CHANGED, words::R_RESETS));
    }
    d
}

fn ui(a: A) -> UiAction {
    UiAction::Settings(a)
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    match (item.id.as_str(), &input) {
        ("+search", Input::Enter) => {
            return Step::Edit(Editor::Text {
                placeholder: String::new(),
                text: s.keybindings.query.clone(),
            });
        }
        ("+search", Input::Text(q)) => return Step::settings(A::ShortcutSearch(q.clone())),
        ("+show", Input::Enter) => {
            return Step::Edit(Editor::Choice {
                title: words::SHOW_FILTER.into(),
                choices: vec![
                    (
                        words::THIS_TERMINAL.into(),
                        Some(words::DEFAULT.to_lowercase()),
                    ),
                    (words::ALL.into(), None),
                ],
                at: usize::from(t.open.contains(SHOW_ALL)),
                filter: false,
            });
        }
        ("+show", Input::Pick(i)) => {
            if *i == 1 {
                t.open.insert(SHOW_ALL.into());
            } else {
                t.open.remove(SHOW_ALL);
            }
            return Step::Nothing;
        }
        ("+reset-all", Input::Enter) => {
            return confirm(
                words::RESET_SHORTCUTS.into(),
                Some(words::RESET_SHORTCUTS_DETAIL),
                Step::Do(vec![ui(A::ResetAllShortcuts), ui(A::Confirm)]),
            );
        }
        _ => {}
    }
    let Some(a) = action_of(&item.id) else {
        return Step::Nothing;
    };
    if settings::is_family(a) {
        return Step::Nothing;
    }
    let conflict = s.keybindings.conflict.filter(|c| c.action == a);
    match input {
        // On a conflict, Enter is Replace: the other action loses the chord.
        Input::Enter | Input::Act(super::providers::ENTER) if conflict.is_some() => {
            Step::settings(A::ReplaceShortcut)
        }
        Input::Enter => Step::Edit(Editor::Chord),
        // Esc on a conflict leaves both as they were: the action takes its own chord back.
        Input::Cancel => match (conflict, m.keymap.chord(a)) {
            (Some(_), Some(c)) => Step::settings(A::Capture {
                action: a,
                chord: Some(c),
            }),
            _ => Step::Nothing,
        },
        Input::Chord(chord) => Step::settings(A::Capture { action: a, chord }),
        Input::Act('t') => Step::Edit(Editor::Text {
            placeholder: "ctrl+shift+p".into(),
            text: String::new(),
        }),
        Input::Text(typed) => {
            let mut chords = Vec::new();
            for part in typed.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                match Chord::parse(part) {
                    Ok(c) => chords.push(c),
                    Err(_) => return Step::Say(words::NOT_CHORD.into()),
                }
            }
            if chords.is_empty() {
                return Step::Say(words::NOT_CHORD.into());
            }
            // Each capture puts its chord first: the last one taken leads.
            Step::Do(
                chords
                    .into_iter()
                    .rev()
                    .map(|c| {
                        ui(A::Capture {
                            action: a,
                            chord: Some(c),
                        })
                    })
                    .collect(),
            )
        }
        Input::Reset => {
            if m.keymap.is_default(a) && conflict.is_none() {
                Step::Say(words::ALREADY_DEFAULT.into())
            } else {
                Step::settings(A::ResetShortcut(a))
            }
        }
        _ => Step::Nothing,
    }
}
