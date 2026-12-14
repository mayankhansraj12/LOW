//! macOS: the child runs under `sandbox-exec` with a profile of its own, stricter than the
//! one `bash` gets: no network, no Mach services, no other programs, writing only in the
//! job's folder, and reading only the job's folder, the one file it reads, its own program
//! and the system's libraries. As for `bash`, every path is a `-D` parameter, never
//! profile text.
//!
//! Checked once a process by running `/usr/bin/true` under the same profile. When that
//! fails (no `sandbox-exec`, or LOW is itself inside a sandbox, where `sandbox-exec` cannot
//! start) children run without it.

use super::Jailed;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// Canonical as far as the path exists (`/tmp` is `/private/tmp` on macOS).
fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

pub(super) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";

/// The reader child's profile. `(deny default)` leaves out the network, every Mach
/// service, `process-fork` and IPC; reading a file's metadata is allowed everywhere (the
/// loader looks at paths), its bytes only where listed. Checked on macOS 27.2: `/` itself
/// must be readable for the loader.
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

/// Seatbelt works here; nothing more to keep.
#[derive(Clone, Debug)]
pub(super) struct Plan;

/// `/usr/bin/true` under the profile, reading and writing only the temp folder.
pub(super) fn check() -> Result<Plan, String> {
    if !Path::new(SANDBOX_EXEC).exists() {
        return Err(format!("there is no {SANDBOX_EXEC}"));
    }
    let tmp = canonical(&std::env::temp_dir());
    let exe = Path::new("/usr/bin/true");
    let args: Vec<std::ffi::OsString> = argv(exe, &[], exe, &tmp);
    let out = std::process::Command::new(SANDBOX_EXEC)
        .args(args)
        .env_clear()
        .current_dir(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    match out {
        Ok(o) if o.status.success() => Ok(Plan),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr);
            let first = err.lines().next().unwrap_or("").trim();
            Err(if first.is_empty() {
                "sandbox-exec cannot start here (is LOW itself in a sandbox?)".into()
            } else {
                format!("sandbox-exec cannot start here ({first})")
            })
        }
        Err(e) => Err(format!("sandbox-exec cannot start here ({e})")),
    }
}

pub(super) fn describe(_: &Plan) -> String {
    "seatbelt".into()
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
    _: &Plan,
    exe: &Path,
    args: &[String],
    src: &Path,
    out: &Path,
) -> Option<Jailed> {
    let exe = canonical(exe);
    let src = canonical(src);
    let out = canonical(out);
    let mut cmd = tokio::process::Command::new(SANDBOX_EXEC);
    cmd.args(argv(&exe, args, &src, &out));
    Some(Jailed {
        cmd,
        env: Vec::new(),
    })
}

/// `sandbox-exec: …`, exit 64, 65 or 71.
pub(super) fn wrapper_failed(code: Option<i32>, stderr: &str) -> bool {
    matches!(code, Some(64 | 65 | 71)) && stderr.starts_with("sandbox-exec:")
}

/// Seatbelt holds the child from outside; it puts nothing on itself.
pub(super) fn enter(_: &str, _: &Path, _: &Path) -> Result<(), String> {
    Ok(())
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
