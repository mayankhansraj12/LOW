//! `mcp.list`, `mcp.refresh`, `mcp.set_key` and `mcp.remove_key`: the MCP servers, as
//! Settings › MCP servers shows them (`Host::mcp_servers` and the calls after it).
//!
//! - `mcp.list` is cheap: no server starts.
//! - `mcp.refresh` starts a server when needed and lists its tools again; a server
//!   config.toml (or the project) does not name is `bad_params`.
//! - `mcp.set_key` and `mcp.remove_key` save or remove a server's key; the key is never
//!   logged or echoed. `io` when it cannot be saved.
//!
//! - `settings.set` of `mcp.servers.<name>.enabled` (the Enabled toggle) comes here too:
//!   with `project`, a server of that project is turned on or off in its
//!   `.low/settings.local.toml` instead of config.toml ([`enabled`]).
//!
//! A `project` that is not listed is `unknown_project`. `app.event` `mcp_changed` says
//! when to ask `mcp.list` again.

use crate::dispatch::{Ctx, Reply, host_error};
use crate::wire::{McpServerList, Request};
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::McpList(p) => match ctx.host.mcp_servers(p.project.as_ref()) {
            Ok(servers) => Reply::ok(&McpServerList { servers }),
            Err(e) => host_error(e),
        },
        R::McpRefresh(p) => match ctx.host.mcp_refresh(&p.name, p.project.as_ref()).await {
            Ok(server) => Reply::ok(&server),
            Err(e) => host_error(e),
        },
        R::McpSetKey(p) => {
            match ctx
                .host
                .mcp_set_key(&p.name, p.project.as_ref(), Some(&p.key))
            {
                Ok(()) => Reply::empty(),
                Err(e) => host_error(e),
            }
        }
        R::McpRemoveKey(p) => match ctx.host.mcp_set_key(&p.name, p.project.as_ref(), None) {
            Ok(()) => Reply::empty(),
            Err(e) => host_error(e),
        },
        _ => return None,
    })
}

/// `settings.set` of `mcp.servers.<name>.enabled` (Settings › MCP servers' toggle):
/// `Host::mcp_set_enabled`, with the request's `project`. `None` for any other key.
pub(crate) fn enabled(ctx: &Ctx, p: &crate::wire::SettingSet) -> Option<Reply> {
    let parts: Vec<&str> = p.key.split('.').collect();
    let ["mcp", "servers", name, "enabled"] = parts.as_slice() else {
        return None;
    };
    let Some(on) = p.value.as_bool() else {
        return Some(Reply::err(crate::wire::RpcError::bad_params(format!(
            "settings.set {}: the value is true or false",
            p.key
        ))));
    };
    Some(
        match ctx.host.mcp_set_enabled(name, p.project.as_ref(), on) {
            Ok(()) => Reply::empty(),
            Err(e) => host_error(e),
        },
    )
}
