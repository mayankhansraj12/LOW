//! Settings › Projects (plan-tui-settings 3.11): one block a project (`AppModel::projects`),
//! its name and whether it is trusted and pinned, then its path and a note; its letters;
//! "+ Add a project…". Stored in LOW's state folder (the project list and `trust.toml`), not
//! in config.toml, so there is no `r` and no scope here.
//!
//! A block's value is the words of its two switches, "Trusted · Pinned" (empty when neither
//! is on); the inspector says each with its letter. Trusting asks first; removing asks
//! first. Rename and Locate… are fields on the block.

use super::providers::{WARN, act_popup, mark, take_mark, text};
use super::rows::confirm;
use super::{Act, Ask, Detail, Does, Editor, Input, Item, Kind, Page, Step, TerminalState, layout};
use crate::app::action::{Effect, UiAction};
use crate::app::model::AppModel;
use crate::app::settings::{Draft, Section, SettingsAction as A};
use crate::words;
use low_types::{Project, ProjectId};
use std::path::Path;

// Words of this page that `low_view::words` does not have yet (plan-tui-settings 4.4).
pub(crate) const STORED_IN_STATE: &str = "trust.toml and projects.toml, in LOW's state folder";
pub(crate) const COPY_PATH: &str = "Copy the path";

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Projects));
    super::rows::page(m, t, groups, |slot| match slot {
        "+projects" => Some(projects(m, t)),
        "+add-project" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::AddEntry,
            label: words::ADD_PROJECT.into(),
            ..Item::default()
        }]),
        _ => None,
    })
}

fn listed(m: &AppModel) -> impl Iterator<Item = &Project> {
    m.projects.iter().filter(|p| !p.scratch)
}

fn projects(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let mut out: Vec<Item> = listed(m).map(|p| block(m, t, p)).collect();
    if out.is_empty() && m.projects_loaded {
        out.push(text("+empty", words::NO_PROJECTS));
    }
    out
}

/// A path with the home folder as `~`.
pub(crate) fn tilde(path: &Path) -> String {
    let shown = path.display().to_string();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match shown.strip_prefix(&home) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
            _ => shown,
        },
        _ => shown,
    }
}

fn block_id(id: &ProjectId) -> String {
    format!("project.{}", id.0)
}

fn block(m: &AppModel, t: &TerminalState, p: &Project) -> Item {
    let mut on = Vec::new();
    if p.trusted {
        on.push(words::TRUSTED);
    }
    if p.pinned {
        on.push(words::PINNED);
    }
    let missing = p.missing || m.settings.facts.missing.contains(&p.id);
    let mut note = Vec::new();
    if t.cwd.as_deref() == Some(p.path.as_path()) {
        note.push(words::THIS_FOLDER);
    }
    if p.trust_pending {
        note.push(words::NOT_DECIDED);
    }
    if missing {
        note.push(words::FOLDER_MISSING);
    }
    let mut line = tilde(&p.path);
    for n in note {
        line.push_str(" · ");
        line.push_str(n);
    }
    let mut lines = vec![line];
    if m.settings.renaming.as_ref() == Some(&p.id) {
        lines.push(m.settings.draft(&Draft::Rename).to_string());
    }
    let mut acts = vec![
        Act::new('t', words::TRUSTED, Does::Run),
        Act::new('p', words::PINNED, Does::Run),
        Act::new('n', "Rename", Does::Run),
        Act::new('o', words::SHOW_IN_FILE_MANAGER, Does::Open),
        Act::new('c', COPY_PATH, Does::Copy),
    ];
    if missing {
        acts.push(Act::new('l', words::LOCATE, Does::Run));
    }
    acts.push(Act::new('x', words::REMOVE_FROM_LOW, Does::Remove));
    Item {
        id: block_id(&p.id),
        kind: Kind::Block,
        label: if missing {
            format!("{WARN} {}", p.name)
        } else {
            p.name.clone()
        },
        value: on.join(" · "),
        lines,
        acts,
        ..Item::default()
    }
}

