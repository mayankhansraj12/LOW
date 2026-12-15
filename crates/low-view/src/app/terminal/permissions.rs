//! Settings › Permissions (plan-tui-settings 3.5): this session's mode, the default mode as
//! a radio group, the sandbox rows and its probes, the three rule lists, the folders LOW may
//! also write to, Allow everything and what is always protected.
//!
//! Rule lists add up across layers (2.7). In your settings every rule is listed: yours,
//! then a trusted project's, tagged with its file and read-only (LOW never writes a
//! project's shared file; one of `.low/settings.local.toml` is removed in that scope). In
//! "this project, only you" only that file's own rules are listed, and they are removable.
//! A new rule is checked by the engine first (`CheckRule`): one it refuses stays in the
//! field with the parser's message under it.

use super::providers::{BAD, BUSY, DONE, act_popup, text};
use super::rows::{self, confirm};
use super::{Act, Ask, Detail, Does, Editor, Input, Item, Kind, Page, Step, TerminalState, layout};
use crate::app::action::UiAction;
use crate::app::model::AppModel;
use crate::app::permissions::PermissionsAction;
use crate::app::settings::{
    self, ALLOW_SETS, Draft, Os, Scope, Section, SettingsAction as A, lookup, sets_with,
};
use crate::words;
use low_types::{Op, PermissionMode, SandboxState};
use serde_json::Value;

// Words kept in `low_view::words::NEW` (plan-tui-settings 4.4).
pub(crate) use crate::words::{
    ADD_A_RULE, LOCAL_RULE, MODE, MODE_HELP, PROJECT_RULE, REMOVE_RULES_QUESTION, RULES_ADD_UP,
};

/// The three rule lists, with their titles.
const LISTS: [(&str, &str); 3] = [
    ("permissions.allow", "Allow"),
    ("permissions.ask", "Ask first"),
    ("permissions.deny", "Deny"),
];

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Permissions));
    rows::page(m, t, groups, |slot| own(m, t, slot))
}

/// The mode's name as the mode picker says it.
pub(crate) fn mode_label(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::Plan => "Plan",
        PermissionMode::Ask => "Ask",
        PermissionMode::AcceptEdits => "Accept edits",
        PermissionMode::Auto => "Auto",
        PermissionMode::AllowAll => "Allow everything",
    }
}

/// The modes this session's popup offers: Auto is the engine's to offer, and only at start.
const SESSION_MODES: [PermissionMode; 4] = [
    PermissionMode::Plan,
    PermissionMode::Ask,
    PermissionMode::AcceptEdits,
    PermissionMode::AllowAll,
];

