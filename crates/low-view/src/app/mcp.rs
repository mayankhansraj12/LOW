//! Settings › MCP servers (wave 5 plan 1.10): the servers the host lists, each with its
//! state and tools.
//!
//! This is the seam: the page lists what the host says ([`McpAction::Load`] when it opens,
//! again on `AppEvent::McpChanged`). Refresh, the Enabled toggle and keys come with the MCP
//! lane.

use super::action::Effect;
use super::model::AppModel;
use low_types::{McpServerInfo, ProjectId};

/// What the page shows ([`AppModel::mcp`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct McpModel {
    /// The servers as last listed, config.toml's first.
    pub servers: Vec<McpServerInfo>,
    /// A list has come since the page opened.
    pub loaded: bool,
    /// Why the last list failed.
    pub error: Option<String>,
}

/// What the user did on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpAction {
    /// The page opened: list the servers (with the project of the session on screen).
    Load,
}

/// Work the page asks of the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEffect {
    /// `Host::mcp_servers` / `mcp.list`; answered with [`McpOutcome::Listed`].
    List { project: Option<ProjectId> },
}

/// What came of an [`McpEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum McpOutcome {
    Listed(Result<Vec<McpServerInfo>, String>),
}

/// The project of the session on screen, whose servers are listed too.
fn project(m: &AppModel) -> Option<ProjectId> {
    let id = m.active.as_ref()?;
    m.open_row(id).map(|o| o.project.clone())
}

pub(crate) fn reduce(m: &mut AppModel, a: McpAction) -> Vec<Effect> {
    match a {
        McpAction::Load => vec![Effect::Mcp(McpEffect::List {
            project: project(m),
        })],
    }
}

pub(crate) fn done(m: &mut AppModel, o: McpOutcome) -> Vec<Effect> {
    match o {
        McpOutcome::Listed(Ok(servers)) => {
            m.mcp.servers = servers;
            m.mcp.loaded = true;
            m.mcp.error = None;
        }
        McpOutcome::Listed(Err(e)) => m.mcp.error = Some(e),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppAction, UiAction, reduce};
    use low_types::{AppEvent, McpServerInfo};

    #[test]
    fn the_page_lists_and_lists_again_when_the_host_says_so() {
        let mut m = AppModel::new(true);
        assert!(reduce(&mut m, AppAction::Host(AppEvent::McpChanged)).is_empty());
        let fx = reduce(&mut m, AppAction::Ui(UiAction::Mcp(McpAction::Load)));
        assert_eq!(fx, [Effect::Mcp(McpEffect::List { project: None })]);
        let server = McpServerInfo {
            name: "files".into(),
            ..Default::default()
        };
        reduce(
            &mut m,
            AppAction::Done(crate::app::Outcome::Mcp(McpOutcome::Listed(Ok(vec![
                server.clone(),
            ])))),
        );
        assert_eq!(m.mcp.servers, [server]);
        let fx = reduce(&mut m, AppAction::Host(AppEvent::McpChanged));
        assert_eq!(fx, [Effect::Mcp(McpEffect::List { project: None })]);
        reduce(
            &mut m,
            AppAction::Done(crate::app::Outcome::Mcp(McpOutcome::Listed(Err(
                "no host".into()
            )))),
        );
        assert_eq!(m.mcp.error.as_deref(), Some("no host"));
    }
}
