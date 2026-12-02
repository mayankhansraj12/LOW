//! Linux, first choice: bubblewrap.
//!
//! ```text
//! bwrap --ro-bind / / --dev /dev --proc /proc --tmpfs /dev/shm
//!       --tmpfs <each sensitive folder that exists>  --ro-bind /dev/null <each such file>
//!       --bind <root> <root> …              (project, session, /tmp, $TMPDIR, add_dirs)
//!       --ro-bind <ro path> <ro path> …     (.low, .git/hooks, .git/config, …; those that exist)
//!       --unshare-all [--share-net] --die-with-parent --new-session
//!       [--unshare-user --disable-userns]
//!       --chdir <dir> -- <shell> -c <command>
//! ```
//!
//! Whether user namespaces work is the probe battery's first probe, run with these very
//! arguments; the sysctls below only shape the remedy.

use super::{Mech, Policy};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Bumped when the arguments change, so cached checks are made again.
pub(crate) const TEMPLATE: &str = "bwrap-1: ro-bind / · dev · proc · tmpfs shm · tmpfs secrets · \
     bind roots · ro-bind protected · unshare-all · die-with-parent · new-session · disable-userns";

/// The folders searched first, before `PATH`.
const SYSTEM: &[&str] = &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap"];

/// `bwrap` on this system: a system folder first, then `PATH`'s absolute entries outside
/// the temporary folders (a session also refuses one inside its own writable roots).
pub(crate) fn find() -> Option<PathBuf> {
    if let Some(p) = SYSTEM.iter().map(Path::new).find(|p| p.is_file()) {
        return Some(p.to_path_buf());
    }
    let temp = super::temp_roots();
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .map(|d| super::canonical(&d))
        .filter(|d| !temp.iter().any(|t| d.starts_with(t)))
        .map(|d| d.join("bwrap"))
        .find(|p| p.is_file())
}

/// The mechanism with what this bwrap can do: its version and `--disable-userns`.
pub(crate) fn describe(path: &Path) -> Mech {
    let out = |arg: &str| {
        super::probe::count_spawn();
        std::process::Command::new(path)
            .arg(arg)
            .stdin(std::process::Stdio::null())
            .output()
            .map(|o| {
                let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
                s.push_str(&String::from_utf8_lossy(&o.stderr));
                s
            })
            .unwrap_or_default()
    };
    let version = out("--version")
        .split_whitespace()
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_string);
    Mech::Bwrap {
        path: path.to_path_buf(),
        version,
        disable_userns: out("--help").contains("--disable-userns"),
    }
}

/// The arguments before `--chdir <dir> -- <program>`. `is_dir` says whether a path exists
/// and is a folder (`None`: it does not exist), so tests need no real files.
pub(crate) fn args(
    policy: &Policy,
    disable_userns: bool,
    is_dir: &dyn Fn(&Path) -> Option<bool>,
) -> Vec<OsString> {
    let mut v: Vec<OsString> = Vec::new();
    let mut push = |a: &str, b: &Path, c: Option<&Path>| {
        v.push(a.into());
        v.push(b.as_os_str().to_os_string());
        if let Some(c) = c {
            v.push(c.as_os_str().to_os_string());
        }
    };
    push("--ro-bind", Path::new("/"), Some(Path::new("/")));
    push("--dev", Path::new("/dev"), None);
    push("--proc", Path::new("/proc"), None);
    push("--tmpfs", Path::new("/dev/shm"), None);
    for p in &policy.deny_read {
        // A file is hidden behind /dev/null, a folder behind an empty tmpfs.
        match is_dir(p) {
            Some(true) => push("--tmpfs", p, None),
            Some(false) => push("--ro-bind", Path::new("/dev/null"), Some(p)),
            None => {}
        }
    }
    for r in &policy.roots {
        if is_dir(r).is_some() {
            push("--bind", r, Some(r));
        }
    }
    for p in &policy.read_only {
        if is_dir(p).is_some() {
            push("--ro-bind", p, Some(p));
        }
    }
    v.push("--unshare-all".into());
    if policy.network {
        v.push("--share-net".into());
    }
    v.push("--die-with-parent".into());
    v.push("--new-session".into());
    if disable_userns {
        v.push("--unshare-user".into());
        v.push("--disable-userns".into());
    }
    // The test hole a policy cannot hold (`super::with_hole` makes the others).
    if super::loosened() == Some("write_outside_refused") {
        v.splice(0..3, ["--bind".into(), "/".into(), "/".into()]);
    }
    v
}

