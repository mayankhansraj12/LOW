//! Usage history over time: the queries and answers of `usage.summary`, `usage.records`
//! and `usage.export` (docs/bridge-protocol.md 7.7), which `low-core`'s usage store
//! computes from the ledger.

use crate::{Billing, SessionId, Usage, UsageKind, UsageRecord};
use serde::{Deserialize, Serialize};

fn is_false(b: &bool) -> bool {
    !*b
}

/// A range that rolls back from today.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageRange {
    /// Today.
    Day,
    /// The last 7 days, today included (the default).
    Week,
    /// The last 30 days.
    Month,
    /// The last 365 days.
    Year,
    /// Everything recorded.
    All,
}

impl UsageRange {
    pub fn parse(s: &str) -> Option<UsageRange> {
        Some(match s.trim() {
            "day" | "today" => UsageRange::Day,
            "week" | "" => UsageRange::Week,
            "month" => UsageRange::Month,
            "year" => UsageRange::Year,
            "all" => UsageRange::All,
            _ => return None,
        })
    }
}

/// How rows are grouped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageGroup {
    Day,
    /// ISO weeks, keyed `2026-W48`.
    Week,
    /// Calendar months, keyed `2026-11`.
    Month,
    Project,
    /// Keyed `provider/model`.
    #[default]
    Model,
    Provider,
    Kind,
    /// The root session (a sub-agent's requests count under its parent).
    Session,
}

/// The size of one bar of the chart: days up to 92 days, ISO weeks up to two years, then
/// months.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesUnit {
    Day,
    Week,
    Month,
}

/// `usage.summary`'s params, and `low usage`'s flags. With neither `range` nor `from`, the
/// range is `week`. Dates are `YYYY-MM-DD`, both ends included.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<UsageRange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// A project folder's path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// `provider/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<UsageKind>,
    /// A root session: its sub-agents' requests are included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    #[serde(default)]
    pub group: UsageGroup,
    /// Also price every record with today's prices (`cost_now_usd`, `unpriced_now`):
    /// reads the range's ledger lines, at most 366 days.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reprice: bool,
    /// At most this many rows (the largest first); left out: all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// Sums over a set of records. Counts that are 0 and figures nobody had are left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageTotals {
    pub requests: u64,
    pub retries: u64,
    pub usage: Usage,
    pub wall_ms: u64,
    /// What the priced metered records cost; left out when none had a price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// ChatGPT plan records at API prices; never part of `cost_usd`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_equiv_usd: Option<f64>,
    /// Metered requests without a price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpriced: Option<u64>,
    /// Requests counted in `approx` records (older sessions' turns).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approx: Option<u64>,
    /// Requests whose usage was not fully reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub partial: Option<u64>,
    /// With `reprice`: `cost_usd` at today's prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_now_usd: Option<f64>,
    /// With `reprice`: `api_equiv_usd` at today's prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_equiv_now_usd: Option<f64>,
    /// With `reprice`: metered requests today's prices do not cover.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpriced_now: Option<u64>,
}

/// The totals of one billing class ([`UsageSummary::billing`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BillingTotals {
    pub billing: Billing,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// One row of the table, by [`UsageQuery::group`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageRow {
    /// What the row groups by: `provider/model`, a path, a date, a kind, a session id.
    pub key: String,
    /// For people: the model id, the project's name, `Mon 23 Nov`, `Sub-agent`, a title.
    pub label: String,
    /// `model` rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// `model` and `provider` rows: one class each.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<Billing>,
    /// `session` rows: the session's folder, and its project when LOW lists one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// `session` rows: the models it used, `provider/model`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    /// `session` rows: when its last request ended, Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ms: Option<i64>,
    /// `session` rows: whether its log is still there ("Open session").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_log: Option<bool>,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// One bar of the chart: a day, an ISO week or a month, by [`UsageSummary::series_unit`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsagePoint {
    /// `2026-11-23`, `2026-W48` or `2026-11`.
    pub key: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// `usage.summary`: totals, rows and the chart's series for a range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    /// The range, both ends included.
    pub from: String,
    pub to: String,
    pub group: UsageGroup,
    pub series_unit: SeriesUnit,
    /// Older sessions were read in (`usage_import`); until then totals leave them out.
    pub imported: bool,
    pub prices: crate::PricesInfo,
    pub total: UsageTotals,
    /// The totals per billing class that has usage: metered, plan, local.
    pub billing: Vec<BillingTotals>,
    pub rows: Vec<UsageRow>,
    /// Rows left out by `limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more_rows: Option<u64>,
    /// Every bucket of the range in order, empty ones included.
    pub series: Vec<UsagePoint>,
    /// Ledger lines that did not parse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped: Option<u64>,
}