fn project_of<'a>(m: &'a AppModel, item_id: &str) -> Option<&'a Project> {
    let id = item_id.strip_prefix("project.")?;
    listed(m).find(|p| p.id.0 == id)
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        ..Detail::default()
    };
    if item.id == "+add-project" {
        d.help = "A folder to work in. LOW asks whether to trust it before its own rules and \
                  commands apply."
            .into();
        return d;
    }
    let Some(p) = project_of(m, &item.id) else {
        return d;
    };
    d.title = p.name.clone();
    d.help = item.lines.join("\n");
    d.facts.push((
        words::TRUSTED.into(),
        if p.trusted { "on" } else { "off" }.into(),
    ));
    d.facts.push((
        words::PINNED.into(),
        if p.pinned { "on" } else { "off" }.into(),
    ));
    d.facts
        .push((words::STORED_IN.into(), STORED_IN_STATE.into()));
    d.facts.push((
        words::APPLIES.into(),
        crate::app::settings::Applies::NewSessions.words().into(),
    ));
    if !p.trusted {
        d.notes.push(words::TRUST_DETAIL.into());
    }
    d.notes.push(words::PINNED_NOTE.into());
    d.notes.push(words::REMOVE_PROJECT_DETAIL.into());
    d
}

fn ui(a: A) -> UiAction {
    UiAction::Settings(a)
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if item.id == "+add-project" {
        return match input {
            Input::Enter => Step::Edit(Editor::Path {
                folder: true,
                text: String::new(),
            }),
            Input::Text(path) => match folder_problem(&path) {
                Some(p) => Step::Say(p),
                None => Step::Ask(Ask::Run(Effect::AddProject(super::expand_home(
                    path.trim(),
                )))),
            },
            _ => Step::Nothing,
        };
    }
    let Some(p) = project_of(m, &item.id) else {
        return Step::Nothing;
    };
    let key = match input {
        Input::Enter => return act_popup(item),
        Input::Pick(i) => match item.acts.get(i) {
            Some(a) => a.key,
            None => return Step::Nothing,
        },
        Input::Act(c) if item.acts.iter().any(|a| a.key == c) => c,
        Input::Text(text) => {
            return match take_mark(t, &item.id).as_deref() {
                Some("locate") => match folder_problem(&text) {
                    Some(problem) => Step::Say(problem),
                    None => Step::Do(vec![UiAction::RelocateProject {
                        project: p.id.clone(),
                        path: super::expand_home(text.trim()),
                    }]),
                },
                // An empty name goes back to the folder's.
                _ => Step::Do(vec![
                    ui(A::Rename(p.id.clone())),
                    ui(A::Draft(Draft::Rename, text.trim().to_string())),
                    ui(A::FinishRename),
                ]),
            };
        }
        Input::Cancel => {
            take_mark(t, &item.id);
            return Step::Nothing;
        }
        _ => return Step::Nothing,
    };
    let id = p.id.clone();
    match key {
        't' if p.trusted => Step::settings(A::Trusted(id, false)),
        't' => confirm(
            words::fill(words::TRUST, &[("name", &p.name)]),
            Some(words::TRUST_DETAIL),
            Step::Do(vec![ui(A::Trusted(id, true)), ui(A::Confirm)]),
        ),
        'p' => Step::settings(A::Pinned(id, !p.pinned)),
        'n' => {
            mark(t, &item.id, "rename");
            Step::Edit(Editor::Text {
                placeholder: p
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                text: p.name.clone(),
            })
        }
        'l' => {
            mark(t, &item.id, "locate");
            Step::Edit(Editor::Path {
                folder: true,
                text: String::new(),
            })
        }
        'o' => Step::Ask(Ask::Reveal(p.path.clone())),
        'c' => Step::Ask(Ask::Copy(p.path.display().to_string())),
        'x' => confirm(
            words::fill(words::REMOVE_PROJECT, &[("name", &p.name)]),
            Some(words::REMOVE_PROJECT_DETAIL),
            Step::Do(vec![ui(A::RemoveProject(id)), ui(A::Confirm)]),
        ),
        _ => Step::Nothing,
    }
}

/// What is wrong with a folder's path, in the words of 4.4.
fn folder_problem(text: &str) -> Option<String> {
    super::problem(
        &Editor::Path {
            folder: true,
            text: String::new(),
        },
        text,
    )
    .or_else(|| text.trim().is_empty().then(|| words::NO_FILE_THERE.into()))
}
