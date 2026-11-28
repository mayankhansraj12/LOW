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
    print!("{}", usage(paths, cfg));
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

/// `usage: <folder> · 1.2 MB in 3 months · 4,120 requests · prices as of 29 Nov 2026
/// (shipped with LOW)`, then the problems of the `[[prices]]` rows.
fn usage(paths: &Paths, cfg: &Config) -> String {
    use low_core::usage::Store;
    use low_view::{format, usage as words};
    let store = Store::open(paths);
    let dir = store.dir();
    let (mut bytes, mut months) = (0u64, 0u32);
    for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
        months += u32::from(
            e.file_name().to_string_lossy().ends_with(".jsonl") && e.file_name() != "prices.jsonl",
        );
    }
    let (book, problems) = low_core::pricing::PriceBook::load(cfg, paths);
    let mut out = format!("usage: {}", dir.display());
    if months == 0 {
        out.push_str(" · nothing recorded yet");
    } else {
        out.push_str(&format!(
            " · {} in {months} {}",
            format::bytes(bytes),
            if months == 1 { "month" } else { "months" }
        ));
        let all = low_types::UsageQuery {
            range: Some(low_types::UsageRange::All),
            ..Default::default()
        };
        match store.summary(&all, &book, &low_core::usage::today()) {
            Ok(s) => {
                out.push_str(&format!(" · {} requests", format::count(s.total.requests)));
                if let Some(n) = s.skipped {
                    out.push_str(&format!(" · {n} lines skipped"));
                }
                if !s.imported {
                    out.push_str(" · older sessions not read yet");
                }
            }
            Err(e) => out.push_str(&format!(" · cannot be read: {e}")),
        }
    }
    if !cfg.usage.record {
        out.push_str(" · off in config.toml ([usage] record = false)");
    }
    let info = book.info();
    if let Some(a) = &info.as_of {
        out.push_str(&format!(
            "\n  {}",
            words::prices_as_of(a, info.updated.as_deref(), &low_core::usage::today())
        ));
    }
    out.push('\n');
    for p in problems {
        out.push_str(&format!("  {p}\n"));
    }
    out
}
