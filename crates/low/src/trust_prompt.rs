//! The trust question before the terminal interface starts: a folder that is undecided and
//! has its own settings or commands (`Project::trust_pending`) asks "Trust this folder?",
//! "No" by default, and the answer goes to `trust.toml`. `low -p` never asks; an
//! undecided folder stays untrusted.
//!
//! Seam S2: TRUST builds it. Until then nothing is asked.

use low_core::config::Paths;
use std::path::Path;

/// Ask about `cwd` when it needs an answer, and record it.
pub fn ask(_paths: &Paths, _cwd: &Path) -> anyhow::Result<()> {
    Ok(())
}
