//! Settings › Skills (plan-tui-settings 3.8): one row a skill the host listed, on or off,
//! with where it comes from and what it does. Space switches it, which writes `[skills]
//! disabled` (the names that are off); `o` shows its folder.

use super::{
    Act, Ask, Detail, Does, Input, Item, Kind, Marks, Page, Source, Step, TerminalState,
    expand_home, layout, rows,
};
use crate::app::model::AppModel;
use crate::app::settings::{Applies, Scope, SettingsAction, project_may_set};
use crate::words;
use low_types::{SkillInfo, SkillSource};

/// The key the skills' switches write.
const KEY: &str = "skills.disabled";
// Words kept in `low_view::words::NEW` (plan-tui-settings 4.4).
pub(crate) use crate::words::FILE;

/// The folder of the user's own skills, beside config.toml.
fn skills_dir(m: &AppModel) -> String {
    beside(&m.settings.facts.config_file, "skills").unwrap_or_else(|| "~/.config/low/skills".into())
}

/// `name` in `file`'s folder, joined with the separator `file`'s own path has there: a
/// Windows path keeps its `\`, and one written with `/` stays all `/` (a joined `\` would
/// mix them).
fn beside(file: &str, name: &str) -> Option<String> {
    let cut = file.rfind(std::path::is_separator)?;
    Some(format!("{}{name}", &file[..=cut]))
}

fn off(m: &AppModel) -> Vec<String> {
    m.settings.list(KEY)
}

/// Why the switches cannot be changed here, when they cannot.
fn disabled(m: &AppModel) -> Option<String> {
    let s = &m.settings;
    if s.parse_error.is_some() && s.scope == Scope::User {
        return Some(words::UNTIL_IT_READS.into());
    }
    (s.scope == Scope::ProjectLocal && !project_may_set(KEY))
        .then(|| words::YOUR_SETTINGS_ONLY.into())
}

fn line(skill: &SkillInfo) -> String {
    let template = match skill.source {
        SkillSource::User => words::SKILL_YOURS,
        SkillSource::Project => words::SKILL_PROJECT,
    };
    words::fill(template, &[("description", &skill.description)])
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let off = off(m);
    let why = disabled(m);
    rows::page(m, t, layout(Page::Skills), |slot| match slot {
        "+intro" => Some(vec![text("+intro", words::SKILLS_INTRO)]),
        "+skills" if m.skills.is_empty() => Some(vec![text("+empty", words::SKILLS_EMPTY)]),
        "+skills" => Some(
            m.skills
                .iter()
                .map(|sk| {
                    let on = !off.contains(&sk.name);
                    Item {
                        id: format!("skill#{}", sk.name),
                        kind: Kind::Toggle(on),
                        label: sk.name.clone(),
                        value: if on { "on" } else { "off" }.into(),
                        lines: vec![line(sk)],
                        marks: Marks {
                            changed: !on,
                            pending: m.settings.pending_on(KEY),
                            source: if on { Source::Default } else { Source::User },
                            ..Marks::default()
                        },
                        disabled: why.clone(),
                        acts: vec![Act::new('o', words::OPEN, Does::Open)],
                        ..Item::default()
                    }
                })
                .collect(),
        ),
        "+foot" => Some(vec![
            text("+foot", words::SKILL_OFF_NOTE),
            Item {
                id: "+skills-folder".into(),
                kind: Kind::Link,
                label: words::OPEN_SKILLS_FOLDER.into(),
                acts: vec![Act::new('c', words::COPY, Does::Copy)],
                ..Item::default()
            },
        ]),
        _ => None,
    })
}

fn text(id: &str, words: &str) -> Item {
    Item {
        id: id.into(),
        kind: Kind::Text,
        label: words.into(),
        ..Item::default()
    }
}

fn skill<'a>(m: &'a AppModel, item: &Item) -> Option<&'a SkillInfo> {
    let name = item.id.strip_prefix("skill#")?;
    m.skills.iter().find(|s| s.name == name)
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let Some(sk) = skill(m, item) else {
        let help = match item.id.as_str() {
            "+skills-folder" => super::local::tilde(&skills_dir(m)),
            _ => String::new(),
        };
        return Detail {
            title: item.label.clone(),
            help,
            acts: item.acts.clone(),
            ..Detail::default()
        };
    };
    let mut notes = Vec::new();
    if item.marks.changed {
        notes.push(format!("● {} · {}", words::CHANGED, words::R_RESETS));
    }
    notes.extend(item.disabled.clone());
    notes.push(words::SKILL_OFF_NOTE.into());
    Detail {
        title: sk.name.clone(),
        help: line(sk),
        facts: vec![
            (words::VALUE.into(), item.value.clone()),
            (words::DEFAULT.into(), "on".into()),
            (words::STORED_IN.into(), rows::scope_file(m).1.into()),
            (String::new(), "[skills] disabled".into()),
            (
                FILE.into(),
                super::local::tilde(&sk.path.join("SKILL.md").display().to_string()),
            ),
            (words::APPLIES.into(), Applies::NewSessions.words().into()),
        ],
        acts: item.acts.clone(),
        notes,
    }
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if item.id == "+skills-folder" {
        let dir = skills_dir(m);
        return match input {
            Input::Enter | Input::Act('o') => Step::Ask(Ask::Reveal(expand_home(&dir))),
            Input::Act('c') => Step::Ask(Ask::Copy(dir)),
            _ => Step::Nothing,
        };
    }
    let Some(sk) = skill(m, item) else {
        return Step::Nothing;
    };
    let on = item.kind == Kind::Toggle(true);
    match input {
        Input::Act('o') => Step::Ask(Ask::Reveal(sk.path.clone())),
        Input::Act('e') => Step::Ask(Ask::Edit {
            file: rows::scope_file(m).0,
            key: Some(KEY.into()),
        }),
        _ if item.disabled.is_some() => match input {
            Input::Cancel => Step::Nothing,
            _ => Step::Say(item.disabled.clone().unwrap_or_default()),
        },
        Input::Enter | Input::Space => Step::settings(SettingsAction::Skill {
            name: sk.name.clone(),
            on: !on,
        }),
        Input::Reset if on => Step::Say(words::ALREADY_DEFAULT.into()),
        Input::Reset => Step::settings(SettingsAction::Skill {
            name: sk.name.clone(),
            on: true,
        }),
        _ => Step::Nothing,
    }
}

#[cfg(test)]
mod tests {
    use super::beside;

    #[test]
    fn the_skills_folder_is_written_as_config_toml_s_path_is() {
        assert_eq!(
            beside("/home/ada/.config/low/config.toml", "skills").as_deref(),
            Some("/home/ada/.config/low/skills")
        );
        assert_eq!(beside("", "skills"), None);
        if cfg!(windows) {
            assert_eq!(
                beside(r"C:\Users\ada\.config\low\config.toml", "skills").as_deref(),
                Some(r"C:\Users\ada\.config\low\skills")
            );
        }
    }
}
