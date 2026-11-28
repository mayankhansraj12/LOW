//! `usage.summary` and `usage.records` over the rollups (plan sections 1.3 and 5).
//!
//! STORE lane: ranges, groupings, filters, the series and `reprice`.

use super::Store;
use crate::pricing::PriceBook;
use low_types::{UsagePage, UsageQuery, UsageRecordsQuery, UsageSummary};
use std::io;

/// Stub: an empty summary for today, with the book's dates.
pub(super) fn summary(
    _store: &Store,
    q: &UsageQuery,
    book: &PriceBook,
    today: &str,
) -> io::Result<UsageSummary> {
    let from = q.from.clone().unwrap_or_else(|| today.to_string());
    let to = q.to.clone().unwrap_or_else(|| today.to_string());
    Ok(UsageSummary::empty(from, to, q.group, book.info()))
}

/// Stub: no records.
pub(super) fn records(_store: &Store, _q: &UsageRecordsQuery) -> io::Result<UsagePage> {
    Ok(UsagePage::default())
}
