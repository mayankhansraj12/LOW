//! Settings › Advanced (plan-tui-settings 3.13): LOW's files and folders, the engine and
//! the Claude fallback, the sub-agents' rows (their tools checked by name), diagnostics
//! and setup.

use super::local::tilde;
use super::rows::{self, row_detail, row_input};
use super::{Act, Ask, Detail, Does, Input, Item, Kind, Page, Step, TerminalState, layout};
use super::{expand_home, scope_file};
use crate::app::model::AppModel;
use crate::app::settings::{Section, SettingsAction};
use crate::words;

/// The built-in tools a sub-agent can have: the engine never gives one `ask`, `edit`,
/// `exit_plan`, `task`, `todo` or `write` (`low_core::engine::CHILD_NEVER`).
pub(crate) const SUB_AGENT_TOOLS: &[&str] =
    &["bash", "fetch", "glob", "grep", "read", "recall", "skill"];
/// A name that is no tool a sub-agent can have.
pub(crate) const NOT_A_TOOL: &str = "{name} is not a tool a sub-agent can have. The tools are: \
     {tools}.";
/// credentials.toml's value: its path is never shown.
pub(crate) const NEVER_OPENED: &str = "never opened from here";
/// The inspector of config.toml.
pub(crate) const CONFIG_HELP: &str = "LOW's settings file. Enter opens it in your editor \
     ($VISUAL, then $EDITOR, then vi); LOW reads it again when the editor closes, and says so \
     if it does not parse.";
/// The inspector of the themes folder, Sessions and Logs.
pub(crate) const FOLDER_HELP: &str = "Enter shows the folder in the file manager.";

/// The inspector of the two diagnostics buttons.
pub(crate) const DIAGNOSTICS_HELP: &str = "What low doctor prints, to read here or to copy.";

/// The files and folders of Advanced › Files: id, label, path.
fn files(m: &AppModel) -> Vec<(&'static str, String, String)> {
    let f = &m.settings.facts;
    let (config, name) = scope_file(m);
    vec![
        ("advanced.files#config", name.into(), config),
        (
            "advanced.files#themes",
            words::THEMES_FOLDER.into(),
            f.themes_dir.clone(),
        ),
        (
            "advanced.files#sessions",
            words::SESSIONS.into(),
            f.sessions_dir.clone(),
        ),
        (
            "advanced.files#logs",
            words::LOGS.into(),
            f.logs_dir.clone(),
        ),
    ]
}

