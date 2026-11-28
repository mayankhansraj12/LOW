//! The login shell's PATH, for a process opened from the desktop.
//!
//! An app opened from the Finder (or a desktop launcher) gets a minimal PATH such as
//! `/usr/bin:/bin:/usr/sbin:/sbin`, which every command it starts inherits: MCP stdio
//! servers (`npx`, `uvx`), hooks, the bash tool and local model servers would not be found.
//! [`adopt`] takes the PATH of the user's login shell instead, keeping what was there too.

/// Adopt the login shell's PATH, at most once per process. It does nothing when stdin is a
/// terminal (started from a shell) or when PATH already has more than the system folders.
/// The login shell gets [`TIMEOUT`]; past it, the usual tool folders are added instead.
///
/// Call it from `main` before any other thread starts: it sets an environment variable.
pub fn adopt() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(adopt_now);
}

/// How long a login shell may take to report its PATH.
pub const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// The folders of the minimal PATH a desktop launch gets. A PATH with anything else came
/// from a shell (or was set on purpose) and is left alone.
const SYSTEM_DIRS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

/// Whether `path` is no more than the system folders (or empty): the PATH of an app
/// opened from the desktop.
pub fn is_minimal(path: &str) -> bool {
    path.split(':')
        .filter(|d| !d.is_empty())
        .all(|d| SYSTEM_DIRS.contains(&d.trim_end_matches('/')))
}

#[cfg(unix)]
fn adopt_now() {
    use std::io::IsTerminal;
    let current = std::env::var("PATH").unwrap_or_default();
    if std::io::stdin().is_terminal() || !is_minimal(&current) {
        return;
    }
    let shell = std::env::var_os("SHELL")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| "/bin/sh".into());
    let path = match unix::path(&shell, None, TIMEOUT) {
        Some(found) => merge(&[&found, &current]),
        None => {
            tracing::warn!(
                "could not read the PATH of {}; adding the usual places",
                shell.display()
            );
            let home = std::env::var("HOME").unwrap_or_default();
            merge(&[&current, &unix::usual_dirs(&home)])
        }
    };
    // SAFETY: `adopt` is called from `main` before the runtime or any other thread exists.
    unsafe { std::env::set_var("PATH", path) };
}

#[cfg(not(unix))]
fn adopt_now() {}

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

#[cfg_attr(not(unix), allow(dead_code))]
const MARK: &str = "__LOW_PATH__";

/// The text between the markers (startup files may print around it).
#[cfg_attr(not(unix), allow(dead_code))]
fn marked(out: &str) -> Option<String> {
    let (_, rest) = out.split_once(MARK)?;
    let (path, _) = rest.split_once(MARK)?;
    (!path.trim().is_empty()).then(|| path.trim().to_string())
}

#[cfg(unix)]
mod unix {
    use super::{MARK, marked};
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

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
        use super::super::TIMEOUT;
        use super::*;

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
    fn only_a_desktop_path_is_replaced() {
        assert!(is_minimal("/usr/bin:/bin:/usr/sbin:/sbin"));
        assert!(is_minimal("/usr/bin:/bin/"));
        assert!(is_minimal(""));
        assert!(!is_minimal("/opt/homebrew/bin:/usr/bin:/bin"));
        assert!(!is_minimal("/usr/local/bin:/usr/bin"));
        // A PATH set on purpose (tests that want nothing found) stays as it is.
        assert!(!is_minimal("/tmp/low-test/nothing"));
    }
}
