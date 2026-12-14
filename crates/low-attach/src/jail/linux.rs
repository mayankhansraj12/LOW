//! Linux: two layers, each enough for the four checks on its own.
//!
//! 1. **bubblewrap**, when it works here: new namespaces for everything (so no network),
//!    the parent's death ends the child, and a root that holds only the loader's folders,
//!    LOW's own program and the job's two paths, then is made read-only:
//!
//!    ```text
//!    bwrap --ro-bind /usr /usr  (--symlink usr/lib /lib | --ro-bind /lib /lib) …
//!          --ro-bind /etc/ld.so.cache …  --proc /proc --dev /dev
//!          --ro-bind <exe> <exe> --ro-bind <src> <src> --bind <out> <out>
//!          --remount-ro / --unshare-all --die-with-parent --new-session
//!          --chdir <out> -- <exe> <args>
//!    ```
//!
//!    No home, no `/tmp`, no `/etc` but the loader's cache.
//! 2. **The child's own lock**, always: once it has read its job, before it opens the
//!    file, the child applies `low_jail::landlock::reader::lock`, a Landlock ruleset that
//!    lets it read `src` and work in `out` and nothing else (no execute anywhere), and a
//!    seccomp filter that refuses sockets, `execve` and `ptrace`. It is told which parts
//!    to apply by `LOW_ATTACH_JAIL`; one it cannot apply stops it with `low-jail: …`, and
//!    the job runs again without the sandbox.
//!
//! Without bubblewrap (not installed, or user namespaces refused, as on Ubuntu 24.04
//! without its AppArmor profile) the lock stands alone. Without Landlock either, there is
//! no sandbox. `LOW_SANDBOX_MECHANISM=landlock` skips bubblewrap.

use super::Jailed;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// What holds the readers here.
#[derive(Clone, Debug)]
pub(super) struct Plan {
    /// bubblewrap, when it works.
    bwrap: Option<PathBuf>,
    /// The Landlock ABI; 0: none.
    abi: u32,
    /// The seccomp filter knows this architecture.
    seccomp: bool,
}

impl Plan {
    /// `LOW_ATTACH_JAIL`'s value: the parts the child puts on itself.
    fn parts(&self) -> String {
        let mut v = Vec::new();
        if self.abi > 0 {
            v.push("landlock");
        }
        if self.seccomp {
            v.push("seccomp");
        }
        v.join(",")
    }
}

/// The loader's folders and files, bound read-only (or as the symbolic links they are).
const LOADER: &[&str] = &[
    "/usr",
    "/lib",
    "/lib64",
    "/lib32",
    "/libx32",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
];

pub(super) fn check() -> Result<Plan, String> {
    let only = std::env::var("LOW_SANDBOX_MECHANISM").ok();
    let abi = low_jail::landlock::abi();
    let seccomp = low_jail::seccomp::Arch::current().is_some();
    let mut why = Vec::new();
    if only.as_deref() != Some("landlock") {
        match low_jail::bwrap::find() {
            Some(bwrap) => match trial(&bwrap) {
                Ok(()) => {
                    return Ok(Plan {
                        bwrap: Some(bwrap),
                        abi,
                        seccomp,
                    });
                }
                Err(e) => why.push(format!("bubblewrap cannot start here ({e})")),
            },
            None => why.push("bubblewrap is not installed".to_string()),
        }
    }
    if abi > 0 {
        return Ok(Plan {
            bwrap: None,
            abi,
            seccomp,
        });
    }
    why.push("this kernel has no Landlock".into());
    Err(why.join("; "))
}

/// `true` inside the readers' bubblewrap, with the temporary folder as its job's folder.
fn trial(bwrap: &Path) -> Result<(), String> {
    let Some(exe) = ["/usr/bin/true", "/bin/true"]
        .into_iter()
        .map(Path::new)
        .find(|p| p.is_file())
    else {
        return Err("no /usr/bin/true to try it with".into());
    };
    let tmp = low_jail::canonical(&std::env::temp_dir());
    let out = std::process::Command::new(bwrap)
        .args(bwrap_args(exe, &[], exe, &tmp))
        .env_clear()
        .current_dir(&tmp)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    Err(err
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| format!("{}", out.status)))
}

pub(super) fn describe(plan: &Plan) -> String {
    let mut v = Vec::new();
    if plan.bwrap.is_some() {
        v.push("bubblewrap".to_string());
    }
    if plan.abi > 0 {
        v.push(format!("landlock ABI {}", plan.abi));
    }
    if plan.seccomp {
        v.push("seccomp".into());
    }
    v.join(" + ")
}

