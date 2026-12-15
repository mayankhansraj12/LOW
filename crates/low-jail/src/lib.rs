//! The OS mechanisms that hold a process LOW starts, shared by `low-core`'s sandbox for
//! shell commands and `low-attach`'s jail for the attached-file readers:
//!
//! - Linux: [`bwrap`] (bubblewrap's arguments), [`landlock`] (a ruleset applied before
//!   `exec`) and [`seccomp`] (the socket filter of the Landlock path).
//! - Windows: [`windows`], a Job object per process tree for commands, and an AppContainer
//!   for the attached-file readers. There is no restricted-token sandbox for commands: it
//!   was dropped after the check on real Windows (plan-windows-shell 2.2).
//!
//! What a process may do is the caller's [`Policy`]; this crate only says it to the OS. It
//! starts nothing on its own and links nothing new: `libc` on unix and `windows-sys` on
//! Windows, both already in LOW.

pub mod bwrap;
pub mod landlock;
pub mod seccomp;
#[cfg(windows)]
pub mod windows;

use low_types::NetMode;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What sandboxed commands may do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// Folders they may write in.
    pub roots: Vec<PathBuf>,
    /// Folders inside the roots they may not write in (`.low`, `.git/hooks`).
    pub read_only: Vec<PathBuf>,
    /// Folders they may not read (`~/.ssh`), where the mechanism can say so.
    pub deny_read: Vec<PathBuf>,
    /// They reach the network directly: true exactly when `net` is [`NetMode::On`].
    pub network: bool,
    /// `[sandbox] network` as a mode. With [`NetMode::Allowlist`] `network` is false and
    /// the mechanism holds commands to LOW's proxy (lane K2); until then it is off.
    pub net: NetMode,
}

impl Policy {
    /// Drop repeated paths, keeping the first.
    pub fn tidy(&mut self) {
        for list in [&mut self.roots, &mut self.read_only, &mut self.deny_read] {
            let mut seen = std::collections::HashSet::new();
            list.retain(|p| seen.insert(p.clone()));
        }
    }

    /// The temporary folder commands get as `TMPDIR`.
    pub fn temp_dir(&self) -> Option<PathBuf> {
        temp_roots().into_iter().next()
    }
}

/// The canonical temporary folders: `$TMPDIR` (or the system's), and `/tmp`.
pub fn temp_roots() -> Vec<PathBuf> {
    let mut v = vec![canonical(&std::env::temp_dir())];
    #[cfg(unix)]
    v.push(canonical(Path::new("/tmp")));
    v.dedup();
    v
}

/// Canonicalise as far as the path exists (resolves symlinks), keeping the rest lexically.
pub fn canonical(p: &Path) -> PathBuf {
    let mut existing = p.to_path_buf();
    let mut tail = Vec::new();
    while !existing.exists() {
        match (
            existing.file_name().map(|n| n.to_os_string()),
            existing.parent(),
        ) {
            (Some(name), Some(parent)) => {
                tail.push(name);
                existing = parent.to_path_buf();
            }
            _ => return p.to_path_buf(),
        }
    }
    let mut out = low_types::fs::canonicalize(&existing).unwrap_or(existing);
    for t in tail.into_iter().rev() {
        out.push(t);
    }
    out
}

static LOOSEN: Mutex<Option<&'static str>> = Mutex::new(None);

/// Tests only: leave a hole in every mechanism so the probe named here must fail
/// (`write_outside_refused`, `network_refused`, `read_denied`, `protected_refused`).
#[doc(hidden)]
pub fn loosen_for_tests(probe: Option<&'static str>) {
    *LOOSEN.lock().unwrap() = probe;
}

/// The probe a test loosened the mechanisms for, if any.
pub fn loosened() -> Option<&'static str> {
    *LOOSEN.lock().unwrap()
}
