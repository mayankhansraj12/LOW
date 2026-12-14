//! Command checkpoints (plan-windows-shell 2.4): LOW's own scan of the project before and
//! after each foreground `bash` command that may write, so a rewind and Review cover what
//! commands change, not only edits. The changes feed the session's list of
//! [`FileChange`]s like an edit's. Stub: lane F5 fills it (`checkpoint/{scan,manifest,
//! pool}.rs`); until then nothing is tracked.

use crate::config::RewindConfig;
use crate::tools::FileChange;
use std::path::{Path, PathBuf};

/// The session's scanner of its project, shared by its sub-agents.
#[derive(Debug, Default)]
pub struct Checkpoints {
    project: PathBuf,
    cfg: RewindConfig,
}

impl Checkpoints {
    /// The scanner of `project` for a session whose folder is `session_dir`.
    pub fn new(project: &Path, _session_dir: &Path, cfg: &RewindConfig) -> Checkpoints {
        Checkpoints {
            project: project.to_path_buf(),
            cfg: cfg.clone(),
        }
    }

    /// The project it scans.
    pub fn project(&self) -> &Path {
        &self.project
    }

    /// `[rewind]` as it applies.
    pub fn config(&self) -> &RewindConfig {
        &self.cfg
    }

    /// Before the command of `call_id`: what changed since the last scan is stored, so
    /// none of it is blamed on the command. `None` when commands are not tracked here
    /// (`[rewind] commands = false`, or past a bound).
    pub async fn before(&self, _call_id: &str) -> Option<Guard> {
        None
    }
}

/// Held around one command: [`Guard::after`] when it ended gives what it changed.
#[derive(Debug)]
pub struct Guard {
    call_id: String,
}

impl Guard {
    /// The changes the command made, each with its call id.
    pub async fn after(self) -> Vec<FileChange> {
        let _ = self.call_id;
        Vec::new()
    }
}
