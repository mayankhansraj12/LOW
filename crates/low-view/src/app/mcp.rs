//! Settings › MCP servers (wave 5 plan 1.10): the servers the host lists, each with its
//! state and tools, and what the page does with them: Refresh tools, the Enabled toggle,
//! Set key… and Remove key, and the Tools and log disclosures.
//!
//! The page lists when it opens ([`McpAction::Load`]) and again on `AppEvent::McpChanged`.
//! Every server is asked about with the project of the session on screen, so a project's
//! servers are listed and its servers' toggles write that project's local settings. The
//! words of a card ([`state_words`], [`detail_line`]) are shared by both apps' pages.

use super::action::{ApiKey, Effect};
use super::model::AppModel;
use low_types::{McpScope, McpServerInfo, McpState, McpToolInfo, McpTransport, ProjectId};
use std::collections::BTreeSet;

/// The lines under the page's title.
pub const INTRO: &str = "Tools from Model Context Protocol servers. LOW starts a server only \
     when one of its tools is needed.";
/// The foot of the page.
pub const FOOT: &str = "Add or change servers in config.toml.";
/// The page with no server: an example to copy.
pub const EMPTY: &str = "No MCP servers yet. Add one to config.toml, for example:";
pub const EXAMPLE: &str = "[mcp.servers.files]\ncommand = \"npx\"\nargs = [\"-y\", \
     \"@modelcontextprotocol/server-filesystem\", \".\"]";
/// Where the page's documentation is.
pub const DOCS: &str = "docs/mcp.md";

/// The key being typed for a server.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyEdit {
    pub server: String,
    pub draft: ApiKey,
}

/// What the page shows ([`AppModel::mcp`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpModel {
    /// The servers as last listed, config.toml's first.
    pub servers: Vec<McpServerInfo>,
    /// A list has come since the page opened.
    pub loaded: bool,
    /// Why the last list failed.
    pub error: Option<String>,
    /// Servers whose Refresh is under way.
    pub refreshing: BTreeSet<String>,
    /// Servers whose Tools disclosure is open.
    pub open_tools: BTreeSet<String>,
    /// Servers whose log is shown.
    pub open_log: BTreeSet<String>,
    pub key_edit: Option<KeyEdit>,
    /// The last thing the page did for a server went wrong: (server, why).
    pub failed: Option<(String, String)>,
}

impl McpModel {
    pub fn server(&self, name: &str) -> Option<&McpServerInfo> {
        self.servers.iter().find(|s| s.name == name)
    }
}

/// What the user did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpAction {
    /// The page opened: list the servers (with the project of the session on screen).
    Load,
    /// Refresh tools.
    Refresh(String),
    /// The Enabled toggle.
    SetEnabled {
        server: String,
        on: bool,
    },
    /// Set key…: open the key field.
    EditKey(String),
    KeyDraft(ApiKey),
    SaveKey,
    CancelKey,
    RemoveKey(String),
    /// The Tools disclosure.
    ToggleTools(String),
    /// Show log.
    ToggleLog(String),
}

/// Work the page asks of the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEffect {
    /// `Host::mcp_servers` / `mcp.list`; answered with [`McpOutcome::Listed`].
    List { project: Option<ProjectId> },
    /// `Host::mcp_refresh` / `mcp.refresh`; answered with [`McpOutcome::Refreshed`].
    Refresh {
        server: String,
        project: Option<ProjectId>,
    },
    /// `Host::mcp_set_enabled` / `settings.set mcp.servers.<name>.enabled` with the
    /// project; answered with [`McpOutcome::Done`].
    SetEnabled {
        server: String,
        project: Option<ProjectId>,
        on: bool,
    },
    /// `Host::mcp_set_key` / `mcp.set_key` (`Some`) or `mcp.remove_key` (`None`);
    /// answered with [`McpOutcome::Done`].
    SetKey {
        server: String,
        project: Option<ProjectId>,
        key: Option<ApiKey>,
    },
}

/// What came of an [`McpEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum McpOutcome {
    Listed(Result<Vec<McpServerInfo>, String>),
    Refreshed {
        server: String,
        result: Result<Box<McpServerInfo>, String>,
    },
    /// A toggle or a key change.
    Done {
        server: String,
        result: Result<(), String>,
    },
}

/// The project of the session on screen, whose servers are listed too.
fn project(m: &AppModel) -> Option<ProjectId> {
    let id = m.active.as_ref()?;
    m.open_row(id).map(|o| o.project.clone())
}

fn flip(set: &mut BTreeSet<String>, name: String) {
    if !set.remove(&name) {
        set.insert(name);
    }
}

