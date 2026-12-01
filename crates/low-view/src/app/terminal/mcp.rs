//! Settings › MCP servers (plan-tui-settings 3.6): one block a server from
//! `AppModel::mcp` (its name and state, where it is set and how LOW reaches it, its command
//! or address, its tools), its letters, the tools and the log under it when open, then the
//! Limits rows. Servers are added and changed in config.toml (owner decision Q1: no form);
//! `e` opens the file at the server's table.
//!
//! A block's value is its state with its glyph ("● Ready", "– Off"); "Off" is the Enabled
//! switch turned off, which Space flips. Its `lines` are `mcp::chips`, the command line and
//! `mcp::detail_line`.

use super::providers::{BAD, BUSY, GOOD, act_popup, text};
use super::rows;
use super::{Act, Ask, Detail, Does, Editor, Input, Item, Kind, Page, Step, TerminalState, layout};
use crate::app::action::UiAction;
use crate::app::mcp::{self, Dot, McpAction};
use crate::app::model::AppModel;
use crate::app::settings::{Scope, Section};
use crate::words;
use low_types::{McpScope, McpServerInfo, McpState};

// Words of this page that `low_view::words` does not have yet (plan-tui-settings 4.4).
pub(crate) const SERVERS_OF: &str = "Servers of";
pub(crate) const YOUR_SERVERS_ONLY: &str = "Your servers only";
pub(crate) const TOOLS_N: &str = "Tools ({n})";
pub(crate) const TURN_ON_FIRST: &str = "Turn it on, or trust the project, first";
pub(crate) const KEY_FOR: &str = "Key for {server}";
pub(crate) const KEY_SENT_ONLY: &str =
    "Kept in the keychain (or credentials.toml), and sent only to this server's address.";
pub(crate) const REFRESHING: &str = "Refreshing tools…";
/// The longest command line or address a block shows; the rest is cut in the middle.
const TARGET_MAX: usize = 60;

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let groups = layout(Page::Section(Section::Mcp));
    rows::page(m, t, groups, |slot| own(m, slot))
}

fn own(m: &AppModel, slot: &str) -> Option<Vec<Item>> {
    match slot {
        "+intro" => Some(vec![text(slot, mcp::INTRO)]),
        "+servers-of" => Some(vec![Item {
            id: slot.into(),
            kind: Kind::Fact,
            label: SERVERS_OF.into(),
            value: servers_of(m),
            ..Item::default()
        }]),
        "+servers" => Some(servers(m)),
        "+foot" => Some(vec![text(
            slot,
            &format!("{} See {}.", mcp::FOOT, mcp::DOCS),
        )]),
        _ => None,
    }
}

/// Whose servers are listed: the project of the session on screen, or yours only.
fn servers_of(m: &AppModel) -> String {
    m.active
        .as_ref()
        .and_then(|id| m.open_row(id))
        .and_then(|o| m.project(&o.project))
        .map_or_else(|| YOUR_SERVERS_ONLY.to_string(), |p| p.name.clone())
}

fn server_id(name: &str) -> String {
    format!("mcp.{name}")
}

fn glyph(state: McpState) -> &'static str {
    match mcp::state_dot(state) {
        Dot::Ok => GOOD,
        Dot::Busy => BUSY,
        Dot::Warn => "◆",
        Dot::Error => BAD,
        Dot::Off => "–",
    }
}

fn servers(m: &AppModel) -> Vec<Item> {
    let p = &m.mcp;
    let mut out = Vec::new();
    if let Some(e) = &p.error {
        out.push(text("mcp#error", &format!("{BAD} {e}")));
    }
    if p.loaded && p.servers.is_empty() {
        out.push(text("+empty", mcp::EMPTY));
        out.push(Item {
            id: "+example".into(),
            kind: Kind::Fact,
            label: mcp::EXAMPLE.into(),
            acts: vec![Act::new('c', words::COPY, Does::Copy)],
            ..Item::default()
        });
        return out;
    }
    for s in &p.servers {
        out.push(block(m, s));
        if p.open_tools.contains(&s.name) {
            out.extend(tools(s));
        }
        if p.open_log.contains(&s.name) {
            for (i, line) in s.log.iter().enumerate() {
                out.push(Item {
                    depth: 1,
                    ..text(&format!("{}#log#{i}", server_id(&s.name)), line)
                });
            }
        }
    }
    out
}

