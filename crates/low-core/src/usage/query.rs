//! `usage.summary` and `usage.records` over the rollups (plan sections 1.3 and 5).
//!
//! A summary is a fold over the month indexes' buckets: nothing but the indexes is read
//! unless `reprice` asks for today's prices, which reads the range's ledger lines (at most
//! 366 days) and prices each record again. `usage.records` reads the ledgers of the months
//! whose buckets match, newest first, until a page is full.

use super::Store;
use super::ledger::{ledger_path, month_of, parse_line};
use super::rollup::{self, Bucket};
use crate::pricing::PriceBook;
use low_types::{
    Billing, BillingTotals, CacheMiss, CacheMissRow, OTHER_GROUP, SERIES_GROUPS, SeriesBy,
    SeriesGroup, SeriesUnit, UsageGroup, UsageKind, UsagePage, UsagePoint, UsageQuery, UsageRange,
    UsageRecord, UsageRecordsQuery, UsageRow, UsageSummary, UsageTotals,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead};
use std::path::Path;
use std::sync::atomic::Ordering;

/// The longest range "Current prices" prices again.
pub(super) const REPRICE_DAYS: i64 = 366;

/// The longest ranges `unit: hour` and `unit: day` take.
const HOUR_DAYS: i64 = 2;
const DAY_DAYS: i64 = 731;

/// A page of `usage.records` when the query asks for 0, and the most it may ask.
const PAGE: u32 = 100;
const PAGE_MAX: u32 = 1000;

pub(super) fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

// ---------------------------------------------------------------------------------------
// Dates

pub(super) fn date(s: &str) -> io::Result<jiff::civil::Date> {
    let d: jiff::civil::Date = s
        .trim()
        .parse()
        .map_err(|_| invalid(format!("`{s}` is not a date (YYYY-MM-DD)")))?;
    Ok(d)
}

fn add_days(d: jiff::civil::Date, n: i64) -> jiff::civil::Date {
    d.saturating_add(jiff::Span::new().days(n))
}

/// Days from `a` to `b`, both included.
pub(super) fn days_in(a: jiff::civil::Date, b: jiff::civil::Date) -> i64 {
    b.since(a).map(|s| i64::from(s.get_days())).unwrap_or(0) + 1
}

/// `2026-W48`, the ISO week of `day`.
pub(super) fn week_key(d: jiff::civil::Date) -> String {
    let w = d.iso_week_date();
    format!("{:04}-W{:02}", w.year(), w.week())
}

/// The unit of the chart's bars over `days` days: days up to 92, ISO weeks up to two
/// years, then months.
pub(super) fn series_unit(days: i64) -> SeriesUnit {
    if days <= 92 {
        SeriesUnit::Day
    } else if days <= 730 {
        SeriesUnit::Week
    } else {
        SeriesUnit::Month
    }
}

/// `Mon 23 Nov`.
pub(super) fn day_label(day: &str) -> String {
    date(day)
        .map(|d| d.strftime("%a %-d %b").to_string())
        .unwrap_or_else(|_| day.to_string())
}

fn week_label(day: &str) -> String {
    match date(day) {
        Ok(d) => {
            let monday = add_days(d, -i64::from(d.weekday().to_monday_zero_offset()));
            format!("Week of {}", monday.strftime("%-d %b %Y"))
        }
        Err(_) => day.to_string(),
    }
}

fn month_label(month: &str) -> String {
    date(&format!("{month}-01"))
        .map(|d| d.strftime("%b %Y").to_string())
        .unwrap_or_else(|_| month.to_string())
}

/// `Sub-agent`, for a `kind` row.
pub(super) fn kind_label(k: UsageKind) -> &'static str {
    match k {
        UsageKind::Turn => "Turn",
        UsageKind::Compaction => "Compaction",
        UsageKind::SubAgent => "Sub-agent",
        UsageKind::Prewarm => "Pre-warm",
        UsageKind::Bench => "Benchmark",
        UsageKind::Unknown => "Other",
    }
}

/// The last part of a folder's path, for a `project` row (the host puts the project's
/// name there when LOW lists it).
fn folder_name(path: &str) -> String {
    match path.trim_end_matches('/').rsplit('/').next() {
        Some(n) if !n.is_empty() => n.to_string(),
        _ if path.is_empty() => "No project".into(),
        _ => path.to_string(),
    }
}

