//! Refused optional request fields, kept across processes (L-02): by provider instance,
//! model and field in `<state>/refusals.toml`, with LOW's version, so an update asks once
//! more. The providers read it through [`low_providers::Refusals`].
//!
//! A stub until PROV writes it: it remembers nothing, as before.

use crate::config::Paths;
use std::path::PathBuf;

/// The refusals store over `<state>/refusals.toml`.
#[derive(Clone, Debug)]
pub struct FileRefusals {
    path: PathBuf,
}

impl FileRefusals {
    pub fn new(paths: &Paths) -> Self {
        Self {
            path: paths.state.join("refusals.toml"),
        }
    }

    /// The file it keeps.
    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

/// Nothing is read or written until PROV fills these in.
impl low_providers::Refusals for FileRefusals {}