/// Why Space cannot switch a server, when it cannot.
fn enable_reason(s: &McpServerInfo) -> Option<&'static str> {
    match s.state {
        McpState::Shadowed => Some(words::HIDDEN_BY_YOURS),
        McpState::NeedsTrust => Some(words::TRUST_FIRST),
        _ => None,
    }
}

/// Why Refresh tools cannot run, when it cannot.
fn refresh_reason(s: &McpServerInfo) -> Option<&'static str> {
    (!s.enabled || matches!(s.state, McpState::NeedsTrust | McpState::Shadowed))
        .then_some(TURN_ON_FIRST)
}

fn block(m: &AppModel, s: &McpServerInfo) -> Item {
    let p = &m.mcp;
    let [scope, transport] = mcp::chips(s);
    let mut lines = vec![
        format!("{scope} · {transport}"),
        mcp::cut_middle(&s.target, TARGET_MAX),
        mcp::detail_line(s),
    ];
    if p.refreshing.contains(&s.name) {
        lines.push(REFRESHING.into());
    }
    if let Some((_, why)) = p.failed.as_ref().filter(|(n, _)| *n == s.name) {
        lines.push(format!("{BAD} {why}"));
    }
    let tools_label = words::fill(TOOLS_N, &[("n", &s.tools_total.to_string())]);
    let log_label = if p.open_log.contains(&s.name) {
        words::HIDE_LOG
    } else {
        words::SHOW_LOG
    };
    let key_label = if mcp::has_saved_key(s) {
        words::REMOVE_KEY
    } else {
        words::SET_KEY
    };
    Item {
        id: server_id(&s.name),
        kind: Kind::Block,
        label: s.name.clone(),
        value: format!("{} {}", glyph(s.state), mcp::state_words(s.state)),
        lines,
        acts: vec![
            Act::new(' ', words::ENABLED, Does::Run),
            Act::new('f', words::REFRESH_TOOLS, Does::Run),
            Act::new('t', tools_label, Does::Run),
            Act::new('k', key_label, Does::Run),
            Act::new('l', log_label, Does::Run),
        ],
        ..Item::default()
    }
}

/// A server's tools, under its block: each with whether it is offered and to which models.
fn tools(s: &McpServerInfo) -> Vec<Item> {
    s.tools
        .iter()
        .map(|tool| {
            let mut lines: Vec<String> = tool.description.clone().into_iter().collect();
            let hints = mcp::hint_words(tool);
            if !hints.is_empty() {
                lines.push(hints.join(" · "));
            }
            Item {
                id: format!("{}#tool#{}", server_id(&s.name), tool.name),
                kind: Kind::Fact,
                depth: 1,
                label: tool.title.clone().unwrap_or_else(|| tool.name.clone()),
                value: mcp::tool_status(tool),
                lines,
                ..Item::default()
            }
        })
        .collect()
}

/// The server an item stands for: its block, or a tool or log line under it.
fn server_of<'a>(m: &'a AppModel, id: &str) -> Option<&'a McpServerInfo> {
    let rest = id.strip_prefix("mcp.")?;
    let name = rest.split_once('#').map_or(rest, |(n, _)| n);
    m.mcp.server(name)
}