/// The range a query covers, both ends included: `range` rolls back from `today`; with
/// neither `range` nor `from`, the last 7 days; `from` and `to` given win. `All` starts on
/// the first day recorded.
fn span(
    q: &UsageQuery,
    today: &str,
    first: impl FnOnce() -> Option<String>,
) -> io::Result<(String, String)> {
    let today_d = date(today)?;
    let back = |n: i64| add_days(today_d, -(n - 1)).to_string();
    let range = q.range.or(q.from.is_none().then_some(UsageRange::Week));
    let (mut from, mut to) = match range {
        Some(UsageRange::Day) => (today.to_string(), today.to_string()),
        Some(UsageRange::Week) => (back(7), today.to_string()),
        Some(UsageRange::Month) => (back(30), today.to_string()),
        Some(UsageRange::Year) => (back(365), today.to_string()),
        Some(UsageRange::All) => {
            let first = first().filter(|f| f.as_str() < today);
            (
                first.unwrap_or_else(|| today.to_string()),
                today.to_string(),
            )
        }
        None => (today.to_string(), today.to_string()),
    };
    if let Some(f) = &q.from {
        from = date(f)?.to_string();
    }
    if let Some(t) = &q.to {
        to = date(t)?.to_string();
    }
    if from > to {
        return Err(invalid(format!(
            "the range starts ({from}) after it ends ({to})"
        )));
    }
    Ok((from, to))
}

/// The months a range touches that have a ledger.
fn months_of(all: &[String], from: &str, to: &str) -> Vec<String> {
    all.iter()
        .filter(|m| m.as_str() >= month_of(from) && m.as_str() <= month_of(to))
        .cloned()
        .collect()
}

// ---------------------------------------------------------------------------------------
// Filters

/// The filters of a summary or a records query.
struct Filter<'a> {
    from: &'a str,
    to: &'a str,
    project: Option<&'a str>,
    provider: Option<&'a str>,
    /// `provider/model`, split at the first `/`.
    model: Option<(&'a str, &'a str)>,
    kind: Option<UsageKind>,
    session: Option<&'a str>,
}

impl<'a> Filter<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        from: &'a str,
        to: &'a str,
        project: Option<&'a str>,
        provider: Option<&'a str>,
        model: Option<&'a str>,
        kind: Option<UsageKind>,
        session: Option<&'a str>,
    ) -> Filter<'a> {
        let model = model.map(|m| m.split_once('/').unwrap_or(("", m)));
        Filter {
            from,
            to,
            project: project
                .map(|p| p.trim_end_matches('/'))
                .filter(|p| !p.is_empty()),
            provider,
            model,
            kind,
            session,
        }
    }

    fn day(&self, day: &str) -> bool {
        day >= self.from && day <= self.to
    }

    #[allow(clippy::too_many_arguments)]
    fn fields(
        &self,
        project: &str,
        provider: &str,
        model: &str,
        kind: UsageKind,
        session: &str,
    ) -> bool {
        self.project
            .is_none_or(|p| project.trim_end_matches('/') == p)
            && self.provider.is_none_or(|p| provider == p)
            && self
                .model
                .is_none_or(|(p, m)| model == m && (p.is_empty() || provider == p))
            && self.kind.is_none_or(|k| kind == k)
            && self.session.is_none_or(|s| session == s)
    }

    fn bucket(&self, day: &str, b: &Bucket) -> bool {
        self.day(day) && self.fields(&b.project, &b.provider, &b.model, b.kind, &b.session)
    }

    fn record(&self, r: &UsageRecord) -> bool {
        let root = r.root_session().map(|s| s.0.as_str()).unwrap_or("");
        self.day(&r.day) && self.fields(&r.project, &r.provider, &r.model, r.kind, root)
    }
}

// ---------------------------------------------------------------------------------------
// Sums

/// Today's prices of a set of records (`reprice`).
#[derive(Clone, Debug, Default)]
struct Now {
    cost: Option<f64>,
    api: Option<f64>,
    unpriced: u64,
}

impl Now {
    fn add(&mut self, o: &Now) {
        if let Some(c) = o.cost {
            *self.cost.get_or_insert(0.0) += c;
        }
        if let Some(c) = o.api {
            *self.api.get_or_insert(0.0) += c;
        }
        self.unpriced += o.unpriced;
    }
}

/// Sums over buckets, as [`UsageTotals`] says them.
#[derive(Clone, Debug, Default)]
struct Sum {
    requests: u64,
    retries: u64,
    usage: low_types::Usage,
    wall_ms: u64,
    cost: Option<f64>,
    api: Option<f64>,
    unpriced: u64,
    approx: u64,
    partial: u64,
    now: Option<Now>,
    cache_expect: u64,
    saved: Option<f64>,
    ttft_n: u64,
    ttft_ms: u64,
    gen_out: u64,
    gen_ms: u64,
    /// Reason → requests, tokens read again, and what reading them again cost.
    misses: BTreeMap<CacheMiss, (u64, u64, Option<f64>)>,
    turns: u64,
    cache_write_unreported: u64,
}

/// What a bucket's cache figures come to at its model's price ([`Pricer`]).
#[derive(Clone, Debug, Default)]
struct Priced {
    saved: Option<f64>,
    reread: BTreeMap<CacheMiss, f64>,
}

