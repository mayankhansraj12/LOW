//! User commands: slash commands written as Markdown files.
//!
//! They come from `<config>/commands/*.md`, and from `.low/commands/*.md` in trusted
//! folders. A file is optional front matter (`description`, `argument-hint`) and a body;
//! `/name args` sends the body with `$ARGUMENTS` replaced by `args`, or with `args`
//! appended when the body has no `$ARGUMENTS`. Built-in commands win over a file of the
//! same name.
//!
//! Seam S2: KEYS reads the files. Until then there are none.

use crate::config::Paths;
use std::path::{Path, PathBuf};

/// One user command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UserCommand {
    /// With its slash: `/review`.
    pub name: String,
    /// `description` from the front matter, for help and completion.
    pub description: Option<String>,
    /// `argument-hint` from the front matter, e.g. `<file>`.
    pub argument_hint: Option<String>,
    /// What is sent, before the arguments go in.
    pub body: String,
    /// The file it was read from.
    pub file: PathBuf,
}

/// The user commands for a session in `cwd`: the user's own, then the folder's when
/// `trusted`, a folder's file winning over the user's of the same name.
pub fn load(_paths: &Paths, _cwd: &Path, _trusted: bool) -> Vec<UserCommand> {
    Vec::new()
}

/// What `line` sends when it names a user command: `None` when it names none (a message,
/// or a built-in command).
pub fn expand(_cmds: &[UserCommand], _line: &str) -> Option<String> {
    None
}
