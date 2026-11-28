//! The rollup of a month's ledger (`YYYY-MM.idx.json`): buckets by day, root session,
//! project, provider, model, kind and billing, folded incrementally by readers
//! (`MonthIndex::catch_up`), never by writers. Plan section 1.3.
//!
//! STORE lane: the index, its incremental update and `rebuild`.

use super::Store;
use std::io;

/// Fold every ledger again from its first line. Stub: nothing to fold yet.
pub(super) fn rebuild(_store: &Store) -> io::Result<()> {
    Ok(())
}