pub(crate) fn detail(m: &AppModel, _t: &TerminalState, item: &Item) -> Detail {
    if let Some(row) = item.row().filter(|r| r.key().is_some()) {
        return rows::row_detail(m, row, item);
    }
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        ..Detail::default()
    };
    match item.id.as_str() {
        "+servers-of" => d.help = mcp::INTRO.into(),
        "+example" => d.help = mcp::EMPTY.into(),
        _ => {}
    }
    let Some(s) = server_of(m, &item.id) else {
        return d;
    };
    if item.id.contains("#tool#") {
        d.help = item.lines.join("\n");
        d.facts.push((words::VALUE.into(), item.value.clone()));
        return d;
    }
    d.help = item.lines.join("\n");
    d.facts.push((
        words::ENABLED.into(),
        if s.enabled { "on" } else { "off" }.into(),
    ));
    let file = match s.scope {
        McpScope::User => "config.toml",
        McpScope::Project => ".low/settings.toml",
    };
    let by = (s.scope == McpScope::Project).then_some(words::THIS_PROJECT);
    match by {
        Some(by) => {
            d.facts.push((words::SET_BY.into(), by.into()));
            d.facts.push((String::new(), file.into()));
        }
        None => d.facts.push((words::STORED_IN.into(), file.into())),
    }
    d.facts
        .push((String::new(), format!("[mcp.servers.{}]", s.name)));
    d.facts.push((
        words::APPLIES.into(),
        crate::app::settings::Applies::NextContext.words().into(),
    ));
    d.notes.extend(enable_reason(s).map(str::to_string));
    if s.state == McpState::NeedsTrust {
        d.notes.push(words::TRUST_AGAIN.into());
    }
    d
}

fn act(a: McpAction) -> Step {
    Step::Do(vec![UiAction::Mcp(a)])
}

pub(crate) fn input(m: &AppModel, _t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if item.id == "+example" {
        return match input {
            Input::Act('c') | Input::Enter => Step::Ask(Ask::Copy(mcp::EXAMPLE.into())),
            _ => Step::Nothing,
        };
    }
    let Some(s) = server_of(m, &item.id) else {
        return match item.row().filter(|r| r.key().is_some()) {
            Some(row) => rows::row_input(m, row, item, input),
            None => Step::Nothing,
        };
    };
    let name = s.name.clone();
    let key = match input {
        Input::Enter => return act_popup(item),
        Input::Pick(i) => match item.acts.get(i) {
            Some(a) => a.key,
            None => return Step::Nothing,
        },
        Input::Space => ' ',
        Input::Act(c) => c,
        Input::Secret(key) => {
            if key.is_blank() {
                return Step::Nothing;
            }
            return Step::Do(vec![
                UiAction::Mcp(McpAction::EditKey(name.clone())),
                UiAction::Mcp(McpAction::KeyDraft(key)),
                UiAction::Mcp(McpAction::SaveKey),
            ]);
        }
        _ => return Step::Nothing,
    };
    match key {
        ' ' => match enable_reason(s) {
            Some(why) => Step::Say(why.into()),
            None => act(McpAction::SetEnabled {
                server: name,
                on: !s.enabled,
            }),
        },
        'f' => match refresh_reason(s) {
            Some(why) => Step::Say(why.into()),
            None => act(McpAction::Refresh(name)),
        },
        't' => act(McpAction::ToggleTools(name)),
        'l' => act(McpAction::ToggleLog(name)),
        'k' if mcp::has_saved_key(s) => act(McpAction::RemoveKey(name)),
        'k' => Step::Edit(Editor::Secret {
            help: format!(
                "{}. {KEY_SENT_ONLY}",
                words::fill(KEY_FOR, &[("server", &name)])
            ),
        }),
        'e' => {
            let st = &m.settings;
            let file = match s.scope {
                McpScope::Project => st
                    .layers
                    .layer(Scope::Project)
                    .map(|l| l.file.clone())
                    .unwrap_or_else(|| rows::scope_file(m).0),
                McpScope::User => st.facts.config_file.clone(),
            };
            Step::Ask(Ask::Edit {
                file,
                key: Some(format!("mcp.servers.{name}")),
            })
        }
        _ => Step::Nothing,
    }
}
