//! Settings › General (plan-tui-settings 3.1): the terminal's own rows, web search,
//! attached files, the usage history, the `low` command and updates (About's
//! "Check for updates", `about::update_items`). The apps' other rows
//! of General are on Desktop app. The pattern for the page lanes: the layout's rows come
//! from [`rows::row_items`], and the page makes only what is not a row, and the rows it
//! words its own way.

use super::rows::{self, confirm};
use super::{Ask, Detail, Input, Item, Kind, Page, Step, TerminalState, layout};
use crate::app::action::{Effect, TerminalEffect};
use crate::app::model::AppModel;
use crate::app::settings::{self, Section};
use crate::{format, words};

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::General));
    rows::page(m, t, groups, |slot| own(m, t, slot))
}

/// The variable that turns a row off for this run, and what it says.
fn env_reason(t: &TerminalState, id: &str) -> Option<(String, String)> {
    let set = |k: &str, v: &str| t.env.get(k).is_some_and(|x| x == v);
    match id {
        "ui.mouse" if set("LOW_TUI_MOUSE", "0") => Some((
            "LOW_TUI_MOUSE".into(),
            "LOW_TUI_MOUSE=0 is set: the mouse is off for this run.".into(),
        )),
        "ui.intro" if set("LOW_INTRO", "0") => {
            Some(("LOW_INTRO".into(), "LOW_INTRO=0 is set.".into()))
        }
        _ => None,
    }
}

fn own(m: &AppModel, t: &TerminalState, slot: &str) -> Option<Vec<Item>> {
    let s = &m.settings;
    match slot {
        "ui.mouse" | "ui.intro" => {
            let row = super::row(slot)?;
            let mut items = rows::row_items(m, t, row);
            let reason = env_reason(t, slot)
                .map(|(var, why)| (Some(var), why))
                .or_else(|| {
                    (slot == "ui.intro" && s.bool("app.reduce_motion"))
                        .then(|| (None, "Reduce motion is on.".to_string()))
                });
            if let (Some((var, why)), Some(item)) = (reason, items.first_mut()) {
                if let Some(var) = var {
                    item.tag = Some(var.clone());
                    item.marks.source = super::Source::Env(var);
                }
                item.disabled = Some(why);
            }
            Some(items)
        }
        "attachments.storage" => {
            let (value, unused) = match &t.storage {
                None => (String::new(), 0),
                Some(Err(e)) => (e.clone(), 0),
                Some(Ok(u)) => (
                    words::fill(
                        words::STORAGE,
                        &[
                            ("size", &format::bytes(u.bytes)),
                            ("files", &u.files.to_string()),
                            ("unused", &u.unused_files.to_string()),
                        ],
                    ),
                    u.unused_files,
                ),
            };
            Some(vec![
                Item {
                    id: slot.into(),
                    kind: Kind::Fact,
                    label: "Storage".into(),
                    value,
                    ..Item::default()
                },
                Item {
                    id: format!("{slot}#clean"),
                    kind: Kind::Button,
                    depth: 1,
                    label: words::CLEAN_UP.into(),
                    disabled: (unused == 0).then(|| words::NO_FILE_UNUSED.into()),
                    ..Item::default()
                },
            ])
        }
        "+open-usage" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Link,
            label: words::OPEN_USAGE.into(),
            ..Item::default()
        }]),
        "general.low_command" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Fact,
            label: "The low command".into(),
            value: s
                .facts
                .low_command
                .as_deref()
                .map(|p| words::fill(words::INSTALLED_AT, &[("path", p)]))
                .unwrap_or_default(),
            ..Item::default()
        }]),
        "app.check_updates" => Some(super::about::update_items(m, slot, words::CHECK_NOW)),
        _ => None,
    }
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    if let Some(row) = item.row().filter(|r| r.key().is_some()) {
        return rows::row_detail(m, row, item);
    }
    let help = match item.id.as_str() {
        "app.check_updates" | "app.check_updates#progress" => settings::UPDATES_HELP,
        "+open-usage" => "Every request's tokens and cost, by day, model and project.",
        _ => "",
    };
    let notes = if item.id.starts_with("app.check_updates") {
        super::about::update_notes(m, item)
    } else {
        item.disabled.clone().into_iter().collect()
    };
    Detail {
        title: item.label.clone(),
        help: help.into(),
        acts: item.acts.clone(),
        notes,
        ..Detail::default()
    }
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    match (item.id.as_str(), &input) {
        ("+open-usage", Input::Enter) => Step::Ask(Ask::Go(Page::Usage)),
        ("attachments.storage#clean", Input::Enter) => {
            if let Some(why) = &item.disabled {
                return Step::Say(why.clone());
            }
            let Some(Ok(u)) = &t.storage else {
                return Step::Nothing;
            };
            confirm(
                words::fill(
                    words::CLEAN_UP_QUESTION,
                    &[
                        ("n", &u.unused_files.to_string()),
                        ("size", &format::bytes(u.unused_bytes)),
                    ],
                ),
                None,
                Step::Ask(Ask::Run(Effect::Terminal(TerminalEffect::CleanUp))),
            )
        }
        (id, _) if id.starts_with("app.check_updates") => {
            super::about::update_input(m, item, input)
        }
        ("general.low_command", Input::Act('c')) => s
            .facts
            .low_command
            .clone()
            .map_or(Step::Nothing, |p| Step::Ask(Ask::Copy(p))),
        _ => match item.row().filter(|r| r.key().is_some()) {
            Some(row) => rows::row_input(m, row, item, input),
            None => Step::Nothing,
        },
    }
}
