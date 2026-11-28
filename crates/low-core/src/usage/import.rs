//! Reading sessions saved before LOW kept each request (plan section 1.4): a cheap scan of
//! `<state>/sessions/*/*.jsonl` and `*/<id>/agents/*.jsonl`, legacy turns as `approx`
//! records, `Record::Usage` lines the ledger lacks as they are. `import.json` says it ran.
//!
//! STORE lane.

use crate::config::{Config, Paths};
use low_providers::CancellationToken;
use low_types::UsageImportResult;
use std::io;

/// The file that says older sessions were read in.
pub(super) fn marker(paths: &Paths) -> std::path::PathBuf {
    paths.usage_dir().join("import.json")
}

pub(super) fn imported(paths: &Paths) -> bool {
    marker(paths).exists()
}

/// Stub: reads nothing.
pub(super) fn run(
    _paths: &Paths,
    _cfg: &Config,
    _progress: &(dyn Fn(u64, u64) + Send + Sync),
    _cancel: &CancellationToken,
) -> io::Result<UsageImportResult> {
    Ok(UsageImportResult::default())
}
