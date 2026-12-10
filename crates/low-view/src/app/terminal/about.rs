//! Settings › About: the mark, the version, "Check for updates" with what it found, the
//! licence, the three links (Enter opens one, `c` copies it), the privacy line and the
//! licences of bundled components.
//!
//! "Check for updates" is also General's: [`update_items`], [`update_notes`] and
//! [`update_input`] serve both. Enter checks, updates or restarts by where the update is;
//! `x` cancels it, `o` opens "What's new" and `c` copies the command to run.

use super::{Act, Ask, Detail, Does, Input, Item, Kind, Page, Step, TerminalState, layout, rows};
use crate::app::model::AppModel;
use crate::app::settings::{
    self, LICENSE, PRIVACY, Section, SettingsAction, UPDATES_HELP, UpdatePhase,
};
use crate::words;

/// The links, in order: their item ids, labels and addresses.
const LINKS: [(&str, &str, &str); 3] = [
    (
        "about.links#docs",
        words::DOCUMENTATION,
        low_types::DOCS_URL,
    ),
    ("about.links#source", words::SOURCE, low_types::SOURCE_URL),
    (
        "about.links#report",
        words::REPORT_PROBLEM,
        low_types::REPORT_URL,
    ),
];

/// The disclosure's id, which [`TerminalState::open`] holds while it is open.
const LICENCES: &str = "about.licences";

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    rows::page(
        m,
        t,
        layout(Page::Section(Section::About)),
        |slot| match slot {
            "+mark" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Text,
                label: "LOW".into(),
                ..Item::default()
            }]),
            "about.version" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Fact,
                label: "Version".into(),
                value: s.facts.version.clone(),
                acts: vec![Act::new('c', words::COPY, Does::Copy)],
                ..Item::default()
            }]),
            "about.updates" => Some(update_items(m, slot, "Check for updates")),
            "about.license" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Fact,
                label: words::LICENCE.into(),
                value: LICENSE.into(),
                ..Item::default()
            }]),
            "about.links" => Some(
                LINKS
                    .iter()
                    .map(|(id, label, _)| Item {
                        id: (*id).into(),
                        kind: Kind::Link,
                        label: (*label).into(),
                        acts: vec![Act::new('c', words::COPY, Does::Copy)],
                        ..Item::default()
                    })
                    .collect(),
            ),
            "about.privacy" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Text,
                label: PRIVACY.into(),
                ..Item::default()
            }]),
            "about.licences" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Block,
                label: "Licences of bundled components".into(),
                lines: if t.open.contains(LICENCES) {
                    vec![words::LICENCES_NOTE.into()]
                } else {
                    Vec::new()
                },
                ..Item::default()
            }]),
            _ => None,
        },
    )
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let help = match item.id.as_str() {
        "about.updates" | "about.updates#progress" => UPDATES_HELP,
        "about.licences" => words::LICENCES_NOTE,
        _ => "",
    };
    let notes = if item.id.starts_with("about.updates") {
        update_notes(m, item)
    } else {
        item.disabled.clone().into_iter().collect()
    };
    Detail {
        title: item.label.clone(),
        help: help.into(),
        facts: match item.id.as_str() {
            "about.version" | "about.license" => {
                vec![(words::VALUE.into(), item.value.clone())]
            }
            id if id.starts_with("about.links#") => LINKS
                .iter()
                .find(|(link, ..)| *link == id)
                .map(|(.., url)| (words::VALUE.into(), (*url).to_string()))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        },
        acts: item.acts.clone(),
        notes,
    }
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    match (item.id.as_str(), input) {
        ("about.version", Input::Act('c')) => Step::Ask(Ask::Copy(s.facts.version.clone())),
        (id, input) if id.starts_with("about.updates") => update_input(m, item, input),
        (id, input @ (Input::Enter | Input::Act('c'))) if id.starts_with("about.links#") => {
            match LINKS.iter().find(|(link, ..)| *link == id) {
                Some((.., url)) if input == Input::Enter => Step::Ask(Ask::Open((*url).into())),
                Some((.., url)) => Step::Ask(Ask::Copy((*url).into())),
                None => Step::Nothing,
            }
        }
        (LICENCES, Input::Enter | Input::Space) => {
            if !t.open.remove(LICENCES) {
                t.open.insert(LICENCES.into());
            }
            Step::Nothing
        }
        _ => Step::Nothing,
    }
}

