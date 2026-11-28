//! Model Context Protocol servers: their tools, offered to the model next to LOW's own.
//!
//! [`Manager`] is shared by every session of a host. It knows each configured server's
//! state, starts a server only when one of its tools is needed (or on Refresh), stops it
//! when idle, and keeps each server's tool list in a cache, so opening a session starts
//! nothing. A session reads the tools through [`Manager::source`], a
//! [`ToolSource`](crate::tools::ToolSource).
//!
//! This is the seam: the servers are not run yet, so no session has MCP tools.

use crate::config::{Config, Paths};
use crate::secrets::Keys;
use crate::tools::ToolSource;
use low_types::McpServerInfo;
use std::path::Path;
use std::sync::Arc;

/// What a [`Manager`] tells its host: a server's state or tool list changed
/// (`AppEvent::McpChanged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEvent {
    Changed,
}

/// The MCP servers of a host.
pub struct Manager {
    #[allow(dead_code)]
    paths: Paths,
    #[allow(dead_code)]
    keys: Keys,
    events: tokio::sync::broadcast::Sender<McpEvent>,
}

impl Manager {
    pub fn new(paths: Paths, keys: Keys) -> Arc<Manager> {
        let (events, _) = tokio::sync::broadcast::channel(16);
        Arc::new(Manager {
            paths,
            keys,
            events,
        })
    }

    /// The tools of the servers a session in `cwd` uses: config.toml's, and the
    /// project's when `trusted` and approved (they are in `cfg`, the session's config).
    /// `None` when no server applies, so a session without MCP pays nothing.
    pub fn source(
        self: &Arc<Self>,
        _cfg: &Config,
        _cwd: &Path,
        _trusted: bool,
    ) -> Option<Arc<dyn ToolSource>> {
        None
    }

    /// Every configured server, as Settings › MCP servers lists it: config.toml's, and,
    /// with `project` (its folder and whether it is trusted), the project's. Cheap: no
    /// process starts.
    pub fn servers(&self, _cfg: &Config, _project: Option<(&Path, bool)>) -> Vec<McpServerInfo> {
        Vec::new()
    }

    /// Start a server (if needed) and list its tools again.
    pub async fn refresh(
        &self,
        _cfg: &Config,
        _project: Option<(&Path, bool)>,
        name: &str,
    ) -> Result<McpServerInfo, String> {
        Err(format!("there is no MCP server named `{name}`"))
    }

    /// Save a server's key (`Some`), or remove it (`None`). The key is bound to the
    /// server's address or command as it is now.
    pub fn set_key(
        &self,
        _cfg: &Config,
        _project: Option<(&Path, bool)>,
        name: &str,
        _key: Option<&str>,
    ) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("there is no MCP server named `{name}`"),
        ))
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<McpEvent> {
        self.events.subscribe()
    }

    /// Stop every server (the host is shutting down, or the terminal `low` exits).
    pub async fn shutdown(&self) {}
}