impl Sum {
    fn add(&mut self, b: &Bucket, now: Option<&Now>, priced: &Priced) {
        self.requests += b.requests;
        self.retries += b.retries;
        self.usage.add(&b.usage);
        self.wall_ms += b.wall_ms;
        if let Some(c) = b.cost_usd {
            *self.cost.get_or_insert(0.0) += c;
        }
        if let Some(c) = b.api_equiv_usd {
            *self.api.get_or_insert(0.0) += c;
        }
        self.unpriced += b.unpriced;
        self.approx += b.approx;
        self.partial += b.partial;
        if let Some(n) = now {
            self.now.get_or_insert_with(Now::default).add(n);
        }
        self.cache_expect += b.cache_expect;
        if let Some(v) = priced.saved {
            *self.saved.get_or_insert(0.0) += v;
        }
        self.ttft_n += b.ttft_n;
        self.ttft_ms += b.ttft_ms;
        self.gen_out += b.gen_out;
        self.gen_ms += b.gen_ms;
        self.turns += b.turns;
        self.cache_write_unreported += b.cache_write_unreported;
        for (why, m) in &b.misses {
            let e = self.misses.entry(*why).or_default();
            e.0 += m.requests;
            e.1 += m.tokens;
            if let Some(c) = priced.reread.get(why) {
                *e.2.get_or_insert(0.0) += c;
            }
        }
    }

    /// Add another sum: the rest of the groups, or a group's share of a bar.
    fn absorb(&mut self, o: &Sum) {
        self.requests += o.requests;
        self.retries += o.retries;
        self.usage.add(&o.usage);
        self.wall_ms += o.wall_ms;
        for (mine, theirs) in [(&mut self.cost, o.cost), (&mut self.api, o.api)] {
            if let Some(c) = theirs {
                *mine.get_or_insert(0.0) += c;
            }
        }
        self.unpriced += o.unpriced;
        self.approx += o.approx;
        self.partial += o.partial;
        if let Some(n) = &o.now {
            self.now.get_or_insert_with(Now::default).add(n);
        }
        self.cache_expect += o.cache_expect;
        if let Some(v) = o.saved {
            *self.saved.get_or_insert(0.0) += v;
        }
        self.ttft_n += o.ttft_n;
        self.ttft_ms += o.ttft_ms;
        self.gen_out += o.gen_out;
        self.gen_ms += o.gen_ms;
        self.turns += o.turns;
        self.cache_write_unreported += o.cache_write_unreported;
        for (why, (n, t, c)) in &o.misses {
            let e = self.misses.entry(*why).or_default();
            e.0 += n;
            e.1 += t;
            if let Some(c) = c {
                *e.2.get_or_insert(0.0) += c;
            }
        }
    }

    /// Tokens, for ordering groups of the same cost.
    fn tokens(&self) -> u64 {
        self.usage.prompt_total() + self.usage.output
    }

    /// The range's misses by reason, most tokens first.
    fn miss_rows(&self) -> Vec<CacheMissRow> {
        let mut rows: Vec<CacheMissRow> = self
            .misses
            .iter()
            .map(|(why, (requests, tokens, cost))| CacheMissRow {
                reason: *why,
                requests: *requests,
                tokens: *tokens,
                cost_usd: cost.map(money),
            })
            .collect();
        rows.sort_by(|a, b| b.tokens.cmp(&a.tokens).then(a.reason.cmp(&b.reason)));
        rows
    }

    fn totals(&self, reprice: bool) -> UsageTotals {
        let count = |n: u64| (n > 0).then_some(n);
        let now = self.now.clone().unwrap_or_default();
        UsageTotals {
            cache_write_unreported: count(self.cache_write_unreported),
            turns: count(self.turns),
            requests: self.requests,
            retries: self.retries,
            usage: self.usage.clone(),
            wall_ms: self.wall_ms,
            cost_usd: self.cost.map(money),
            api_equiv_usd: self.api.map(money),
            unpriced: count(self.unpriced),
            approx: count(self.approx),
            partial: count(self.partial),
            cost_now_usd: reprice.then_some(now.cost).flatten().map(money),
            api_equiv_now_usd: reprice.then_some(now.api).flatten().map(money),
            unpriced_now: reprice.then(|| count(now.unpriced)).flatten(),
            cache_expect: count(self.cache_expect),
            saved_usd: self.saved.map(money),
            ttft_ms: (self.ttft_n > 0)
                .then(|| (self.ttft_ms as f64 / self.ttft_n as f64).round() as u64),
            out_tps: (self.ttft_n > 0 && self.gen_ms > 0)
                .then(|| (self.gen_out as f64 * 10_000.0 / self.gen_ms as f64).round() / 10.0),
        }
    }
}

/// Dollars without the noise of adding floats: to a billionth.
pub(super) fn money(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
}

