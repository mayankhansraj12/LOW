//! `low host --stdio [--mock FILE]`: serve the app protocol on stdin and stdout for the
//! macOS app (`docs/bridge-protocol.md`). stdout carries only protocol lines; logs go to
//! stderr, where the app keeps the last lines for its "the host stopped" banner.

use low_bridge::{BridgeConfig, MockScript};
use low_core::config::{LowMemory, Paths};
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
    // A config.toml that does not parse is reported by the host itself.
    let app = low_core::config::load_user(&paths)
        .map(|c| c.app)
        .unwrap_or_default();
    // LOW.app's own host gets the app's updates ready, and puts them in place once the
    // app has quit (docs/updates.md).
    let mac_host = in_app_bundle();
    if mac_host {
        low_core::update::set_frontend(low_core::update::Frontend::MacHost);
    }
    let parent = parent_pid();
    let mut host = HostConfig::new(paths);
    host.auto_allowed = auto_allowed;
    host.low_memory = low_memory(app.low_memory, total_ram_mib());
    let served = rt.block_on(low_bridge::serve_stdio(BridgeConfig { host, mock }));
    if mac_host {
        low_core::update::at_exit(low_core::update::AtExit { after_pid: parent });
    }
    served?;
    Ok(ExitCode::SUCCESS)
}

/// Whether this `low` is LOW.app's helper (`LOW.app/Contents/Helpers/low`).
fn in_app_bundle() -> bool {
    low_core::update::install::this_exe().is_some_and(|exe| {
        let s = exe.to_string_lossy().replace('\\', "/");
        s.contains(".app/Contents/Helpers/")
    })
}

/// The process that started this one (the app).
fn parent_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id())
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Low-memory mode for the host: `[app] low_memory`, or on at 8 GB or less when it is
/// `auto` (ui-spec.md 10.3).
fn low_memory(setting: LowMemory, total_ram_mib: Option<u64>) -> bool {
    match setting {
        LowMemory::On => true,
        LowMemory::Off => false,
        LowMemory::Auto => total_ram_mib.is_some_and(|m| m > 0 && m <= 8 * 1024),
    }
}

/// The computer's memory in MiB, when it can be read.
fn total_ram_mib() -> Option<u64> {
    let total = low_local::hw::probe().ram_total / (1024 * 1024);
    (total > 0).then_some(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_memory_follows_the_setting_or_the_memory_size() {
        let gb = |n: u64| Some(n * 1024);
        assert!(low_memory(LowMemory::On, gb(64)));
        assert!(!low_memory(LowMemory::Off, gb(4)));
        assert!(low_memory(LowMemory::Auto, gb(8)));
        assert!(!low_memory(LowMemory::Auto, gb(16)));
        assert!(!low_memory(LowMemory::Auto, None));
    }
}
