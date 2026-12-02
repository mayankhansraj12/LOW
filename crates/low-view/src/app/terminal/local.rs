//! Settings › Local models (plan-tui-settings 3.4): the llama-server program with the
//! path's checks, how long models stay loaded, the port's two-step choice (Automatic, or
//! Fixed and then its number), the memory kept free, the models folder, the Hugging Face
//! token and the way to the model manager.

use super::rows::{self, row_detail, row_input};
use super::{
    Act, Ask, Detail, Does, Editor, Input, Item, Kind, Page, Source, Step, TerminalState,
    expand_home, layout, problem,
};
use crate::app::model::{AppModel, ModelsView};
use crate::app::settings::{Section, SettingsAction, lookup};
use crate::words;
use serde_json::Value;

// Words kept in `low_view::words::NEW` (plan-tui-settings 4.4).
pub(crate) use crate::words::{FIXED, HEADROOM_HELP};

/// A path with the home folder as `~`.
pub(crate) fn tilde(path: &str) -> String {
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() && path.starts_with(&home) => {
            let rest = &path[home.len()..];
            if rest.is_empty() {
                "~".into()
            } else if rest.starts_with('/') {
                format!("~{rest}")
            } else {
                path.to_string()
            }
        }
        _ => path.to_string(),
    }
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    let groups = layout(Page::Section(Section::LocalModels));
    rows::page(m, t, groups, |slot| match slot {
        "local.server_binary" => {
            let row = super::row(slot)?;
            let mut items = rows::row_items(m, t, row);
            let item = items.first_mut()?;
            let path = s
                .str(slot)
                .map(str::to_string)
                .or_else(|| s.facts.server_binary.clone());
            item.value = path.as_deref().map(tilde).unwrap_or_default();
            item.lines = match &path {
                None => vec![words::NOT_FOUND.into()],
                Some(_) => server_version(m)
                    .map(|v| format!("version {v}"))
                    .into_iter()
                    .collect(),
            };
            Some(items)
        }
        "local.port" => {
            let row = super::row(slot)?;
            let mut items = rows::row_items(m, t, row);
            if let Some(item) = items.first_mut()
                && s.port_fixed
                && s.int(slot).is_none()
            {
                item.value = FIXED.into();
            }
            Some(items)
        }
        "local.models_folder" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Fact,
            label: "Models folder".into(),
            value: tilde(&s.facts.models_dir),
            acts: vec![
                Act::new('o', words::OPEN, Does::Open),
                Act::new('c', words::COPY, Does::Copy),
            ],
            ..Item::default()
        }]),
        "local.hf_token" => {
            let set = s.facts.hf_token || t.env.contains_key("HF_TOKEN");
            let mut item = Item {
                id: slot.into(),
                kind: Kind::Fact,
                label: "Hugging Face token".into(),
                value: if set {
                    words::HF_TOKEN_SET.into()
                } else {
                    words::HF_TOKEN_UNSET.into()
                },
                ..Item::default()
            };
            if set {
                item.marks.source = Source::Env("HF_TOKEN".into());
            }
            Some(vec![item])
        }
        "+open-manager" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Link,
            label: words::OPEN_MODEL_MANAGER.into(),
            ..Item::default()
        }]),
        _ => None,
    })
}

/// The version of the llama-server LOW found, when the setup's look at this computer
/// said it.
fn server_version(m: &AppModel) -> Option<String> {
    m.onboarding.local.info.as_ref()?.server_version.clone()
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let s = &m.settings;
    match item.id.as_str() {
        "local.models_folder" => {
            return Detail {
                title: item.label.clone(),
                help: words::fill(words::FILES_KEPT_IN, &[("dir", &item.value)]),
                acts: item.acts.clone(),
                ..Detail::default()
            };
        }
        "local.hf_token" => {
            return Detail {
                title: item.label.clone(),
                help: item.value.clone(),
                ..Detail::default()
            };
        }
        "+open-manager" => {
            return Detail {
                title: item.label.clone(),
                ..Detail::default()
            };
        }
        _ => {}
    }
    let Some(row) = item.row() else {
        return Detail {
            title: item.label.clone(),
            ..Detail::default()
        };
    };
    let mut d = row_detail(m, row, item);
    match row.id {
        "local.gpu_headroom_mib" if d.help.is_empty() => d.help = HEADROOM_HELP.into(),
        "local.server_binary" => {
            // The default is the one found: `$LLAMA_SERVER`, then the PATH.
            let found = s
                .facts
                .server_binary
                .as_deref()
                .map_or_else(|| words::NOT_FOUND.to_string(), tilde);
            if let Some(f) = d.facts.iter_mut().find(|(n, _)| n == words::DEFAULT) {
                f.1 = found;
            }
            if let Some(f) = d.facts.iter_mut().find(|(n, _)| n == words::VALUE) {
                f.1 = if item.value.is_empty() {
                    words::NOT_FOUND.into()
                } else {
                    item.value.clone()
                };
            }
            d.notes.extend(item.lines.iter().cloned());
        }
        "local.port" => {
            if let Some(f) = d.facts.iter_mut().find(|(n, _)| n == words::DEFAULT) {
                f.1 = words::AUTOMATIC.into();
            }
            if let Some(i) = d.facts.iter().position(|(n, _)| n == words::DEFAULT) {
                d.facts.insert(
                    i + 1,
                    (
                        words::CHOICES.into(),
                        format!("{} · {FIXED}, 1 to 65535", words::AUTOMATIC),
                    ),
                );
            }
        }
        _ => {}
    }
    d
}

