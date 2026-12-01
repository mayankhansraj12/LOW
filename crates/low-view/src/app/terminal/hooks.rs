//! Settings › Hooks (plan-tui-settings 3.7): the commands LOW runs before and after tool
//! calls and when a turn ends, read-only, from every layer: config.toml's, then the
//! project's `.low/settings.toml`, then `.low/settings.local.toml`. `e` opens the file
//! that holds the selected hook; nothing here writes one (owner decision Q1).

use super::{
    Act, Ask, Detail, Does, Input, Item, Kind, Marks, Page, Source, Step, TerminalState, layout,
    rows,
};
use crate::app::model::AppModel;
use crate::app::settings::{Applies, Scope, lookup};
use crate::words;
use serde_json::Value;

/// The inspector's names for a hook's parts.
pub(crate) const MATCH: &str = "Match";
pub(crate) const COMMAND: &str = "Command";
pub(crate) const TIME_LIMIT: &str = "Time limit";
/// The tag of a project's hook the project's trust does not cover yet.
pub(crate) const NEEDS_TRUST: &str = "Needs trust";
/// The inspector's note on every hook.
pub(crate) const READ_ONLY: &str = "Hooks are read-only here. e opens the file at this hook.";
/// What the empty page offers to copy.
pub(crate) const EXAMPLE: &str =
    "[[hooks.pre_tool_use]]\nmatch = \"bash(git push*)\"\ncommand = \"scripts/check-push.sh\"";
/// A hook's time limit when it names none.
const TIMEOUT_SECS: u64 = 30;

/// The three events: their key, their group's heading and what a hook of theirs does.
const EVENTS: [(&str, &str, &str); 3] = [
    ("pre_tool_use", words::HOOK_BEFORE_GROUP, words::HOOK_BEFORE),
    ("post_tool_use", words::HOOK_AFTER_GROUP, words::HOOK_AFTER),
    ("stop", words::HOOK_STOP_GROUP, words::HOOK_STOP),
];

/// One hook as a layer has it.
#[derive(Clone, Debug, PartialEq)]
struct Hook {
    event: &'static str,
    scope: Scope,
    /// The file that holds it, as a full path.
    file: String,
    trusted: bool,
    matcher: Option<String>,
    command: String,
    timeout: u64,
    /// Its place among its layer's hooks of the event.
    at: usize,
}

impl Hook {
    fn id(&self) -> String {
        let layer = match self.scope {
            Scope::User => "user",
            Scope::Project => "project",
            Scope::ProjectLocal => "local",
        };
        format!("hook#{}#{layer}#{}", self.event, self.at)
    }

    fn what(&self) -> String {
        match (&self.matcher, self.event) {
            (_, "stop") => words::EVERY_TURN.into(),
            (Some(m), _) => m.clone(),
            (None, _) => words::EVERY_TOOL.into(),
        }
    }

    fn by(&self) -> &'static str {
        match self.scope {
            Scope::User => words::YOURS_THEME,
            Scope::Project => words::THIS_PROJECT,
            Scope::ProjectLocal => words::SCOPE_LOCAL,
        }
    }

    fn file_name(&self) -> &'static str {
        match self.scope {
            Scope::User => "config.toml",
            Scope::Project => ".low/settings.toml",
            Scope::ProjectLocal => ".low/settings.local.toml",
        }
    }
}

fn read(
    list: Option<&Value>,
    event: &'static str,
    scope: Scope,
    file: &str,
    trusted: bool,
) -> Vec<Hook> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(at, h)| {
            let command = h.get("command")?.as_str()?.to_string();
            Some(Hook {
                event,
                scope,
                file: file.to_string(),
                trusted,
                matcher: h.get("match").and_then(Value::as_str).map(str::to_string),
                command,
                timeout: h
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .unwrap_or(TIMEOUT_SECS),
                at,
            })
        })
        .collect()
}