/// bubblewrap's arguments for `exe args`, reading `src` and working in `out`. Each path is
/// bound from its canonical form to the path the child is given.
fn bwrap_args(exe: &Path, args: &[String], src: &Path, out: &Path) -> Vec<OsString> {
    let mut v: Vec<OsString> = Vec::new();
    let mut push = |a: &[&std::ffi::OsStr]| v.extend(a.iter().map(|s| s.to_os_string()));
    for d in LOADER.iter().map(Path::new) {
        if let Ok(target) = std::fs::read_link(d) {
            push(&["--symlink".as_ref(), target.as_os_str(), d.as_os_str()]);
        } else if d.exists() {
            push(&["--ro-bind".as_ref(), d.as_os_str(), d.as_os_str()]);
        }
    }
    push(&["--proc".as_ref(), "/proc".as_ref()]);
    push(&["--dev".as_ref(), "/dev".as_ref()]);
    for (flag, p) in [("--ro-bind", exe), ("--ro-bind", src), ("--bind", out)] {
        let from = low_jail::canonical(p);
        push(&[flag.as_ref(), from.as_os_str(), p.as_os_str()]);
    }
    for a in [
        "--remount-ro",
        "/",
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--chdir",
    ] {
        push(&[a.as_ref()]);
    }
    push(&[out.as_os_str(), "--".as_ref(), exe.as_os_str()]);
    v.extend(args.iter().map(OsString::from));
    v
}

pub(super) fn command(
    plan: &Plan,
    exe: &Path,
    args: &[String],
    src: &Path,
    out: &Path,
) -> Option<Jailed> {
    let cmd = match &plan.bwrap {
        // bubblewrap binds each path where the child is told it is.
        Some(_) if ![exe, src, out].iter().all(|p| p.is_absolute()) => return None,
        Some(bwrap) => {
            let mut c = tokio::process::Command::new(bwrap);
            c.args(bwrap_args(exe, args, src, out));
            c
        }
        None => {
            let mut c = tokio::process::Command::new(exe);
            c.args(args);
            c
        }
    };
    let parts = plan.parts();
    let env = if parts.is_empty() {
        Vec::new()
    } else {
        vec![(super::LOCK_ENV, parts)]
    };
    Some(Jailed { cmd, env })
}

/// `bwrap: …`, exit 1: it could not make the namespaces or the binds.
pub(super) fn wrapper_failed(code: Option<i32>, stderr: &str) -> bool {
    code == Some(1) && stderr.starts_with("bwrap:")
}

/// The child's own lock: `parts` is [`Plan::parts`].
pub(super) fn enter(parts: &str, src: &Path, out: &Path) -> Result<(), String> {
    let has = |p: &str| parts.split(',').any(|x| x.trim() == p);
    low_jail::landlock::reader::lock(src, out, has("landlock"), has("seccomp"))
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[OsString]) -> Vec<String> {
        v.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn bubblewrap_binds_only_the_loader_the_program_and_the_job() {
        let v = strs(&bwrap_args(
            Path::new("/opt/low/low"),
            &["x".into()],
            Path::new("/no/such/job/src"),
            Path::new("/no/such/job/out"),
        ));
        let n = v.len();
        assert_eq!(&v[n - 4..], ["/no/such/job/out", "--", "/opt/low/low", "x"]);
        assert!(v.iter().any(|a| a == "--unshare-all"));
        assert!(!v.iter().any(|a| a == "--share-net"));
        let pairs: Vec<(&str, &str)> = v
            .windows(3)
            .filter(|w| w[0] == "--bind")
            .map(|w| (w[1].as_str(), w[2].as_str()))
            .collect();
        assert_eq!(pairs, [("/no/such/job/out", "/no/such/job/out")]);
        let ro: Vec<&str> = v
            .windows(3)
            .filter(|w| w[0] == "--ro-bind")
            .map(|w| w[2].as_str())
            .collect();
        assert!(ro.contains(&"/opt/low/low") && ro.contains(&"/no/such/job/src"));
        for p in &ro {
            assert!(
                LOADER.contains(p) || ["/opt/low/low", "/no/such/job/src"].contains(p),
                "{p} is bound"
            );
        }
        // The root is made read-only after the binds, before the program.
        let at = |a: &str| v.iter().position(|x| x == a).unwrap();
        assert!(at("--remount-ro") > at("--bind") && at("--remount-ro") < at("--"));
    }

    #[test]
    fn the_child_is_told_its_parts() {
        let plan = Plan {
            bwrap: None,
            abi: 5,
            seccomp: true,
        };
        assert_eq!(plan.parts(), "landlock,seccomp");
        assert_eq!(describe(&plan), "landlock ABI 5 + seccomp");
        let plan = Plan {
            bwrap: Some("/usr/bin/bwrap".into()),
            abi: 0,
            seccomp: true,
        };
        assert_eq!(plan.parts(), "seccomp");
        assert_eq!(describe(&plan), "bubblewrap + seccomp");
        assert!(wrapper_failed(
            Some(1),
            "bwrap: Creating new namespace failed: Permission denied"
        ));
        assert!(!wrapper_failed(Some(1), "error: something else"));
    }
}
