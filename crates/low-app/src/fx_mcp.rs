//! Settings › MCP servers' effects: the host's MCP calls, off the UI thread.

use low_core::host::Host;
use low_view::app::Outcome;
use low_view::app::mcp::{McpEffect, McpOutcome};

/// The outcome of one of the page's effects (run with `spawn_blocking` or on the runtime).
pub async fn run(host: Host, e: McpEffect) -> Outcome {
    match e {
        McpEffect::List { project } => Outcome::Mcp(McpOutcome::Listed(
            host.mcp_servers(project.as_ref())
                .map_err(|e| e.to_string()),
        )),
    }
}