impl UsageSummary {
    /// Nothing recorded, for `from..=to`.
    pub fn empty(from: String, to: String, group: UsageGroup, prices: crate::PricesInfo) -> Self {
        Self {
            from,
            to,
            group,
            series_unit: SeriesUnit::Day,
            imported: false,
            prices,
            total: UsageTotals::default(),
            billing: Vec::new(),
            rows: Vec::new(),
            more_rows: None,
            series: Vec::new(),
            skipped: None,
        }
    }
}

/// `usage.records`'s params: one session's requests (or a range's), newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageRecordsQuery {
    /// A root session: its sub-agents' records are included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<UsageKind>,
    /// The `next` of the page before: the records older than it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    pub limit: u32,
}

/// `usage.records`: a page of records, newest first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsagePage {
    pub records: Vec<UsageRecord>,
    /// There are older records.
    pub more: bool,
    /// An opaque cursor for the next page (`before`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// With a `session` filter: the session's row (title, project, models, totals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<UsageRow>,
}

/// What `usage.export` writes: the summary's rows, or the records themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportWhat {
    Rows,
    Records,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Csv,
    Json,
}

/// The CSV columns of `usage.export` and `low usage --format csv`, in order.
pub const USAGE_CSV_COLUMNS: &[&str] = &[
    "key",
    "label",
    "billing",
    "requests",
    "retries",
    "input",
    "cache_read",
    "cache_write",
    "output",
    "reasoning",
    "wall_ms",
    "cost_usd",
    "api_equiv_usd",
    "unpriced",
    "approx",
    "partial",
];

/// `usage.export`'s params.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageExportParams {
    pub query: UsageQuery,
    pub what: ExportWhat,
    pub format: ExportFormat,
    /// Where to write, chosen by the user in a save dialog.
    pub path: String,
}

/// `usage.export`'s result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageExported {
    pub path: String,
    /// Rows (or records) written.
    pub rows: u64,
    pub bytes: u64,
}

/// What a `usage_import` job read: logs, the records it added, and how many of those were
/// rebuilt from turn totals.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageImportResult {
    pub logs: u64,
    pub records: u64,
    pub approx: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_flat_and_leave_out_what_is_zero() {
        let row = UsageRow {
            key: "anthropic/claude-opus-5-5".into(),
            label: "claude-opus-5-5".into(),
            provider: Some("anthropic".into()),
            billing: Some(Billing::Metered),
            totals: UsageTotals {
                requests: 2,
                cost_usd: Some(0.5),
                ..Default::default()
            },
            ..Default::default()
        };
        let s = serde_json::to_string(&row).unwrap();
        assert_eq!(
            s,
            r#"{"key":"anthropic/claude-opus-5-5","label":"claude-opus-5-5","provider":"anthropic","billing":"metered","requests":2,"retries":0,"usage":{"input":0,"cache_read":0,"cache_write":0,"output":0},"wall_ms":0,"cost_usd":0.5}"#
        );
        assert_eq!(serde_json::from_str::<UsageRow>(&s).unwrap(), row);
    }

    #[test]
    fn a_query_defaults_to_the_model_grouping() {
        let q: UsageQuery = serde_json::from_str(r#"{"range":"week"}"#).unwrap();
        assert_eq!(q.group, UsageGroup::Model);
        assert_eq!(q.range, Some(UsageRange::Week));
        assert_eq!(UsageRange::parse("today"), Some(UsageRange::Day));
        assert_eq!(UsageRange::parse("fortnight"), None);
    }
}
