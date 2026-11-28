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
    let mut host = HostConfig::new(paths);
    host.auto_allowed = auto_allowed;
    host.low_memory = low_memory(app.low_memory, total_ram_mib());
    rt.block_on(low_bridge::serve_stdio(BridgeConfig { host, mock }))?;
    Ok(ExitCode::SUCCESS)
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

/// An app opened from the Finder gets a minimal PATH, which the host's tools and the local
/// servers it starts would inherit. When stdin is not a terminal (the app started this
/// host), take the PATH of the user's login shell instead, keeping what was there too.
///
/// Call it before any thread starts: it sets an environment variable.
#[cfg(unix)]
pub fn adopt_login_path() {
    use std::io::IsTerminal;
    if std::io::stdin().is_terminal() {
        return;
    }
    let shell = std::env::var_os("SHELL")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| "/bin/sh".into());
    let current = std::env::var("PATH").unwrap_or_default();
    let path = match login::path(&shell, None, login::TIMEOUT) {
        Some(found) => login::merge(&[&found, &current]),
        None => {
            tracing::warn!(
                "could not read the PATH of {}; adding the usual places",
                shell.display()
            );
            let home = std::env::var("HOME").unwrap_or_default();
            let usual = login::usual_dirs(&home);
            login::merge(&[&current, &usual])
        }
    };
    // SAFETY: called from `main` before the runtime or any other thread exists.
    unsafe { std::env::set_var("PATH", path) };
}

#[cfg(not(unix))]
pub fn adopt_login_path() {}

#[cfg(unix)]
mod login {
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    /// How long a login shell may take to report its PATH.
    pub const TIMEOUT: Duration = Duration::from_secs(3);
    const MARK: &str = "__LOW_PATH__";

    /// The PATH a login shell sets, or `None` when it fails or takes too long. `home`
    /// overrides `HOME` for the shell (tests).
    pub fn path(shell: &Path, home: Option<&Path>, timeout: Duration) -> Option<String> {
        let mut cmd = Command::new(shell);
        cmd.args(["-l", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(h) = home {
            cmd.env("HOME", h);
        }
        let mut child = cmd.spawn().ok()?;
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break,
                Ok(None) if start.elapsed() < timeout => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
        let mut out = String::new();
        child.stdout.take()?.read_to_string(&mut out).ok()?;
        marked(&out)
    }

    /// The text between the markers (startup files may print around it).
    pub fn marked(out: &str) -> Option<String> {
        let (_, rest) = out.split_once(MARK)?;
        let (path, _) = rest.split_once(MARK)?;
        (!path.trim().is_empty()).then(|| path.trim().to_string())
    }

    /// Join PATH lists, first occurrence first, without repeats or empty entries.
    pub fn merge(lists: &[&str]) -> String {
        let mut seen: Vec<&str> = Vec::new();
        for list in lists {
            for dir in list.split(':') {
                if !dir.is_empty() && !seen.contains(&dir) {
                    seen.push(dir);
                }
            }
        }
        seen.join(":")
    }

    /// Where tools usually are when the login shell cannot say (those that exist).
    pub fn usual_dirs(home: &str) -> String {
        let mut dirs = vec![
            "/opt/homebrew/bin".to_string(),
            "/opt/homebrew/sbin".to_string(),
            "/usr/local/bin".to_string(),
        ];
        if !home.is_empty() {
            dirs.push(format!("{home}/.local/bin"));
            dirs.push(format!("{home}/.cargo/bin"));
        }
        dirs.retain(|d| Path::new(d).is_dir());
        dirs.join(":")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_path_is_read_between_the_markers_and_merged() {
            assert_eq!(
                marked("motd\n__LOW_PATH__/a:/b__LOW_PATH__").as_deref(),
                Some("/a:/b")
            );
            assert_eq!(marked("no markers"), None);
            assert_eq!(marked("__LOW_PATH____LOW_PATH__"), None);
            assert_eq!(merge(&["/a:/b", "/b:/c::/a"]), "/a:/b:/c");
        }

        #[test]
        fn a_login_shell_reports_its_path() {
            // HOME is an empty folder, so no startup file of the user runs.
            let home = std::env::temp_dir().join(format!("low-login-{}", std::process::id()));
            std::fs::create_dir_all(&home).unwrap();
            let found = path(Path::new("/bin/sh"), Some(&home), TIMEOUT).expect("a PATH");
            assert!(
                found.split(':').any(|d| d == "/bin" || d == "/usr/bin"),
                "{found}"
            );
            assert_eq!(
                path(Path::new("/nonexistent/sh"), Some(&home), TIMEOUT),
                None
            );
            let _ = std::fs::remove_dir_all(&home);
        }
    }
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
