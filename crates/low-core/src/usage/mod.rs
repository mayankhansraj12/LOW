//! The usage history: every model request's tokens and cost, kept on this computer
//! (docs/usage.md).
//!
//! - [`ledger`]: the writer. Each request is one line in `<state>/usage/YYYY-MM.jsonl`,
//!   besides its `Record::Usage` in the session log.
//! - [`Store`]: the reader behind `usage.summary`, `usage.records`, `usage.export`, `low
//!   usage` and the Usage screen. It folds the ledger into a rollup per month
//!   (`YYYY-MM.idx.json`), catching up on new lines when it is read; writers never do.
//! - [`import`]: once, sessions saved before LOW kept each request are read in.
//!
//! The API here is frozen for the wave (usage-seam.md). The bodies are in `rollup.rs` (the
//! month indexes), `query.rs` (summaries, records, current prices), `import.rs` (older
//! sessions), `export.rs` (CSV and JSON) and `report.rs` (`/usage` in a session).

mod export;
mod import;
pub mod ledger;
mod query;
mod report;
mod rollup;

pub use ledger::{LedgerSink, MemorySink, NullSink, PriceNote, UsageSink, ledger_sink};

use crate::config::{Config, Paths};
use crate::pricing::PriceBook;
use low_providers::CancellationToken;
use low_types::{
    ExportFormat, ExportWhat, SessionId, UsageImportResult, UsagePage, UsageQuery,
    UsageRecordsQuery, UsageSummary,
};
use std::io::{self, Write};

/// The usage history's reader. Cheap to open: it touches no file until it is asked.
pub struct Store {
    paths: Paths,
    /// The parsed month indexes, caught up on each read (`rollup.rs`).
    months: std::sync::Mutex<std::collections::BTreeMap<String, rollup::MonthIndex>>,
    /// Ledger bytes read so far: tests check that a warm read reads none.
    ledger_bytes: std::sync::atomic::AtomicU64,
}

impl Store {
    /// The history in `paths` (`Paths::usage_dir`). Touches no file.
    pub fn open(paths: &Paths) -> Store {
        Store {
            paths: paths.clone(),
            months: Default::default(),
            ledger_bytes: Default::default(),
        }
    }

    /// The folder it reads.
    pub fn dir(&self) -> std::path::PathBuf {
        self.paths.usage_dir()
    }

    /// Totals, rows and the chart's series for `q`, with `book` for `reprice` and the
    /// prices' date, `today` (`YYYY-MM-DD`) for ranges that roll back from today.
    pub fn summary(
        &self,
        q: &UsageQuery,
        book: &PriceBook,
        today: &str,
    ) -> io::Result<UsageSummary> {
        query::summary(self, q, book, today)
    }

    /// A page of records, newest first.
    pub fn records(&self, q: &UsageRecordsQuery) -> io::Result<UsagePage> {
        query::records(self, q)
    }

    /// Write `q`'s rows or records to `out` as CSV or JSON; returns how many were written.
    pub fn export(
        &self,
        q: &UsageQuery,
        what: ExportWhat,
        f: ExportFormat,
        out: &mut dyn Write,
        book: &PriceBook,
        today: &str,
    ) -> io::Result<u64> {
        export::export(self, q, what, f, out, book, today)
    }

    /// Older sessions were read in already (`import.json` is there).
    pub fn imported(&self) -> bool {
        import::imported(&self.paths)
    }

    /// Fold every ledger again from its first line (`low usage rebuild`): reads only the
    /// ledgers.
    pub fn rebuild(&self) -> io::Result<()> {
        rollup::rebuild(self)
    }
}

/// Read sessions saved before LOW kept each request into the ledger, once (and again with
/// `low usage rebuild --from-logs`). `progress(done, total)` counts logs. Idempotent.
pub fn import(
    paths: &Paths,
    cfg: &Config,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
    cancel: &CancellationToken,
) -> io::Result<UsageImportResult> {
    import::run(paths, cfg, progress, cancel)
}

/// The text of `/usage` in a session (`Event::Report` titled `Usage`): totals for `range`
/// (`day`, `week`, `month`, `all`; `None`: `week`), the top models, and the line of
/// `session`. Never runs the import.
pub fn report(
    paths: &Paths,
    cfg: &Config,
    range: Option<&str>,
    session: Option<&SessionId>,
) -> String {
    report::report(paths, cfg, range, session)
}

/// Today's local date, `YYYY-MM-DD`: the day new records are filed under.
pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

/// The local date at Unix milliseconds `at_ms`, `YYYY-MM-DD`.
pub fn day_of(at_ms: i64) -> String {
    match jiff::Timestamp::from_millisecond(at_ms) {
        Ok(t) => jiff::tz::TimeZone::system()
            .to_datetime(t)
            .date()
            .to_string(),
        Err(_) => today(),
    }
}

/// Unix milliseconds now.
pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_local_dates() {
        let d = today();
        assert_eq!(d.len(), 10, "{d}");
        assert_eq!(day_of(now_ms()), d);
        assert_eq!(ledger::month_of(&d), &d[..7]);
    }

    #[test]
    fn the_stubs_answer_empty() {
        let home = crate::tools::testutil::tempdir("usage-store");
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let store = Store::open(&paths);
        assert!(!store.imported());
        let q = UsageQuery::default();
        let s = store
            .summary(&q, PriceBook::shipped(), "2026-11-29")
            .unwrap();
        assert!(s.rows.is_empty() && s.total.requests == 0);
        assert!(
            store
                .records(&UsageRecordsQuery::default())
                .unwrap()
                .records
                .is_empty()
        );
        assert!(!paths.usage_dir().exists(), "reading touches nothing");
        let _ = std::fs::remove_dir_all(&home);
    }
}