fn own(m: &AppModel, t: &TerminalState, slot: &str) -> Option<Vec<Item>> {
    match slot {
        "+session-mode" => Some(vec![match &t.session {
            Some(session) => Item {
                id: slot.into(),
                kind: Kind::Fact,
                label: MODE.into(),
                value: words::fill(MODE_HELP, &[("mode", mode_label(session.mode))]),
                ..Item::default()
            },
            None => text(slot, words::NO_SESSION),
        }]),
        "sandbox.status" => Some(sandbox(m, t)),
        "sandbox.allow_sets" => Some(allow_sets(m)),
        "sandbox.allow_domains" => {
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
        "+rules-help" => Some(vec![text(slot, settings::RULES_HELP)]),
        "permissions.allow" | "permissions.ask" | "permissions.deny" => {
            Some(rule_list(m, slot, true))
        }
        "permissions.add_dirs" => Some(rule_list(m, slot, false)),
        "+allow-everything" => {
            let label = match t.acks {
                None => String::new(),
                Some(0) => words::NOT_CONFIRMED.into(),
                Some(1) => words::CONFIRMED_IN_ONE.into(),
                Some(n) => words::fill(words::CONFIRMED_IN, &[("n", &n.to_string())]),
            };
            let mut lines = Vec::new();
            if m.permissions.forgetting {
                lines.push(format!("{BUSY} {}", words::CHECKING));
            }
            lines.extend(m.permissions.error.clone());
            Some(vec![Item {
                id: slot.into(),
                kind: Kind::Button,
                label,
                value: words::FORGET_CONFIRMATIONS.into(),
                lines,
                disabled: (t.acks == Some(0)).then(|| words::NO_PROJECT_CONFIRMED.into()),
                ..Item::default()
            }])
        }
        "permissions.protected" => Some(vec![text(slot, settings::PROTECTED)]),
        _ => None,
    }
}

/// The sandbox's status in a line: its state with a glyph, what it is and when it was
/// checked, and why when it is not verified.
fn sandbox_line(m: &AppModel, os: Os) -> (String, Vec<String>) {
    let s = &m.settings;
    if s.checking_sandbox {
        return (format!("{BUSY} {}", words::SANDBOX_CHECKING), Vec::new());
    }
    let Some(st) = &s.facts.sandbox else {
        return (words::SANDBOX_NOT_CHECKED.into(), s.sandbox_lines(os));
    };
    let (glyph, state) = match st.state {
        SandboxState::Off => ("", words::SANDBOX_OFF),
        SandboxState::Checking => (BUSY, words::SANDBOX_CHECKING),
        SandboxState::Verified => (DONE, words::SANDBOX_VERIFIED),
        SandboxState::Failed => (BAD, words::SANDBOX_FAILED),
        SandboxState::Unavailable => ("", words::SANDBOX_UNAVAILABLE),
    };
    let mut parts = vec![if glyph.is_empty() {
        state.to_string()
    } else {
        format!("{glyph} {state}")
    }];
    if st.state == SandboxState::Verified
        && let Some(d) = &st.detail
    {
        parts.push(d.clone());
    }
    if let Some(c) = &st.checked
        && matches!(st.state, SandboxState::Verified | SandboxState::Failed)
    {
        parts.push(words::fill(words::CHECKED_WHEN, &[("when", c)]));
    }
    let mut lines: Vec<String> = if st.state == SandboxState::Off {
        Vec::new()
    } else {
        [&st.reason, &st.remedy]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    };
    lines.extend(s.sandbox_lines(os));
    (parts.join(" · "), lines)
}

/// The allowlist's sets (`[sandbox] allow_sets`): the row's line, then a switch a set
/// with its domains (plan-windows-shell 2.5).
fn allow_sets(m: &AppModel) -> Vec<Item> {
    let s = &m.settings;
    let Some(row) = super::row("sandbox.allow_sets") else {
        return Vec::new();
    };
    let disabled = rows::disabled(m, row);
    let on = ALLOW_SETS
        .iter()
        .filter(|set| s.set_is_on(set.name))
        .count();
    let mut out = vec![Item {
        id: row.id.into(),
        kind: Kind::Fact,
        label: row.label.into(),
        value: on.to_string(),
        disabled: disabled.clone(),
        ..Item::default()
    }];
    out.extend(ALLOW_SETS.iter().map(|set| Item {
        id: format!("{}#{}", row.id, set.name),
        kind: Kind::Toggle(s.set_is_on(set.name)),
        value: if s.set_is_on(set.name) { "on" } else { "off" }.into(),
        depth: 1,
        label: set.label.into(),
        lines: vec![set.line()],
        disabled: disabled.clone(),
        ..Item::default()
    }));
    out
}

fn sandbox(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let s = &m.settings;
    let (value, lines) = sandbox_line(m, t.os);
    let probes = s.facts.sandbox.as_ref().map(|st| &st.probes);
    let mut out = vec![Item {
        id: "sandbox.status".into(),
        kind: Kind::Fact,
        label: "Sandbox status".into(),
        value,
        lines,
        acts: probes
            .filter(|p| !p.is_empty())
            .map(|_| Act::new('d', words::DETAILS, Does::Run))
            .into_iter()
            .collect(),
        ..Item::default()
    }];
    if t.open.contains("sandbox.status#details") {
        for p in probes.into_iter().flatten() {
            let line = if p.ok {
                words::fill(words::PROBE_PASSED, &[("name", &p.name)])
            } else {
                words::fill(
                    words::PROBE_FAILED,
                    &[
                        ("name", &p.name),
                        ("detail", p.detail.as_deref().unwrap_or("")),
                    ],
                )
            };
            out.push(Item {
                depth: 1,
                ..text(&format!("sandbox.status#probe#{}", p.name), &line)
            });
        }
    }
    out.push(Item {
        id: "sandbox.status#check".into(),
        kind: Kind::Button,
        depth: 1,
        label: "Sandbox status".into(),
        value: if s.checking_sandbox {
            words::CHECKING.into()
        } else {
            words::CHECK_AGAIN.into()
        },
        disabled: s.checking_sandbox.then(|| words::CHECKING.into()),
        ..Item::default()
    });
    out
}

/// A list's own entries in the file in scope.
fn scope_list(m: &AppModel, key: &str) -> Vec<String> {
    let s = &m.settings;
    match s.scope {
        Scope::ProjectLocal => s
            .layers
            .layer(Scope::ProjectLocal)
            .and_then(|l| lookup(&l.values, key))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        _ => s.list(key),
    }
}

/// A trusted project's entries of a list, with the layer that holds them: shown, tagged
/// and read-only, in your settings only.
fn project_entries(m: &AppModel, key: &str) -> Vec<(Scope, String)> {
    let s = &m.settings;
    if s.scope != Scope::User {
        return Vec::new();
    }
    s.layers
        .project
        .iter()
        .filter(|l| l.trusted)
        .flat_map(|l| {
            lookup(&l.values, key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(|r| (l.scope, r.to_string())))
        })
        .collect()
}

/// A rule list (or the folders): its title, its entries, then "+ Add…" with the field's
/// text and the engine's message while a rule it refused waits there.
fn rule_list(m: &AppModel, key: &str, rules: bool) -> Vec<Item> {
    let s = &m.settings;
    let Some(row) = super::row(key) else {
        return Vec::new();
    };
    let disabled = rows::disabled(m, row);
    let own = scope_list(m, key);
    let theirs = project_entries(m, key);
    let mut out = Vec::new();
    if rules {
        out.push(Item {
            id: key.into(),
            kind: Kind::Fact,
            label: row.label.into(),
            value: (own.len() + theirs.len()).to_string(),
            marks: super::Marks {
                changed: !own.is_empty(),
                pending: s.pending_on(key),
                ..super::Marks::default()
            },
            ..Item::default()
        });
    }
    let depth = u8::from(rules);
    for e in &own {
        out.push(Item {
            id: format!("{key}#{e}"),
            kind: Kind::Entry,
            depth,
            label: e.clone(),
            disabled: disabled.clone(),
            marks: super::Marks {
                pending: s.pending_on(key),
                ..super::Marks::default()
            },
            ..Item::default()
        });
    }
    for (scope, e) in theirs {
        let (tag, why) = match scope {
            Scope::ProjectLocal => (words::SCOPE_LOCAL, LOCAL_RULE),
            _ => (words::THIS_PROJECT, PROJECT_RULE),
        };
        out.push(Item {
            id: format!("{key}#{}#{e}", scope_slug(scope)),
            kind: Kind::Entry,
            depth,
            label: e,
            tag: Some(tag.into()),
            disabled: Some(why.into()),
            marks: super::Marks {
                source: match scope {
                    Scope::ProjectLocal => super::Source::ProjectLocal,
                    _ => super::Source::Project,
                },
                ..super::Marks::default()
            },
            ..Item::default()
        });
    }
    let draft = if rules {
        s.draft(&Draft::Rule(key.into())).to_string()
    } else {
        String::new()
    };
    out.push(Item {
        id: format!("{key}#+"),
        kind: Kind::AddEntry,
        depth,
        label: if rules {
            ADD_A_RULE.into()
        } else {
            words::ADD_FOLDER.into()
        },
        value: draft,
        lines: s.row_errors.get(key).cloned().into_iter().collect(),
        marks: super::Marks {
            failed: s.row_errors.contains_key(key),
            ..super::Marks::default()
        },
        disabled,
        ..Item::default()
    });
    out
}

fn scope_slug(scope: Scope) -> &'static str {
    match scope {
        Scope::User => "user",
        Scope::Project => "project",
        Scope::ProjectLocal => "local",
    }
}