/// What to do when bubblewrap cannot make its namespaces: on Ubuntu 24.04 and later, load
/// the AppArmor profile; elsewhere, allow unprivileged user namespaces.
pub(crate) fn remedy() -> Option<String> {
    let read = |p: &str| {
        std::fs::read_to_string(p)
            .ok()
            .map(|s| s.trim().to_string())
    };
    let mut steps = Vec::new();
    if read("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").as_deref() == Some("1") {
        steps.push(
            "Ubuntu limits user namespaces: sudo apt install apparmor-profiles, then sudo cp \
             /usr/share/apparmor/extra-profiles/bwrap-userns-restrict /etc/apparmor.d/ and sudo \
             apparmor_parser -r /etc/apparmor.d/bwrap-userns-restrict."
                .to_string(),
        );
    }
    if read("/proc/sys/user/max_user_namespaces").as_deref() == Some("0") {
        steps.push("User namespaces are off: set user.max_user_namespaces above 0.".into());
    }
    if read("/proc/sys/kernel/unprivileged_userns_clone").as_deref() == Some("0") {
        steps.push(
            "Unprivileged user namespaces are off: set kernel.unprivileged_userns_clone = 1."
                .into(),
        );
    }
    steps.push(
        "Until then commands are not run; turn the sandbox off in Settings › Permissions to run \
         them unsandboxed."
            .into(),
    );
    Some(steps.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[OsString]) -> Vec<String> {
        v.iter().map(|s| s.to_string_lossy().into_owned()).collect()
    }

    fn policy(network: bool) -> Policy {
        Policy {
            roots: vec![
                "/home/me/p".into(),
                "/home/me/.local/state/low/sessions/x/s".into(),
                "/tmp".into(),
                "/gone".into(),
            ],
            read_only: vec![
                "/home/me/p/.low".into(),
                "/home/me/p/.git/hooks".into(),
                "/home/me/p/.git/config".into(),
            ],
            deny_read: vec![
                "/home/me/.ssh".into(),
                "/home/me/.netrc".into(),
                "/home/me/.aws".into(),
            ],
            network,
        }
    }

    fn exists(p: &Path) -> Option<bool> {
        match p.to_str()? {
            "/gone" | "/home/me/.aws" | "/home/me/p/.git/config" => None,
            "/home/me/.netrc" => Some(false),
            _ => Some(true),
        }
    }

    #[test]
    fn the_whole_system_is_read_only_with_the_roots_bound_and_secrets_hidden() {
        let v = strs(&args(&policy(false), true, &exists));
        let s = v.join(" ");
        assert!(
            s.starts_with("--ro-bind / / --dev /dev --proc /proc --tmpfs /dev/shm"),
            "{s}"
        );
        assert!(s.contains("--tmpfs /home/me/.ssh"));
        assert!(s.contains("--ro-bind /dev/null /home/me/.netrc"));
        assert!(!s.contains(".aws"), "a missing secret is skipped");
        assert!(s.contains("--bind /home/me/p /home/me/p"));
        assert!(s.contains("--bind /tmp /tmp"));
        assert!(!s.contains("/gone"), "a missing root is skipped");
        assert!(s.contains("--ro-bind /home/me/p/.git/hooks /home/me/p/.git/hooks"));
        assert!(
            !s.contains(".git/config"),
            "a missing protected path is skipped"
        );
        // The protected binds come after the roots they sit in.
        assert!(
            s.find("--bind /home/me/p ").unwrap() < s.find("--ro-bind /home/me/p/.low").unwrap()
        );
        assert!(
            s.ends_with(
                "--unshare-all --die-with-parent --new-session --unshare-user --disable-userns"
            ),
            "{s}"
        );
        assert!(!s.contains("--share-net"));
    }

    #[test]
    fn the_network_is_shared_only_when_on() {
        let s = strs(&args(&policy(true), false, &exists)).join(" ");
        assert!(
            s.ends_with("--unshare-all --share-net --die-with-parent --new-session"),
            "{s}"
        );
    }
}