/// The current price of each metered model a summary meets, for what its cache reads
/// saved and what its misses cost to read again (`saved_usd`, `cache_misses`). Per
/// million tokens, without tiers: a bucket's tokens are many requests'.
struct Pricer<'a> {
    book: &'a PriceBook,
    paths: &'a crate::config::Paths,
    cfg: Option<crate::config::Config>,
    rates: HashMap<(String, String), Option<low_types::Rate>>,
}

impl<'a> Pricer<'a> {
    fn new(book: &'a PriceBook, paths: &'a crate::config::Paths) -> Self {
        Pricer {
            book,
            paths,
            cfg: None,
            rates: HashMap::new(),
        }
    }

    fn of(&mut self, b: &Bucket) -> Priced {
        // Priced metered records only: a plan's reads cost nothing, a local model's neither.
        if b.billing != Billing::Metered
            || b.cost_usd.is_none()
            || (b.usage.cache_read == 0 && b.misses.is_empty())
        {
            return Priced::default();
        }
        let key = (b.provider.clone(), b.model.clone());
        if !self.rates.contains_key(&key) {
            let (paths, book) = (self.paths, self.book);
            let cfg = self
                .cfg
                .get_or_insert_with(|| crate::config::load_user(paths).unwrap_or_default());
            let ty = crate::settings::provider_kind(cfg, &b.provider);
            let rate = book.rate(&b.provider, ty, &b.model, None);
            self.rates.insert(key.clone(), rate);
        }
        let Some(rate) = self.rates[&key].as_ref() else {
            return Priced::default();
        };
        let per = |tokens: u64, price: f64| tokens as f64 * price / 1e6;
        let read_at = rate.cache_read.unwrap_or(rate.input);
        Priced {
            saved: (b.usage.cache_read > 0)
                .then(|| per(b.usage.cache_read, (rate.input - read_at).max(0.0))),
            reread: b
                .misses
                .iter()
                .map(|(why, m)| (*why, per(m.tokens, rate.input)))
                .collect(),
        }
    }
}

/// One row being summed.
#[derive(Default)]
struct RowAcc {
    sum: Sum,
    provider: Option<String>,
    /// Requests per billing class: the row's class is the one with the most.
    billing: BTreeMap<Billing, u64>,
    project: Option<String>,
    models: BTreeSet<String>,
    last_ms: i64,
}

/// The pieces of a summary, before they are put in order.
struct Fold {
    group: UsageGroup,
    unit: SeriesUnit,
    total: Sum,
    billing: BTreeMap<Billing, Sum>,
    rows: HashMap<String, RowAcc>,
    series: BTreeMap<String, Sum>,
    /// With `series_by`: each group's sums over the range, and per point.
    stack: Option<SeriesBy>,
    groups: HashMap<String, Sum>,
    stacks: HashMap<String, HashMap<String, Sum>>,
}

impl Fold {
    fn new(group: UsageGroup, unit: SeriesUnit, from: &str, to: &str) -> io::Result<Fold> {
        let mut series = BTreeMap::new();
        let (a, b) = (date(from)?, date(to)?);
        let mut d = a;
        while d <= b {
            if unit == SeriesUnit::Hour {
                for h in 0..24 {
                    series.insert(format!("{d}T{h:02}"), Sum::default());
                }
            } else {
                series.entry(unit_key(unit, d)).or_insert_with(Sum::default);
            }
            d = add_days(d, 1);
        }
        Ok(Fold {
            group,
            unit,
            total: Sum::default(),
            billing: BTreeMap::new(),
            rows: HashMap::new(),
            series,
            stack: None,
            groups: HashMap::new(),
            stacks: HashMap::new(),
        })
    }

    /// Fold in a bucket of `day`; its bar is `point` (an hour's key), else the day's.
    fn add(&mut self, day: &str, point: Option<&str>, b: &Bucket, now: Option<&Now>, p: &Priced) {
        self.total.add(b, now, p);
        self.billing.entry(b.billing).or_default().add(b, now, p);
        let point = match point {
            Some(k) => Some(k.to_string()),
            None => date(day).ok().map(|d| unit_key(self.unit, d)),
        };
        if let Some(point) = point {
            self.series.entry(point.clone()).or_default().add(b, now, p);
            if let Some(by) = self.stack {
                let key = stack_key(by, b);
                self.groups.entry(key.clone()).or_default().add(b, now, p);
                self.stacks
                    .entry(point)
                    .or_default()
                    .entry(key)
                    .or_default()
                    .add(b, now, p);
            }
        }
        let key = match self.group {
            UsageGroup::Day => day.to_string(),
            UsageGroup::Week => date(day).map(week_key).unwrap_or_else(|_| day.to_string()),
            UsageGroup::Month => month_of(day).to_string(),
            UsageGroup::Project => b.project.clone(),
            UsageGroup::Model => format!("{}/{}", b.provider, b.model),
            UsageGroup::Provider => b.provider.clone(),
            UsageGroup::Kind => b.kind.as_str().to_string(),
            UsageGroup::Session => b.session.clone(),
        };
        let row = self.rows.entry(key).or_default();
        row.sum.add(b, now, p);
        *row.billing.entry(b.billing).or_default() += b.requests;
        if self.group == UsageGroup::Model {
            row.provider = Some(b.provider.clone());
        }
        if self.group == UsageGroup::Session {
            if row.project.is_none() && !b.project.is_empty() {
                row.project = Some(b.project.clone());
            }
            row.models.insert(format!("{}/{}", b.provider, b.model));
            row.last_ms = row.last_ms.max(b.last_ms);
        }
    }

