//! Settings › Appearance (plan-tui-settings 3.2): one radio row a theme, the themes
//! folder, the two reasoning rows and Reduce motion.
//!
//! A theme's item is `theme#<name>`: the screen draws the preview of the theme under the
//! cursor from that name (`Detail`'s "Preview" says it too), and Enter keeps it
//! ([`SettingsAction::Theme`]). Moving away without Enter changes nothing.

use super::rows::{self, row_detail, row_input};
use super::{Act, Ask, Detail, Does, Input, Item, Kind, Marks, Page, Source, Step, TerminalState};
use super::{expand_home, layout};
use crate::app::model::AppModel;
use crate::app::settings::{Section, Settings, SettingsAction};
use crate::theme::{self, Theme};
use crate::words;
use low_types::Level;
use std::path::Path;

/// The banner, and the reason every theme is dim, when `NO_COLOR` is set (2.12).
pub(crate) const NO_COLOR_IS_SET: &str = "NO_COLOR is set: the mono theme is used.";
/// The inspector of a theme.
pub(crate) const THEME_HELP: &str = "The terminal and the app share the themes. Moving over a \
     theme previews it; Enter keeps it.";
pub(crate) const THEMES_NOTE: &str = "Your own themes are files in the themes folder; a theme \
     that does not parse is listed with the reason and cannot be chosen.";
pub(crate) const PREVIEW: &str = "Preview";
pub(crate) const THEME_KEY: &str = "theme (wins over config.toml [ui] theme)";
pub(crate) const SHOW_THINKING_HELP: &str = "Ctrl+T switches it in the chat.";
pub(crate) const REDUCE_MOTION_HELP: &str =
    "No launch animation and a still working light, here and in the app.";

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let mut out = Vec::new();
    if no_color(m, t) {
        out.push(Item {
            id: "!no-color".into(),
            kind: Kind::Banner(Level::Info),
            label: NO_COLOR_IS_SET.into(),
            ..Item::default()
        });
    }
    let groups = layout(Page::Section(Section::Appearance));
    out.extend(rows::page(m, t, groups, |slot| match slot {
        "theme" => Some(themes(m, t)),
        "+themes-folder" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Link,
            label: words::OPEN_THEMES_FOLDER.into(),
            acts: vec![
                Act::new('o', words::SHOW_IN_FILE_MANAGER, Does::Open),
                Act::new('c', words::COPY, Does::Copy),
            ],
            ..Item::default()
        }]),
        _ => None,
    }));
    out
}

fn no_color(m: &AppModel, t: &TerminalState) -> bool {
    m.settings.facts.no_color || t.env.contains_key("NO_COLOR")
}

/// The theme `[ui] theme` names: what `r` goes back to.
fn default_theme(m: &AppModel) -> String {
    super::row("theme")
        .and_then(|r| rows::default_of(m, r))
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "low-dark".into())
}

/// The themes on offer: the ones Settings read (the built-in ones before a load), then
/// the files in the themes folder that do not parse, each with the parser's reason.
pub(crate) fn listed(s: &Settings) -> Vec<(String, bool, Option<String>)> {
    let mut out: Vec<(String, bool, Option<String>)> = if s.themes.is_empty() {
        theme::BUILTIN
            .iter()
            .map(|n| (n.to_string(), true, None))
            .collect()
    } else {
        s.themes
            .iter()
            .map(|t| (t.name.clone(), theme::builtin(&t.name).is_some(), None))
            .collect()
    };
    if !s.facts.themes_dir.is_empty() {
        let dir = Path::new(&s.facts.themes_dir);
        for name in theme::names(dir) {
            if out.iter().any(|(n, _, _)| *n == name) {
                continue;
            }
            if let Err(e) = theme::find(dir, &name) {
                out.push((name, false, Some(e)));
            }
        }
    }
    out
}

