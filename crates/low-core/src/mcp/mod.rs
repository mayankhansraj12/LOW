//! Model Context Protocol servers: their tools, offered to the model next to LOW's own
//! (docs/mcp.md, wave 5 plan section 1).
//!
//! [`Manager`] is shared by every session of a host. It knows each configured server's
//! state, starts a server only when one of its tools is needed (or on Refresh), stops it
//! when idle, and keeps each server's tool list in a cache, so opening a session starts
//! nothing. A session reads the tools through [`Manager::source`], a
//! [`ToolSource`](crate::tools::ToolSource).
//!
//! - Transports: stdio ([`stdio`]) and Streamable HTTP ([`http`]); revisions `2026-07-28`
//!   (modern) and, through `initialize`, `2025-11-25`, `2025-06-18` and `2025-03-26`
//!   (plus `2024-11-05` over stdio). The old HTTP+SSE transport is not spoken.
//! - LOW declares no client capabilities and tells a server only its name and version.
//! - No OAuth: a server takes a key saved with [`Manager::set_key`] (bound to the
//!   server's address or command), or one in `key_env`.

pub mod config;
pub mod era;
#[cfg(any(test, feature = "testkit"))]
pub mod fake;
pub mod headers;
pub mod http;
pub mod jsonrpc;
pub mod list;
mod manager;
pub mod result;
pub mod specs;
pub mod stdio;
#[cfg(test)]
mod tests;
mod tool;

pub use manager::Instance;
pub use tool::McpTool;

use crate::config::{Config, Paths};
use crate::secrets::Keys;
use crate::tools::ToolSource;
use config::Gate;
use low_types::{McpScope, McpServerInfo};
use manager::Ctx;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// What a [`Manager`] tells its host: a server's state or tool list changed
/// (`AppEvent::McpChanged`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpEvent {
    Changed,
}

/// How long Refresh may take.
pub const REFRESH: Duration = Duration::from_secs(60);

/// The MCP servers of a host.
pub struct Manager {
    ctx: Arc<Ctx>,
}

impl Manager {
    pub fn new(paths: Paths, keys: Keys) -> Arc<Manager> {
        let (events, _) = tokio::sync::broadcast::channel(16);
        Arc::new(Manager {
            ctx: Arc::new(Ctx {
                paths,
                keys,
                events,
                stamp: Default::default(),
                idle: std::sync::Mutex::new(Duration::from_secs(600)),
                instances: Default::default(),
            }),
        })
    }

    /// The tools of the servers a session in `cwd` uses: config.toml's, and the
    /// project's when `trusted` and approved (they are in `cfg`, the session's config).
    /// `None` when no server applies, so a session without MCP pays nothing.
    pub fn source(
        self: &Arc<Self>,
        cfg: &Config,
        cwd: &Path,
        _trusted: bool,
    ) -> Option<Arc<dyn ToolSource>> {
        let defs = manager::usable(config::session_defs(cfg, cwd));
        if defs.is_empty() {
            return None;
        }
        self.ctx.configure(cfg);
        let instances = defs.iter().map(|d| self.ctx.instance(d)).collect();
        Some(Arc::new(manager::Source {
            ctx: self.ctx.clone(),
            defs,
            instances,
            mcp: cfg.mcp.clone(),
        }))
    }

    /// Every configured server, as Settings › MCP servers lists it: config.toml's, and,
    /// with `project` (its folder and whether it is trusted), the project's. Cheap: no
    /// process starts.
    pub fn servers(&self, cfg: &Config, project: Option<(&Path, bool)>) -> Vec<McpServerInfo> {
        self.ctx.configure(cfg);
        manager::infos(
            &self.ctx,
            cfg,
            config::settings_defs(&self.ctx.paths, cfg, project),
        )
    }

    /// The server `name` Settings lists, and whether it is used.
    fn find(
        &self,
        cfg: &Config,
        project: Option<(&Path, bool)>,
        name: &str,
    ) -> Option<(config::Def, Gate)> {
        config::settings_defs(&self.ctx.paths, cfg, project)
            .into_iter()
            .find(|(d, _)| d.name == name)
    }

