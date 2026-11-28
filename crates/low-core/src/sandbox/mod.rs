//! The OS sandbox for shell commands (`bash` and `!`): Seatbelt on macOS, bubblewrap or
//! Landlock on Linux (docs/sandbox.md). Commands may write only to the project, the
//! session and temporary folders and `add_dirs`, and use the network only with
//! `[sandbox] network = true`. A probe battery checks the mechanism before it is relied on;
//! when a probe fails, commands are refused rather than run unsandboxed.
//!
//! LOW itself, MCP servers and hooks are not sandboxed.
//!
//! This is the seam: no mechanism is built in yet, so sessions run commands as v0.1 did
//! and auto mode needs `--dangerously-auto`.

use crate::config::{Config, Paths};
use crate::permissions::AutoBasis;
use low_types::{SandboxKind, SandboxState, SandboxStatus};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What sandboxed commands may do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Policy {
    /// Folders they may write in.
    pub roots: Vec<PathBuf>,
    /// Folders inside the roots they may not write in (`.low`, `.git/hooks`).
    pub read_only: Vec<PathBuf>,
    /// Folders they may not read (`~/.ssh`), where the mechanism can say so.
    pub deny_read: Vec<PathBuf>,
    pub network: bool,
}

/// A verified sandbox, ready to wrap commands.
#[derive(Debug)]
pub struct Sandbox {
    kind: SandboxKind,
    #[allow(dead_code)]
    policy: Policy,
}

impl Sandbox {
    /// The command that runs `program args` in `dir` inside the sandbox. Environment,
    /// pipes, process group and kill are the caller's, as for an unwrapped command.
    pub fn command(
        &self,
        program: &OsStr,
        args: &[&OsStr],
        dir: &Path,
    ) -> std::io::Result<tokio::process::Command> {
        let mut c = tokio::process::Command::new(program);
        c.args(args).current_dir(dir);
        Ok(c)
    }

    /// The line added to a failed command's result when its output looks like the
    /// sandbox refused something.
    pub fn hint(&self, _output: &str, _exit: Option<i32>) -> Option<&'static str> {
        None
    }

    pub fn kind(&self) -> SandboxKind {
        self.kind
    }
}

/// How a session runs shell commands.
#[derive(Clone, Debug, Default)]
pub enum Session {
    /// As v0.1: `[sandbox]` is off, or no mechanism exists here (the status says so).
    #[default]
    Off,
    Wrapped(Arc<Sandbox>),
    /// Commands are refused, with this message (the check failed, or is still running).
    Refuse(String),
}

/// How a session in `cwd` with its log in `session_dir` runs commands; `user_roots` are
/// config.toml's `add_dirs` and `--add-dir`.
pub fn for_session(
    _cfg: &Config,
    _paths: &Paths,
    _cwd: &Path,
    _session_dir: &Path,
    _user_roots: &[PathBuf],
) -> Session {
    Session::Off
}

/// The status as last checked, from the cache only: it runs nothing.
pub fn status(cfg: &Config, _paths: &Paths) -> SandboxStatus {
    let s = &cfg.sandbox;
    let mut status = SandboxStatus {
        kind: SandboxKind::None,
        state: SandboxState::Off,
        enabled: s.enabled,
        network: s.network,
        auto: false,
        ..Default::default()
    };
    if s.enabled {
        status.state = SandboxState::Unavailable;
        status.reason = Some("This build of LOW cannot sandbox commands yet.".into());
        status.remedy =
            Some("Commands run unsandboxed; auto mode needs --dangerously-auto.".into());
    }
    status
}

/// Check the sandbox again: run the probe battery and cache the result.
pub async fn check(cfg: &Config, paths: &Paths) -> SandboxStatus {
    status(cfg, paths)
}

/// What auto mode rests on: the sandbox when it is on and verified, else `--dangerously-auto`
/// (`flag`), else nothing.
pub fn auto_basis(_cfg: &Config, _paths: &Paths, flag: bool) -> AutoBasis {
    if flag {
        AutoBasis::Flag
    } else {
        AutoBasis::None
    }
}

/// When this process was started as a sandbox probe (`LOW_SANDBOX_PROBE`), run the probe
/// and give its exit code; `None` otherwise. Called first in `main`.
pub fn probe_child() -> Option<std::process::ExitCode> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seam_runs_commands_as_before() {
        let paths = Paths::from_env(|_| None, Some(PathBuf::from("/nowhere")));
        let mut cfg = Config::default();
        assert_eq!(status(&cfg, &paths).state, SandboxState::Off);
        cfg.sandbox.enabled = true;
        let s = status(&cfg, &paths);
        assert_eq!((s.state, s.auto), (SandboxState::Unavailable, false));
        assert!(matches!(
            for_session(&cfg, &paths, Path::new("/p"), Path::new("/s"), &[]),
            Session::Off
        ));
        assert_eq!(auto_basis(&cfg, &paths, false), AutoBasis::None);
        assert_eq!(auto_basis(&cfg, &paths, true), AutoBasis::Flag);
        assert!(probe_child().is_none());
    }
}
