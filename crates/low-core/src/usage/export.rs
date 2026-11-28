//! `usage.export` and `low usage --format csv|json` (columns:
//! [`low_types::USAGE_CSV_COLUMNS`]).
//!
//! STORE lane.

use super::Store;
use crate::pricing::PriceBook;
use low_types::{ExportFormat, ExportWhat, UsageQuery};
use std::io::{self, Write};

/// Stub: writes nothing.
pub(super) fn export(
    _store: &Store,
    _q: &UsageQuery,
    _what: ExportWhat,
    _f: ExportFormat,
    _out: &mut dyn Write,
    _book: &PriceBook,
    _today: &str,
) -> io::Result<u64> {
    Ok(0)
}
