//! Settings › MCP servers' effects: the host's MCP calls, off the UI thread.

use low_core::host::Host;
use low_view::app::Outcome;
use low_view::app::mcp::{McpEffect, McpOutcome};

/// The outcome of one of the page's effects (run on the runtime).
pub async fn run(host: Host, e: McpEffect) -> Outcome {
    let o = match e {
        McpEffect::List { project } => McpOutcome::Listed(
            host.mcp_servers(project.as_ref())
                .map_err(|e| e.to_string()),
        ),
        McpEffect::Refresh { server, project } => {
            let result = host
                .mcp_refresh(&server, project.as_ref())
                .await
                .map(Box::new)
                .map_err(|e| e.to_string());
            McpOutcome::Refreshed { server, result }
        }
        McpEffect::SetEnabled {
            server,
            project,
            on,
        } => {
            let result = host
                .mcp_set_enabled(&server, project.as_ref(), on)
                .map_err(|e| e.to_string());
            McpOutcome::Done { server, result }
        }
        McpEffect::SetKey {
            server,
            project,
            key,
        } => {
            let result = host
                .mcp_set_key(&server, project.as_ref(), key.as_ref().map(|k| k.expose()))
                .map_err(|e| e.to_string());
            McpOutcome::Done { server, result }
        }
    };
    Outcome::Mcp(o)
}