fn themes(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    let default = default_theme(m);
    let dim = no_color(m, t).then(|| NO_COLOR_IS_SET.to_string());
    listed(s)
        .into_iter()
        .map(|(name, builtin, broken)| {
            let chosen = name == s.theme;
            Item {
                id: format!("theme#{name}"),
                kind: Kind::Radio(chosen),
                label: name.clone(),
                value: if builtin {
                    words::BUILT_IN.into()
                } else {
                    words::YOURS_THEME.into()
                },
                marks: Marks {
                    changed: chosen && name != default,
                    source: Source::Prefs,
                    ..Marks::default()
                },
                disabled: dim.clone().or(broken),
                ..Item::default()
            }
        })
        .collect()
}

/// A theme's colours by name, built in or read.
fn colours(s: &Settings, name: &str) -> Option<Theme> {
    s.themes
        .iter()
        .find(|t| t.name == name)
        .cloned()
        .or_else(|| theme::builtin(name))
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let s = &m.settings;
    if let Some(name) = item.id.strip_prefix("theme#") {
        let mut notes = Vec::new();
        if item.marks.changed {
            notes.push(format!("● {} · {}", words::CHANGED, words::R_RESETS));
        }
        notes.extend(item.disabled.clone());
        notes.push(THEMES_NOTE.into());
        if let Some(t) = colours(s, name) {
            notes.extend(
                t.colors
                    .entries()
                    .iter()
                    .map(|(role, rgb)| format!("{role:<11} {}", rgb.hex())),
            );
        }
        return Detail {
            title: "Theme".into(),
            help: THEME_HELP.into(),
            facts: vec![
                (words::VALUE.into(), s.theme.clone()),
                (words::DEFAULT.into(), default_theme(m)),
                (PREVIEW.into(), name.to_string()),
                (words::STORED_IN.into(), "ui.toml".into()),
                (String::new(), THEME_KEY.into()),
                (
                    words::APPLIES.into(),
                    crate::app::settings::Applies::Now.words().into(),
                ),
            ],
            acts: item.acts.clone(),
            notes,
        };
    }
    if item.id == "+themes-folder" {
        return Detail {
            title: item.label.clone(),
            help: super::local::tilde(&s.facts.themes_dir),
            acts: item.acts.clone(),
            ..Detail::default()
        };
    }
    if item.id == "!no-color" {
        return Detail {
            title: item.label.clone(),
            ..Detail::default()
        };
    }
    match item.row() {
        Some(row) => {
            let mut d = row_detail(m, row, item);
            if d.help.is_empty() {
                d.help = match row.id {
                    "show_thinking" => SHOW_THINKING_HELP.into(),
                    "app.reduce_motion" => REDUCE_MOTION_HELP.into(),
                    _ => String::new(),
                };
            }
            d
        }
        None => Detail {
            title: item.label.clone(),
            ..Detail::default()
        },
    }
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    if let Some(name) = item.id.strip_prefix("theme#") {
        return match input {
            Input::Enter | Input::Space => {
                if let Some(why) = &item.disabled {
                    Step::Say(why.clone())
                } else if name == s.theme {
                    Step::Nothing
                } else {
                    Step::settings(SettingsAction::Theme(name.to_string()))
                }
            }
            Input::Reset => {
                let back = default_theme(m);
                if s.theme == back {
                    Step::Say(words::ALREADY_DEFAULT.into())
                } else {
                    Step::settings(SettingsAction::Theme(back))
                }
            }
            _ => Step::Nothing,
        };
    }
    if item.id == "+themes-folder" {
        let dir = &s.facts.themes_dir;
        return match input {
            Input::Enter | Input::Act('o') if !dir.is_empty() => {
                Step::Ask(Ask::Reveal(expand_home(dir)))
            }
            Input::Act('c') if !dir.is_empty() => Step::Ask(Ask::Copy(dir.clone())),
            _ => Step::Nothing,
        };
    }
    match item.row() {
        Some(row) if row.key().is_some() || row.id == "show_thinking" => {
            if row.id == "show_thinking" && input == Input::Reset && !item.marks.changed {
                return Step::Say(words::ALREADY_DEFAULT.into());
            }
            row_input(m, row, item, input)
        }
        _ => Step::Nothing,
    }
}
