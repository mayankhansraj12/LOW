//! `low host --stdio [--mock FILE]`: serve the app protocol on stdin and stdout for the
//! macOS app (`docs/bridge-protocol.md`). stdout carries only protocol lines; logs go to
//! stderr, where the app keeps the last lines for its "the host stopped" banner.

use low_bridge::{BridgeConfig, MockScript};
use low_core::config::Paths;
use low_core::host::HostConfig;
use std::path::Path;
use std::process::ExitCode;

/// Logs to stderr at `LOW_LOG` (default: warnings).
pub fn init_logging() {
    let filter = std::env::var("LOW_LOG").unwrap_or_else(|_| "warn".into());
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new(filter))
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .try_init();
}

pub fn run(
    rt: &tokio::runtime::Runtime,
    paths: Paths,
    stdio: bool,
    mock: Option<&Path>,
    auto_allowed: bool,
) -> anyhow::Result<ExitCode> {
    if !stdio {
        anyhow::bail!("`low host` needs --stdio (the only transport so far)");
    }
    let mock = mock.map(MockScript::load).transpose()?;
    let mut host = HostConfig::new(paths);
    host.auto_allowed = auto_allowed;
    rt.block_on(low_bridge::serve_stdio(BridgeConfig { host, mock }))?;
    Ok(ExitCode::SUCCESS)
}