fn path_of(m: &AppModel, id: &str) -> Option<String> {
    files(m)
        .into_iter()
        .find(|(i, _, _)| *i == id)
        .map(|(_, _, p)| p)
        .filter(|p| !p.is_empty())
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    rows::page(
        m,
        t,
        layout(Page::Section(Section::Advanced)),
        |slot| match slot {
            "advanced.files" => {
                let mut out: Vec<Item> = files(m)
                    .into_iter()
                    .map(|(id, label, path)| {
                        let mut acts = vec![
                            Act::new('o', words::SHOW_IN_FILE_MANAGER, Does::Open),
                            Act::new('c', words::COPY, Does::Copy),
                        ];
                        if id == "advanced.files#config" {
                            acts.insert(0, Act::new('e', words::EDIT, Does::Open));
                        }
                        Item {
                            id: id.into(),
                            kind: Kind::Link,
                            label,
                            value: tilde(&path),
                            acts,
                            ..Item::default()
                        }
                    })
                    .collect();
                out.push(Item {
                    id: "advanced.files#credentials".into(),
                    kind: Kind::Fact,
                    label: "credentials.toml".into(),
                    value: NEVER_OPENED.into(),
                    ..Item::default()
                });
                Some(out)
            }
            "advanced.engine" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Fact,
                label: "Engine".into(),
                value: if t.session.is_some() {
                    words::ENGINE_RUNNING.into()
                } else {
                    words::NO_SESSION.into()
                },
                ..Item::default()
            }]),
            "agents.tools" => {
                let row = super::row(slot)?;
                let mut out = vec![Item {
                    id: format!("{slot}#label"),
                    kind: Kind::Text,
                    label: row.label.into(),
                    ..Item::default()
                }];
                out.extend(rows::row_items(m, t, row));
                Some(out)
            }
            "advanced.diagnostics" => Some(vec![
                Item {
                    id: "advanced.diagnostics#view".into(),
                    kind: Kind::Button,
                    label: "Diagnostics".into(),
                    value: words::VIEW.into(),
                    ..Item::default()
                },
                Item {
                    id: "advanced.diagnostics#copy".into(),
                    kind: Kind::Button,
                    label: "Diagnostics".into(),
                    value: words::COPY_DIAGNOSTICS.into(),
                    lines: s
                        .diagnosing
                        .then(|| words::CHECKING.to_string())
                        .into_iter()
                        .collect(),
                    ..Item::default()
                },
            ]),
            "advanced.setup" => Some(vec![Item {
                id: slot.into(),
                kind: Kind::Button,
                label: "Setup".into(),
                value: words::RUN_SETUP_AGAIN.into(),
                ..Item::default()
            }]),
            _ => None,
        },
    )
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let plain = |help: &str| Detail {
        title: item.label.clone(),
        help: help.into(),
        acts: item.acts.clone(),
        notes: item.disabled.clone().into_iter().collect(),
        ..Detail::default()
    };
    match item.id.as_str() {
        "advanced.files#config" => {
            let mut d = plain(CONFIG_HELP);
            d.facts.push((String::new(), item.value.clone()));
            d
        }
        "advanced.files#themes" | "advanced.files#sessions" | "advanced.files#logs" => {
            let mut d = plain(FOLDER_HELP);
            d.facts.push((String::new(), item.value.clone()));
            d
        }
        "advanced.files#credentials" => plain(words::CREDENTIALS_NEVER_OPENED),
        "advanced.engine" => plain(words::ENGINE_INSIDE),
        "advanced.diagnostics#view" | "advanced.diagnostics#copy" => plain(DIAGNOSTICS_HELP),
        "advanced.setup" => plain(words::SETUP_NOTE),
        _ => match item.row().filter(|r| r.key().is_some()) {
            Some(row) => row_detail(m, row, item),
            None => plain(""),
        },
    }
}

/// What is wrong with a sub-agent's tool name, when it is no tool.
pub(crate) fn tool_problem(name: &str) -> Option<String> {
    (!SUB_AGENT_TOOLS.contains(&name)).then(|| {
        words::fill(
            NOT_A_TOOL,
            &[("name", name), ("tools", &SUB_AGENT_TOOLS.join(", "))],
        )
    })
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let id = item.id.as_str();
    if let Some(path) = path_of(m, id) {
        return match input {
            Input::Enter | Input::Act('e') if id == "advanced.files#config" => {
                Step::Ask(Ask::Edit {
                    file: path,
                    key: None,
                })
            }
            Input::Enter | Input::Act('o') => Step::Ask(Ask::Reveal(expand_home(&path))),
            Input::Act('c') => Step::Ask(Ask::Copy(path)),
            _ => Step::Nothing,
        };
    }
    match (id, &input) {
        ("advanced.diagnostics#copy", Input::Enter) => {
            if m.settings.diagnosing {
                Step::Nothing
            } else {
                Step::settings(SettingsAction::CopyDiagnostics)
            }
        }
        // View shows `low doctor`'s report in the screen's long-text box, which needs a way
        // to hand the screen that text (asked of the lead); until then it does nothing.
        ("advanced.diagnostics#view", _) => Step::Nothing,
        ("advanced.setup", Input::Enter) => Step::Ask(Ask::Setup),
        ("agents.tools#+", Input::Text(name)) => match tool_problem(name.trim()) {
            Some(p) if !name.trim().is_empty() => Step::Say(p),
            _ => match item.row() {
                Some(row) => row_input(m, row, item, input),
                None => Step::Nothing,
            },
        },
        _ => match item.row().filter(|r| r.key().is_some()) {
            Some(row) => row_input(m, row, item, input),
            None => Step::Nothing,
        },
    }
}