pub(crate) fn reduce(m: &mut AppModel, a: McpAction) -> Vec<Effect> {
    let project = project(m);
    let p = &mut m.mcp;
    let fx = |e: McpEffect| vec![Effect::Mcp(e)];
    match a {
        McpAction::Load => fx(McpEffect::List { project }),
        McpAction::Refresh(server) => {
            if !p.refreshing.insert(server.clone()) {
                return Vec::new();
            }
            p.failed = None;
            fx(McpEffect::Refresh { server, project })
        }
        McpAction::SetEnabled { server, on } => {
            if let Some(s) = p.servers.iter_mut().find(|s| s.name == server) {
                s.enabled = on;
            }
            p.failed = None;
            fx(McpEffect::SetEnabled {
                server,
                project,
                on,
            })
        }
        McpAction::EditKey(server) => {
            p.key_edit = Some(KeyEdit {
                server,
                draft: ApiKey::default(),
            });
            Vec::new()
        }
        McpAction::KeyDraft(draft) => {
            if let Some(e) = &mut p.key_edit {
                e.draft = draft;
            }
            Vec::new()
        }
        McpAction::CancelKey => {
            p.key_edit = None;
            Vec::new()
        }
        McpAction::SaveKey => match p.key_edit.take() {
            Some(e) if !e.draft.is_blank() => fx(McpEffect::SetKey {
                server: e.server,
                project,
                key: Some(ApiKey::new(e.draft.trimmed())),
            }),
            other => {
                p.key_edit = other;
                Vec::new()
            }
        },
        McpAction::RemoveKey(server) => fx(McpEffect::SetKey {
            server,
            project,
            key: None,
        }),
        McpAction::ToggleTools(server) => {
            flip(&mut p.open_tools, server);
            Vec::new()
        }
        McpAction::ToggleLog(server) => {
            flip(&mut p.open_log, server);
            Vec::new()
        }
    }
}

pub(crate) fn done(m: &mut AppModel, o: McpOutcome) -> Vec<Effect> {
    let p = &mut m.mcp;
    match o {
        McpOutcome::Listed(Ok(servers)) => {
            p.servers = servers;
            p.loaded = true;
            p.error = None;
        }
        McpOutcome::Listed(Err(e)) => p.error = Some(e),
        McpOutcome::Refreshed { server, result } => {
            p.refreshing.remove(&server);
            match result {
                Ok(info) => match p.servers.iter_mut().find(|s| s.name == info.name) {
                    Some(s) => *s = *info,
                    None => p.servers.push(*info),
                },
                Err(e) => p.failed = Some((server, e)),
            }
        }
        McpOutcome::Done { server, result } => {
            if let Err(e) = result {
                p.failed = Some((server, e));
                // The toggle shows what the host has again.
                return reduce(m, McpAction::Load);
            }
        }
    }
    Vec::new()
}

/// `AppEvent::McpChanged`: list again, when the page has listed before.
pub(crate) fn changed(m: &mut AppModel) -> Vec<Effect> {
    if m.mcp.loaded {
        reduce(m, McpAction::Load)
    } else {
        Vec::new()
    }
}

// --- What a card says ---

/// The state's words beside its dot.
pub fn state_words(state: McpState) -> &'static str {
    match state {
        McpState::NeverListed => "Not listed yet",
        McpState::Listed => "Ready",
        McpState::Starting => "Starting",
        McpState::Running => "Running",
        McpState::Failed => "Failed",
        McpState::NeedsKey => "Needs a key",
        McpState::NeedsOauth => "Needs sign-in",
        McpState::Disabled => "Off",
        McpState::Shadowed => "Hidden",
        McpState::NeedsTrust => "Needs trust",
    }
}

/// How a state's dot looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Ok,
    Busy,
    Warn,
    Error,
    Off,
}

pub fn state_dot(state: McpState) -> Dot {
    match state {
        McpState::Listed | McpState::Running => Dot::Ok,
        McpState::Starting => Dot::Busy,
        McpState::NeedsKey | McpState::NeedsOauth | McpState::NeedsTrust => Dot::Warn,
        McpState::Failed => Dot::Error,
        McpState::NeverListed | McpState::Disabled | McpState::Shadowed => Dot::Off,
    }
}

/// The chips after the name: where it is configured and how LOW reaches it.
pub fn chips(s: &McpServerInfo) -> [&'static str; 2] {
    [
        match s.scope {
            McpScope::User => "yours",
            McpScope::Project => "this project",
        },
        match s.transport {
            McpTransport::Stdio => "stdio",
            McpTransport::Http => "http",
        },
    ]
}