    fn row(&self, key: &str, acc: &RowAcc, reprice: bool) -> UsageRow {
        let g = self.group;
        let label = match g {
            UsageGroup::Day => day_label(key),
            UsageGroup::Week => acc_week_label(key),
            UsageGroup::Month => month_label(key),
            UsageGroup::Project => folder_name(key),
            UsageGroup::Model => key.split_once('/').map_or(key, |(_, m)| m).to_string(),
            UsageGroup::Provider => key.to_string(),
            UsageGroup::Kind => kind_label(kind_of(key)).to_string(),
            UsageGroup::Session if key.is_empty() => "Without a session".into(),
            UsageGroup::Session => key.to_string(),
        };
        let billing = matches!(g, UsageGroup::Model | UsageGroup::Provider)
            .then(|| {
                acc.billing
                    .iter()
                    .max_by_key(|(b, n)| (**n, std::cmp::Reverse(**b)))
                    .map(|(b, _)| *b)
            })
            .flatten();
        let session = g == UsageGroup::Session;
        UsageRow {
            key: key.to_string(),
            label,
            provider: acc.provider.clone(),
            billing,
            project: acc.project.clone().filter(|_| session),
            project_id: None,
            models: session.then(|| acc.models.iter().cloned().collect()),
            last_ms: session.then_some(acc.last_ms),
            has_log: None,
            totals: acc.sum.totals(reprice),
        }
    }
}

/// The label of a week row, from its key's Monday.
fn acc_week_label(key: &str) -> String {
    let monday = key
        .split_once("-W")
        .and_then(|(y, w)| Some((y.parse::<i16>().ok()?, w.parse::<i8>().ok()?)))
        .and_then(|(y, w)| jiff::civil::ISOWeekDate::new(y, w, jiff::civil::Weekday::Monday).ok())
        .map(|w| w.date().to_string());
    monday.map_or_else(|| key.to_string(), |m| week_label(&m))
}

/// The group a bucket is stacked in.
fn stack_key(by: SeriesBy, b: &Bucket) -> String {
    match by {
        SeriesBy::Model => format!("{}/{}", b.provider, b.model),
        SeriesBy::Project => b.project.clone(),
        SeriesBy::Kind => b.kind.as_str().to_string(),
    }
}

fn stack_label(by: SeriesBy, key: &str) -> String {
    match by {
        SeriesBy::Model => key.split_once('/').map_or(key, |(_, m)| m).to_string(),
        SeriesBy::Project => folder_name(key),
        SeriesBy::Kind => kind_label(kind_of(key)).to_string(),
    }
}

/// The hour key of a record, `2026-11-29T09`: its day and its local hour.
fn hour_key(r: &UsageRecord) -> String {
    let hour = jiff::Timestamp::from_millisecond(r.at_ms)
        .map(|t| jiff::tz::TimeZone::system().to_datetime(t).hour())
        .unwrap_or(0);
    format!("{}T{hour:02}", r.day)
}

fn kind_of(key: &str) -> UsageKind {
    serde_json::from_value(serde_json::Value::String(key.to_string())).unwrap_or(UsageKind::Unknown)
}

fn unit_key(unit: SeriesUnit, d: jiff::civil::Date) -> String {
    match unit {
        // Hours are keyed by each record's hour ([`hour_key`]); a day stands for them here.
        SeriesUnit::Hour | SeriesUnit::Day => d.to_string(),
        SeriesUnit::Week => week_key(d),
        SeriesUnit::Month => d.to_string()[..7].to_string(),
    }
}

// ---------------------------------------------------------------------------------------
// Summary