    /// Start a server (if needed) and list its tools again.
    pub async fn refresh(
        &self,
        cfg: &Config,
        project: Option<(&Path, bool)>,
        name: &str,
    ) -> Result<McpServerInfo, String> {
        let Some((def, gate)) = self.find(cfg, project, name) else {
            return Err(format!("there is no MCP server named `{name}`"));
        };
        match gate {
            Gate::Usable => {}
            Gate::Shadowed => {
                return Err(format!(
                    "the project's `{name}` is hidden by your server of the same name"
                ));
            }
            Gate::NeedsTrust(why) => return Err(why),
        }
        def.check()?;
        if !def.server.enabled {
            return Err(format!("`{name}` is turned off"));
        }
        self.ctx.configure(cfg);
        let inst = self.ctx.instance(&def);
        inst.reset();
        let cancel = CancellationToken::new();
        match tokio::time::timeout(REFRESH, inst.list(&def, &cancel)).await {
            Ok(Ok(_)) => {}
            Ok(Err(f)) => return Err(f.message),
            Err(_) => {
                cancel.cancel();
                return Err(format!("`{name}` did not list its tools within 60 s"));
            }
        }
        self.servers(cfg, project)
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("there is no MCP server named `{name}`"))
    }

    /// Save a server's key (`Some`), or remove it (`None`). The key is bound to the
    /// server's address or command as it is now.
    pub fn set_key(
        &self,
        cfg: &Config,
        project: Option<(&Path, bool)>,
        name: &str,
        key: Option<&str>,
    ) -> std::io::Result<()> {
        let Some((def, _)) = self.find(cfg, project, name) else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("there is no MCP server named `{name}`"),
            ));
        };
        let slot = config::key_name(name);
        match key.map(str::trim) {
            Some("") => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "the key is empty",
                ));
            }
            Some(key) => {
                let saved = config::SavedKey {
                    key: key.to_string(),
                    bound: def.key_binding(),
                };
                let text = serde_json::to_string(&saved).map_err(std::io::Error::other)?;
                self.ctx.keys.secret_set(&slot, &text)?;
            }
            None => {
                self.ctx.keys.secret_remove(&slot)?;
            }
        }
        // The list may differ by key, and a running server has the old one.
        let inst = self.ctx.instance(&def);
        inst.forget_cache();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move { inst.stop(None).await });
        }
        self.ctx.changed();
        Ok(())
    }

    /// Settings › MCP servers' Enabled toggle. A server config.toml names is turned on or
    /// off there; a project's server in the project's `.low/settings.local.toml`, so no
    /// config.toml entry of that name shadows it (see [`config`]). Whether config.toml was
    /// written (the host then reads it again).
    pub fn set_enabled(
        &self,
        cfg: &Config,
        project: Option<&Path>,
        name: &str,
        on: bool,
    ) -> Result<bool, String> {
        let user = cfg
            .mcp
            .servers
            .get(name)
            .is_some_and(|s| s.scope == McpScope::User);
        if user {
            crate::settings::set(
                &self.ctx.paths,
                &format!("mcp.servers.{name}.enabled"),
                toml::Value::Boolean(on),
            )
            .map_err(|e| e.to_string())?;
            self.stop_named(name, on);
            self.ctx.changed();
            return Ok(true);
        }
        let Some(dir) = project else {
            return Err(format!(
                "there is no MCP server named `{name}` in config.toml"
            ));
        };
        match self.find(cfg, Some((dir, false)), name) {
            Some((d, _)) if d.scope == McpScope::Project => {}
            _ => return Err(format!("there is no MCP server named `{name}`")),
        }
        config::set_project_enabled(dir, name, on)?;
        self.stop_named(name, on);
        self.ctx.changed();
        Ok(false)
    }

    /// A server turned off stops now (every instance of that name).
    fn stop_named(&self, name: &str, on: bool) {
        if on {
            return;
        }
        let all: Vec<Arc<Instance>> = self
            .ctx
            .instances
            .lock()
            .unwrap()
            .values()
            .filter(|i| i.name == name)
            .cloned()
            .collect();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                for i in all {
                    i.stop(None).await;
                }
            });
        }
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<McpEvent> {
        self.ctx.events.subscribe()
    }

    /// Stop every server (the host is shutting down, or the terminal `low` exits).
    pub async fn shutdown(&self) {
        let all: Vec<Arc<Instance>> = self
            .ctx
            .instances
            .lock()
            .unwrap()
            .values()
            .cloned()
            .collect();
        futures_util::future::join_all(all.iter().map(|i| i.stop(None))).await;
    }

    /// Stop servers after `idle` without a call instead of `mcp.idle_minutes` (tests).
    #[doc(hidden)]
    pub fn set_idle(&self, idle: Duration) {
        *self.ctx.idle.lock().unwrap() = idle;
    }

    /// Servers with a process or connection now (tests, the self-test).
    #[doc(hidden)]
    pub fn running(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .ctx
            .instances
            .lock()
            .unwrap()
            .values()
            .filter(|i| i.running())
            .map(|i| i.name.clone())
            .collect();
        v.sort();
        v
    }
}

/// Modern stdio servers announce tool changes only on a `subscriptions/listen` stream,
/// whose parameters are not in the pages LOW was written from (wave 5 plan 1.13). Until
/// then this says it is not supported, and freshness comes from re-listing on every
/// connect and from Refresh.
pub fn listen() -> Result<(), &'static str> {
    Err("subscriptions/listen is not supported yet")
}