/// The list key and the entry an item of a list stands for.
fn list_entry(id: &str) -> Option<(&'static str, &str)> {
    let (key, rest) = id.split_once('#')?;
    let key = LISTS
        .iter()
        .map(|(k, _)| *k)
        .chain(["permissions.add_dirs"])
        .find(|k| *k == key)?;
    Some((key, rest))
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    let s = &m.settings;
    if let Some((key, rest)) = list_entry(&item.id) {
        let row = super::row(key);
        let title = LISTS.iter().find(|(k, _)| *k == key).map_or_else(
            || item.label.clone(),
            |(_, t)| format!("{t} · {}", item.label),
        );
        let mut d = Detail {
            title,
            help: if key == "permissions.add_dirs" {
                String::new()
            } else {
                settings::RULES_HELP.into()
            },
            acts: item.acts.clone(),
            ..Detail::default()
        };
        let (by, file) = match item.marks.source {
            super::Source::Project => (Some(words::THIS_PROJECT), ".low/settings.toml"),
            super::Source::ProjectLocal => (Some(words::SCOPE_LOCAL), ".low/settings.local.toml"),
            _ => (None, rows::scope_file(m).1),
        };
        match by {
            Some(by) => {
                d.facts.push((words::SET_BY.into(), by.into()));
                d.facts.push((String::new(), file.into()));
            }
            None => d.facts.push((words::STORED_IN.into(), file.into())),
        }
        d.facts.push((String::new(), rows::key_words(key)));
        if let Some(r) = row {
            d.facts
                .push((words::APPLIES.into(), r.applies.words().into()));
        }
        if rest == "+" {
            d.notes.extend(s.row_errors.get(key).cloned());
        }
        d.notes.extend(item.disabled.clone());
        if s.scope == Scope::User && !project_entries(m, key).is_empty() {
            d.notes.push(RULES_ADD_UP.into());
        }
        return d;
    }
    if let Some(set) = item
        .id
        .strip_prefix("sandbox.allow_sets#")
        .and_then(|n| ALLOW_SETS.iter().find(|s| s.name == n))
    {
        let mut d = item
            .row()
            .map(|row| rows::row_detail(m, row, item))
            .unwrap_or_default();
        d.title = set.label.into();
        d.help = format!("{} {}", set.line(), d.help);
        return d;
    }
    if let Some(row) = item.row().filter(|r| r.key().is_some()) {
        return rows::row_detail(m, row, item);
    }
    let help = match item.id.as_str() {
        "+session-mode" => settings::AUTO_MODE_NOTE,
        "sandbox.status" | "sandbox.status#check" => settings::SANDBOX_APPLIES,
        "+allow-everything" => words::FORGET_DETAIL,
        "permissions.protected" => settings::PROTECTED,
        _ => "",
    };
    Detail {
        title: item.label.clone(),
        help: help.into(),
        acts: item.acts.clone(),
        notes: item.lines.iter().chain(&item.disabled).cloned().collect(),
        ..Detail::default()
    }
}

