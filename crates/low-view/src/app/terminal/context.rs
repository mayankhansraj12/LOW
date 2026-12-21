//! Settings › Context (plan-tui-settings 3.10): compaction, tool results, the cloud
//! window, memory files and their budgets, the memory files this folder really has, the
//! prompt cache and the narration reminder.

use super::rows;
use super::{Ask, Detail, Input, Item, Kind, Page, Step, TerminalState, expand_home, layout};
use crate::app::model::AppModel;
use crate::app::settings::Section;
use crate::{format, words};

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Context));
    rows::page(m, t, groups, |slot| match slot {
        "+memory-here" => Some(memory_here(t)),
        _ => None,
    })
}

/// One fact a memory file LOW would read here, with its tokens or "not there".
fn memory_here(t: &TerminalState) -> Vec<Item> {
    t.memory
        .iter()
        .map(|f| Item {
            id: format!("memory#{}", f.path),
            kind: Kind::Fact,
            depth: 1,
            label: f.path.clone(),
            value: match f.tokens {
                Some(n) => format!("{} tokens", format::tokens(n)),
                None => words::NOT_THERE.into(),
            },
            ..Item::default()
        })
        .collect()
}

/// The help of the rows the apps leave without one (plan-tui-settings 3.10, new words).
fn help(id: &str) -> Option<&'static str> {
    Some(match id {
        "context.warn_pct" => "The context meter takes the warning colour at this fill.",
        "context.compact_pct_local" | "context.compact_pct_cloud" => {
            "The fill of the context window at which LOW compacts the conversation, or \
             suggests it."
        }
        "context.cloud_max_tokens" => {
            "A cloud model's window is capped here, even when the model allows more."
        }
        "memory.files" => {
            "Checked in each folder from the repository's root down; the first one found is \
             read."
        }
        _ => return None,
    })
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    if let Some(row) = item.row().filter(|r| r.key().is_some()) {
        let mut d = rows::row_detail(m, row, item);
        if d.help.is_empty()
            && let Some(h) = help(row.id)
        {
            d.help = h.into();
        }
        return d;
    }
    let mut d = Detail {
        title: item.label.clone(),
        ..Detail::default()
    };
    if item.id.starts_with("memory#") {
        d.help = "Checked in each folder from the repository's root down; the first one found \
                  is read. /memory reload in the chat reads them again."
            .into();
        d.facts.push((words::VALUE.into(), item.value.clone()));
    }
    d
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if let Some(path) = item.id.strip_prefix("memory#") {
        return match input {
            Input::Enter | Input::Act('e') => Step::Ask(Ask::Edit {
                file: expand_home(path).display().to_string(),
                key: None,
            }),
            Input::Act('c') => Step::Ask(Ask::Copy(path.to_string())),
            _ => Step::Nothing,
        };
    }
    match item.row().filter(|r| r.key().is_some()) {
        Some(row) => rows::row_input(m, row, item, input),
        None => Step::Nothing,
    }
}
