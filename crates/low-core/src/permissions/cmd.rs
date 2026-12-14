//! The cmd dialect (plan-windows-shell 2.1): `&`, `&&`, `||`, `|`, parentheses and `^`;
//! `%VAR%` as the program; `call`, `start`, `cmd /c`, `for … do` and `if … ( … )` looked
//! through; cmd's read-only programs and its risks. Stub: lane A2b fills it. Until then a
//! cmd command line is read as the POSIX classifier reads it, as before.

use super::Classification;
use std::path::Path;

/// Classify a cmd command line.
pub(super) fn classify(cmd: &str, workspace: &Path, cwd: Option<&Path>) -> Classification {
    super::classify_at(cmd, workspace, cwd)
}