fn set(key: &str, value: Value) -> Step {
    Step::settings(SettingsAction::Set {
        key: key.into(),
        value,
    })
}

/// A program LOW could start: a file that may be run.
fn runnable(path: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|md| md.is_file() && md.permissions().mode() & 0o111 != 0)
    }
    // Windows runs a file by its extension, not a mode bit.
    #[cfg(not(unix))]
    {
        path.is_file()
            && path.extension().is_some_and(|e| {
                ["exe", "com", "bat", "cmd"]
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(x))
            })
    }
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let s = &m.settings;
    let models_dir = &s.facts.models_dir;
    match (item.id.as_str(), &input) {
        ("+open-manager", Input::Enter) => {
            return Step::Ask(Ask::Go(Page::Models(ModelsView::Library)));
        }
        ("local.models_folder", Input::Enter | Input::Act('o')) if !models_dir.is_empty() => {
            return Step::Ask(Ask::Reveal(expand_home(models_dir)));
        }
        ("local.models_folder", Input::Act('c')) if !models_dir.is_empty() => {
            return Step::Ask(Ask::Copy(models_dir.clone()));
        }
        ("local.models_folder" | "local.hf_token" | "+open-manager", _) => return Step::Nothing,
        _ => {}
    }
    let Some(row) = item.row().filter(|r| r.key().is_some()) else {
        return Step::Nothing;
    };
    if item.disabled.is_some() || matches!(input, Input::Reset | Input::Act('e')) {
        return row_input(m, row, item, input);
    }
    match (row.id, input) {
        ("local.server_binary", Input::Enter) => Step::Edit(Editor::Path {
            folder: false,
            text: s.str(row.id).map(tilde).unwrap_or_default(),
        }),
        ("local.server_binary", Input::Text(text)) => {
            let text = text.trim();
            if text.is_empty() {
                // Back to the one found.
                return match lookup(&s.config, row.id).filter(|v| !v.is_null()) {
                    Some(_) => set(row.id, Value::Null),
                    None => Step::Nothing,
                };
            }
            let editor = Editor::Path {
                folder: false,
                text: text.to_string(),
            };
            if let Some(p) = problem(&editor, text) {
                return Step::Say(p);
            }
            let path = expand_home(text);
            if !runnable(&path) {
                return Step::Say(words::NOT_PROGRAM.into());
            }
            set(row.id, Value::String(path.display().to_string()))
        }
        ("local.port", Input::Enter | Input::Space) => {
            let fixed = s.port_is_fixed();
            Step::Edit(Editor::Choice {
                title: row.label.into(),
                choices: vec![
                    (words::AUTOMATIC.into(), Some(words::DEFAULT.to_lowercase())),
                    (FIXED.into(), None),
                ],
                at: usize::from(fixed),
                filter: false,
            })
        }
        // "Automatic": the port leaves config.toml.
        ("local.port", Input::Pick(0)) => {
            if s.port_is_fixed() {
                Step::settings(SettingsAction::PortFixed(false))
            } else {
                Step::Nothing
            }
        }
        // "Fixed": then its number.
        ("local.port", Input::Pick(1)) => Step::Edit(port_editor(
            s.int(row.id).map(|p| p.to_string()).unwrap_or_default(),
        )),
        ("local.port", Input::Text(text)) => {
            if let Some(p) = problem(&port_editor(text.clone()), &text) {
                return Step::Say(p);
            }
            match text.trim().parse::<i64>() {
                Ok(port) => set(row.id, Value::from(port)),
                Err(_) => Step::Nothing,
            }
        }
        (_, input) => row_input(m, row, item, input),
    }
}

/// The number a fixed port takes.
fn port_editor(text: String) -> Editor {
    Editor::Number {
        unit: "",
        min: 1,
        max: 65535,
        float: false,
        text,
    }
}
