//! `low doctor`: what LOW can see on this machine ([`low_core::diagnostics::report`], the
//! same text the apps' "Copy diagnostics" copies), then the OS sandbox, checked again
//! (its probe battery runs every time), and the MCP servers.

use low_core::config::{Config, Paths};
use low_core::mcp::Manager;
use low_core::secrets::Keys;
use low_types::SandboxState;
use std::process::ExitCode;

pub async fn run(paths: &Paths, cfg: &Config) -> anyhow::Result<ExitCode> {
    print!("{}", low_core::diagnostics::report(paths, cfg).await);
    print!("{}", sandbox(paths, cfg).await);
    let manager = Manager::new(paths.clone(), Keys::new(paths));
    let cwd = std::env::current_dir().ok();
    let project = cwd
        .as_ref()
        .map(|c| (c.as_path(), low_core::trust::is_trusted(paths, c)));
    let servers = manager.servers(cfg, project);
    if servers.is_empty() {
        println!("mcp: no servers");
    }
    for s in servers {
        println!("mcp: {} · {:?} · {}", s.name, s.state, s.target);
    }
    Ok(ExitCode::SUCCESS)
}

/// `sandbox: seatbelt · verified (14 probes) · network off`, each failing probe, and what
/// to do.
async fn sandbox(paths: &Paths, cfg: &Config) -> String {
    // Checked as if on, so the line says whether turning it on would work.
    let mut on = cfg.clone();
    on.sandbox.enabled = true;
    let s = low_core::sandbox::check(&on, paths).await;
    let mut out = format!("sandbox: {}", low_core::sandbox::summary(&s));
    if !cfg.sandbox.enabled {
        out.push_str(" · off in config.toml ([sandbox] enabled = false)");
    }
    out.push('\n');
    if let Some(d) = &s.detail {
        out.push_str(&format!("  {d}\n"));
    }
    for p in s.probes.iter().filter(|p| !p.ok) {
        out.push_str(&format!(
            "  failed: {}{}\n",
            p.name,
            p.detail
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        ));
    }
    if s.state != SandboxState::Verified
        && let Some(r) = &s.remedy
    {
        out.push_str(&format!("  {r}\n"));
    }
    out
}