/// A token count as the card says it: `960`, `4.2K`, `31K`.
pub fn tokens(n: u32) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..10_000 => format!("{:.1}K", f64::from(n) / 1000.0),
        _ => format!("{}K", (n + 500) / 1000),
    }
}

/// The card's third line, by state.
pub fn detail_line(s: &McpServerInfo) -> String {
    let err = || s.error.clone().unwrap_or_default();
    match s.state {
        McpState::Listed | McpState::Running => format!(
            "{} tool{} · {} offered to local models · about {} tokens in every prompt",
            s.tools_total,
            if s.tools_total == 1 { "" } else { "s" },
            s.offered.lean,
            tokens(s.spec_tokens.full)
        ),
        McpState::NeverListed => "Not listed yet".into(),
        McpState::Starting => "Starting…".into(),
        McpState::Failed => err(),
        McpState::NeedsKey => match &s.error {
            Some(e) => format!("Needs a key: {e}"),
            None => "Needs a key".into(),
        },
        McpState::NeedsOauth => "Asks for OAuth sign-in, which LOW does not do yet".into(),
        McpState::Disabled => "Turned off".into(),
        McpState::Shadowed => "Hidden by your server of the same name".into(),
        McpState::NeedsTrust => err(),
    }
}

/// A long command line or URL cut in the middle to `max` characters.
pub fn cut_middle(text: &str, max: usize) -> String {
    let n = text.chars().count();
    if n <= max || max < 5 {
        return text.to_string();
    }
    let keep = max - 1;
    let head: String = text.chars().take(keep.div_ceil(2)).collect();
    let tail: String = text.chars().skip(n - keep / 2).collect();
    format!("{head}…{tail}")
}

/// A tool's line in the Tools disclosure: whether it is offered, and to which models.
pub fn tool_status(t: &McpToolInfo) -> String {
    use low_types::McpProfile as P;
    if let Some(why) = &t.rejected {
        return format!("rejected: {why}");
    }
    match (t.offered.contains(&P::Full), t.offered.contains(&P::Lean)) {
        (true, true) => "offered".into(),
        (true, false) => "offered to cloud models; not to local ones (cap)".into(),
        (false, true) => "offered to local models; not to cloud ones (cap)".into(),
        (false, false) => "not offered (cap)".into(),
    }
}

/// The muted hint chips of a tool: what the server says of it.
pub fn hint_words(t: &McpToolInfo) -> Vec<String> {
    t.hints
        .iter()
        .map(|h| format!("says {}", h.replace('_', "-")))
        .collect()
}