pub(super) fn summary(
    store: &Store,
    q: &UsageQuery,
    book: &PriceBook,
    today: &str,
) -> io::Result<UsageSummary> {
    let dir = store.dir();
    let all = rollup::months(&dir)?;
    let first = || {
        store
            .with_months(&all, |m| {
                m.iter().find_map(|i| i.first_day().map(str::to_string))
            })
            .ok()
            .flatten()
    };
    let (from, to) = span(q, today, first)?;
    let days = days_in(date(&from)?, date(&to)?);
    if q.reprice && days > REPRICE_DAYS {
        return Err(invalid(format!(
            "today's prices cover at most {REPRICE_DAYS} days; this range has {days}"
        )));
    }
    let unit = match q.unit {
        Some(SeriesUnit::Hour) if days > HOUR_DAYS => {
            return Err(invalid(format!(
                "hours need a range of at most {HOUR_DAYS} days"
            )));
        }
        Some(SeriesUnit::Day) if days > DAY_DAYS => {
            return Err(invalid(format!(
                "days need a range of at most {DAY_DAYS} days"
            )));
        }
        Some(u) => u,
        None => series_unit(days),
    };
    let hourly = unit == SeriesUnit::Hour;
    let months = months_of(&all, &from, &to);
    let filter = Filter::new(
        &from,
        &to,
        q.project.as_deref(),
        q.provider.as_deref(),
        q.model.as_deref(),
        q.kind,
        q.session.as_ref().map(|s| s.0.as_str()),
    );
    let mut fold = Fold::new(q.group, unit, &from, &to)?;
    fold.stack = q.series_by;
    let mut pricer = Pricer::new(book, &store.paths);
    let skipped = if q.reprice || hourly {
        // The indexes still say how many lines were skipped, and keep the ledgers caught up.
        let skipped = store.with_months(&months, |m| m.iter().map(|i| i.skipped).sum::<u64>())?;
        let book = q.reprice.then_some(book);
        scan_fold(
            store,
            &months,
            &filter,
            book,
            hourly,
            &mut pricer,
            &mut fold,
        )?;
        skipped
    } else {
        store.with_months(&months, |m| {
            for idx in m {
                for (day, buckets) in &idx.days {
                    for b in buckets.iter().filter(|b| filter.bucket(day, b)) {
                        fold.add(day, None, b, None, &pricer.of(b));
                    }
                }
            }
            m.iter().map(|i| i.skipped).sum::<u64>()
        })?
    };
    Ok(finish(store, q, book, from, to, fold, skipped))
}

fn finish(
    store: &Store,
    q: &UsageQuery,
    book: &PriceBook,
    from: String,
    to: String,
    fold: Fold,
    skipped: u64,
) -> UsageSummary {
    let reprice = q.reprice;
    let mut rows: Vec<UsageRow> = fold
        .rows
        .iter()
        .map(|(k, acc)| fold.row(k, acc, reprice))
        .collect();
    let by_time = matches!(
        q.group,
        UsageGroup::Day | UsageGroup::Week | UsageGroup::Month
    );
    if by_time {
        rows.sort_by(|a, b| a.key.cmp(&b.key));
    } else {
        rows.sort_by(|a, b| {
            let cost = |r: &UsageRow| r.totals.cost_usd.unwrap_or(0.0);
            cost(b)
                .total_cmp(&cost(a))
                .then(b.totals.requests.cmp(&a.totals.requests))
                .then(a.key.cmp(&b.key))
        });
    }
    let mut more_rows = None;
    if let Some(limit) = q.limit.map(|l| l as usize)
        && rows.len() > limit
    {
        more_rows = Some((rows.len() - limit) as u64);
        if by_time {
            // The newest ones.
            rows.drain(..rows.len() - limit);
        } else {
            rows.truncate(limit);
        }
    }
    // The five largest groups, then the rest.
    let mut series_groups: Vec<SeriesGroup> = Vec::new();
    let mut slots: HashMap<&str, usize> = HashMap::new();
    if let Some(by) = fold.stack {
        let mut ranked: Vec<(&String, &Sum)> = fold.groups.iter().collect();
        let worth = |s: &Sum| s.cost.unwrap_or(0.0) + s.api.unwrap_or(0.0);
        ranked.sort_by(|a, b| {
            worth(b.1)
                .total_cmp(&worth(a.1))
                .then(b.1.tokens().cmp(&a.1.tokens()))
                .then(a.0.cmp(b.0))
        });
        let mut other = Sum::default();
        let mut more = false;
        for (i, (k, sum)) in ranked.into_iter().enumerate() {
            if i < SERIES_GROUPS {
                slots.insert(k.as_str(), i);
                series_groups.push(SeriesGroup {
                    key: k.clone(),
                    label: stack_label(by, k),
                    totals: sum.totals(reprice),
                });
            } else {
                more = true;
                slots.insert(k.as_str(), SERIES_GROUPS);
                other.absorb(sum);
            }
        }
        if more {
            series_groups.push(SeriesGroup {
                key: OTHER_GROUP.into(),
                label: "Other".into(),
                totals: other.totals(reprice),
            });
        }
    }
    let point_groups = |key: &str| -> Vec<UsageTotals> {
        if series_groups.is_empty() {
            return Vec::new();
        }
        let mut sums = vec![Sum::default(); series_groups.len()];
        if let Some(by_group) = fold.stacks.get(key) {
            for (g, sum) in by_group {
                if let Some(&i) = slots.get(g.as_str()) {
                    sums[i].absorb(sum);
                }
            }
        }
        sums.iter().map(|s| s.totals(reprice)).collect()
    };
    UsageSummary {
        from,
        to,
        group: q.group,
        series_unit: fold.unit,
        imported: store.imported(),
        prices: book.info(),
        total: fold.total.totals(reprice),
        billing: fold
            .billing
            .iter()
            .filter(|(_, s)| s.requests > 0)
            .map(|(b, s)| BillingTotals {
                billing: *b,
                totals: s.totals(reprice),
            })
            .collect(),
        rows,
        more_rows,
        series: fold
            .series
            .iter()
            .map(|(k, s)| UsagePoint {
                key: k.clone(),
                totals: s.totals(reprice),
                groups: point_groups(k),
            })
            .collect(),
        skipped: (skipped > 0).then_some(skipped),
        cache_misses: fold.total.miss_rows(),
        series_groups,
    }
}