/// The id of the bar under "Check for updates" while an update downloads.
fn progress_id(slot: &str) -> String {
    format!("{slot}#progress")
}

/// "Check for updates" (`slot`: About's or General's row): the button, whose value is
/// what Enter does now (`idle` before there is an update to act on), with the lines of
/// [`settings::updates_view`] under it, then, while the update job runs, a bar that says
/// what it does ([`settings::update_progress`]).
pub(crate) fn update_items(m: &AppModel, slot: &str, idle: &str) -> Vec<Item> {
    let s = &m.settings;
    let view = settings::updates_view(s);
    let mut acts = Vec::new();
    let mut lines = Vec::new();
    let mut bar = None;
    if let Some(v) = &view {
        // While it runs, the bar says what it does, and how far under it: the line is too
        // long for a bar beside it.
        match (v.progress, settings::update_progress(s)) {
            (Some(fill), Some((doing, size))) => {
                bar = Some(Item {
                    id: progress_id(slot),
                    kind: Kind::Progress(fill),
                    depth: 1,
                    label: doing,
                    lines: size.into_iter().collect(),
                    acts: vec![Act::new('x', words::CANCEL, Does::Remove)],
                    ..Item::default()
                });
            }
            _ => lines.push(v.line.clone()),
        }
        lines.extend(v.detail.clone());
        lines.extend(v.command.clone());
        if v.cancel {
            acts.push(Act::new('x', words::CANCEL, Does::Remove));
        }
        if v.command.is_some() {
            acts.push(Act::new('c', words::COPY, Does::Copy));
        }
        if v.whats_new.is_some() {
            acts.push(Act::new('o', words::WHATS_NEW, Does::Open));
        }
    }
    let value = match view.as_ref().and_then(|v| v.primary) {
        Some(b) => b.label(),
        None => idle,
    };
    let mut items = vec![Item {
        id: slot.into(),
        kind: Kind::Button,
        label: "Check for updates".into(),
        value: value.into(),
        lines,
        disabled: settings::updates_reason(s)
            .map(|r| words::fill(words::NOT_AVAILABLE, &[("reason", r)])),
        acts,
        ..Item::default()
    }];
    items.extend(bar);
    items
}

/// The inspector's notes for "Check for updates" and its bar: why it cannot run, else
/// what the area says.
pub(crate) fn update_notes(m: &AppModel, item: &Item) -> Vec<String> {
    if let Some(why) = &item.disabled {
        return vec![why.clone()];
    }
    let Some(v) = settings::updates_view(&m.settings) else {
        return Vec::new();
    };
    let mut notes = vec![v.line];
    notes.extend(v.detail);
    notes.extend(v.command);
    notes
}

/// A key on "Check for updates" or its bar. Enter: "Check now", "Update", "Restart now"
/// or "Try again", by where the update is, and nothing while it downloads; `x` cancels
/// it; `o` opens "What's new"; `c` copies the command to run.
pub(crate) fn update_input(m: &AppModel, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    let view = settings::updates_view(s);
    let bar = item.id.ends_with("#progress");
    match input {
        Input::Enter if bar => Step::Nothing,
        Input::Enter => {
            if let Some(why) = &item.disabled {
                return Step::Say(why.clone());
            }
            match view.as_ref().and_then(|v| v.primary) {
                Some(b) => Step::settings(b.action()),
                None if settings::updating(s) => Step::Nothing,
                // A ready update LOW does not put in place: the command is the way.
                None if matches!(s.update, UpdatePhase::Ready { .. }) => Step::Nothing,
                None => Step::settings(SettingsAction::CheckUpdates),
            }
        }
        Input::Act('x') if view.as_ref().is_some_and(|v| v.cancel) => {
            Step::settings(SettingsAction::CancelUpdate)
        }
        Input::Act('o') => view
            .and_then(|v| v.whats_new)
            .map_or(Step::Nothing, |u| Step::Ask(Ask::Open(u))),
        Input::Act('c') => view
            .and_then(|v| v.command)
            .map_or(Step::Nothing, |c| Step::Ask(Ask::Copy(c))),
        _ => Step::Nothing,
    }
}
