//! The PowerShell dialect (plan-windows-shell 2.1): a tokenizer for both string kinds,
//! here-strings, the backtick, comments and nested `$( )`, `@( )` and `{ }`; aliases to
//! cmdlets; parameters by prefix; `-Command` and `-EncodedCommand` read as scripts. Stub:
//! lane A2b fills it. Until then a PowerShell command line is read as the POSIX classifier
//! reads it, as before.

use super::Classification;
use std::path::Path;

/// Classify a PowerShell command line.
pub(super) fn classify(cmd: &str, workspace: &Path, cwd: Option<&Path>) -> Classification {
    super::classify_at(cmd, workspace, cwd)
}