/// A day's (or an hour's) buckets, with their prices today when asked for.
type Buckets = Vec<(Bucket, Option<Now>)>;

/// Fold in each record of `months` that passes `filter` from the ledgers themselves:
/// with `book`, priced again with today's prices (`reprice`); with `hourly`, each in the
/// bar of its hour.
fn scan_fold(
    store: &Store,
    months: &[String],
    filter: &Filter,
    book: Option<&PriceBook>,
    hourly: bool,
    pricer: &mut Pricer,
    fold: &mut Fold,
) -> io::Result<()> {
    let cfg = book.map(|_| crate::config::load_user(&store.paths).unwrap_or_default());
    let mut rates: HashMap<(String, String, Option<String>, Billing), Option<low_types::Rate>> =
        HashMap::new();
    let dir = store.dir();
    for m in months {
        // Fold per day (and hour) and bucket first, so a row's buckets add up as from the
        // indexes; turns are counted per session within the month, as the indexes do.
        let mut days: BTreeMap<(String, Option<String>), Buckets> = BTreeMap::new();
        let mut last_turn: HashMap<String, Option<u32>> = HashMap::new();
        let read = scan(&ledger_path(&dir, m), |_, r| {
            let turned = match &r.session {
                Some(s) => {
                    super::rollup::starts_turn(last_turn.entry(s.0.clone()).or_default(), &r)
                }
                None => false,
            };
            if !filter.record(&r) {
                return;
            }
            let now = match (book, cfg.as_ref()) {
                (Some(book), Some(cfg)) => {
                    let key = (
                        r.provider.clone(),
                        r.model.clone(),
                        r.served.clone(),
                        r.billing,
                    );
                    let rate = rates.entry(key).or_insert_with(|| match r.billing {
                        Billing::Metered => {
                            let ty = crate::settings::provider_kind(cfg, &r.provider);
                            book.rate(&r.provider, ty, &r.model, r.served.as_deref())
                        }
                        Billing::Plan => book.api_equiv(&r.model, r.served.as_deref()),
                        Billing::Local => None,
                    });
                    let cost = rate.as_ref().and_then(|rate| rate.cost(&r.usage));
                    Some(match r.billing {
                        Billing::Metered => Now {
                            cost,
                            api: None,
                            unpriced: if cost.is_none() {
                                u64::from(r.requests)
                            } else {
                                0
                            },
                        },
                        Billing::Plan => Now {
                            cost: None,
                            api: cost,
                            unpriced: 0,
                        },
                        Billing::Local => Now::default(),
                    })
                }
                _ => None,
            };
            let point = hourly.then(|| hour_key(&r));
            let day = days.entry((r.day.clone(), point)).or_default();
            match day.iter_mut().find(|(b, _)| b.holds(&r)) {
                Some((b, n)) => {
                    b.add(&r);
                    b.turns += u64::from(turned);
                    if let (Some(n), Some(now)) = (n.as_mut(), now.as_ref()) {
                        n.add(now);
                    }
                }
                None => {
                    let mut b = Bucket::of(&r);
                    b.add(&r);
                    b.turns += u64::from(turned);
                    day.push((b, now));
                }
            }
        })?;
        store.ledger_bytes.fetch_add(read, Ordering::Relaxed);
        for ((day, point), buckets) in &days {
            for (b, now) in buckets {
                fold.add(day, point.as_deref(), b, now.as_ref(), &pricer.of(b));
            }
        }
    }
    Ok(())
}

/// Every record of the ledger at `path` with the byte offset of its line, in order; lines
/// that do not parse are passed over. Returns the bytes read. A missing ledger is empty.
pub(super) fn scan(path: &Path, mut f: impl FnMut(u64, UsageRecord)) -> io::Result<u64> {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    let mut rd = io::BufReader::with_capacity(64 * 1024, file);
    let mut line = Vec::new();
    let mut at = 0u64;
    loop {
        line.clear();
        let n = rd.read_until(b'\n', &mut line)?;
        if n == 0 || line.last() != Some(&b'\n') {
            return Ok(at + n as u64);
        }
        if let Some(r) = std::str::from_utf8(&line[..n - 1])
            .ok()
            .and_then(parse_line)
        {
            f(at, r);
        }
        at += n as u64;
    }
}

