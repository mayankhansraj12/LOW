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
    Billing, BillingTotals, SeriesUnit, UsageGroup, UsageKind, UsagePage, UsagePoint, UsageQuery,
    UsageRange, UsageRecord, UsageRecordsQuery, UsageRow, UsageSummary, UsageTotals,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{self, BufRead};
use std::path::Path;
use std::sync::atomic::Ordering;

/// The longest range "Current prices" prices again.
pub(super) const REPRICE_DAYS: i64 = 366;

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
}

impl Sum {
    fn add(&mut self, b: &Bucket, now: Option<&Now>) {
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
    }

    fn totals(&self, reprice: bool) -> UsageTotals {
        let count = |n: u64| (n > 0).then_some(n);
        let now = self.now.clone().unwrap_or_default();
        UsageTotals {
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
            // Seam S3: the CORE lane sums these (plan-frontier 5.3).
            cache_expect: None,
            saved_usd: None,
            ttft_ms: None,
            out_tps: None,
        }
    }
}

/// Dollars without the noise of adding floats: to a billionth.
pub(super) fn money(v: f64) -> f64 {
    (v * 1e9).round() / 1e9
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
}

impl Fold {
    fn new(group: UsageGroup, unit: SeriesUnit, from: &str, to: &str) -> io::Result<Fold> {
        let mut series = BTreeMap::new();
        let (a, b) = (date(from)?, date(to)?);
        let mut d = a;
        while d <= b {
            series.entry(unit_key(unit, d)).or_insert_with(Sum::default);
            d = add_days(d, 1);
        }
        Ok(Fold {
            group,
            unit,
            total: Sum::default(),
            billing: BTreeMap::new(),
            rows: HashMap::new(),
            series,
        })
    }

    fn add(&mut self, day: &str, b: &Bucket, now: Option<&Now>) {
        self.total.add(b, now);
        self.billing.entry(b.billing).or_default().add(b, now);
        if let Ok(d) = date(day) {
            self.series
                .entry(unit_key(self.unit, d))
                .or_default()
                .add(b, now);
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
        row.sum.add(b, now);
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

fn kind_of(key: &str) -> UsageKind {
    serde_json::from_value(serde_json::Value::String(key.to_string())).unwrap_or(UsageKind::Unknown)
}

fn unit_key(unit: SeriesUnit, d: jiff::civil::Date) -> String {
    match unit {
        // Seam S3: hours are the CORE lane's (`UsageQuery::unit`); never chosen yet.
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
    let unit = series_unit(days);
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
    let skipped = if q.reprice {
        // The indexes still say how many lines were skipped, and keep the ledgers caught up.
        let skipped = store.with_months(&months, |m| m.iter().map(|i| i.skipped).sum::<u64>())?;
        reprice(store, &months, &filter, book, &mut fold)?;
        skipped
    } else {
        store.with_months(&months, |m| {
            for idx in m {
                for (day, buckets) in &idx.days {
                    for b in buckets.iter().filter(|b| filter.bucket(day, b)) {
                        fold.add(day, b, None);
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
                groups: Vec::new(),
            })
            .collect(),
        skipped: (skipped > 0).then_some(skipped),
        // Seam S3: the CORE lane fills these (`UsageQuery::series_by`, the cache health).
        series_groups: Vec::new(),
        cache_misses: Vec::new(),
    }
}

/// Price each record of `months` that passes `filter` with today's book, and fold it in.
fn reprice(
    store: &Store,
    months: &[String],
    filter: &Filter,
    book: &PriceBook,
    fold: &mut Fold,
) -> io::Result<()> {
    let cfg = crate::config::load_user(&store.paths).unwrap_or_default();
    let mut rates: HashMap<(String, String, Option<String>, Billing), Option<low_types::Rate>> =
        HashMap::new();
    let dir = store.dir();
    for m in months {
        // Fold per day and bucket first, so a row's buckets add up as without `reprice`.
        let mut days: BTreeMap<String, Vec<(Bucket, Now)>> = BTreeMap::new();
        let read = scan(&ledger_path(&dir, m), |_, r| {
            if !filter.record(&r) {
                return;
            }
            let key = (
                r.provider.clone(),
                r.model.clone(),
                r.served.clone(),
                r.billing,
            );
            let rate = rates.entry(key).or_insert_with(|| match r.billing {
                Billing::Metered => {
                    let ty = crate::settings::provider_kind(&cfg, &r.provider);
                    book.rate(&r.provider, ty, &r.model, r.served.as_deref())
                }
                Billing::Plan => book.api_equiv(&r.model, r.served.as_deref()),
                Billing::Local => None,
            });
            let cost = rate.as_ref().and_then(|rate| rate.cost(&r.usage));
            let now = match r.billing {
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
            };
            let day = days.entry(r.day.clone()).or_default();
            match day.iter_mut().find(|(b, _)| b.holds(&r)) {
                Some((b, n)) => {
                    b.add(&r);
                    n.add(&now);
                }
                None => {
                    let mut b = Bucket::of(&r);
                    b.add(&r);
                    day.push((b, now));
                }
            }
        })?;
        store.ledger_bytes.fetch_add(read, Ordering::Relaxed);
        for (day, buckets) in &days {
            for (b, now) in buckets {
                fold.add(day, b, Some(now));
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
            };
            for i in m {
                for (d, bs) in &i.days {
                    for b in bs.iter().filter(|b| b.session == s.0) {
                        fold.add(d, b, None);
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
