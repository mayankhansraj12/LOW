//! Workspace trust: which folders' own settings and commands LOW may use.
//!
//! `trust.toml` (`Paths::trust_file`) records the user's answer for each folder, by its
//! canonical path. A folder without an answer is undecided: its `.low/settings.toml`,
//! `.low/settings.local.toml` and `.low/commands` are not used, and the apps ask before its
//! first session when it has any of them (`Project::trust_pending`).
//!
//! Seam S2: TRUST reads and writes the file, and copies a `trusted = true` from
//! `projects.toml` over once. Until then nothing is recorded, every folder is undecided,
//! and `Projects::trusted` decides as before.

use crate::config::Paths;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The recorded answers, by canonical folder path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trust {
    file: PathBuf,
    decisions: BTreeMap<PathBuf, bool>,
}

impl Trust {
    /// Read `trust.toml`; a missing file has no answers.
    pub fn load(paths: &Paths) -> Trust {
        Trust {
            file: paths.trust_file(),
            decisions: BTreeMap::new(),
        }
    }

    /// The user's answer for a folder: `Some(true)` trusted, `Some(false)` not, `None`
    /// undecided.
    pub fn decision(&self, path: &Path) -> Option<bool> {
        self.decisions.get(path).copied()
    }

    /// Record an answer for a folder.
    pub fn set(&mut self, path: &Path, trusted: bool) -> std::io::Result<()> {
        self.decisions.insert(path.to_path_buf(), trusted);
        Ok(())
    }

    /// The file the answers are kept in.
    pub fn file(&self) -> &Path {
        &self.file
    }
}
