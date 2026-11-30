//! `usage.export` and `low usage --format csv|json` (columns:
//! [`low_types::USAGE_CSV_COLUMNS`]).
//!
//! - Rows as CSV: one line per row of the summary, with the fixed columns. Money nobody
//!   had is an empty cell; counts are numbers.
//! - Rows as JSON: the whole [`low_types::UsageSummary`] (rows, totals and series).
//! - Records as CSV: one line per record, in the order they were recorded; `key` is the local time it ended,
//!   `label` its `provider/model`.
//! - Records as JSON: an array of records as the ledger keeps them, in that order.
//!
//! Records are read a month at a time and written as they come, so an export of
//! everything holds one line in memory, not the history.

use super::ledger::ledger_path;
use super::query::{self, scan};
use super::{Store, rollup};
use crate::pricing::PriceBook;
use low_types::{
    ExportFormat, ExportWhat, USAGE_CSV_COLUMNS, UsageQuery, UsageRecord, UsageRecordsQuery,
    UsageRow, UsageTotals,
};
use std::io::{self, Write};

pub(super) fn export(
    store: &Store,
    q: &UsageQuery,
    what: ExportWhat,
    f: ExportFormat,
    out: &mut dyn Write,
    book: &PriceBook,
    today: &str,
) -> io::Result<u64> {
    match what {
        ExportWhat::Rows => {
            let s = store.summary(q, book, today)?;
            match f {
                ExportFormat::Json => {
                    serde_json::to_writer_pretty(&mut *out, &s).map_err(io::Error::other)?;
                    out.write_all(b"\n")?;
                }
                ExportFormat::Csv => {
                    header(out)?;
                    for r in &s.rows {
                        row_line(out, r)?;
                    }
                }
            }
            out.flush()?;
            Ok(s.rows.len() as u64)
        }
        ExportWhat::Records => records(store, q, f, out, book, today),
    }
}

/// The CSV header line.
pub(super) fn header(out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "{}", USAGE_CSV_COLUMNS.join(","))
}

/// One row as a CSV line.
pub(super) fn row_line(out: &mut dyn Write, r: &UsageRow) -> io::Result<()> {
    let billing = r.billing.map(|b| b.as_str()).unwrap_or("");
    line(out, &r.key, &r.label, billing, &r.totals)
}

fn line(
    out: &mut dyn Write,
    key: &str,
    label: &str,
    billing: &str,
    t: &UsageTotals,
) -> io::Result<()> {
    let money = |v: Option<f64>| v.map(|v| format!("{v}")).unwrap_or_default();
    let cells = [
        cell(key),
        cell(label),
        billing.to_string(),
        t.requests.to_string(),
        t.retries.to_string(),
        t.usage.input.to_string(),
        t.usage.cache_read.to_string(),
        t.usage.cache_write.to_string(),
        t.usage.output.to_string(),
        t.usage.reasoning.unwrap_or(0).to_string(),
        t.wall_ms.to_string(),
        money(t.cost_usd),
        money(t.api_equiv_usd),
        t.unpriced.unwrap_or(0).to_string(),
        t.approx.unwrap_or(0).to_string(),
        t.partial.unwrap_or(0).to_string(),
    ];
    debug_assert_eq!(cells.len(), USAGE_CSV_COLUMNS.len());
    writeln!(out, "{}", cells.join(","))
}

/// A CSV cell: quoted when it holds a comma, a quote or a line break.
fn cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// A record's totals, for its CSV line.
fn totals_of(r: &UsageRecord) -> UsageTotals {
    let n = u64::from(r.requests);
    let count = |b: bool| b.then_some(n);
    UsageTotals {
        requests: n,
        retries: u64::from(r.retries),
        usage: r.usage.clone(),
        wall_ms: r.wall_ms,
        cost_usd: r.cost_usd,
        api_equiv_usd: r.api_equiv_usd,
        unpriced: count(r.unpriced()),
        approx: count(r.approx),
        partial: count(r.partial),
        cache_write_unreported: count(r.usage.cache_write_reported == Some(false)),
        ..Default::default()
    }
}

/// The local time a record ended: `2026-11-29 09:15:12`.
fn local_time(at_ms: i64) -> String {
    jiff::Timestamp::from_millisecond(at_ms)
        .map(|t| {
            jiff::tz::TimeZone::system()
                .to_datetime(t)
                .strftime("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|_| at_ms.to_string())
}

fn records(
    store: &Store,
    q: &UsageQuery,
    f: ExportFormat,
    out: &mut dyn Write,
    book: &PriceBook,
    today: &str,
) -> io::Result<u64> {
    // The range and filters of the summary, without reading what the summary would.
    let probe = UsageQuery {
        group: low_types::UsageGroup::Kind,
        reprice: false,
        limit: Some(0),
        ..q.clone()
    };
    let s = store.summary(&probe, book, today)?;
    let rq = UsageRecordsQuery {
        session: q.session.clone(),
        from: Some(s.from.clone()),
        to: Some(s.to.clone()),
        project: q.project.clone(),
        provider: q.provider.clone(),
        model: q.model.clone(),
        kind: q.kind,
        before: None,
        limit: 0,
    };
    let dir = store.dir();
    let months: Vec<String> = rollup::months(&dir)?
        .into_iter()
        .filter(|m| m.as_str() >= &s.from[..7] && m.as_str() <= &s.to[..7])
        .collect();
    let filter = query::records_filter(&rq);
    let mut n = 0u64;
    let mut failed = None;
    if f == ExportFormat::Csv {
        header(out)?;
    } else {
        out.write_all(b"[")?;
    }
    for m in &months {
        scan(&ledger_path(&dir, m), |_, r| {
            if failed.is_some() || !filter(&r) {
                return;
            }
            let res = match f {
                ExportFormat::Csv => line(
                    out,
                    &local_time(r.at_ms),
                    &format!("{}/{}", r.provider, r.model),
                    r.billing.as_str(),
                    &totals_of(&r),
                ),
                ExportFormat::Json => (|| {
                    out.write_all(if n == 0 { b"\n" } else { b",\n" })?;
                    serde_json::to_writer(&mut *out, &r).map_err(io::Error::other)
                })(),
            };
            match res {
                Ok(()) => n += 1,
                Err(e) => failed = Some(e),
            }
        })?;
        if let Some(e) = failed {
            return Err(e);
        }
    }
    if f == ExportFormat::Json {
        out.write_all(if n == 0 { b"]\n" } else { b"\n]\n" })?;
    }
    out.flush()?;
    Ok(n)
}
