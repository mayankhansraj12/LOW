//! One writer per session log. `<id>.lock` beside the log names the process that has the
//! session open, so the app and a terminal `low` never append to the same file. A lock
//! left behind by a process that no longer exists does not count.
//!
//! The lock names its holder by pid and by program: what [`set_program`] said this process
//! is (`app`, `terminal`), else what the engine opening the session is (`interactive`,
//! `headless`).

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static PROGRAM: OnceLock<&'static str> = OnceLock::new();

/// Say which program this process is (`app` for the hosts of the apps, `terminal` for
/// `low` in a terminal), so the locks it takes name it, and another process can say where
/// a session is open. The first call wins.
pub fn set_program(name: &'static str) {
    let _ = PROGRAM.set(name);
}

/// What [`set_program`] said this process is.
pub fn program() -> Option<&'static str> {
    PROGRAM.get().copied()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockInfo {
    pub pid: u32,
    /// What kind of program holds it, e.g. `app` or `terminal`.
    pub owner: String,
}

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("this session is already open in another LOW window (process {pid}, {owner})")]
    Held { pid: u32, owner: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub fn lock_path(log: &Path) -> PathBuf {
    log.with_extension("lock")
}

fn read(path: &Path) -> Option<LockInfo> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// Another live process holding the session at `log`, if any.
pub fn holder(log: &Path) -> Option<LockInfo> {
    read(&lock_path(log))
        .filter(|i| i.pid != std::process::id() && low_local::server::pid_alive(i.pid))
}

/// Whether any live process has the session at `log` open, this one included.
pub fn open_anywhere(log: &Path) -> bool {
    read(&lock_path(log))
        .is_some_and(|i| i.pid == std::process::id() || low_local::server::pid_alive(i.pid))
}

/// Held while a session is open; removing the file on drop.
#[derive(Debug)]
pub struct SessionLock {
    path: PathBuf,
}

impl SessionLock {
    /// Lock the session at `log` for this process. `owner` names it when [`set_program`]
    /// was not called.
    pub fn acquire(log: &Path, owner: &str) -> Result<Self, LockError> {
        let owner = program().unwrap_or(owner);
        let path = lock_path(log);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let info = LockInfo {
            pid: std::process::id(),
            owner: owner.to_string(),
        };
        let body = serde_json::to_string(&info).map_err(std::io::Error::other)?;
        for _ in 0..2 {
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    f.write_all(body.as_bytes())?;
                    return Ok(Self { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if let Some(h) = holder(log) {
                        return Err(LockError::Held {
                            pid: h.pid,
                            owner: h.owner,
                        });
                    }
                    // Stale, or ours: take it over.
                    std::fs::remove_file(&path)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Err(LockError::Io(std::io::Error::other(
            "could not create the session lock",
        )))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SessionLock {
    fn drop(&mut self) {
        // Remove it only if it is still ours.
        if read(&self.path).is_some_and(|i| i.pid == std::process::id()) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("low-lock-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("s1.jsonl")
    }

    #[test]
    fn acquire_release_and_stale_takeover() {
        let l = log("basic");
        let lock = SessionLock::acquire(&l, "app").unwrap();
        assert!(lock.path().exists());
        // Our own lock does not block us (the host prevents double opens itself).
        assert!(holder(&l).is_none());
        drop(lock);
        assert!(!lock_path(&l).exists());

        // A lock from a process that is gone is taken over.
        std::fs::write(lock_path(&l), r#"{"pid":999999,"owner":"terminal"}"#).unwrap();
        let lock = SessionLock::acquire(&l, "app").unwrap();
        assert_eq!(read(lock.path()).unwrap().owner, "app");
    }

    #[cfg(unix)]
    #[test]
    fn a_live_holder_blocks() {
        let l = log("held");
        // pid 1 always exists.
        std::fs::write(lock_path(&l), r#"{"pid":1,"owner":"terminal"}"#).unwrap();
        assert_eq!(holder(&l).unwrap().pid, 1);
        let err = SessionLock::acquire(&l, "app").unwrap_err();
        assert!(matches!(err, LockError::Held { pid: 1, .. }), "{err}");
        assert!(err.to_string().contains("already open"));
        // The other process's lock is left alone.
        assert!(lock_path(&l).exists());
    }
}
