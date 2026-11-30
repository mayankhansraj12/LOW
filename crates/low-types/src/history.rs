//! Usage history over time: the queries and answers of `usage.summary`, `usage.records`
//! and `usage.export` (docs/bridge-protocol.md 7.7), which `low-core`'s usage store
//! computes from the ledger.

use crate::{Billing, CacheMiss, SessionId, Usage, UsageKind, UsageRecord};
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
/// months, unless [`UsageQuery::unit`] asks for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesUnit {
    /// Local hours, keyed `2026-11-29T09`: only when asked for, over at most 2 days.
    Hour,
    Day,
    Week,
    Month,
}

/// What the chart's bars are stacked by ([`UsageQuery::series_by`]): the five largest
/// groups of the range and the rest ([`UsageSummary::series_groups`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeriesBy {
    /// Keyed `provider/model`.
    Model,
    /// Keyed by the project's folder.
    Project,
    Kind,
}

/// How many groups [`UsageSummary::series_groups`] names before the rest, `other`.
pub const SERIES_GROUPS: usize = 5;

/// The key of the group that gathers the rest.
pub const OTHER_GROUP: &str = "other";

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
    /// Stack the chart by this: `series_groups` names the five largest groups and the
    /// rest, and each point's `groups` splits its totals by them. Left out: not stacked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_by: Option<SeriesBy>,
    /// The size of a bar, instead of the one the range's length picks: `hour` over at most
    /// 2 days, `day` over at most 731 (the calendar of "When you work"); `bad_params`
    /// beyond. Left out: by the range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<SeriesUnit>,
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
    /// The prompt tokens the records expected to read from the cache (the sum of their
    /// `cache_expect`): the base of "93 % cached" against what could have been.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_expect: Option<u64>,
    /// What reading from the cache saved against paying the full input price for those
    /// tokens, for the priced metered records (plan records are left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_usd: Option<f64>,
    /// The mean time to the first token, over the requests that report one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<u64>,
    /// Output tokens per second of writing (each request's time after its first token),
    /// over the requests that report a first token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out_tps: Option<f64>,
    /// Turns: a turn is counted when a session's `turn` number changes as the records are
    /// folded, so older records count too. The base of "per turn".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turns: Option<u64>,
    /// Requests whose route does not report cache writes (`cache_write_reported` false):
    /// their cache writes are unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_unreported: Option<u64>,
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

/// One bar of the chart: an hour, a day, an ISO week or a month, by
/// [`UsageSummary::series_unit`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsagePoint {
    /// `2026-11-29T09`, `2026-11-23`, `2026-W48` or `2026-11`.
    pub key: String,
    #[serde(flatten)]
    pub totals: UsageTotals,
    /// With [`UsageQuery::series_by`]: the bar's totals split by
    /// [`UsageSummary::series_groups`], in that order (one each, empty ones included).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<UsageTotals>,
}

/// A group the chart is stacked by ([`UsageSummary::series_groups`]): one of the five
/// largest of the range, or the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SeriesGroup {
    /// `provider/model`, a project's folder, a kind; [`OTHER_GROUP`] for the rest.
    pub key: String,
    /// For people: the model id, the project's name, `Sub-agent`; `Other`.
    pub label: String,
    /// Over the whole range.
    #[serde(flatten)]
    pub totals: UsageTotals,
}

/// The requests of a range that missed the cache for one reason ([`UsageSummary::cache_misses`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CacheMissRow {
    pub reason: CacheMiss,
    pub requests: u64,
    /// The prompt tokens read again at the full price: what was expected from the cache
    /// and not read from it.
    pub tokens: u64,
    /// What reading them again cost, for the priced metered records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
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
    /// With [`UsageQuery::series_by`]: the groups each point's `groups` follows, the five
    /// largest of the range first (by cost, plan records at their API price, then by
    /// tokens) and the rest last as [`OTHER_GROUP`] when there is any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub series_groups: Vec<SeriesGroup>,
    /// The range's cache misses by reason, most tokens first (the Cache health card).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cache_misses: Vec<CacheMissRow>,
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
            series_groups: Vec::new(),
            cache_misses: Vec::new(),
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