// ---------------------------------------------------------------------------------------
// Records

/// Where a record sits: newest first is the largest first.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Place {
    at_ms: i64,
    month: String,
    offset: u64,
}

impl Place {
    fn cursor(&self) -> String {
        format!(
            "c{}-{}-{}",
            self.at_ms,
            self.month.replace('-', ""),
            self.offset
        )
    }

    fn parse(s: &str) -> io::Result<Place> {
        let bad = || invalid(format!("`{s}` is not a cursor of usage.records"));
        let rest = s.strip_prefix('c').ok_or_else(bad)?;
        let mut parts = rest.splitn(3, '-');
        let at_ms = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
        let month = parts.next().filter(|m| m.len() == 6).ok_or_else(bad)?;
        let offset = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
        Ok(Place {
            at_ms,
            month: format!("{}-{}", &month[..4], &month[4..]),
            offset,
        })
    }
}

/// Whether a record passes `q`'s filters (its dates as given, `YYYY-MM-DD`).
pub(super) fn records_filter(q: &UsageRecordsQuery) -> impl Fn(&UsageRecord) -> bool + '_ {
    let f = Filter::new(
        q.from.as_deref().unwrap_or("0000-01-01"),
        q.to.as_deref().unwrap_or("9999-12-31"),
        q.project.as_deref(),
        q.provider.as_deref(),
        q.model.as_deref(),
        q.kind,
        q.session.as_ref().map(|s| s.0.as_str()),
    );
    move |r| f.record(r)
}

pub(super) fn records(store: &Store, q: &UsageRecordsQuery) -> io::Result<UsagePage> {
    let limit = match q.limit {
        0 => PAGE,
        n => n.min(PAGE_MAX),
    } as usize;
    let before = q.before.as_deref().map(Place::parse).transpose()?;
    let from = q
        .from
        .as_deref()
        .map(date)
        .transpose()?
        .map(|d| d.to_string());
    let to =
        q.to.as_deref()
            .map(date)
            .transpose()?
            .map(|d| d.to_string());
    let (from, to) = (
        from.unwrap_or_else(|| "0000-01-01".into()),
        to.unwrap_or_else(|| "9999-12-31".into()),
    );
    let filter = Filter::new(
        &from,
        &to,
        q.project.as_deref(),
        q.provider.as_deref(),
        q.model.as_deref(),
        q.kind,
        q.session.as_ref().map(|s| s.0.as_str()),
    );
    let dir = store.dir();
    let all = months_of(&rollup::months(&dir)?, &from, &to);
    // The months that hold a matching record, by their buckets; and the session's row.
    let (mut months, session) = store.with_months(&all, |m| {
        let months: Vec<String> = m
            .iter()
            .filter(|i| {
                i.days
                    .iter()
                    .any(|(d, bs)| bs.iter().any(|b| filter.bucket(d, b)))
            })
            .map(|i| i.month.clone())
            .collect();
        let session = q.session.as_ref().map(|s| {
            let mut fold = Fold {
                group: UsageGroup::Session,
                unit: SeriesUnit::Day,
                total: Sum::default(),
                billing: BTreeMap::new(),
                rows: HashMap::new(),
                series: BTreeMap::new(),
                stack: None,
                groups: HashMap::new(),
                stacks: HashMap::new(),
            };
            for i in m {
                for (d, bs) in &i.days {
                    for b in bs.iter().filter(|b| b.session == s.0) {
                        fold.add(d, None, b, None, &Priced::default());
                    }
                }
            }
            fold.rows.get(&s.0).map(|acc| fold.row(&s.0, acc, false))
        });
        (months, session.flatten())
    })?;
    if let Some(b) = &before {
        months.retain(|m| *m <= b.month);
    }
    let mut got: Vec<(Place, UsageRecord)> = Vec::new();
    while let Some(m) = months.pop() {
        let read = scan(&ledger_path(&dir, &m), |offset, r| {
            if !filter.record(&r) {
                return;
            }
            let place = Place {
                at_ms: r.at_ms,
                month: m.clone(),
                offset,
            };
            if before.as_ref().is_none_or(|b| place < *b) {
                got.push((place, r));
            }
        })?;
        store.ledger_bytes.fetch_add(read, Ordering::Relaxed);
        if got.len() > limit {
            break;
        }
    }
    got.sort_by(|a, b| b.0.cmp(&a.0));
    let more = got.len() > limit || !months.is_empty();
    got.truncate(limit);
    let next = more.then(|| got.last().map(|(p, _)| p.cursor())).flatten();
    Ok(UsagePage {
        more: more && next.is_some(),
        next,
        records: got.into_iter().map(|(_, r)| r).collect(),
        session,
    })
}