/// What the key button is: Set key… or Remove key.
pub fn has_saved_key(s: &McpServerInfo) -> bool {
    matches!(
        s.key,
        low_types::McpKeySource::Keychain | low_types::McpKeySource::File
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppAction, Outcome, UiAction, reduce};
    use low_types::{AppEvent, McpCounts, McpKeySource, McpProfile, McpServerInfo};

    fn act(m: &mut AppModel, a: McpAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(UiAction::Mcp(a)))
    }

    fn done(m: &mut AppModel, o: McpOutcome) -> Vec<Effect> {
        reduce(m, AppAction::Done(Outcome::Mcp(o)))
    }

    fn server(name: &str) -> McpServerInfo {
        McpServerInfo {
            name: name.into(),
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn the_page_lists_and_lists_again_when_the_host_says_so() {
        let mut m = AppModel::new(true);
        assert!(reduce(&mut m, AppAction::Host(AppEvent::McpChanged)).is_empty());
        let fx = act(&mut m, McpAction::Load);
        assert_eq!(fx, [Effect::Mcp(McpEffect::List { project: None })]);
        done(&mut m, McpOutcome::Listed(Ok(vec![server("files")])));
        assert_eq!(m.mcp.servers, [server("files")]);
        let fx = reduce(&mut m, AppAction::Host(AppEvent::McpChanged));
        assert_eq!(fx, [Effect::Mcp(McpEffect::List { project: None })]);
        done(&mut m, McpOutcome::Listed(Err("no host".into())));
        assert_eq!(m.mcp.error.as_deref(), Some("no host"));
    }

    #[test]
    fn refresh_toggle_and_keys_go_to_the_host() {
        let mut m = AppModel::new(true);
        done(
            &mut m,
            McpOutcome::Listed(Ok(vec![server("files"), server("tracker")])),
        );
        let fx = act(&mut m, McpAction::Refresh("files".into()));
        assert_eq!(
            fx,
            [Effect::Mcp(McpEffect::Refresh {
                server: "files".into(),
                project: None
            })]
        );
        assert!(
            act(&mut m, McpAction::Refresh("files".into())).is_empty(),
            "once"
        );
        let listed = McpServerInfo {
            state: McpState::Running,
            tools_total: 2,
            ..server("files")
        };
        done(
            &mut m,
            McpOutcome::Refreshed {
                server: "files".into(),
                result: Ok(Box::new(listed.clone())),
            },
        );
        assert_eq!(m.mcp.server("files"), Some(&listed));
        assert!(m.mcp.refreshing.is_empty());
        done(
            &mut m,
            McpOutcome::Refreshed {
                server: "tracker".into(),
                result: Err("it did not answer".into()),
            },
        );
        assert_eq!(
            m.mcp.failed,
            Some(("tracker".into(), "it did not answer".into()))
        );

        let fx = act(
            &mut m,
            McpAction::SetEnabled {
                server: "files".into(),
                on: false,
            },
        );
        assert!(!m.mcp.server("files").unwrap().enabled);
        assert_eq!(
            fx,
            [Effect::Mcp(McpEffect::SetEnabled {
                server: "files".into(),
                project: None,
                on: false
            })]
        );
        // Refused: list again so the toggle shows the truth.
        let fx = done(
            &mut m,
            McpOutcome::Done {
                server: "files".into(),
                result: Err("no".into()),
            },
        );
        assert_eq!(fx, [Effect::Mcp(McpEffect::List { project: None })]);

        act(&mut m, McpAction::EditKey("tracker".into()));
        assert!(act(&mut m, McpAction::SaveKey).is_empty(), "a blank key");
        act(&mut m, McpAction::KeyDraft(ApiKey::new("  tk-1\n")));
        let fx = act(&mut m, McpAction::SaveKey);
        assert_eq!(
            fx,
            [Effect::Mcp(McpEffect::SetKey {
                server: "tracker".into(),
                project: None,
                key: Some(ApiKey::new("tk-1"))
            })]
        );
        assert!(m.mcp.key_edit.is_none());
        assert!(!format!("{fx:?}").contains("tk-1"), "a key never prints");
        let fx = act(&mut m, McpAction::RemoveKey("tracker".into()));
        assert_eq!(
            fx,
            [Effect::Mcp(McpEffect::SetKey {
                server: "tracker".into(),
                project: None,
                key: None
            })]
        );
        act(&mut m, McpAction::ToggleTools("files".into()));
        assert!(m.mcp.open_tools.contains("files"));
        act(&mut m, McpAction::ToggleTools("files".into()));
        assert!(m.mcp.open_tools.is_empty());
    }

    #[test]
    fn a_card_says_what_its_state_is() {
        let s = McpServerInfo {
            state: McpState::Listed,
            tools_total: 31,
            offered: McpCounts { full: 31, lean: 8 },
            spec_tokens: McpCounts {
                full: 4210,
                lean: 960,
            },
            key: McpKeySource::Keychain,
            ..server("tracker")
        };
        assert_eq!(
            detail_line(&s),
            "31 tools · 8 offered to local models · about 4.2K tokens in every prompt"
        );
        assert!(has_saved_key(&s));
        for (state, line) in [
            (McpState::NeverListed, "Not listed yet"),
            (McpState::NeedsKey, "Needs a key"),
            (
                McpState::NeedsOauth,
                "Asks for OAuth sign-in, which LOW does not do yet",
            ),
            (McpState::Shadowed, "Hidden by your server of the same name"),
        ] {
            assert_eq!(detail_line(&McpServerInfo { state, ..s.clone() }), line);
        }
        let failed = McpServerInfo {
            state: McpState::Failed,
            error: Some("could not start `npx`".into()),
            ..s.clone()
        };
        assert_eq!(detail_line(&failed), "could not start `npx`");
        assert_eq!(chips(&s), ["yours", "stdio"]);
        assert_eq!(tokens(960), "960");
        assert_eq!(tokens(31_400), "31K");
        assert_eq!(
            cut_middle("npx -y @modelcontextprotocol/server-filesystem .", 20),
            "npx -y @mo…esystem ."
        );
        let t = McpToolInfo {
            offered: vec![McpProfile::Full],
            hints: vec!["read_only".into()],
            ..Default::default()
        };
        assert_eq!(
            tool_status(&t),
            "offered to cloud models; not to local ones (cap)"
        );
        assert_eq!(hint_words(&t), ["says read-only"]);
    }
}
