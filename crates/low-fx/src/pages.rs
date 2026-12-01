//! The host calls of MCP servers, Usage and Allow everything, as `low-app`'s `fx_mcp`,
//! `fx_usage` and `fx_permissions` make them.

use low_core::host::Host;
use low_types::{JobSpec, UsageExportParams};
use low_view::app::Outcome;
use low_view::app::mcp::{McpEffect, McpOutcome};
use low_view::app::permissions::{PermissionsEffect, PermissionsOutcome};
use low_view::app::usage::{UsageEffect, UsageOutcome};

/// Settings › MCP servers: the list (each server's state, tools and log), a server on or
/// off, its tools asked for again, its key.
pub(crate) async fn mcp(host: Host, e: McpEffect) -> Outcome {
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

/// The Usage screen. "Export…" in the terminal names its file in a field (no save
/// dialog), and "Check for latest prices" answers what the host says when this build has
/// no prices address, as the apps do.
pub(crate) async fn usage(host: Host, e: UsageEffect) -> Outcome {
    let o = match e {
        UsageEffect::Summary(q) => UsageOutcome::Summary(
            host.usage_summary(q)
                .await
                .map(Box::new)
                .map_err(|e| e.to_string()),
        ),
        UsageEffect::Records(q) => UsageOutcome::Records(
            host.usage_records(q)
                .await
                .map(Box::new)
                .map_err(|e| e.to_string()),
        ),
        UsageEffect::Prices => UsageOutcome::Prices(Ok(Box::new(host.usage_prices()))),
        UsageEffect::UpdatePrices => {
            UsageOutcome::PricesUpdated(host.update_prices().await.map_err(|e| e.to_string()))
        }
        UsageEffect::Export {
            query,
            what,
            format,
            path,
        } => UsageOutcome::Exported(
            host.usage_export(UsageExportParams {
                query,
                what,
                format,
                path,
            })
            .await
            .map_err(|e| e.to_string()),
        ),
        UsageEffect::Import => UsageOutcome::Importing(host.start_job(JobSpec::UsageImport)),
        // No save dialog here: as one that was cancelled.
        UsageEffect::PickExport { what, format, .. } => UsageOutcome::ExportPicked {
            what,
            format,
            path: None,
        },
        UsageEffect::OpenFolder => {
            let dir = host.usage_store().dir();
            // The folder exists once something was recorded; show its parent before that.
            let shown = if dir.exists() {
                dir
            } else {
                dir.parent().map(|p| p.to_path_buf()).unwrap_or(dir)
            };
            UsageOutcome::Reveal(shown)
        }
        UsageEffect::OpenConfig => UsageOutcome::Reveal(host.paths().config_file()),
    };
    Outcome::Usage(o)
}

/// Allow everything: what a project's folder allows, the confirmation, forgetting them.
pub(crate) fn permissions(host: &Host, e: PermissionsEffect) -> Outcome {
    let o = match e {
        PermissionsEffect::Info { project } => PermissionsOutcome::Info {
            result: host.allow_all_info(&project).map_err(|e| e.to_string()),
            project,
        },
        PermissionsEffect::Ack { project } => PermissionsOutcome::Acked {
            result: host.ack_allow_all(&project).map_err(|e| e.to_string()),
            project,
        },
        PermissionsEffect::Forget => {
            PermissionsOutcome::Forgot(host.forget_acks().map_err(|e| e.to_string()))
        }
    };
    Outcome::Permissions(o)
}