/// Every hook of every layer, by event, config.toml's first.
fn hooks(m: &AppModel) -> Vec<Hook> {
    let s = &m.settings;
    let mut out = Vec::new();
    for (event, _, _) in EVENTS {
        let key = format!("hooks.{event}");
        out.extend(read(
            s.value(&key),
            event,
            Scope::User,
            &s.facts.config_file,
            true,
        ));
        for l in &s.layers.project {
            out.extend(read(
                lookup(&l.values, &key),
                event,
                l.scope,
                &l.file,
                l.trusted,
            ));
        }
    }
    out
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let all = hooks(m);
    rows::page(m, t, layout(Page::Hooks), |slot| match slot {
        "+intro" => Some(vec![text("+intro", words::HOOKS_INTRO)]),
        "+hooks" if all.is_empty() => Some(vec![
            text("+empty", words::HOOKS_EMPTY),
            Item {
                id: "+example".into(),
                kind: Kind::Fact,
                depth: 1,
                label: EXAMPLE.lines().next().unwrap_or_default().into(),
                lines: EXAMPLE.lines().skip(1).map(str::to_string).collect(),
                acts: vec![Act::new('c', words::COPY, Does::Copy)],
                ..Item::default()
            },
        ]),
        "+hooks" => {
            let mut out = Vec::new();
            for (event, heading, _) in EVENTS {
                let of: Vec<&Hook> = all.iter().filter(|h| h.event == event).collect();
                if of.is_empty() {
                    continue;
                }
                out.push(Item {
                    id: format!("#{heading}"),
                    kind: Kind::Heading,
                    label: heading.into(),
                    ..Item::default()
                });
                out.extend(of.into_iter().map(block));
            }
            Some(out)
        }
        "+foot" => Some(vec![
            text("+foot", words::HOOKS_FOOT),
            Item {
                id: "+open-config".into(),
                kind: Kind::Link,
                label: words::OPEN_CONFIG.into(),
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

fn block(h: &Hook) -> Item {
    Item {
        id: h.id(),
        kind: Kind::Block,
        label: h.what(),
        value: h.command.clone(),
        lines: vec![format!("{} s · {}", h.timeout, h.by())],
        tag: (!h.trusted).then(|| NEEDS_TRUST.to_string()),
        marks: Marks {
            source: match h.scope {
                Scope::User => Source::User,
                Scope::Project => Source::Project,
                Scope::ProjectLocal => Source::ProjectLocal,
            },
            ..Marks::default()
        },
        acts: vec![Act::new('c', words::COPY, Does::Copy)],
        ..Item::default()
    }
}

fn hook_of(m: &AppModel, item: &Item) -> Option<Hook> {
    hooks(m).into_iter().find(|h| h.id() == item.id)
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let Some(h) = hook_of(m, item) else {
        let help = match item.id.as_str() {
            "+example" => EXAMPLE,
            "+open-config" => words::HOOKS_FOOT,
            _ => "",
        };
        return Detail {
            title: item.label.clone(),
            help: help.into(),
            acts: item.acts.clone(),
            ..Detail::default()
        };
    };
    let (_, title, help) = EVENTS
        .iter()
        .find(|(e, _, _)| *e == h.event)
        .copied()
        .unwrap_or_default();
    let mut notes = vec![READ_ONLY.to_string()];
    if !h.trusted {
        notes.push(words::TRUST_AGAIN.into());
    }
    Detail {
        title: title.into(),
        help: help.into(),
        facts: vec![
            (MATCH.into(), h.what()),
            (COMMAND.into(), h.command.clone()),
            (TIME_LIMIT.into(), format!("{} s", h.timeout)),
            (words::STORED_IN.into(), h.file_name().into()),
            (String::new(), format!("[[hooks.{}]]", h.event)),
            (words::SET_BY.into(), h.by().into()),
            (words::APPLIES.into(), Applies::NewSessions.words().into()),
        ],
        acts: item.acts.clone(),
        notes,
    }
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    let config = || Ask::Edit {
        file: m.settings.facts.config_file.clone(),
        key: None,
    };
    match (item.id.as_str(), input) {
        ("+example", Input::Act('c')) => Step::Ask(Ask::Copy(EXAMPLE.into())),
        ("+open-config", Input::Enter | Input::Act('e')) => Step::Ask(config()),
        (_, input) => match (hook_of(m, item), input) {
            (Some(h), Input::Enter | Input::Act('e')) => Step::Ask(Ask::Edit {
                file: h.file,
                key: Some(format!("hooks.{}[{}]", h.event, h.at)),
            }),
            (Some(h), Input::Act('c')) => Step::Ask(Ask::Copy(h.command)),
            _ => Step::Nothing,
        },
    }
}
