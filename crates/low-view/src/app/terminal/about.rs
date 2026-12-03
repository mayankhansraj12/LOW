//! Settings › About: the mark, the version, "Check for updates" with what it found, the
//! licence, the three links (Enter opens one, `c` copies it), the privacy line and the
//! licences of bundled components.

use super::{Act, Ask, Detail, Does, Input, Item, Kind, Page, Step, TerminalState, layout, rows};
use crate::app::model::AppModel;
use crate::app::settings::{
    self, LICENSE, OPEN_RELEASE, PRIVACY, Section, SettingsAction, UPDATES_HELP,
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
            "about.updates" => {
                let line = settings::updates_line(s);
                let url = line.as_ref().and_then(|(_, u)| u.clone());
                Some(vec![Item {
                    id: slot.into(),
                    kind: Kind::Button,
                    label: "Check for updates".into(),
                    value: "Check for updates".into(),
                    lines: line.map(|(l, _)| l).into_iter().collect(),
                    disabled: settings::updates_reason(s)
                        .map(|r| words::fill(words::NOT_AVAILABLE, &[("reason", r)])),
                    acts: url
                        .map(|_| Act::new('o', OPEN_RELEASE, Does::Open))
                        .into_iter()
                        .collect(),
                    ..Item::default()
                }])
            }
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
        "about.updates" => UPDATES_HELP,
        "about.licences" => words::LICENCES_NOTE,
        _ => "",
    };
    let mut notes: Vec<String> = item.disabled.clone().into_iter().collect();
    if item.id == "about.updates" && settings::updates_reason(&m.settings).is_none() {
        notes.extend(item.lines.iter().cloned());
    }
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
        ("about.updates", Input::Enter) => match &item.disabled {
            Some(why) => Step::Say(why.clone()),
            None => Step::settings(SettingsAction::CheckUpdates),
        },
        ("about.updates", Input::Act('o')) => settings::updates_line(s)
            .and_then(|(_, url)| url)
            .map_or(Step::Nothing, |u| Step::Ask(Ask::Open(u))),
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