fn ui(a: A) -> UiAction {
    UiAction::Settings(a)
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if let Some((key, rest)) = list_entry(&item.id) {
        return list_input(m, item, key, rest, input);
    }
    match (item.id.as_str(), input) {
        ("+session-mode", Input::Enter) => {
            let Some(session) = &t.session else {
                return Step::Nothing;
            };
            Step::Edit(Editor::Choice {
                title: MODE.into(),
                choices: SESSION_MODES
                    .iter()
                    .map(|m| (mode_label(*m).to_string(), None))
                    .collect(),
                at: SESSION_MODES
                    .iter()
                    .position(|m| *m == session.mode)
                    .unwrap_or(1),
                filter: false,
            })
        }
        ("+session-mode", Input::Pick(i)) => {
            let Some(session) = &t.session else {
                return Step::Nothing;
            };
            match SESSION_MODES.get(i) {
                // Its confirmation, as in the chat.
                Some(PermissionMode::AllowAll) => match &session.id {
                    Some(id) => Step::Do(vec![UiAction::Permissions(PermissionsAction::Choose {
                        session: id.clone(),
                    })]),
                    None => Step::Nothing,
                },
                Some(mode) => Step::Ask(Ask::Op(Op::SetMode { mode: *mode })),
                None => Step::Nothing,
            }
        }
        ("sandbox.status", Input::Act('d') | Input::Pick(0)) => {
            let id = "sandbox.status#details".to_string();
            if !t.open.remove(&id) {
                t.open.insert(id);
            }
            Step::Nothing
        }
        ("sandbox.status", Input::Enter) => act_popup(item),
        (id, Input::Enter | Input::Space) if id.starts_with("sandbox.allow_sets#") => {
            if let Some(why) = &item.disabled {
                return Step::Say(why.clone());
            }
            let name = &id["sandbox.allow_sets#".len()..];
            let on = m.settings.set_is_on(name);
            let list = m.settings.list("sandbox.allow_sets");
            Step::settings(A::Set {
                key: "sandbox.allow_sets".into(),
                value: Value::from(sets_with(&list, name, !on)),
            })
        }
        ("sandbox.status#check", Input::Enter) => match &item.disabled {
            Some(_) => Step::Nothing,
            None => Step::settings(A::CheckSandbox),
        },
        ("+allow-everything", Input::Enter) => match &item.disabled {
            Some(why) => Step::Say(why.clone()),
            None => confirm(
                words::FORGET_QUESTION.into(),
                Some(words::FORGET_DETAIL),
                Step::Do(vec![UiAction::Permissions(PermissionsAction::Forget)]),
            ),
        },
        (_, input) => match item.row().filter(|r| r.key().is_some()) {
            Some(row) => rows::row_input(m, row, item, input),
            None => Step::Nothing,
        },
    }
}

