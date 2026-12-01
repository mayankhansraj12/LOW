//! Settings › Desktop app (plan-tui-settings 3.12): every row of the apps' Settings that
//! only the LOW app uses (`Row.shows == Apps`), kept in the same config.toml: how it
//! starts, its notifications, its look, the editor the Review tab opens, its renderer.

use super::rows::{self, row_detail, row_input};
use super::{Detail, Editor, Input, Item, Kind, Page, Step, TerminalState, layout};
use crate::app::model::AppModel;
use crate::app::settings::{SHORT_NOTES, SettingsAction};
use crate::words;
use serde_json::Value;

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    rows::page(m, t, layout(Page::DesktopApp), |slot| match slot {
        "+intro" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Text,
            label: words::DESKTOP_INTRO.into(),
            ..Item::default()
        }]),
        _ => None,
    })
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let Some(row) = item.row() else {
        return Detail {
            title: item.label.clone(),
            help: words::DESKTOP_INTRO.into(),
            ..Detail::default()
        };
    };
    let mut d = row_detail(m, row, item);
    // A row with a short line of its own shows that; the whole note follows it.
    if let Some((_, short)) = SHORT_NOTES.iter().find(|(id, _)| *id == row.id) {
        if !d.help.is_empty() {
            d.notes.push(d.help.clone());
        }
        d.help = short.to_string();
    }
    if row.id == "advanced.renderer" {
        d.notes.push(words::EGUI_ONLY.into());
    }
    d
}

/// The themes a light or dark theme can be.
fn theme_names(m: &AppModel) -> Vec<String> {
    super::appearance::listed(&m.settings)
        .into_iter()
        .filter(|(_, _, broken)| broken.is_none())
        .map(|(name, _, _)| name)
        .collect()
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let Some(row) = item.row().filter(|r| r.key().is_some()) else {
        return Step::Nothing;
    };
    let key = row.key().unwrap_or(row.id);
    if item.disabled.is_some() || matches!(input, Input::Reset | Input::Act('e')) {
        return row_input(m, row, item, input);
    }
    match (row.id, input) {
        // Light theme · Dark theme: a choice of the themes.
        ("ui.theme_light" | "ui.theme_dark", Input::Enter | Input::Space) => {
            let names = theme_names(m);
            let now = m.settings.str(key).unwrap_or_default();
            let default = rows::default_of(m, row);
            let default = default.as_ref().and_then(Value::as_str);
            Step::Edit(Editor::Choice {
                title: row.label.into(),
                at: names.iter().position(|n| n == now).unwrap_or(0),
                filter: names.len() > 8,
                choices: names
                    .into_iter()
                    .map(|n| {
                        let note =
                            (Some(n.as_str()) == default).then(|| words::DEFAULT.to_lowercase());
                        (n, note)
                    })
                    .collect(),
            })
        }
        ("ui.theme_light" | "ui.theme_dark", Input::Pick(i)) => match theme_names(m).get(i) {
            Some(n) => Step::settings(SettingsAction::Set {
                key: key.into(),
                value: Value::String(n.clone()),
            }),
            None => Step::Nothing,
        },
        // A command without the file's place in it cannot open the file.
        ("app.editor", Input::Text(text))
            if !text.trim().is_empty() && !text.contains("{path}") =>
        {
            Step::Say(words::PUT_PATH.into())
        }
        (_, input) => row_input(m, row, item, input),
    }
}
