//! The OS sandbox around a reader child (plan 9.2, docs/sandbox.md "The reader child").
//!
//! The process boundary is the main defence: the readers are memory-safe Rust, and a
//! reader that panics, loops or allocates is killed without taking the host along. The
//! sandbox is the second one, for a reader that a hostile file could make do more.
//!
//! - **macOS:** the child runs under `sandbox-exec` with a profile of its own, stricter
//!   than the one `bash` gets: no network, no Mach services, no other programs, writing
//!   only in the job's folder, and reading only the job's folder, the one file it reads,
//!   its own program and the system's libraries. As for `bash`, every path is a `-D`
//!   parameter, never profile text.
//! - **Linux and Windows:** no sandbox around the child yet; the process boundary stands
//!   alone.
//!
//! The sandbox is checked once a process, by running `/usr/bin/true` under the same
//! profile. When that fails (no `sandbox-exec`, or LOW is itself inside a sandbox, where
//! `sandbox-exec` cannot start) children run without it. `LOW_SANDBOX_MECHANISM=none`
//! turns it off, as it does for `bash`.

use std::path::{Path, PathBuf};

/// Whether reader children run inside the OS sandbox on this computer.
pub fn available() -> bool {
    imp::available()
}

/// The command that runs `exe args` inside the sandbox, allowed to read `src` and to read
/// and write `out`, with `out` as its working directory. `None`: no sandbox here.
pub(crate) fn command(
    exe: &Path,
    args: &[String],
    src: &Path,
    out: &Path,
) -> Option<tokio::process::Command> {
    if !available() {
        return None;
    }
    imp::command(exe, args, src, out)
}

/// Whether a child that ended without an answer was stopped by the wrapper itself,
/// before the reader ran (`sandbox-exec: …`, exit 64, 65 or 71). Its job is run again
/// without the sandbox, and later jobs skip it.
pub(crate) fn wrapper_failed(code: Option<i32>, stderr: &str) -> bool {
    matches!(code, Some(64 | 65 | 71)) && stderr.starts_with("sandbox-exec:")
}

/// Children run without the sandbox from now on, in this process.
pub(crate) fn give_up() {
    imp::give_up();
}

/// Canonical as far as the path exists (`/tmp` is `/private/tmp` on macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn turned_off() -> bool {
    std::env::var("LOW_SANDBOX_MECHANISM").is_ok_and(|m| m == "none")
}

#[cfg(target_os = "macos")]
mod imp {
    use std::path::Path;
    use std::process::Stdio;
    use std::sync::Mutex;

    pub(super) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

    /// The reader child's profile. `(deny default)` leaves out the network, every Mach
    /// service, `process-fork` and IPC; reading a file's metadata is allowed everywhere
    /// (the loader looks at paths), its bytes only where listed. Checked on macOS 27.2:
    /// `/` itself must be readable for the loader.
    pub(super) const PROFILE: &str = r#"(version 1)
(deny default)
(allow process-exec (literal (param "EXE")))
(allow sysctl-read)
(allow file-read-metadata)
(allow file-read*
  (literal "/")
  (literal (param "EXE"))
  (literal (param "SRC"))
  (subpath (param "OUT"))
  (subpath "/usr/lib")
  (subpath "/System")
  (literal "/dev/urandom")
  (literal "/dev/null"))
(allow file-write* (subpath (param "OUT")))
"#;

    /// `None` until checked; then whether the sandbox works here.
    static STATE: Mutex<Option<bool>> = Mutex::new(None);

    pub(super) fn available() -> bool {
        if super::turned_off() {
            return false;
        }
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        *state.get_or_insert_with(check)
    }

    pub(super) fn give_up() {
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(false);
    }

    /// `/usr/bin/true` under the profile, reading and writing only the temp folder.
    fn check() -> bool {
        if !Path::new(SANDBOX_EXEC).exists() {
            return false;
        }
        let tmp = super::canonical(&std::env::temp_dir());
        let exe = Path::new("/usr/bin/true");
        let args: Vec<std::ffi::OsString> = argv(exe, &[], exe, &tmp);
        std::process::Command::new(SANDBOX_EXEC)
            .args(args)
            .env_clear()
            .current_dir(&tmp)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    fn argv(exe: &Path, args: &[String], src: &Path, out: &Path) -> Vec<std::ffi::OsString> {
        let mut v: Vec<std::ffi::OsString> = vec!["-p".into(), PROFILE.into()];
        for (k, p) in [("EXE", exe), ("SRC", src), ("OUT", out)] {
            v.push("-D".into());
            let mut kv = std::ffi::OsString::from(format!("{k}="));
            kv.push(p.as_os_str());
            v.push(kv);
        }
        v.push("--".into());
        v.push(exe.as_os_str().to_os_string());
        v.extend(args.iter().map(Into::into));
        v
    }

    pub(super) fn command(
        exe: &Path,
        args: &[String],
        src: &Path,
        out: &Path,
    ) -> Option<tokio::process::Command> {
        let exe = super::canonical(exe);
        let src = super::canonical(src);
        let out = super::canonical(out);
        let mut c = tokio::process::Command::new(SANDBOX_EXEC);
        c.args(argv(&exe, args, &src, &out));
        Some(c)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn paths_are_parameters_and_the_command_comes_last() {
            assert!(!PROFILE.contains("/Users") && !PROFILE.contains("/private"));
            assert!(!PROFILE.contains("network") && !PROFILE.contains("mach-lookup"));
            let v = argv(
                Path::new("/a/low"),
                &["x".into()],
                Path::new("/s/src"),
                Path::new("/s/out"),
            );
            let n = v.len();
            assert_eq!(v[0], "-p");
            assert_eq!(
                &v[2..8],
                ["-D", "EXE=/a/low", "-D", "SRC=/s/src", "-D", "OUT=/s/out"]
            );
            assert_eq!(&v[n - 3..], ["--", "/a/low", "x"]);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use std::path::Path;

    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn give_up() {}

    pub(super) fn command(
        _exe: &Path,
        _args: &[String],
        _src: &Path,
        _out: &Path,
    ) -> Option<tokio::process::Command> {
        None
    }
}