/// A key on a list's title, an entry or "+ Add…".
fn list_input(m: &AppModel, item: &Item, key: &str, rest: &str, input: Input) -> Step {
    let s = &m.settings;
    let rules = key != "permissions.add_dirs";
    let title = LISTS.iter().find(|(k, _)| *k == key).map(|(_, t)| *t);
    if input == Input::Act('e') {
        let file = match item.marks.source {
            super::Source::Project => s
                .layers
                .layer(Scope::Project)
                .map(|l| l.file.clone())
                .unwrap_or_else(|| rows::scope_file(m).0),
            super::Source::ProjectLocal => s
                .layers
                .layer(Scope::ProjectLocal)
                .map(|l| l.file.clone())
                .unwrap_or_else(|| rows::scope_file(m).0),
            _ => rows::scope_file(m).0,
        };
        return Step::Ask(Ask::Edit {
            file,
            key: Some(key.into()),
        });
    }
    if let Some(why) = &item.disabled {
        return match input {
            Input::Cancel => Step::Nothing,
            _ => Step::Say(why.clone()),
        };
    }
    let list = scope_list(m, key);
    match (item.kind, input) {
        // The list's title: `r` takes every rule of the file in scope out, after asking.
        (Kind::Fact, Input::Reset) => {
            if list.is_empty() {
                return Step::Say(words::ALREADY_DEFAULT.into());
            }
            confirm(
                words::fill(
                    REMOVE_RULES_QUESTION,
                    &[
                        ("n", &list.len().to_string()),
                        ("list", title.unwrap_or_default()),
                    ],
                ),
                None,
                Step::settings(A::Set {
                    key: key.into(),
                    value: Value::Null,
                }),
            )
        }
        (Kind::AddEntry, Input::Enter) => Step::Edit(if rules {
            Editor::Text {
                placeholder: settings::RULE_PLACEHOLDER.into(),
                text: s.draft(&Draft::Rule(key.into())).to_string(),
            }
        } else {
            Editor::Path {
                folder: true,
                text: String::new(),
            }
        }),
        (Kind::AddEntry, Input::Text(text)) => {
            let text = text.trim().to_string();
            if text.is_empty() {
                return Step::Nothing;
            }
            if rules {
                // The engine reads it first; its message stays under the field.
                Step::Do(vec![
                    ui(A::Draft(Draft::Rule(key.into()), text)),
                    ui(A::AddRule(key.into())),
                ])
            } else {
                if let Some(p) = super::problem(
                    &Editor::Path {
                        folder: true,
                        text: String::new(),
                    },
                    &text,
                ) {
                    return Step::Say(p);
                }
                if list.contains(&text) {
                    return Step::Nothing;
                }
                let mut list = list;
                list.push(text);
                Step::settings(A::Set {
                    key: key.into(),
                    value: Value::from(list),
                })
            }
        }
        (Kind::AddEntry, Input::Cancel) if rules => {
            Step::Do(vec![ui(A::Draft(Draft::Rule(key.into()), String::new()))])
        }
        (Kind::Entry, Input::Act('x')) => {
            let mut list = list;
            let before = list.len();
            list.retain(|e| *e != rest);
            if list.len() == before {
                return Step::Nothing;
            }
            Step::settings(A::Set {
                key: key.into(),
                value: if list.is_empty() && s.scope == Scope::ProjectLocal {
                    Value::Null
                } else {
                    Value::from(list)
                },
            })
        }
        (Kind::Entry, Input::Act('c')) => Step::Ask(Ask::Copy(rest.to_string())),
        _ => Step::Nothing,
    }
}
