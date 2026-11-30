//! The words of cost and usage (ui-spec.md 7.9, 6.13; plan sections 2.3, 4.4 and 9),
//! shared by the TUI, the egui app and, mirrored, the Mac app, and checked against
//! `tests/fixtures/ui/usage-format.json`. Also the Usage screen's chart geometry: whole
//! points, cached by the page, drawn as flat rectangles.
//!
//! Who pays decides the words: a metered model's cost ("$0.042"), "no price" for metered
//! requests without one, "Included in your ChatGPT plan" for a ChatGPT plan (with what it
//! would have cost at API prices, never added to a cost), "Local" for a model on this
//! computer or a local server.

use crate::format;
use low_types::{
    Billing, OTHER_GROUP, Rate, SeriesGroup, SeriesUnit, SessionStats, UsageKind, UsagePoint,
    UsageRecord, UsageSummary, UsageTotals,
};
use std::collections::BTreeSet;

/// "Included in your ChatGPT plan": the plan's long form.
pub const PLAN: &str = "Included in your ChatGPT plan";
/// The plan in a status line or a table cell.
pub const PLAN_SHORT: &str = "ChatGPT plan";
/// A model on this computer or a local server.
pub const LOCAL: &str = "Local";
/// A metered request without a price, in a cell or the status line.
pub const NO_PRICE: &str = "no price";
/// The inspector's words when the model has no price.
pub const NO_PRICE_MODEL: &str = "No price for this model";
/// "Check for latest prices" while this build has no prices address.
pub const NOT_CONFIGURED: &str = "Price updates are not set up in this build.";
/// Tokens of requests whose provider did not report them.
pub const NOT_REPORTED: &str = "not reported";
/// The tooltip of the "Approximate" chip.
pub const APPROX_TIP: &str =
    "From sessions saved before LOW kept each request. Totals per turn; the day is the session's.";
/// The failed state.
pub const FAILED: &str = "Could not read the usage history.";
/// How old prices may get before the page says they may have changed, in days.
pub const STALE_DAYS: i64 = 180;

/// A session's cost, as the status line and the inspector word it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostWords {
    /// The status line's right side; `None`: show the speeds, as for a local model.
    pub status: Option<String>,
    /// The inspector's "This session › Cost"; `None`: no cost row.
    pub inspector: Option<String>,
}

/// How a session's cost reads, by who pays (`billing`; `None` from an older host) and the
/// price its requests are costed at.
///
/// - Local: the speeds in the status line, "Local" in the inspector.
/// - A ChatGPT plan: "ChatGPT plan", and "Included in your ChatGPT plan".
/// - Metered: the cost, with " +" (status) or " · 3 requests have no price" (inspector)
///   when some requests had none; "no price" and "No price for this model" when none had
///   one, or the model has no price and nothing was spent yet.
/// - An older host: the cost when there is one, as before.
pub fn session_cost(
    stats: &SessionStats,
    billing: Option<Billing>,
    rate: Option<&Rate>,
) -> CostWords {
    let cost = stats.cost_usd;
    let money = || format::money(cost);
    match billing {
        Some(Billing::Local) => CostWords {
            status: None,
            inspector: Some(LOCAL.into()),
        },
        Some(Billing::Plan) => CostWords {
            status: Some(PLAN_SHORT.into()),
            inspector: Some(PLAN.into()),
        },
        Some(Billing::Metered) => {
            let unpriced = u64::from(stats.unpriced);
            let none = cost <= 0.0 && (unpriced > 0 || rate.is_none());
            if none {
                CostWords {
                    status: Some(NO_PRICE.into()),
                    inspector: Some(NO_PRICE_MODEL.into()),
                }
            } else if unpriced > 0 {
                CostWords {
                    status: Some(format!("{} +", money())),
                    inspector: Some(format!("{} · {}", money(), have_no_price(unpriced))),
                }
            } else {
                CostWords {
                    status: Some(money()),
                    inspector: Some(money()),
                }
            }
        }
        None => CostWords {
            status: (cost > 0.0).then(money),
            inspector: Some(money()),
        },
    }
}

/// "12 requests have no price", "1 request has no price".
pub fn have_no_price(n: u64) -> String {
    if n == 1 {
        "1 request has no price".into()
    } else {
        format!("{} requests have no price", format::count(n))
    }
}

/// A cost in a table cell and in a sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CostCell {
    /// "$7.41", "$2.45 +", "no price", "Plan · ~$0.548", "ChatGPT plan", "Local".
    pub cell: String,
    /// "$2.45 · 12 requests have no price", "Included in your ChatGPT plan · about $0.548
    /// at API prices", …
    pub long: String,
}

/// The Cost cell of a row (or a total) by who paid for it, at the prices it was recorded
/// with. `billing` is `None` for a row that mixes classes (a day, a project): it reads as
/// what it holds.
pub fn cost_cell(billing: Option<Billing>, t: &UsageTotals) -> CostCell {
    cost_words(billing, t.cost_usd, t.unpriced, t.api_equiv_usd, t.requests)
}

/// The same at today's prices (`reprice`), when the summary has them; else as recorded.
pub fn cost_cell_now(billing: Option<Billing>, t: &UsageTotals) -> CostCell {
    if t.cost_now_usd.is_none() && t.unpriced_now.is_none() && t.api_equiv_now_usd.is_none() {
        return cost_cell(billing, t);
    }
    cost_words(
        billing,
        t.cost_now_usd,
        t.unpriced_now,
        t.api_equiv_now_usd,
        t.requests,
    )
}

fn cost_words(
    billing: Option<Billing>,
    cost: Option<f64>,
    unpriced: Option<u64>,
    api: Option<f64>,
    requests: u64,
) -> CostCell {
    let unpriced = unpriced.unwrap_or(0);
    let plan = |api: Option<f64>| match api {
        Some(a) => CostCell {
            cell: format!("Plan · ~{}", format::money(a)),
            long: format!("{PLAN} · about {} at API prices", format::money(a)),
        },
        None => CostCell {
            cell: PLAN_SHORT.into(),
            long: PLAN.into(),
        },
    };
    let metered = |cost: f64| {
        if unpriced > 0 {
            CostCell {
                cell: format!("{} +", format::money(cost)),
                long: format!("{} · {}", format::money(cost), have_no_price(unpriced)),
            }
        } else {
            let m = format::money(cost);
            CostCell {
                cell: m.clone(),
                long: m,
            }
        }
    };
    let none = || CostCell {
        cell: NO_PRICE.into(),
        long: NO_PRICE_MODEL.into(),
    };
    let local = || CostCell {
        cell: LOCAL.into(),
        long: LOCAL.into(),
    };
    match billing {
        Some(Billing::Local) => local(),
        Some(Billing::Plan) => plan(api),
        Some(Billing::Metered) => match cost {
            Some(c) => metered(c),
            None if unpriced > 0 => none(),
            None => metered(0.0),
        },
        // A row of several classes: its cost, else what it holds.
        None => match cost {
            Some(c) => metered(c),
            None if unpriced > 0 => none(),
            None if api.is_some() => plan(api),
            None if requests > 0 => local(),
            None => metered(0.0),
        },
    }
}

/// The size of a bar for a range of `days` days: days up to 92, ISO weeks up to two years
/// (730 days), then months.
pub fn series_unit(days: u32) -> SeriesUnit {
    match days {
        0..=92 => SeriesUnit::Day,
        93..=730 => SeriesUnit::Week,
        _ => SeriesUnit::Month,
    }
}

// ---------------------------------------------------------------------------------------
// Numbers

/// Tokens as 7.9 says, and as it says thousands, millions: one decimal and M from a
/// million (`5.9M`, `12.3M`, a decimal of 0 dropped: `2M`), none from 100 million (`128M`).
pub fn tokens(n: u64) -> String {
    if n < 1_000_000 {
        return format::tokens(n);
    }
    let tenths = (n + 50_000) / 100_000;
    if tenths >= 1000 {
        format!("{}M", (n + 500_000) / 1_000_000)
    } else if tenths.is_multiple_of(10) {
        format!("{}M", tenths / 10)
    } else {
        format!("{}.{}M", tenths / 10, tenths % 10)
    }
}

/// Time spent on requests: `45 s`, `58 min`, `1 h 27 min`, `2 h`.
pub fn duration(ms: u64) -> String {
    let secs = (ms + 500) / 1000;
    if secs < 60 {
        return format!("{secs} s");
    }
    let minutes = (secs + 30) / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

// ---------------------------------------------------------------------------------------
// Dates (local calendar days, `YYYY-MM-DD`, as the ledger keeps them)

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(n: i64) -> (i64, u32, u32) {
    let z = n + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// A day's number (days since 1970-01-01), from `YYYY-MM-DD`.
pub fn day_number(day: &str) -> Option<i64> {
    let mut it = day.get(..10)?.splitn(3, '-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then(|| days_from_civil(y, m, d))
}

/// `YYYY-MM-DD` of a day's number.
pub fn day_of_number(n: i64) -> String {
    let (y, m, d) = civil_from_days(n);
    format!("{y:04}-{m:02}-{d:02}")
}

/// How many days from `from` to `to`, both included.
pub fn days_in(from: &str, to: &str) -> Option<u32> {
    let (a, b) = (day_number(from)?, day_number(to)?);
    u32::try_from(b - a + 1).ok()
}

/// "29 Nov 2026".
pub fn date_long(day: &str) -> String {
    match day_number(day) {
        Some(n) => {
            let (y, m, d) = civil_from_days(n);
            format!("{d} {} {y}", MONTHS[m as usize - 1])
        }
        None => day.to_string(),
    }
}

/// "29 Nov".
pub fn date_short(day: &str) -> String {
    match day_number(day) {
        Some(n) => {
            let (_, m, d) = civil_from_days(n);
            format!("{d} {}", MONTHS[m as usize - 1])
        }
        None => day.to_string(),
    }
}

/// "Wed 25 Nov".
pub fn date_weekday(day: &str) -> String {
    match day_number(day) {
        Some(n) => format!(
            "{} {}",
            WEEKDAYS[(n + 3).rem_euclid(7) as usize],
            date_short(day)
        ),
        None => day.to_string(),
    }
}

/// Today's local date, `YYYY-MM-DD`, from the clock (Unix seconds, seconds east of UTC).
pub fn today(unix: i64, utc_offset: i32) -> String {
    day_of_number((unix + i64::from(utc_offset)).div_euclid(86_400))
}

/// A local time of day, `14:05`, of a Unix time in milliseconds.
pub fn clock_time(at_ms: i64, utc_offset: i32) -> String {
    let secs = at_ms.div_euclid(1000) + i64::from(utc_offset);
    let of_day = secs.rem_euclid(86_400);
    format!("{:02}:{:02}", of_day / 3600, of_day / 60 % 60)
}

/// The first and last days of a bucket of the chart or a Day, Week or Month row:
/// `2026-11-25`, `2026-W48` (ISO week), `2026-11`.
pub fn bucket_days(key: &str) -> Option<(String, String)> {
    if let Some((y, w)) = key.split_once("-W") {
        let (y, w): (i64, i64) = (y.parse().ok()?, w.parse().ok()?);
        let jan4 = days_from_civil(y, 1, 4);
        let monday = jan4 - (jan4 + 3).rem_euclid(7) + 7 * (w - 1);
        return Some((day_of_number(monday), day_of_number(monday + 6)));
    }
    if key.len() == 7 {
        let (y, m): (i64, u32) = (key[..4].parse().ok()?, key[5..].parse().ok()?);
        if !(1..=12).contains(&m) {
            return None;
        }
        let first = days_from_civil(y, m, 1);
        let next = if m == 12 {
            days_from_civil(y + 1, 1, 1)
        } else {
            days_from_civil(y, m + 1, 1)
        };
        return Some((day_of_number(first), day_of_number(next - 1)));
    }
    day_number(key).map(|_| (key[..10].to_string(), key[..10].to_string()))
}

/// A bucket as a sentence names it: "on Wed 25 Nov", "in the week of 23 Nov", "in Nov
/// 2026".
fn bucket_when(key: &str, unit: SeriesUnit) -> String {
    let first = bucket_days(key)
        .map(|(f, _)| f)
        .unwrap_or_else(|| key.into());
    match unit {
        SeriesUnit::Hour => format!("at {} on {}", hour_of(key), date_weekday(&first)),
        SeriesUnit::Day => format!("on {}", date_weekday(&first)),
        SeriesUnit::Week => format!("in the week of {}", date_short(&first)),
        SeriesUnit::Month => format!("in {}", month_name(&first)),
    }
}

/// A bucket as the axis and the tooltip show it: "25 Nov", "23 Nov", "Nov 2026".
pub fn bucket_label(key: &str, unit: SeriesUnit) -> String {
    let first = bucket_days(key)
        .map(|(f, _)| f)
        .unwrap_or_else(|| key.into());
    match unit {
        SeriesUnit::Hour => hour_of(key),
        SeriesUnit::Day | SeriesUnit::Week => date_short(&first),
        SeriesUnit::Month => month_name(&first),
    }
}

/// An hour bucket's time, "09:00", from its key `2026-11-29T09`.
fn hour_of(key: &str) -> String {
    match key.split_once('T') {
        Some((_, h)) if h.len() == 2 => format!("{h}:00"),
        _ => key.to_string(),
    }
}

fn month_name(day: &str) -> String {
    match day_number(day) {
        Some(n) => {
            let (y, m, _) = civil_from_days(n);
            format!("{} {y}", MONTHS[m as usize - 1])
        }
        None => day.to_string(),
    }
}

/// "23 to 29 Nov", "23 Nov to 5 Dec", "23 Dec 2025 to 5 Jan 2026".
pub fn range_words(from: &str, to: &str) -> String {
    let (Some(a), Some(b)) = (day_number(from), day_number(to)) else {
        return format!("{from} to {to}");
    };
    let ((ya, ma, da), (yb, mb, db)) = (civil_from_days(a), civil_from_days(b));
    if a == b {
        date_short(from)
    } else if ya != yb {
        format!("{} to {}", date_long(from), date_long(to))
    } else if ma != mb {
        format!("{} to {}", date_short(from), date_short(to))
    } else {
        format!("{da} to {db} {}", MONTHS[mb as usize - 1])
    }
}

/// The head of the Prices dialog: "Prices as of 29 Nov 2026 (shipped with LOW)", or
/// "(updated 16 Dec 2026)" after a fetch, and past 180 days ". They may have changed."
pub fn prices_as_of(as_of: &str, updated: Option<&str>, today: &str) -> String {
    let source = match updated {
        Some(u) => format!("updated {}", date_long(u)),
        None => "shipped with LOW".into(),
    };
    let mut s = format!("Prices as of {} ({source})", date_long(as_of));
    if let (Some(a), Some(t)) = (day_number(as_of), day_number(today))
        && t - a > STALE_DAYS
    {
        s.push_str(". They may have changed.");
    }
    s
}

/// The page's foot.
pub fn estimate_foot(as_of: &str) -> String {
    format!(
        "Costs are estimates from list prices as of {}. Your provider's invoice is what you pay. Usage is kept on this computer.",
        date_long(as_of)
    )
}

/// What "Check for latest prices" found: "3 prices changed, 2 added.", "The prices are
/// up to date."
pub fn prices_updated(u: &low_types::PricesUpdated) -> String {
    let mut parts = Vec::new();
    let n = |k: u32, one: &str, many: &str| {
        if k == 1 {
            format!("1 {one}")
        } else {
            format!("{k} {many}")
        }
    };
    if u.changed > 0 {
        parts.push(n(u.changed, "price changed", "prices changed"));
    }
    if u.added > 0 {
        parts.push(format!("{} added", u.added));
    }
    if u.removed > 0 {
        parts.push(format!("{} removed", u.removed));
    }
    if parts.is_empty() {
        "The prices are up to date.".into()
    } else {
        format!("{}.", parts.join(", "))
    }
}

/// A rate as the inspector and the Prices dialog say it: "$4 in / $20 out per million
/// tokens · as of 29 Nov 2026".
pub fn rate_words(r: &Rate) -> String {
    let n = |v: f64| {
        let s = format!("{v:.3}");
        let s = s.trim_end_matches('0').trim_end_matches('.');
        format!("${s}")
    };
    let mut s = format!("{} in / {} out per million tokens", n(r.input), n(r.output));
    if let Some(a) = &r.as_of {
        s.push_str(&format!(" · as of {}", date_long(a)));
    }
    s
}

/// The `[[prices]]` snippet "Add a price…" offers, for a `provider/model` key.
pub fn price_snippet(key: Option<&str>) -> String {
    let (provider, model) = key
        .and_then(|k| k.split_once('/'))
        .unwrap_or(("<provider>", "<model>"));
    format!(
        "[[prices]]\nprovider = \"{provider}\"\nmodel = \"{model}\"\ninput = 0.0    # USD per million tokens\noutput = 0.0\n"
    )
}

// ---------------------------------------------------------------------------------------
// The totals card

/// One of the totals card's five cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TotalCell {
    pub label: &'static str,
    pub value: String,
    /// Under it, in `small` `text_muted`; may be empty.
    pub note: String,
}

/// Cost, Input tokens, Output tokens, Requests, Time.
pub fn total_cells(s: &UsageSummary, reprice: bool) -> [TotalCell; 5] {
    let t = &s.total;
    let cost = if reprice {
        t.cost_now_usd.or(t.cost_usd)
    } else {
        t.cost_usd
    };
    let cost_note = match (reprice, t.cost_now_usd, t.cost_usd) {
        (true, Some(_), Some(was)) => format!("{} recorded", format::money(was)),
        _ => "estimate".into(),
    };
    let reasoning = t.usage.reasoning.unwrap_or(0);
    [
        TotalCell {
            label: "Cost",
            value: format::money(cost.unwrap_or(0.0)),
            note: cost_note,
        },
        TotalCell {
            label: "Input tokens",
            value: tokens(t.usage.prompt_total()),
            note: format!("{} cached", tokens(t.usage.cache_read)),
        },
        TotalCell {
            label: "Output tokens",
            value: tokens(t.usage.output),
            note: if reasoning > 0 {
                format!("{} reasoning", tokens(reasoning))
            } else {
                String::new()
            },
        },
        TotalCell {
            label: "Requests",
            value: format::count(t.requests),
            note: if t.retries > 0 {
                format!("{} retried", format::count(t.retries))
            } else {
                String::new()
            },
        },
        TotalCell {
            label: "Time",
            value: duration(t.wall_ms),
            note: String::new(),
        },
    ]
}

/// Under the Cost cell when a ChatGPT plan was used: "ChatGPT plan: about $0.548 at API
/// prices".
pub fn plan_api_line(s: &UsageSummary, reprice: bool) -> Option<String> {
    let t = s.billing.iter().find(|b| b.billing == Billing::Plan)?;
    let api = if reprice {
        t.totals.api_equiv_now_usd.or(t.totals.api_equiv_usd)
    } else {
        t.totals.api_equiv_usd
    }?;
    Some(format!(
        "{PLAN_SHORT}: about {} at API prices",
        format::money(api)
    ))
}

/// What a class line is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassKind {
    Local,
    Plan,
    NoPrice,
}

/// One line under the cells for each class that has usage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClassLine {
    pub kind: ClassKind,
    /// "Local", "Included in your ChatGPT plan", "12 requests have no price".
    pub name: String,
    /// "1.9M input, 88K output", "124K tokens"; may be empty.
    pub detail: String,
}

/// Local, the plan, then the requests without a price.
pub fn class_lines(s: &UsageSummary) -> Vec<ClassLine> {
    let mut out = Vec::new();
    let rw = |t: &UsageTotals| {
        format!(
            "{} input, {} output",
            tokens(t.usage.prompt_total()),
            tokens(t.usage.output)
        )
    };
    for (billing, kind, name) in [
        (Billing::Local, ClassKind::Local, LOCAL),
        (Billing::Plan, ClassKind::Plan, PLAN),
    ] {
        if let Some(b) = s
            .billing
            .iter()
            .find(|b| b.billing == billing && b.totals.requests > 0)
        {
            out.push(ClassLine {
                kind,
                name: name.into(),
                detail: rw(&b.totals),
            });
        }
    }
    let unpriced = s.total.unpriced.unwrap_or(0);
    if unpriced > 0 {
        // The tokens are known when the rows that hold only unpriced requests hold all.
        let whole: Vec<&UsageTotals> = s
            .rows
            .iter()
            .map(|r| &r.totals)
            .filter(|t| t.unpriced.unwrap_or(0) == t.requests && t.requests > 0)
            .collect();
        let detail = if whole.iter().map(|t| t.requests).sum::<u64>() == unpriced {
            let n: u64 = whole
                .iter()
                .map(|t| t.usage.prompt_total() + t.usage.output)
                .sum();
            format!("{} tokens", tokens(n))
        } else {
            String::new()
        };
        out.push(ClassLine {
            kind: ClassKind::NoPrice,
            name: have_no_price(unpriced),
            detail,
        });
    }
    out
}

/// The model "Add a price…" names (6.13), `provider/model`, when the rows name one: the
/// first none of whose requests has a price, else the first with an unpriced request.
pub fn first_unpriced_model(s: &UsageSummary) -> Option<&str> {
    if s.group != low_types::UsageGroup::Model {
        return None;
    }
    let mut unpriced = s.rows.iter().filter(|r| r.totals.unpriced.unwrap_or(0) > 0);
    let first = unpriced.clone().next();
    unpriced
        .find(|r| r.totals.cost_usd.is_none())
        .or(first)
        .map(|r| r.key.as_str())
}

// ---------------------------------------------------------------------------------------
// The session drill-down

/// A request's kind chip: "Turn 6", "Sub-agent", "Compaction", "Pre-warm", "Benchmark".
pub fn kind_chip(r: &UsageRecord) -> String {
    match r.kind {
        UsageKind::Turn => match r.turn {
            Some(t) => format!("Turn {t}"),
            None => "Turn".into(),
        },
        k => kind_name(k).into(),
    }
}

/// A kind as the kinds picker and a Kind row name it.
pub fn kind_name(k: UsageKind) -> &'static str {
    match k {
        UsageKind::Turn => "Turns",
        UsageKind::SubAgent => "Sub-agent",
        UsageKind::Compaction => "Compaction",
        UsageKind::Prewarm => "Pre-warm",
        UsageKind::Bench => "Benchmark",
        UsageKind::Unknown => "Other",
    }
}

/// A request's input: "1.2K · 48K cached · 900 cache writes".
pub fn record_read(r: &UsageRecord) -> String {
    if r.partial && r.usage.is_empty() {
        return NOT_REPORTED.into();
    }
    let u = &r.usage;
    let mut s = tokens(u.input);
    if u.cache_read > 0 {
        s.push_str(&format!(" · {} cached", tokens(u.cache_read)));
    }
    if u.cache_write > 0 {
        s.push_str(&format!(" · {} cache writes", tokens(u.cache_write)));
    }
    s
}

/// A request's output: "412", "1.9K · 120 reasoning".
pub fn record_written(r: &UsageRecord) -> String {
    if r.partial && r.usage.is_empty() {
        return NOT_REPORTED.into();
    }
    match r.usage.reasoning.filter(|n| *n > 0) {
        Some(n) => format!("{} · {} reasoning", tokens(r.usage.output), tokens(n)),
        None => tokens(r.usage.output),
    }
}

/// How long a request took: "8.4 s · first token 0.9 s".
pub fn record_took(r: &UsageRecord) -> String {
    match r.ttft_ms {
        Some(t) => format!(
            "{} · first token {}",
            format::took(r.wall_ms),
            format::took(t)
        ),
        None => format::took(r.wall_ms),
    }
}

/// A request's cost cell.
pub fn record_cost(r: &UsageRecord) -> CostCell {
    cost_words(
        Some(r.billing),
        r.cost_usd,
        r.unpriced().then_some(u64::from(r.requests.max(1))),
        r.api_equiv_usd,
        u64::from(r.requests),
    )
}

// ---------------------------------------------------------------------------------------
// The chart (plan-frontier 5.3)

/// At most this many rectangles a chart: the bars, the hover column and the crosshair.
pub const CHART_RECTS: usize = 400;
/// The rectangles the chart keeps for the hover column and the crosshair.
const OVERLAY_RECTS: usize = 2;
/// A bar is at most this thick; the rest of its column is air (ui-spec.md 6.13, D2).
pub const BAR_MAX_W: f32 = 40.0;
/// A bar is at least this thick while its column has the room.
pub const BAR_MIN_W: f32 = 6.0;
/// A bar takes this share of its column: `clamp(slot × 0.6, 6, 40)`.
pub const BAR_SHARE: f32 = 0.6;
/// A date under every bar up to this many bars, every nth beyond.
pub const DATED_BARS: usize = 14;
/// The surface gap between the segments of a stack.
pub const SEGMENT_GAP: f32 = 2.0;
/// The rounding of a bar's data end; its baseline end stays square.
pub const BAR_RADIUS: f32 = 4.0;
/// A tile's sparkline has at most this many points.
pub const SPARK_POINTS: usize = 92;
/// A chart of days shows at most this many bars; more days are drawn as weeks or months.
pub const DAY_BARS: usize = 92;

/// What the chart shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChartMetric {
    /// What was billed.
    #[default]
    Cost,
    /// Tokens read and written: from the cache, fresh, written to the cache, output.
    Tokens,
    /// Tokens read from the cache, and what was expected but missed.
    Cache,
    /// Requests.
    Requests,
}

impl ChartMetric {
    pub const ALL: [ChartMetric; 4] = [
        ChartMetric::Cost,
        ChartMetric::Tokens,
        ChartMetric::Cache,
        ChartMetric::Requests,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ChartMetric::Cost => "Cost",
            ChartMetric::Tokens => "Tokens",
            ChartMetric::Cache => "Cache",
            ChartMetric::Requests => "Requests",
        }
    }
}

/// What colours a mark: a slot of the theme's chart series (`[chart.themes.<name>]`), the
/// rest ("Other"), or the warning of a request that missed the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ink {
    Series(u8),
    Other,
    Warning,
}

/// A part of a bar, which decides its colour. The parts of one bar take neighbouring
/// slots bottom up, the only pairs the palette is validated for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarPart {
    /// One bar of cost.
    Cost,
    /// One bar of requests.
    Requests,
    /// Read from the cache; at the bottom.
    Cached,
    /// Fresh input; with Cache, what was expected from the cache and missed.
    Fresh,
    /// Written to the cache.
    CacheWrite,
    /// Output; at the top.
    Output,
    /// Expected from the cache and missed (the Cache metric).
    Missed,
    /// A group of the stacking, by its place in `series_groups`.
    Group(u8),
    /// The groups past the top five.
    Other,
    /// The mark of a request that missed the cache (the waterfall).
    Flag,
}

impl BarPart {
    pub fn ink(self) -> Ink {
        match self {
            BarPart::Cost | BarPart::Requests | BarPart::Cached => Ink::Series(0),
            BarPart::Fresh | BarPart::Missed => Ink::Series(1),
            BarPart::CacheWrite => Ink::Series(2),
            BarPart::Output => Ink::Series(3),
            BarPart::Group(i) => Ink::Series(i.min(4)),
            BarPart::Other => Ink::Other,
            BarPart::Flag => Ink::Warning,
        }
    }

    /// The part's name in a legend and a tooltip (a group's is its label).
    pub fn label(self) -> &'static str {
        match self {
            BarPart::Cost => "Cost",
            BarPart::Requests => "Requests",
            BarPart::Cached => "Cached tokens",
            BarPart::Fresh => "Uncached input tokens",
            BarPart::CacheWrite => "Cache writes",
            BarPart::Output => "Output tokens",
            BarPart::Missed => "Missed the cache",
            BarPart::Group(_) => "",
            BarPart::Other => "Other",
            BarPart::Flag => "Missed the cache",
        }
    }
}

/// One flat rectangle of a chart, in whole points from the chart's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRect {
    pub bucket: usize,
    pub part: BarPart,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The bar's top segment: its upper corners are rounded.
    pub top: bool,
}

/// A chart's geometry for one width and height.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bars {
    /// Each bucket's column, `(x, w)`, side by side: what a click or the hover hits.
    pub slots: Vec<(f32, f32)>,
    pub rects: Vec<BarRect>,
    /// The tallest bar's value (the top of the scale), and which bucket it is.
    pub max: f64,
    pub highest: Option<usize>,
}

/// The stacking of a chart: the summary's groups, and those the legend hides.
#[derive(Clone, Copy, Debug)]
pub struct Stack<'a> {
    pub groups: &'a [SeriesGroup],
    pub hidden: &'a BTreeSet<String>,
}

impl Stack<'_> {
    /// A group's part: its slot, or Other.
    pub fn part(&self, i: usize) -> BarPart {
        match self.groups.get(i) {
            Some(g) if g.key == OTHER_GROUP => BarPart::Other,
            _ => BarPart::Group(i.min(u8::MAX as usize) as u8),
        }
    }
}

/// A total's value for the metric: its cost (at today's prices with `now`, when the summary
/// has them), its tokens read and written, its tokens read from the cache, or its requests.
pub fn metric_value(t: &UsageTotals, metric: ChartMetric, now: bool) -> f64 {
    match metric {
        ChartMetric::Cost => {
            let v = if now {
                t.cost_now_usd.or(t.cost_usd)
            } else {
                t.cost_usd
            };
            v.unwrap_or(0.0).max(0.0)
        }
        ChartMetric::Tokens => (t.usage.prompt_total() + t.usage.output) as f64,
        ChartMetric::Cache => t.usage.cache_read as f64,
        ChartMetric::Requests => t.requests as f64,
    }
}

/// A bucket's value for the metric.
pub fn point_value(p: &UsagePoint, metric: ChartMetric, now: bool) -> f64 {
    metric_value(&p.totals, metric, now)
}

/// What was expected from the cache and not read: `cache_expect` less `cache_read`.
pub fn cache_missed(t: &UsageTotals) -> u64 {
    t.cache_expect
        .unwrap_or(0)
        .saturating_sub(t.usage.cache_read)
}

/// A bucket's parts, bottom first, with their values (zero ones too): its groups when the
/// chart is stacked and the bucket has them, else the metric's own parts.
pub fn parts(
    p: &UsagePoint,
    metric: ChartMetric,
    now: bool,
    stack: Option<&Stack>,
) -> Vec<(BarPart, f64)> {
    if let Some(s) = stack
        && !p.groups.is_empty()
        && !s.groups.is_empty()
    {
        return p
            .groups
            .iter()
            .enumerate()
            .filter(|(i, _)| s.groups.get(*i).is_none_or(|g| !s.hidden.contains(&g.key)))
            .map(|(i, t)| (s.part(i), metric_value(t, metric, now)))
            .collect();
    }
    let t = &p.totals;
    let u = &t.usage;
    match metric {
        ChartMetric::Cost => vec![(BarPart::Cost, metric_value(t, metric, now))],
        ChartMetric::Requests => vec![(BarPart::Requests, t.requests as f64)],
        ChartMetric::Tokens => vec![
            (BarPart::Cached, u.cache_read as f64),
            (BarPart::Fresh, u.input as f64),
            (BarPart::CacheWrite, u.cache_write as f64),
            (BarPart::Output, u.output as f64),
        ],
        ChartMetric::Cache => vec![
            (BarPart::Cached, u.cache_read as f64),
            (BarPart::Missed, cache_missed(t) as f64),
        ],
    }
}

/// The gap between bars for the room each has.
/// The thickness of a bar in a column `slot` wide, in whole points:
/// `clamp(slot × 0.6, 6, 40)`, and never wider than the column less its air.
pub fn bar_width(slot: f32) -> f32 {
    let air = (slot - bar_gap(slot)).floor().max(1.0);
    (slot * BAR_SHARE)
        .clamp(BAR_MIN_W, BAR_MAX_W)
        .floor()
        .min(air)
}

/// Every how many bars a date is written under the chart: each bar up to
/// [`DATED_BARS`], then every nth so at most about 14 are written.
pub fn date_step(bars: usize) -> usize {
    if bars <= DATED_BARS {
        1
    } else {
        bars.div_ceil(DATED_BARS)
    }
}

/// The date under a bar: "Mon 23" for a day, else the bucket's short label.
pub fn bar_date(key: &str, unit: SeriesUnit) -> String {
    match unit {
        SeriesUnit::Day => match day_number(key) {
            Some(n) => {
                let (_, _, d) = civil_from_days(n);
                format!("{} {d}", WEEKDAYS[(n + 3).rem_euclid(7) as usize])
            }
            None => key.to_string(),
        },
        _ => bucket_label(key, unit),
    }
}

/// One of the chart's three gridlines (0, half, max), in `border_subtle`, labelled in
/// `micro` `text_disabled`.
#[derive(Clone, Debug, PartialEq)]
pub struct Gridline {
    /// Its height as a share of the chart's: 0, 0.5, 1.
    pub at: f32,
    pub label: String,
}

/// The gridlines of a chart whose tallest bar is `max`.
pub fn gridlines(max: f64, metric: ChartMetric) -> [Gridline; 3] {
    let max = max.max(0.0);
    [0.0, 0.5, 1.0].map(|at| Gridline {
        at: at as f32,
        label: if at == 0.0 {
            "0".to_string()
        } else {
            chart_value(max * at, metric)
        },
    })
}

/// What the chart's legend lists: only the series with something in the metric (bug 15).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Legend {
    /// The groups listed, by index into the summary's `series_groups`.
    pub shown: Vec<usize>,
    /// The labels of those left out, with a reason where one is known ("plan", "no
    /// price").
    pub left_out: Vec<String>,
}

/// The legend of a stacked chart: the groups above zero in `metric`, and the rest.
pub fn legend(groups: &[SeriesGroup], metric: ChartMetric, now: bool) -> Legend {
    let mut out = Legend::default();
    for (i, g) in groups.iter().enumerate() {
        if metric_value(&g.totals, metric, now) > 0.0 {
            out.shown.push(i);
            continue;
        }
        let label = if g.key == OTHER_GROUP {
            "Other".to_string()
        } else {
            g.label.clone()
        };
        let reason = match metric {
            ChartMetric::Cost if g.totals.api_equiv_usd.is_some_and(|v| v > 0.0) => Some("plan"),
            ChartMetric::Cost if g.totals.unpriced.is_some_and(|n| n > 0) => Some(NO_PRICE),
            _ => None,
        };
        out.left_out.push(match reason {
            Some(r) => format!("{label} ({r})"),
            None => label,
        });
    }
    out
}

/// The legend's footnote: "3 models have no cost here: gpt-5.2 (plan), bonsai, granite";
/// `None` when nothing was left out. `noun` is the stacking's, singular ("model").
pub fn legend_foot(legend: &Legend, metric: ChartMetric, noun: &str) -> Option<String> {
    let n = legend.left_out.len();
    if n == 0 {
        return None;
    }
    let what = match metric {
        ChartMetric::Cost => "cost",
        ChartMetric::Tokens => "tokens",
        ChartMetric::Cache => "cached tokens",
        ChartMetric::Requests => "requests",
    };
    let (noun, have) = if n == 1 {
        (noun.to_string(), "has")
    } else {
        (format!("{noun}s"), "have")
    };
    Some(format!(
        "{n} {noun} {have} no {what} here: {}",
        legend.left_out.join(", ")
    ))
}

/// The table's "Per turn" column (L-07): the tokens read and written each turn, "—"
/// where the turns are not known.
pub const PER_TURN_COLUMN: &str = "Per turn";

/// A row's tokens per turn ("4.2K per turn" says [`format::per_turn`]; the column says
/// "4.2K"), or "—" without turns.
pub fn per_turn_cell(t: &UsageTotals) -> String {
    match t.turns.filter(|n| *n > 0) {
        Some(n) => tokens((t.usage.prompt_total() + t.usage.output) / n),
        None => format::UNKNOWN.into(),
    }
}

/// A tile draws its sparkline only for a series of at least three distinct values: a flat
/// line with a dot says nothing (D2).
pub fn spark_shown(values: &[Option<f64>]) -> bool {
    let mut seen: Vec<f64> = Vec::new();
    for v in values.iter().flatten() {
        if !seen.iter().any(|s| (s - v).abs() < f64::EPSILON) {
            seen.push(*v);
            if seen.len() >= 3 {
                return true;
            }
        }
    }
    false
}

fn bar_gap(room: f32) -> f32 {
    match room {
        r if r >= 24.0 => 8.0,
        r if r >= 10.0 => 4.0,
        r if r >= 5.0 => 2.0,
        r if r >= 3.0 => 1.0,
        _ => 0.0,
    }
}

/// Split `total` whole points over `values` in proportion, each non-zero value at least 1.
fn split(total: f32, values: &[f64]) -> Vec<f32> {
    let sum: f64 = values.iter().sum();
    let mut out: Vec<f32> = values
        .iter()
        .map(|v| {
            if *v > 0.0 {
                ((f64::from(total) * v / sum).round() as f32).max(1.0)
            } else {
                0.0
            }
        })
        .collect();
    // Fix the sum on the largest part.
    let got: f32 = out.iter().sum();
    if let Some(i) = (0..out.len()).max_by(|a, b| out[*a].total_cmp(&out[*b])) {
        out[i] = (out[i] + total - got).max(1.0);
    }
    out
}

/// Keep at most `k` parts: the smallest beyond go into one, `into` (Other for a stack; for
/// the metric's own parts, what is written to the cache joins the fresh input first).
fn fold(parts: &mut Vec<(BarPart, f64)>, k: usize, stacked: bool) {
    if parts.len() <= k {
        return;
    }
    if !stacked && let Some(w) = parts.iter().position(|(p, _)| *p == BarPart::CacheWrite) {
        let (_, v) = parts.remove(w);
        match parts.iter_mut().find(|(p, _)| *p == BarPart::Fresh) {
            Some(f) => f.1 += v,
            None => parts.push((BarPart::Fresh, v)),
        }
        if parts.len() <= k {
            return;
        }
    }
    let k = k.max(1);
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|a, b| parts[*b].1.total_cmp(&parts[*a].1));
    let keep: BTreeSet<usize> = order[..k - 1].iter().copied().collect();
    let mut rest = 0.0;
    let mut kept = Vec::with_capacity(k);
    for (i, p) in parts.iter().enumerate() {
        if keep.contains(&i) && p.0 != BarPart::Other {
            kept.push(*p);
        } else {
            rest += p.1;
        }
    }
    let into = if stacked {
        BarPart::Other
    } else {
        // The largest of what went.
        order
            .iter()
            .find(|i| !keep.contains(i))
            .map(|i| parts[*i].0)
            .unwrap_or(BarPart::Fresh)
    };
    kept.push((into, rest));
    *parts = kept;
}

/// The bars of `series` in a chart `width` x `height` points: whole points everywhere, at
/// most [`BAR_MAX_W`] thick and centred in their columns, segments [`SEGMENT_GAP`] apart,
/// and never more than [`CHART_RECTS`] rectangles (the smallest segments of a crowded chart
/// go into Other; the tooltip and the table keep every number).
pub fn bars(
    series: &[UsagePoint],
    metric: ChartMetric,
    now: bool,
    stack: Option<&Stack>,
    width: f32,
    height: f32,
) -> Bars {
    let all: Vec<Vec<(BarPart, f64)>> = series
        .iter()
        .map(|p| parts(p, metric, now, stack))
        .collect();
    let stacked = stack.is_some() && series.iter().any(|p| !p.groups.is_empty());
    columns(all, stacked, width, height, 0.0)
}

/// Lay out one bar a bucket from its parts (bottom first), leaving `headroom` points above
/// the tallest.
fn columns(
    all: Vec<Vec<(BarPart, f64)>>,
    stacked: bool,
    width: f32,
    height: f32,
    headroom: f32,
) -> Bars {
    let n = all.len();
    let (width, height) = (width.floor().max(0.0), height.floor().max(0.0));
    if n == 0 || width < 1.0 || height < 1.0 {
        return Bars::default();
    }
    let pitch = width / n as f32;
    let bw = bar_width(pitch);
    let sums: Vec<f64> = all
        .iter()
        .map(|ps| ps.iter().map(|(_, v)| v.max(0.0)).sum())
        .collect();
    let (highest, max) = sums
        .iter()
        .copied()
        .enumerate()
        .fold(
            (None, 0.0),
            |(hi, m), (i, v)| {
                if v > m { (Some(i), v) } else { (hi, m) }
            },
        );
    let mut out = Bars {
        slots: Vec::with_capacity(n),
        rects: Vec::new(),
        max,
        highest,
    };
    let room = (height - headroom).max(1.0);
    let k = ((CHART_RECTS - OVERLAY_RECTS) / n).max(1);
    for (i, (mut ps, sum)) in all.into_iter().zip(sums).enumerate() {
        let sx = (i as f32 * pitch).round();
        let sw = ((i + 1) as f32 * pitch).round() - sx;
        out.slots.push((sx, sw));
        if max <= 0.0 || sum <= 0.0 {
            continue;
        }
        let x = sx + ((sw - bw) / 2.0).floor().max(0.0);
        let w = bw.min(sw).max(1.0);
        let h = ((f64::from(room) * sum / max).round() as f32).clamp(1.0, room);
        ps.retain(|(_, v)| *v > 0.0);
        fold(&mut ps, k, stacked);
        // Too short for each part and the gaps between them: the smallest go.
        while ps.len() > 1 && (ps.len() as f32 + SEGMENT_GAP * (ps.len() - 1) as f32) > h {
            if let Some(j) = (0..ps.len()).min_by(|a, b| ps[*a].1.total_cmp(&ps[*b].1)) {
                ps.remove(j);
            }
        }
        let gaps = SEGMENT_GAP * ps.len().saturating_sub(1) as f32;
        let vals: Vec<f64> = ps.iter().map(|(_, v)| *v).collect();
        let hs = split(h - gaps, &vals);
        let mut bottom = height;
        let last = ps.len().saturating_sub(1);
        for (j, ((part, _), sh)) in ps.iter().zip(hs).enumerate() {
            out.rects.push(BarRect {
                bucket: i,
                part: *part,
                x,
                y: bottom - sh,
                w,
                h: sh,
                top: j == last,
            });
            bottom -= sh + SEGMENT_GAP;
        }
    }
    out
}

/// A value as a tooltip and the table say it, exactly: "$0.534", "1,284,412", "90".
pub fn exact_value(v: f64, metric: ChartMetric) -> String {
    match metric {
        ChartMetric::Cost => format::money(v),
        _ => format::count(v.max(0.0).round() as u64),
    }
}

/// A value as the chart labels it: "$0.534", "1.3M", "90"; its max label adds " max".
pub fn chart_value(v: f64, metric: ChartMetric) -> String {
    match metric {
        ChartMetric::Cost => format::money(v),
        ChartMetric::Tokens | ChartMetric::Cache => tokens(v.max(0.0).round() as u64),
        ChartMetric::Requests => format::count(v.max(0.0).round() as u64),
    }
}

/// A value as a sentence or a row says it: "$0.534", "1.3M tokens", "803K cached", "90
/// requests". The chart's name, "Where it went" and the calendar use it.
pub fn value_words(v: f64, metric: ChartMetric) -> String {
    let n = v.max(0.0).round() as u64;
    match metric {
        ChartMetric::Cost => format::money(v),
        ChartMetric::Tokens => format!("{} tokens", tokens(n)),
        ChartMetric::Cache => format!("{} cached", tokens(n)),
        ChartMetric::Requests => requests_words(n),
    }
}

/// The series the chart draws, and its unit: the summary's, but a long run of days (a
/// year asked by the day, for the calendar) drawn as ISO weeks, or months past two years.
pub fn chart_series(s: &UsageSummary) -> (std::borrow::Cow<'_, [UsagePoint]>, SeriesUnit) {
    use std::borrow::Cow;
    if s.series_unit != SeriesUnit::Day || s.series.len() <= DAY_BARS {
        return (Cow::Borrowed(&s.series), s.series_unit);
    }
    let days = match (s.series.first(), s.series.last()) {
        (Some(a), Some(b)) => days_in(&a.key, &b.key).unwrap_or(0),
        _ => 0,
    };
    let unit = match series_unit(days) {
        SeriesUnit::Month => SeriesUnit::Month,
        _ => SeriesUnit::Week,
    };
    let mut out: Vec<UsagePoint> = Vec::new();
    for p in &s.series {
        let key = match (unit, day_number(&p.key)) {
            (SeriesUnit::Week, Some(n)) => iso_week(n),
            (_, Some(_)) => p.key[..7].to_string(),
            (_, None) => p.key.clone(),
        };
        match out.last_mut() {
            Some(last) if last.key == key => {
                add_totals(&mut last.totals, &p.totals);
                if last.groups.len() < p.groups.len() {
                    last.groups.resize(p.groups.len(), UsageTotals::default());
                }
                for (a, b) in last.groups.iter_mut().zip(&p.groups) {
                    add_totals(a, b);
                }
            }
            _ => out.push(UsagePoint { key, ..p.clone() }),
        }
    }
    (Cow::Owned(out), unit)
}

/// The ISO week key of a day's number: `2026-W48`.
fn iso_week(n: i64) -> String {
    let weekday = (n + 3).rem_euclid(7); // 0 is Monday
    let thursday = n - weekday + 3;
    let (y, _, _) = civil_from_days(thursday);
    let week = (thursday - days_from_civil(y, 1, 1)) / 7 + 1;
    format!("{y:04}-W{week:02}")
}

/// Add `b` to `a`: sums, and the speeds as means weighted by requests and output.
pub fn add_totals(a: &mut UsageTotals, b: &UsageTotals) {
    fn sum<T: std::ops::Add<Output = T> + Copy>(a: &mut Option<T>, b: Option<T>) {
        if let Some(b) = b {
            *a = Some(match *a {
                Some(x) => x + b,
                None => b,
            });
        }
    }
    let mean = |x: Option<f64>, wx: f64, y: Option<f64>, wy: f64| match (x, y) {
        (Some(x), Some(y)) if wx + wy > 0.0 => Some((x * wx + y * wy) / (wx + wy)),
        (x, None) => x,
        (None, y) => y,
        (Some(x), Some(_)) => Some(x),
    };
    a.ttft_ms = mean(
        a.ttft_ms.map(|v| v as f64),
        a.requests as f64,
        b.ttft_ms.map(|v| v as f64),
        b.requests as f64,
    )
    .map(|v| v.round() as u64);
    a.out_tps = mean(
        a.out_tps,
        a.usage.output as f64,
        b.out_tps,
        b.usage.output as f64,
    );
    a.requests += b.requests;
    a.retries += b.retries;
    a.usage.add(&b.usage);
    a.wall_ms += b.wall_ms;
    sum(&mut a.cost_usd, b.cost_usd);
    sum(&mut a.api_equiv_usd, b.api_equiv_usd);
    sum(&mut a.unpriced, b.unpriced);
    sum(&mut a.approx, b.approx);
    sum(&mut a.partial, b.partial);
    sum(&mut a.cost_now_usd, b.cost_now_usd);
    sum(&mut a.api_equiv_now_usd, b.api_equiv_now_usd);
    sum(&mut a.unpriced_now, b.unpriced_now);
    sum(&mut a.cache_expect, b.cache_expect);
    sum(&mut a.saved_usd, b.saved_usd);
}

fn unit_word(unit: SeriesUnit) -> &'static str {
    match unit {
        SeriesUnit::Hour => "hour",
        SeriesUnit::Day => "day",
        SeriesUnit::Week => "week",
        SeriesUnit::Month => "month",
    }
}

/// The chart's accessible name: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25
/// Nov"; "Tokens per week, 23 to 29 Nov. No usage" when every bucket is empty.
/// The chart card's title, which names the metric (D2-06: the tiles choose it): "Cost by
/// day", "Tokens by hour".
pub fn chart_title(metric: ChartMetric, unit: SeriesUnit) -> String {
    format!("{} by {}", metric.label(), unit_word(unit))
}

/// The noun of a stacking for the legend's footnote ("model"); `None` unstacked.
pub fn stack_noun(by: Option<low_types::SeriesBy>) -> Option<&'static str> {
    use low_types::SeriesBy;
    by.map(|b| match b {
        SeriesBy::Model => "model",
        SeriesBy::Project => "project",
        SeriesBy::Kind => "kind",
    })
}

pub fn chart_name(s: &UsageSummary, metric: ChartMetric, now: bool) -> String {
    let (series, unit) = chart_series(s);
    let mut name = format!(
        "{} per {}, {}",
        metric.label(),
        unit_word(unit),
        range_words(&s.from, &s.to)
    );
    let highest = series
        .iter()
        .enumerate()
        .map(|(i, p)| (i, point_value(p, metric, now)))
        .fold(None, |best: Option<(usize, f64)>, (i, v)| match best {
            Some((_, m)) if m >= v => best,
            _ if v > 0.0 => Some((i, v)),
            _ => best,
        });
    match highest {
        Some((i, v)) => name.push_str(&format!(
            ". Highest {} {}",
            value_words(v, metric),
            bucket_when(&series[i].key, unit)
        )),
        None => name.push_str(". No usage"),
    }
    name
}

/// One line of a bucket's tooltip: the part's colour, its value, its name.
#[derive(Clone, Debug, PartialEq)]
pub struct TipLine {
    pub ink: Option<Ink>,
    pub value: String,
    pub name: String,
}

/// A bucket's tooltip: "Wed 25 Nov" (or "09:00 on Sun 29 Nov", "Week of 23 Nov"), then
/// every series at it, then the total, as the chart's metric counts them. Every number is
/// here, whatever the chart could draw.
pub fn bucket_tip(
    p: &UsagePoint,
    unit: SeriesUnit,
    metric: ChartMetric,
    now: bool,
    stack: Option<&Stack>,
) -> (String, Vec<TipLine>) {
    let head = bucket_head(&p.key, unit);
    let mut lines = Vec::new();
    let stacked = stack.filter(|s| !p.groups.is_empty() && !s.groups.is_empty());
    match stacked {
        Some(s) => {
            for (i, t) in p.groups.iter().enumerate() {
                let Some(g) = s.groups.get(i) else { continue };
                if s.hidden.contains(&g.key) {
                    continue;
                }
                lines.push(TipLine {
                    ink: Some(s.part(i).ink()),
                    value: exact_value(metric_value(t, metric, now), metric),
                    name: g.label.clone(),
                });
            }
        }
        None => {
            let ps = parts(p, metric, now, None);
            if ps.len() > 1 {
                for (part, v) in ps {
                    lines.push(TipLine {
                        ink: Some(part.ink()),
                        value: format::count(v.max(0.0).round() as u64),
                        name: part.label().into(),
                    });
                }
            }
        }
    }
    let t = &p.totals;
    let total = match metric {
        ChartMetric::Cost => cost_cell_now(None, t).long,
        ChartMetric::Tokens => format!(
            "{} input, {} output",
            format::count(t.usage.prompt_total()),
            format::count(t.usage.output)
        ),
        ChartMetric::Cache => match t.usage.cached_pct() {
            Some(pct) => format!("{pct} % of input cached"),
            None => "No input".into(),
        },
        ChartMetric::Requests => {
            let mut s = requests_words(t.requests);
            if t.retries > 0 {
                s.push_str(&format!(", {} retried", format::count(t.retries)));
            }
            s
        }
    };
    // The total's words carry its figure.
    lines.push(TipLine {
        ink: None,
        value: String::new(),
        name: total,
    });
    (head, lines)
}

/// A bucket as a tooltip heads it: "Wed 25 Nov", "09:00 on Sun 29 Nov", "Week of 23 Nov",
/// "Nov 2026".
pub fn bucket_head(key: &str, unit: SeriesUnit) -> String {
    let first = bucket_days(key)
        .map(|(f, _)| f)
        .unwrap_or_else(|| key.into());
    match unit {
        SeriesUnit::Hour => format!("{} on {}", hour_of(key), date_weekday(&first)),
        SeriesUnit::Day => date_weekday(&first),
        SeriesUnit::Week => format!("Week of {}", date_short(&first)),
        SeriesUnit::Month => month_name(&first),
    }
}

/// A bucket's spoken line, for the chart's value while a bar has focus: "Wed 25 Nov:
/// $0.534".
pub fn bucket_spoken(
    p: &UsagePoint,
    unit: SeriesUnit,
    metric: ChartMetric,
    now: bool,
    stack: Option<&Stack>,
) -> String {
    let (head, lines) = bucket_tip(p, unit, metric, now, stack);
    let body: Vec<String> = lines
        .iter()
        .map(|l| match (l.value.is_empty(), l.name.is_empty()) {
            (true, _) => l.name.clone(),
            (_, true) => l.value.clone(),
            _ => format!("{} {}", l.name, l.value),
        })
        .collect();
    format!("{head}: {}", body.join(", "))
}

/// "1 request", "412 requests".
pub fn requests_words(n: u64) -> String {
    if n == 1 {
        "1 request".into()
    } else {
        format!("{} requests", format::count(n))
    }
}

// ---------------------------------------------------------------------------------------
// The tiles

/// One of the five tiles: a value, a note, the metric a click sets (`None` for Speed,
/// whose click lists the speeds by who pays), and its sparkline's values (one a bucket;
/// `None` where there is nothing to measure).
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub note: String,
    /// The note's second line: a tile's note is exactly two lines, so tiles in a row line
    /// up (bug 18); empty when there is nothing to say.
    pub note2: String,
    pub metric: Option<ChartMetric>,
    pub spark: Vec<Option<f64>>,
}

impl Tile {
    /// Its accessible value: "$2.45, ChatGPT plan: about $0.548 at API prices".
    pub fn spoken(&self) -> String {
        let value = self.value.replace(" %", " percent");
        [self.note.as_str(), self.note2.as_str()]
            .into_iter()
            .filter(|n| !n.is_empty())
            .fold(value, |acc, n| format!("{acc}, {n}"))
    }
}

/// "26.8 tok/s" as 7.9 says speeds.
pub fn speed_words(tps: f64) -> String {
    format::speed(tps as f32)
}

/// "1.4 s to first token".
pub fn first_token_words(ms: u64) -> String {
    format!("{} to first token", format::took(ms))
}

/// The Speed tile's value without a measured speed.
pub const NOT_MEASURED: &str = "Not measured";

/// Spend, Tokens, Cache, Speed and Work.
pub fn tiles(s: &UsageSummary, reprice: bool) -> [Tile; 5] {
    let t = &s.total;
    let (series, _) = chart_series(s);
    let spark = |f: &dyn Fn(&UsageTotals) -> Option<f64>| -> Vec<Option<f64>> {
        series.iter().map(|p| f(&p.totals)).collect()
    };
    let cost = if reprice {
        t.cost_now_usd.or(t.cost_usd)
    } else {
        t.cost_usd
    };
    let spend_note = match (
        plan_api_line(s, reprice),
        reprice,
        t.cost_now_usd,
        t.cost_usd,
    ) {
        (Some(line), ..) => line,
        (None, true, Some(_), Some(was)) => format!("{} recorded", format::money(was)),
        _ => "estimate".into(),
    };
    let input = t.usage.prompt_total();
    let cache_value = format!("{} % cached", t.usage.cached_pct().unwrap_or(0));
    let cache_note = match t.saved_usd {
        Some(v) if v > 0.0 => format!("saved {}", format::money(v)),
        _ if t.usage.cache_read > 0 => format!("{} cached", tokens(t.usage.cache_read)),
        _ if input > 0 => "nothing cached".into(),
        _ => String::new(),
    };
    let speed_value = match t.out_tps {
        Some(v) if v > 0.0 => speed_words(v),
        _ => NOT_MEASURED.into(),
    };
    let speed_note = t.ttft_ms.map(first_token_words).unwrap_or_default();
    let mut work_note = duration(t.wall_ms);
    if t.retries > 0 {
        work_note.push_str(&format!(" · {} retried", format::count(t.retries)));
    }
    // The second lines: per turn where the turns are known, and the cache writes ("—"
    // where the route does not report them).
    let spend_note2 = match (cost, t.turns.filter(|n| *n > 0)) {
        (Some(c), Some(n)) => format!("{} {}", format::money(c / n as f64), format::PER_TURN),
        _ => String::new(),
    };
    let tokens_note2 = format::per_turn(input + t.usage.output, t.turns).unwrap_or_default();
    let cache_note2 = if input > 0 || t.usage.cache_write_reported == Some(false) {
        format!("writes {}", format::cache_writes(&t.usage))
    } else {
        String::new()
    };
    let work_note2 = match t.turns {
        Some(1) => "1 turn".to_string(),
        Some(n) if n > 0 => format!("{} turns", format::count(n)),
        _ => String::new(),
    };
    [
        Tile {
            label: "Spend",
            value: format::money(cost.unwrap_or(0.0)),
            note: spend_note,
            note2: spend_note2,
            metric: Some(ChartMetric::Cost),
            spark: spark(&|t| Some(metric_value(t, ChartMetric::Cost, reprice))),
        },
        Tile {
            label: "Tokens",
            value: tokens(input + t.usage.output),
            note: format!(
                "{} input · {} output",
                tokens(input),
                tokens(t.usage.output)
            ),
            note2: tokens_note2,
            metric: Some(ChartMetric::Tokens),
            spark: spark(&|t| Some(metric_value(t, ChartMetric::Tokens, false))),
        },
        Tile {
            label: "Cache",
            value: cache_value,
            note: cache_note,
            note2: cache_note2,
            metric: Some(ChartMetric::Cache),
            spark: spark(&|t| {
                let p = t.usage.prompt_total();
                (p > 0).then(|| t.usage.cache_read as f64 / p as f64)
            }),
        },
        Tile {
            label: "Speed",
            value: speed_value,
            note: speed_note,
            note2: String::new(),
            metric: None,
            spark: spark(&|t| t.out_tps.filter(|v| *v > 0.0)),
        },
        Tile {
            label: "Work",
            value: requests_words(t.requests),
            note: work_note,
            note2: work_note2,
            metric: Some(ChartMetric::Requests),
            spark: spark(&|t| Some(t.requests as f64)),
        },
    ]
}

/// The head of the Speed tile's popover.
pub const SPEED_TITLE: &str = "Speed by who pays";
/// The popover without a measured speed.
pub const NO_SPEEDS: &str = "No speeds were measured in this range.";

/// Who pays, as the speeds name it: "Metered", "ChatGPT plan", "Local".
pub fn billing_name(b: Billing) -> &'static str {
    match b {
        Billing::Metered => "Metered",
        Billing::Plan => PLAN_SHORT,
        Billing::Local => LOCAL,
    }
}

/// The Speed tile's popover: a line for each who-pays with a measured speed, "Metered ·
/// 38.8 tok/s · 1.4 s to first token".
pub fn speed_lines(s: &UsageSummary) -> Vec<String> {
    s.billing
        .iter()
        .filter(|b| b.totals.requests > 0)
        .filter_map(|b| {
            let t = &b.totals;
            let mut parts = vec![billing_name(b.billing).to_string()];
            if let Some(v) = t.out_tps.filter(|v| *v > 0.0) {
                parts.push(speed_words(v));
            }
            if let Some(ms) = t.ttft_ms {
                parts.push(first_token_words(ms));
            }
            (parts.len() > 1).then(|| parts.join(" · "))
        })
        .collect()
}

/// A sparkline's points in a `width` x `height` box, from its top left: at most
/// [`SPARK_POINTS`] (longer runs are averaged down), gaps where a value is missing, the
/// highest at the top and zero on the bottom edge.
pub fn spark(values: &[Option<f64>], width: f32, height: f32) -> Vec<Vec<(f32, f32)>> {
    let vals: Vec<Option<f64>> = if values.len() > SPARK_POINTS {
        let per = values.len().div_ceil(SPARK_POINTS);
        values
            .chunks(per)
            .map(|c| {
                let got: Vec<f64> = c.iter().flatten().copied().collect();
                (!got.is_empty()).then(|| got.iter().sum::<f64>() / got.len() as f64)
            })
            .collect()
    } else {
        values.to_vec()
    };
    let n = vals.len();
    if n == 0 || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let max = vals.iter().flatten().fold(0.0f64, |m, v| m.max(*v));
    let step = if n > 1 { width / (n - 1) as f32 } else { 0.0 };
    let mut runs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut run: Vec<(f32, f32)> = Vec::new();
    for (i, v) in vals.iter().enumerate() {
        match v {
            Some(v) => {
                let y = if max > 0.0 {
                    height - (f64::from(height) * v.max(0.0) / max) as f32
                } else {
                    height
                };
                run.push((i as f32 * step, y));
            }
            None => {
                if !run.is_empty() {
                    runs.push(std::mem::take(&mut run));
                }
            }
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    // A single point of one bucket draws as a short flat line.
    for r in &mut runs {
        if r.len() == 1 {
            let (x, y) = r[0];
            let w = if n == 1 { width } else { step.min(width) / 2.0 };
            r[0] = ((x - w / 2.0).max(0.0), y);
            r.push(((x + w / 2.0).min(width), y));
        }
    }
    runs
}

// ---------------------------------------------------------------------------------------
// Where it went

/// A bar of "Where it went".
#[derive(Clone, Debug, PartialEq)]
pub struct WhereRow {
    pub key: String,
    pub label: String,
    /// The metric's value, and its share of the range in whole percent (none at zero).
    pub value: f64,
    pub share: Option<u64>,
    /// "$2.45", "Plan · ~$0.548", "Local", "3.3M tokens", "3.1M cached", "289 requests".
    pub words: String,
}

impl WhereRow {
    /// What its row shows at the right: "$2.45 · 82 %", "Local".
    pub fn text(&self) -> String {
        match self.share {
            Some(p) => format!("{} · {p} %", self.words),
            None => self.words.clone(),
        }
    }

    /// Its accessible value: "$2.45, 82 percent".
    pub fn spoken(&self) -> String {
        match self.share {
            Some(p) => format!("{}, {p} percent", self.words),
            None => self.words.clone(),
        }
    }
}

/// The most rows "Where it went" lists; the table has the rest.
pub const WHERE_LIMIT: usize = 8;

/// The table's rows as horizontal bars for the metric, largest first (ties keep the
/// host's order), at most `limit`. A plan's worth at API prices is never a cost: its row
/// has no Cost bar.
pub fn where_rows(s: &UsageSummary, metric: ChartMetric, now: bool, limit: usize) -> Vec<WhereRow> {
    let total = metric_value(&s.total, metric, now);
    let mut rows: Vec<WhereRow> = s
        .rows
        .iter()
        .map(|r| {
            let value = metric_value(&r.totals, metric, now);
            let words = match metric {
                ChartMetric::Cost if now => cost_cell_now(r.billing, &r.totals).cell,
                ChartMetric::Cost => cost_cell(r.billing, &r.totals).cell,
                m => value_words(value, m),
            };
            WhereRow {
                key: r.key.clone(),
                label: r.label.clone(),
                value,
                share: (value > 0.0 && total > 0.0).then(|| format::percent_value(value, total)),
                words,
            }
        })
        .collect();
    rows.sort_by(|a, b| b.value.total_cmp(&a.value));
    rows.truncate(limit);
    rows
}

// ---------------------------------------------------------------------------------------
// When you work

/// A day of the calendar: where it sits (week column, weekday row from Monday) and its
/// strength, 0 for none and 1 to 4 by quartile of the active days.
#[derive(Clone, Debug, PartialEq)]
pub struct CalendarDay {
    pub day: String,
    pub value: f64,
    pub level: u8,
    pub col: u16,
    pub row: u8,
}

/// "When you work": a year of days as 53 weeks of 7.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calendar {
    pub days: Vec<CalendarDay>,
    pub weeks: u16,
    /// Where each month starts: its column and short name.
    pub months: Vec<(u16, &'static str)>,
    pub active: usize,
    /// The busiest day, an index into `days`.
    pub busiest: Option<usize>,
}

/// The calendar's weeks.
pub const CALENDAR_WEEKS: u16 = 53;

/// The last 53 weeks of a summary by the day (none for another unit), up to its last day,
/// valued by the metric.
pub fn calendar(s: &UsageSummary, metric: ChartMetric, now: bool) -> Option<Calendar> {
    if s.series_unit != SeriesUnit::Day {
        return None;
    }
    let to = day_number(&s.to)?;
    let from = day_number(&s.from).unwrap_or(i64::MIN);
    let monday = to - (to + 3).rem_euclid(7);
    let start = monday - 7 * i64::from(CALENDAR_WEEKS - 1);
    let values: std::collections::HashMap<i64, f64> = s
        .series
        .iter()
        .filter_map(|p| Some((day_number(&p.key)?, point_value(p, metric, now))))
        .collect();
    let mut active: Vec<f64> = values.values().copied().filter(|v| *v > 0.0).collect();
    active.sort_by(f64::total_cmp);
    let q = |f: f64| -> f64 {
        if active.is_empty() {
            0.0
        } else {
            active[((active.len() - 1) as f64 * f).round() as usize]
        }
    };
    let (q1, q2, q3) = (q(0.25), q(0.5), q(0.75));
    let mut cal = Calendar {
        weeks: CALENDAR_WEEKS,
        ..Default::default()
    };
    let mut last_month = 0;
    for n in start.max(from)..=to {
        let col = ((n - start) / 7) as u16;
        let row = (n - start).rem_euclid(7) as u8;
        let (_, m, d) = civil_from_days(n);
        if d <= 7 && row == 0 && m != last_month {
            cal.months.push((col, MONTHS[m as usize - 1]));
            last_month = m;
        }
        let v = values.get(&n).copied().unwrap_or(0.0);
        let level = if v <= 0.0 {
            0
        } else {
            1 + u8::from(v > q1) + u8::from(v > q2) + u8::from(v > q3)
        };
        if v > 0.0 {
            cal.active += 1;
            if cal.busiest.is_none_or(|b| cal.days[b].value < v) {
                cal.busiest = Some(cal.days.len());
            }
        }
        cal.days.push(CalendarDay {
            day: day_of_number(n),
            value: v,
            level,
            col,
            row,
        });
    }
    Some(cal)
}

/// The calendar's accessible value: "212 active days. Busiest: Wed 25 Nov, $0.534".
pub fn calendar_spoken(c: &Calendar, metric: ChartMetric) -> String {
    let days = match c.active {
        0 => return "No active days".into(),
        1 => "1 active day".to_string(),
        n => format!("{} active days", format::count(n as u64)),
    };
    match c.busiest.and_then(|i| c.days.get(i)) {
        Some(d) => format!(
            "{days}. Busiest: {}",
            calendar_day(d, metric).replace(" · ", ", ")
        ),
        None => days,
    }
}

/// A day of the calendar as its tooltip says it: "Wed 25 Nov · $0.534", "Sun 29 Nov · 3.1M
/// cached".
pub fn calendar_day(d: &CalendarDay, metric: ChartMetric) -> String {
    format!(
        "{} · {}",
        date_weekday(&d.day),
        value_words(d.value, metric)
    )
}

// ---------------------------------------------------------------------------------------
// Cache health

/// The Cache health card's words.
#[derive(Clone, Debug, PartialEq)]
pub struct CacheHealth {
    /// "62 % of input cached · 6 avoidable misses · $1.08 re-read".
    pub line: String,
    /// Some miss has no reason LOW knows: the alarm.
    pub unknown: bool,
    pub misses: u64,
    /// "3.7M of the 3.9M tokens expected from the cache were cached (95 %)", when the
    /// range expected any.
    pub expected: Option<String>,
    /// "Saved $13.95 against uncached prices", when the cache saved any.
    pub saved: Option<String>,
    /// The misses by reason, in the host's order.
    pub miss_rows: Vec<MissRow>,
}

/// The misses of one reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissRow {
    pub reason: low_types::CacheMiss,
    /// "Expired", "Effort changed".
    pub name: String,
    /// "4 requests · 192K tok re-read · $0.864".
    pub detail: String,
}

impl CacheHealth {
    /// Its accessible value, the first line: "62 percent of input cached, 6 avoidable
    /// misses, $1.08 re-read".
    pub fn spoken(&self) -> String {
        self.line.replace(" % ", " percent ").replace(" · ", ", ")
    }
}

/// Beside an unknown miss: the alarm in words.
pub const UNKNOWN_MISS: &str = "nothing LOW did explains it";

/// A miss's reason as the card lists it: "expired", "effort changed".
pub fn miss_reason(r: low_types::CacheMiss) -> &'static str {
    match r {
        low_types::CacheMiss::Expired => "expired",
        r => r.words(),
    }
}

/// "Expired", "Effort changed".
fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// The card, when the range had any input. Its first line is also `low usage`'s.
pub fn cache_health(s: &UsageSummary) -> Option<CacheHealth> {
    let t = &s.total;
    let pct = t.usage.cached_pct()?;
    let misses: u64 = s.cache_misses.iter().map(|m| m.requests).sum();
    let mut line = format!("{pct} % of input cached");
    if misses == 0 {
        line.push_str(" · no avoidable misses");
    } else {
        line.push_str(&format!(
            " · {} avoidable {}",
            format::count(misses),
            if misses == 1 { "miss" } else { "misses" }
        ));
        let cost: Option<f64> = s
            .cache_misses
            .iter()
            .filter_map(|m| m.cost_usd)
            .reduce(|a, b| a + b);
        match cost {
            Some(c) => line.push_str(&format!(" · {} re-read", format::money(c))),
            None => {
                let tok: u64 = s.cache_misses.iter().map(|m| m.tokens).sum();
                line.push_str(&format!(" · {} tok re-read", tokens(tok)));
            }
        }
    }
    let expected = t.cache_expect.filter(|e| *e > 0).map(|e| {
        let got = t.usage.cache_read.min(e);
        format!(
            "{} of the {} tokens expected from the cache were cached ({} %)",
            tokens(got),
            tokens(e),
            format::percent_value(got as f64, e as f64)
        )
    });
    let saved = t
        .saved_usd
        .filter(|v| *v > 0.0)
        .map(|v| format!("Saved {} against uncached prices", format::money(v)));
    let miss_rows = s
        .cache_misses
        .iter()
        .map(|m| {
            let mut detail = format!(
                "{} · {} tok re-read",
                requests_words(m.requests),
                tokens(m.tokens)
            );
            if let Some(c) = m.cost_usd {
                detail.push_str(&format!(" · {}", format::money(c)));
            }
            MissRow {
                reason: m.reason,
                name: capitalized(miss_reason(m.reason)),
                detail,
            }
        })
        .collect();
    Some(CacheHealth {
        line,
        unknown: s
            .cache_misses
            .iter()
            .any(|m| m.reason == low_types::CacheMiss::Unknown),
        misses,
        expected,
        saved,
        miss_rows,
    })
}

/// The range's input as the card's bar splits it, as the chart stacks it: cached,
/// uncached, cache writes; with their values.
pub fn input_parts(t: &UsageTotals) -> [(BarPart, u64); 3] {
    [
        (BarPart::Cached, t.usage.cache_read),
        (BarPart::Fresh, t.usage.input),
        (BarPart::CacheWrite, t.usage.cache_write),
    ]
}

/// What "What is this?" says (docs/caching.md, short).
pub const CACHE_HELP: [&str; 3] = [
    "Providers keep the start of a conversation for a few minutes, and charge a fraction of the price to use it again. LOW keeps that start the same from one request to the next, so most of each request's input is cached.",
    "A miss is a request that got less than 80 % of what the one before it sent from the cache. LOW names why: the cache expired, the effort, model, tools or system prompt changed, a new context began, or a rewind cut the conversation.",
    "An unknown cause is the alarm: nothing LOW did explains it. low doctor lists the last ten. Local models keep their own cache and report none of it, so their input counts as uncached.",
];

// ---------------------------------------------------------------------------------------
// Exact figures (the tiles' and the rows' hover, the drill-down's columns)

/// The cache-hit share of a total's input: "95 %"; "–" without input.
pub fn cached_share(t: &UsageTotals) -> String {
    match t.usage.cached_pct() {
        Some(p) => format!("{p} %"),
        None => "\u{2013}".into(),
    }
}

/// A total's figures in full, as its hover lists them: input (and the cached part of it),
/// cache writes and reasoning where reported, output, then the speeds and the cost.
pub fn total_details(
    t: &UsageTotals,
    billing: Option<Billing>,
    now: bool,
) -> Vec<(String, String)> {
    let u = &t.usage;
    let mut out = vec![
        ("Input tokens".to_string(), format::count(u.prompt_total())),
        (
            "Cached tokens".to_string(),
            match u.cached_pct() {
                Some(p) => format!("{} · {p} %", format::count(u.cache_read)),
                None => format::count(u.cache_read),
            },
        ),
    ];
    if u.cache_write > 0 {
        out.push(("Cache writes".into(), format::count(u.cache_write)));
    } else if u.cache_write_reported == Some(false) {
        // The route does not report its cache writes: unknown, not none.
        out.push(("Cache writes".into(), format::UNKNOWN.into()));
    }
    out.push(("Output tokens".into(), format::count(u.output)));
    if let Some(r) = u.reasoning.filter(|r| *r > 0) {
        out.push(("Reasoning tokens".into(), format::count(r)));
    }
    out.push(("Requests".into(), format::count(t.requests)));
    if let Some(ms) = t.ttft_ms {
        out.push(("First token".into(), format::took(ms)));
    }
    if let Some(v) = t.out_tps.filter(|v| *v > 0.0) {
        out.push(("Output speed".into(), speed_words(v)));
    }
    if let Some(v) = t.saved_usd.filter(|v| *v > 0.0) {
        out.push(("Saved by the cache".into(), format::money(v)));
    }
    let cost = if now {
        cost_cell_now(billing, t)
    } else {
        cost_cell(billing, t)
    };
    out.push(("Cost".into(), cost.long));
    out
}

/// A request's output speed: its output over the time after the first token.
pub fn record_tps(r: &UsageRecord) -> Option<f64> {
    let after = r.wall_ms.checked_sub(r.ttft_ms?)?;
    (r.usage.output > 0 && after > 0).then(|| r.usage.output as f64 * 1000.0 / after as f64)
}

// ---------------------------------------------------------------------------------------
// The tables

/// The grouped table's columns, in order: the name, then the numbers. Narrow, Time goes,
/// then Requests, then Input and Output become one column, [`TOKENS_COLUMN`].
pub const TABLE_COLUMNS: [&str; 7] = [
    "Name", "Requests", "Input", "Cached", "Output", "Time", "Cost",
];
/// Input and Output in one column, on a narrow page.
pub const TOKENS_COLUMN: &str = "Tokens";
/// The drill-down's request columns, in order. Narrow, Retries goes, then Reasoning,
/// Speed, First token and Took.
pub const REQUEST_COLUMNS: [&str; 12] = [
    "Time",
    "Kind",
    "Model",
    "Input",
    "Cached",
    "Output",
    "Reasoning",
    "Took",
    "First token",
    "Speed",
    "Retries",
    "Cost",
];

/// What a column of the grouped table counts, for its header's tooltip.
pub fn column_help(label: &str) -> Option<&'static str> {
    Some(match label {
        "Input" => "Input tokens: uncached, cached and cache writes",
        "Cached" => "The share of the input that was cached",
        "Output" => "Output tokens, reasoning included",
        "Tokens" => "Input and output tokens",
        "Time" => "Time spent on requests",
        _ => return None,
    })
}

/// A row's cell of the grouped table: its column, its words, and with "Current prices" the
/// recorded cost when it differs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowCell {
    pub column: &'static str,
    pub text: String,
    pub recorded: Option<String>,
}

/// A row's number cells, in [`TABLE_COLUMNS`] order (`merged`: Input and Output as one
/// Tokens cell, "5,921,000 / 185,000"). "not reported" for tokens where every request of
/// the row is partial.
pub fn row_cells(
    t: &UsageTotals,
    billing: Option<Billing>,
    reprice: bool,
    merged: bool,
) -> Vec<RowCell> {
    let partial = t.requests > 0 && t.partial.unwrap_or(0) >= t.requests;
    let tok = |n: u64| {
        if partial {
            NOT_REPORTED.to_string()
        } else {
            format::count(n)
        }
    };
    let input = tok(t.usage.prompt_total());
    let output = tok(t.usage.output);
    let (cost, recorded) = if reprice {
        let now = cost_cell_now(billing, t).cell;
        let was = cost_cell(billing, t).cell;
        let recorded = (now != was).then_some(was);
        (now, recorded)
    } else {
        (cost_cell(billing, t).cell, None)
    };
    let cell = |column: &'static str, text: String| RowCell {
        column,
        text,
        recorded: None,
    };
    let mut out = vec![cell("Requests", format::count(t.requests))];
    if merged {
        let text = if partial {
            NOT_REPORTED.to_string()
        } else {
            format!("{input} / {output}")
        };
        out.push(cell(TOKENS_COLUMN, text));
        out.push(cell("Cached", cached_share(t)));
    } else {
        out.push(cell("Input", input));
        out.push(cell("Cached", cached_share(t)));
        out.push(cell("Output", output));
    }
    out.push(cell("Time", duration(t.wall_ms)));
    out.push(RowCell {
        column: "Cost",
        text: cost,
        recorded,
    });
    out
}

/// A row's accessible value: every figure, the columns a narrow window drops too, "Requests
/// 412, Input 5,921,000, Cached 62 %, Output 185,000, Time 1 h 27 min, Cost $2.45".
pub fn row_spoken(t: &UsageTotals, billing: Option<Billing>, reprice: bool) -> String {
    row_cells(t, billing, reprice, false)
        .iter()
        .map(|c| format!("{} {}", c.column, c.text))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The drill-down's line under the session's title: "24 requests · 586K input · 62 %
/// cached · 9.1K output · 3 min · $0.743", then "· 3 web searches" when the provider ran
/// any.
pub fn session_totals(t: &UsageTotals, billing: Option<Billing>) -> String {
    let mut line = format!(
        "{} · {} input · {} cached · {} output · {} · {}",
        requests_words(t.requests),
        tokens(t.usage.prompt_total()),
        cached_share(t),
        tokens(t.usage.output),
        duration(t.wall_ms),
        cost_cell(billing, t).long
    );
    if let Some(searches) = web_searches_words(t.usage.web_searches) {
        line.push_str(" · ");
        line.push_str(&searches);
    }
    line
}

/// The web searches the provider ran: "1 web search", "3 web searches"; `None` for 0.
pub fn web_searches_words(n: u32) -> Option<String> {
    match n {
        0 => None,
        1 => Some("1 web search".into()),
        n => Some(format!("{n} web searches")),
    }
}

/// A request's row of the drill-down, each figure exact, in [`REQUEST_COLUMNS`] order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RequestCells {
    /// Its local time of day, "09:31".
    pub time: String,
    /// "Turn 4", "Sub-agent".
    pub kind: String,
    /// The model that served it.
    pub model: String,
    /// Input tokens, the cached part included.
    pub input: String,
    /// "48,000 · 96 %".
    pub cached: String,
    pub output: String,
    pub reasoning: String,
    pub took: String,
    pub ttft: String,
    pub tps: String,
    /// "2" when it was retried, else empty.
    pub retries: String,
    pub cost: String,
}

impl RequestCells {
    /// The cells by column, in [`REQUEST_COLUMNS`] order.
    pub fn by_column(&self) -> [(&'static str, &str); 12] {
        [
            ("Time", &self.time),
            ("Kind", &self.kind),
            ("Model", &self.model),
            ("Input", &self.input),
            ("Cached", &self.cached),
            ("Output", &self.output),
            ("Reasoning", &self.reasoning),
            ("Took", &self.took),
            ("First token", &self.ttft),
            ("Speed", &self.tps),
            ("Retries", &self.retries),
            ("Cost", &self.cost),
        ]
    }

    /// The row's accessible value: every figure after the name's, "Time 09:31, Input
    /// 50,100, Cached 48,000 · 95 %, Output 412, Took 8.4 s, …, Cost $0.027".
    pub fn spoken(&self) -> String {
        self.by_column()
            .iter()
            .filter(|(c, v)| !v.is_empty() && *c != "Kind" && *c != "Model")
            .map(|(c, v)| format!("{c} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// A request's row name: its kind and model, "Turn 4 · claude-opus-5-5".
pub fn request_name(r: &UsageRecord) -> String {
    format!(
        "{} · {}",
        kind_chip(r),
        r.served.as_deref().unwrap_or(&r.model)
    )
}

/// The drill-down's figures of a request; "not reported" where its provider gave none.
pub fn request_cells(r: &UsageRecord, utc_offset: i32) -> RequestCells {
    let none = r.partial && r.usage.is_empty();
    let n = |v: u64| {
        if none {
            NOT_REPORTED.to_string()
        } else {
            format::count(v)
        }
    };
    let u = &r.usage;
    let cached = if none {
        NOT_REPORTED.to_string()
    } else {
        match u.cached_pct() {
            Some(p) => format!("{} · {p} %", format::count(u.cache_read)),
            None => format::count(u.cache_read),
        }
    };
    RequestCells {
        time: clock_time(r.at_ms, utc_offset),
        kind: kind_chip(r),
        model: r.served.clone().unwrap_or_else(|| r.model.clone()),
        input: n(u.prompt_total()),
        cached,
        output: n(u.output),
        reasoning: u
            .reasoning
            .filter(|v| *v > 0)
            .map(format::count)
            .unwrap_or_default(),
        took: format::took(r.wall_ms),
        ttft: r.ttft_ms.map(format::took).unwrap_or_default(),
        tps: record_tps(r).map(speed_words).unwrap_or_default(),
        retries: if r.retries > 0 {
            r.retries.to_string()
        } else {
            String::new()
        },
        cost: record_cost(r).cell,
    }
}

// ---------------------------------------------------------------------------------------
// A session's waterfall

/// The waterfall shows at most this many requests, the newest: four parts and a mark each,
/// within the chart's rectangles.
pub const WATERFALL_MAX: usize = 78;
/// Above each bar, room for the mark of a miss.
const FLAG_ROOM: f32 = 6.0;

/// The waterfall card's title for a page of `n` requests: "Requests", or "The latest 78 of
/// 140 requests".
pub fn waterfall_title(n: usize) -> String {
    if n > WATERFALL_MAX {
        format!("The latest {WATERFALL_MAX} of {}", requests_words(n as u64))
    } else {
        "Requests".into()
    }
}

/// The requests the waterfall shows, oldest first, from a page of them newest first.
pub fn waterfall_records(records: &[UsageRecord]) -> Vec<&UsageRecord> {
    let mut rs: Vec<&UsageRecord> = records.iter().take(WATERFALL_MAX).collect();
    rs.sort_by_key(|r| (r.at_ms, r.seq));
    rs
}

/// One bar a request: read from the cache at the bottom, then fresh input, written to the
/// cache and output; a request that missed the cache has a mark above its bar.
pub fn waterfall(records: &[UsageRecord], width: f32, height: f32) -> Bars {
    let rs = waterfall_records(records);
    let all: Vec<Vec<(BarPart, f64)>> = rs
        .iter()
        .map(|r| {
            let u = &r.usage;
            vec![
                (BarPart::Cached, u.cache_read as f64),
                (BarPart::Fresh, u.input as f64),
                (BarPart::CacheWrite, u.cache_write as f64),
                (BarPart::Output, u.output as f64),
            ]
        })
        .collect();
    let mut b = columns(all, false, width, height, FLAG_ROOM);
    let mut flags = Vec::new();
    for (i, r) in rs.iter().enumerate() {
        if !r.missed_cache() {
            continue;
        }
        let top = b
            .rects
            .iter()
            .filter(|x| x.bucket == i)
            .map(|x| x.y)
            .fold(height.floor(), f32::min);
        let (sx, sw) = b.slots[i];
        let w = bar_width(sw);
        flags.push(BarRect {
            bucket: i,
            part: BarPart::Flag,
            x: sx + ((sw - w) / 2.0).floor().max(0.0),
            y: (top - FLAG_ROOM + 1.0).max(0.0),
            w,
            h: 3.0,
            top: false,
        });
    }
    b.rects.extend(flags);
    b
}

/// A request's tooltip: "Request 6 · Turn 3 · 09:31", then its parts and, when it missed
/// the cache, why.
pub fn request_tip(r: &UsageRecord, n: usize, utc_offset: i32) -> (String, Vec<TipLine>) {
    let head = format!(
        "Request {n} · {} · {}",
        kind_chip(r),
        clock_time(r.at_ms, utc_offset)
    );
    let u = &r.usage;
    let mut lines: Vec<TipLine> = [
        (BarPart::Cached, u.cache_read),
        (BarPart::Fresh, u.input),
        (BarPart::CacheWrite, u.cache_write),
        (BarPart::Output, u.output),
    ]
    .into_iter()
    .map(|(p, v)| TipLine {
        ink: Some(p.ink()),
        value: format::count(v),
        name: p.label().into(),
    })
    .collect();
    if r.missed_cache() {
        let why = r.cache_miss.unwrap_or(low_types::CacheMiss::Unknown);
        lines.push(TipLine {
            ink: Some(Ink::Warning),
            value: format::count(r.cache_expect.saturating_sub(u.cache_read)),
            name: format!("missed the cache: {}", miss_reason(why)),
        });
    }
    (head, lines)
}

/// The waterfall's accessible value: "14 requests. Request 6 missed the cache: expired".
pub fn waterfall_spoken(records: &[UsageRecord]) -> String {
    let rs = waterfall_records(records);
    let head = requests_words(rs.len() as u64);
    let missed: Vec<String> = rs
        .iter()
        .enumerate()
        .filter(|(_, r)| r.missed_cache())
        .map(|(i, r)| {
            format!(
                "request {} ({})",
                i + 1,
                miss_reason(r.cache_miss.unwrap_or(low_types::CacheMiss::Unknown))
            )
        })
        .collect();
    match missed.len() {
        0 => format!("{head}. None missed the cache"),
        1 => {
            let (i, r) = rs
                .iter()
                .enumerate()
                .find(|(_, r)| r.missed_cache())
                .expect("one missed");
            format!(
                "{head}. Request {} missed the cache: {}",
                i + 1,
                miss_reason(r.cache_miss.unwrap_or(low_types::CacheMiss::Unknown))
            )
        }
        n => format!(
            "{head}. {n} missed the cache: {}",
            missed.into_iter().take(3).collect::<Vec<_>>().join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chart_title_names_the_metric_the_tiles_chose() {
        assert_eq!(
            chart_title(ChartMetric::Cost, SeriesUnit::Day),
            "Cost by day"
        );
        assert_eq!(
            chart_title(ChartMetric::Tokens, SeriesUnit::Hour),
            "Tokens by hour"
        );
        assert_eq!(stack_noun(Some(low_types::SeriesBy::Model)), Some("model"));
        assert_eq!(stack_noun(None), None);
    }
    use low_types::{UsageGroup, UsagePage};
    use serde_json::Value;

    fn fixture(name: &str) -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui")
            .join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    fn summary(key: &str) -> UsageSummary {
        serde_json::from_value(fixture("usage-summary.json")[key].clone()).unwrap()
    }

    // -----------------------------------------------------------------------------------
    // The Usage page's words in usage-format.json, which the Mac app checks too.

    /// `patch` merged into `base`: objects key by key (null removes), arrays of the same
    /// length element by element (null keeps), anything else replaces.
    fn merge(base: &mut Value, patch: &Value) {
        match (base, patch) {
            (Value::Array(b), Value::Array(p)) if b.len() != p.len() => *b = p.clone(),
            (Value::Object(b), Value::Object(p)) => {
                for (k, v) in p {
                    if v.is_null() {
                        b.remove(k);
                    } else {
                        merge(b.entry(k.clone()).or_insert(Value::Null), v);
                    }
                }
            }
            (Value::Array(b), Value::Array(p)) => {
                for (x, v) in b.iter_mut().zip(p) {
                    if !v.is_null() {
                        merge(x, v);
                    }
                }
            }
            (b, p) => *b = p.clone(),
        }
    }

    fn patched(mut v: Value, c: &Value) -> Value {
        if let Some(p) = c.get("patch") {
            merge(&mut v, p);
        }
        v
    }

    fn case_summary(c: &Value) -> UsageSummary {
        let key = c["summary"].as_str().unwrap();
        let v = patched(fixture("usage-summary.json")[key].clone(), c);
        serde_json::from_value(v).unwrap()
    }

    fn case_records(c: &Value) -> Vec<UsageRecord> {
        let key = c["records"].as_str().unwrap();
        let v = patched(fixture("usage-summary.json")[key]["records"].clone(), c);
        serde_json::from_value(v).unwrap()
    }

    fn case_metric(c: &Value) -> ChartMetric {
        match c["metric"].as_str().unwrap() {
            "cost" => ChartMetric::Cost,
            "tokens" => ChartMetric::Tokens,
            "cache" => ChartMetric::Cache,
            "requests" => ChartMetric::Requests,
            m => panic!("metric {m}"),
        }
    }

    fn metric_name(m: ChartMetric) -> &'static str {
        match m {
            ChartMetric::Cost => "cost",
            ChartMetric::Tokens => "tokens",
            ChartMetric::Cache => "cache",
            ChartMetric::Requests => "requests",
        }
    }

    fn ink_name(i: Option<Ink>) -> Value {
        match i {
            Some(Ink::Series(n)) => format!("series {n}").into(),
            Some(Ink::Other) => "other".into(),
            Some(Ink::Warning) => "warning".into(),
            None => Value::Null,
        }
    }

    fn tip_json(head: String, lines: Vec<TipLine>) -> Value {
        serde_json::json!({
            "head": head,
            "lines": lines
                .into_iter()
                .map(|l| serde_json::json!({"ink": ink_name(l.ink), "value": l.value, "name": l.name}))
                .collect::<Vec<_>>(),
        })
    }

    /// What a case of a section says, from its inputs.
    fn words_of(section: &str, c: &Value) -> Value {
        use serde_json::json;
        let reprice = c["reprice"].as_bool().unwrap_or(false);
        match section {
            "tiles" => {
                let s = case_summary(c);
                let t: Vec<Value> = tiles(&s, reprice)
                    .iter()
                    .map(|t| {
                        json!({
                            "label": t.label,
                            "value": t.value,
                            "note": t.note,
                            "note2": t.note2,
                            "metric": t.metric.map(metric_name),
                            "spoken": t.spoken(),
                        })
                    })
                    .collect();
                json!({ "tiles": t })
            }
            "speed_lines" => json!({ "lines": speed_lines(&case_summary(c)) }),
            "where_rows" => {
                let s = case_summary(c);
                let rows: Vec<Value> = where_rows(&s, case_metric(c), reprice, WHERE_LIMIT)
                    .iter()
                    .map(|r| {
                        json!({"key": r.key, "label": r.label, "words": r.words, "share": r.share, "text": r.text(), "spoken": r.spoken()})
                    })
                    .collect();
                json!({ "rows": rows })
            }
            "cache_health" => {
                let s = case_summary(c);
                let parts: Vec<Value> = input_parts(&s.total)
                    .iter()
                    .map(|(p, v)| json!({"label": p.label(), "value": format::count(*v)}))
                    .collect();
                let h = cache_health(&s).map(|h| {
                    json!({
                        "line": h.line,
                        "spoken": h.spoken(),
                        "expected": h.expected,
                        "saved": h.saved,
                        "unknown": h.unknown,
                        "misses": h.miss_rows.iter().map(|m| json!({"name": m.name, "detail": m.detail})).collect::<Vec<_>>(),
                        "parts": parts,
                    })
                });
                json!({ "health": h })
            }
            "calendar_spoken" => {
                let s = case_summary(c);
                let m = case_metric(c);
                let cal = calendar(&s, m, reprice).unwrap();
                json!({
                    "spoken": calendar_spoken(&cal, m),
                    "busiest": cal.busiest.map(|i| calendar_day(&cal.days[i], m)),
                })
            }
            "chart_name" => {
                json!({ "name": chart_name(&case_summary(c), case_metric(c), reprice) })
            }
            "bucket_tip" => {
                let s = case_summary(c);
                let m = case_metric(c);
                let hidden: BTreeSet<String> = c["hidden"]
                    .as_array()
                    .map(|a| a.iter().map(|k| k.as_str().unwrap().to_string()).collect())
                    .unwrap_or_default();
                let stack = Stack {
                    groups: &s.series_groups,
                    hidden: &hidden,
                };
                let st = c["stacked"].as_bool().unwrap_or(false).then_some(&stack);
                let (series, unit) = chart_series(&s);
                let p = &series[c["bucket"].as_u64().unwrap() as usize];
                let (head, lines) = bucket_tip(p, unit, m, reprice, st);
                json!({
                    "tip": tip_json(head, lines),
                    "spoken": bucket_spoken(p, unit, m, reprice, st),
                })
            }
            "total_details" => {
                let s = case_summary(c);
                let (t, b) = match c["row"].as_u64() {
                    Some(i) => (&s.rows[i as usize].totals, s.rows[i as usize].billing),
                    None => (&s.total, None),
                };
                json!({ "details": total_details(t, b, reprice) })
            }
            "row_cells" => {
                let s = case_summary(c);
                let r = &s.rows[c["row"].as_u64().unwrap() as usize];
                let merged = c["merged"].as_bool().unwrap();
                let cells: Vec<Value> = row_cells(&r.totals, r.billing, reprice, merged)
                    .iter()
                    .map(|x| json!({"column": x.column, "text": x.text, "recorded": x.recorded}))
                    .collect();
                json!({
                    "cells": cells,
                    "spoken": row_spoken(&r.totals, r.billing, reprice),
                    "session_totals": session_totals(&r.totals, r.billing),
                })
            }
            "request_cells" => {
                let rs = case_records(c);
                let r = &rs[c["index"].as_u64().unwrap() as usize];
                let cells = request_cells(r, c["utc_offset"].as_i64().unwrap() as i32);
                let by: serde_json::Map<String, Value> = cells
                    .by_column()
                    .iter()
                    .map(|(k, v)| (k.to_string(), Value::from(*v)))
                    .collect();
                json!({
                    "name": request_name(r),
                    "cells": REQUEST_COLUMNS.iter().map(|k| by[*k].clone()).collect::<Vec<_>>(),
                    "spoken": cells.spoken(),
                })
            }
            "waterfall_spoken" => {
                let rs = case_records(c);
                let shown = waterfall_records(&rs);
                let tips: Vec<Value> = shown
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let (h, l) = request_tip(r, i + 1, 0);
                        tip_json(h, l)
                    })
                    .collect();
                json!({
                    "spoken": waterfall_spoken(&rs),
                    "title": waterfall_title(rs.len()),
                    "tips": tips,
                })
            }
            "class_lines" => {
                let lines: Vec<Value> = class_lines(&case_summary(c))
                    .into_iter()
                    .map(|l| json!({"name": l.name, "detail": l.detail}))
                    .collect();
                json!({ "lines": lines })
            }
            _ => panic!("section {section}"),
        }
    }

    /// The sections that are a whole, not cases.
    fn fixed_words() -> Vec<(&'static str, Value)> {
        use serde_json::json;
        let kinds = [
            UsageKind::Turn,
            UsageKind::SubAgent,
            UsageKind::Compaction,
            UsageKind::Prewarm,
            UsageKind::Bench,
            UsageKind::Unknown,
        ];
        let help: serde_json::Map<String, Value> = TABLE_COLUMNS
            .iter()
            .chain([&TOKENS_COLUMN])
            .filter_map(|c| Some((c.to_string(), Value::from(column_help(c)?))))
            .collect();
        let toks: Vec<Value> = [
            412u64,
            18_200,
            999_999,
            1_000_000,
            2_000_000,
            5_921_000,
            12_345_678,
            99_960_000,
            128_400_000,
        ]
        .iter()
        .map(|n| json!([n, tokens(*n)]))
        .collect();
        let durs: Vec<Value> = [0u64, 45_000, 3_480_000, 3_600_000, 5_220_000, 7_230_000]
            .iter()
            .map(|n| json!([n, duration(*n)]))
            .collect();
        let parts: Vec<&str> = [
            BarPart::Cached,
            BarPart::Fresh,
            BarPart::CacheWrite,
            BarPart::Output,
            BarPart::Missed,
        ]
        .iter()
        .map(|p| p.label())
        .collect();
        let slots: Vec<Value> = [1.0f32, 4.0, 9.0, 12.0, 20.0, 40.0, 66.5, 118.0, 580.0]
            .iter()
            .map(|w| json!([w, bar_width(*w)]))
            .collect();
        let steps: Vec<Value> = [1usize, 7, 14, 15, 30, 31, 92]
            .iter()
            .map(|n| json!([n, date_step(*n)]))
            .collect();
        let dates: Vec<Value> = [
            ("2026-11-23", SeriesUnit::Day),
            ("2026-11-29", SeriesUnit::Day),
        ]
        .iter()
        .map(|(k, u)| json!([k, bar_date(k, *u)]))
        .collect();
        let grid: Vec<Value> = gridlines(0.534, ChartMetric::Cost)
            .iter()
            .map(|g| json!([g.at, g.label]))
            .collect();
        let foot = |left: &[&str]| {
            legend_foot(
                &Legend {
                    shown: vec![0],
                    left_out: left.iter().map(|s| s.to_string()).collect(),
                },
                ChartMetric::Cost,
                "model",
            )
        };
        let sparks: Vec<Value> = [
            vec![Some(1.0), Some(1.0), Some(1.0)],
            vec![Some(1.0), None, Some(2.0), Some(1.0)],
            vec![Some(1.0), Some(2.0), Some(3.0)],
        ]
        .iter()
        .map(|v| json!([v, spark_shown(v)]))
        .collect();
        vec![
            (
                "geometry",
                json!({
                    "bar_width": slots,
                    "date_step": steps,
                    "bar_date": dates,
                    "gridlines": grid,
                    "legend_foot": [
                        [["gpt-5.2 (plan)"], foot(&["gpt-5.2 (plan)"])],
                        [["bonsai-2.5-27b", "granite (no price)"], foot(&["bonsai-2.5-27b", "granite (no price)"])],
                    ],
                    "spark_shown": sparks,
                }),
            ),
            ("numbers", json!({ "tokens": toks, "duration": durs })),
            (
                "columns",
                json!({
                    "table": TABLE_COLUMNS,
                    "tokens": TOKENS_COLUMN,
                    "requests": REQUEST_COLUMNS,
                    "help": help,
                }),
            ),
            (
                "kind_names",
                Value::Object(
                    kinds
                        .iter()
                        .map(|k| (k.as_str().to_string(), Value::from(kind_name(*k))))
                        .collect(),
                ),
            ),
            ("cache_help", json!(CACHE_HELP)),
            (
                "words",
                json!({
                    "speed_title": SPEED_TITLE,
                    "no_speeds": NO_SPEEDS,
                    "not_measured": NOT_MEASURED,
                    "unknown_miss": UNKNOWN_MISS,
                    "waterfall_title": [[5, waterfall_title(5)], [140, waterfall_title(140)]],
                    "bar_parts": parts,
                }),
            ),
        ]
    }

    const CASE_SECTIONS: [&str; 12] = [
        "tiles",
        "speed_lines",
        "where_rows",
        "cache_health",
        "calendar_spoken",
        "chart_name",
        "bucket_tip",
        "total_details",
        "row_cells",
        "request_cells",
        "waterfall_spoken",
        "class_lines",
    ];

    /// Every case of the Usage page's sections says what usage-format.json says. With
    /// `LOW_BLESS_USAGE_FORMAT=<file>`, what they say now is written there instead, for the
    /// fixture to be brought up to date from.
    #[test]
    fn the_usage_page_says_what_usage_format_json_says() {
        let doc = fixture("usage-format.json");
        let mut got = serde_json::Map::new();
        for section in CASE_SECTIONS {
            let cases = doc[section]
                .as_array()
                .unwrap_or_else(|| panic!("{section}"));
            assert!(!cases.is_empty(), "{section}");
            let mut out = Vec::new();
            for c in cases {
                let words = words_of(section, c);
                for (k, v) in words.as_object().unwrap() {
                    if std::env::var_os("LOW_BLESS_USAGE_FORMAT").is_none() {
                        assert_eq!(&c[k], v, "{section}: {} › {k}", c["case"]);
                    }
                }
                out.push(words);
            }
            got.insert(section.into(), Value::Array(out));
        }
        for (section, words) in fixed_words() {
            if std::env::var_os("LOW_BLESS_USAGE_FORMAT").is_none() {
                assert_eq!(doc[section], words, "{section}");
            }
            got.insert(section.into(), words);
        }
        if let Some(path) = std::env::var_os("LOW_BLESS_USAGE_FORMAT") {
            std::fs::write(path, serde_json::to_string_pretty(&got).unwrap()).unwrap();
        }
    }

    #[test]
    fn session_cost_says_what_usage_format_json_says() {
        let doc = fixture("usage-format.json");
        for c in doc["session_cost"].as_array().unwrap() {
            let stats: SessionStats = serde_json::from_value(c["stats"].clone()).unwrap();
            let billing: Option<Billing> = serde_json::from_value(c["billing"].clone()).unwrap();
            let rate: Option<Rate> = c
                .get("price")
                .map(|p| serde_json::from_value(p.clone()).unwrap());
            let w = session_cost(&stats, billing, rate.as_ref());
            assert_eq!(w.status.as_deref(), c["status"].as_str(), "{}", c["case"]);
            assert_eq!(
                w.inspector.as_deref(),
                c["inspector"].as_str(),
                "{}",
                c["case"]
            );
        }
    }

    #[test]
    fn cost_cells_say_what_usage_format_json_says() {
        let doc = fixture("usage-format.json");
        for c in doc["cost_cell"].as_array().unwrap() {
            let billing: Option<Billing> = serde_json::from_value(c["billing"].clone()).unwrap();
            let t = UsageTotals {
                requests: 12,
                cost_usd: c["cost_usd"].as_f64(),
                unpriced: c["unpriced"].as_u64(),
                api_equiv_usd: c["api_equiv_usd"].as_f64(),
                ..Default::default()
            };
            let cell = cost_cell(billing, &t);
            assert_eq!(cell.cell, c["cell"].as_str().unwrap(), "{}", c["case"]);
            assert_eq!(cell.long, c["long"].as_str().unwrap(), "{}", c["case"]);
        }
    }

    #[test]
    fn the_series_unit_switches_at_92_and_730_days() {
        let doc = fixture("usage-format.json");
        for c in doc["series_unit"].as_array().unwrap() {
            let days = c["days"].as_u64().unwrap() as u32;
            let want: SeriesUnit = serde_json::from_value(c["unit"].clone()).unwrap();
            assert_eq!(series_unit(days), want, "{days} days");
        }
    }

    #[test]
    fn prices_and_the_foot_say_their_date() {
        let doc = fixture("usage-format.json");
        for c in doc["prices_as_of"].as_array().unwrap() {
            let got = prices_as_of(
                c["as_of"].as_str().unwrap(),
                c["updated"].as_str(),
                c["today"].as_str().unwrap(),
            );
            assert_eq!(got, c["words"].as_str().unwrap());
        }
        assert_eq!(
            estimate_foot("2026-11-29"),
            doc["estimate_foot"].as_str().unwrap()
        );
        assert_eq!(NOT_CONFIGURED, doc["not_configured"].as_str().unwrap());
    }

    /// "Add a price…" names a model with no price at all before one that is partly priced
    /// (6.13); when every unpriced model is partly priced, the first of them.
    #[test]
    fn the_model_with_no_price_wins_over_a_partly_priced_one() {
        let mut s = summary("by_model");
        // Claude, first in the rows, has a price for most of its requests, not all.
        s.rows[0].totals.unpriced = Some(4);
        assert!(s.rows[0].totals.cost_usd.is_some());
        assert_eq!(s.rows[3].totals.cost_usd, None);
        assert_eq!(first_unpriced_model(&s), Some("openai/gpt-x"));
        // Every unpriced model is partly priced: the first of them.
        s.rows[3].totals.cost_usd = Some(0.01);
        assert_eq!(first_unpriced_model(&s), Some("anthropic/claude-opus-5-5"));
        // None is unpriced: none named.
        s.rows[0].totals.unpriced = None;
        s.rows[3].totals.unpriced = None;
        assert_eq!(first_unpriced_model(&s), None);
        // Only rows by model name one.
        let mut s = summary("by_model");
        s.group = UsageGroup::Day;
        assert_eq!(first_unpriced_model(&s), None);
    }

    #[test]
    fn the_totals_card_reads_the_week_by_model() {
        let s = summary("by_model");
        let cells = total_cells(&s, false);
        // The cost is `format::money`'s, whatever it makes of 2.445.
        let cost = format::money(2.445);
        let words: Vec<(&str, &str, &str)> = cells
            .iter()
            .map(|c| (c.label, c.value.as_str(), c.note.as_str()))
            .collect();
        assert_eq!(
            words,
            [
                ("Cost", cost.as_str(), "estimate"),
                ("Input tokens", "5.9M", "3.7M cached"),
                ("Output tokens", "185K", "21K reasoning"),
                ("Requests", "412", "3 retried"),
                ("Time", "1 h 27 min", ""),
            ]
        );
        assert_eq!(
            plan_api_line(&s, false).as_deref(),
            Some("ChatGPT plan: about $0.548 at API prices")
        );
        let lines: Vec<(String, String)> = class_lines(&s)
            .into_iter()
            .map(|l| (l.name, l.detail))
            .collect();
        assert_eq!(
            lines,
            [
                ("Local".into(), "1.9M input, 88K output".into()),
                (PLAN.into(), "620K input, 41K output".into()),
                ("12 requests have no price".into(), "124K tokens".into()),
            ]
        );
        assert_eq!(first_unpriced_model(&s), Some("openai/gpt-x"));
        let cells: Vec<String> = s
            .rows
            .iter()
            .map(|r| cost_cell(r.billing, &r.totals).cell)
            .collect();
        assert_eq!(
            cells,
            [cost.as_str(), "Plan · ~$0.548", "Local", "no price"]
        );
    }

    #[test]
    fn current_prices_show_beside_the_recorded_ones() {
        let s = summary("by_day_reprice");
        let cells = total_cells(&s, true);
        assert_eq!(cells[0].value, "$2.49");
        assert_eq!(cells[0].note, format!("{} recorded", format::money(2.445)));
        assert_eq!(cost_cell_now(None, &s.rows[0].totals).cell, "$0.242 +");
        assert_eq!(cost_cell(None, &s.rows[0].totals).cell, "$0.237 +");
    }

    #[test]
    fn the_chart_is_named_by_a_sentence() {
        let s = summary("by_model");
        assert_eq!(
            chart_name(&s, ChartMetric::Cost, false),
            "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25 Nov"
        );
        assert!(
            chart_name(&s, ChartMetric::Tokens, false)
                .starts_with("Tokens per day, 23 to 29 Nov. Highest 1.3M tokens on Wed 25 Nov")
        );
    }

    #[test]
    fn the_legend_lists_only_series_above_zero_and_says_what_it_left_out() {
        let g =
            |key: &str, cost: Option<f64>, api: Option<f64>, unpriced: Option<u64>| SeriesGroup {
                key: key.into(),
                label: key.rsplit('/').next().unwrap().into(),
                totals: UsageTotals {
                    requests: 3,
                    cost_usd: cost,
                    api_equiv_usd: api,
                    unpriced,
                    ..Default::default()
                },
            };
        let groups = [
            g("anthropic/claude", Some(1.2), None, None),
            g("chatgpt/gpt-5.2", Some(0.0), Some(0.5), None),
            g("local/bonsai", None, None, None),
            g("x/granite", None, None, Some(2)),
        ];
        let l = legend(&groups, ChartMetric::Cost, false);
        assert_eq!(l.shown, [0]);
        assert_eq!(
            l.left_out,
            ["gpt-5.2 (plan)", "bonsai", "granite (no price)"]
        );
        assert_eq!(
            legend_foot(&l, ChartMetric::Cost, "model").as_deref(),
            Some("3 models have no cost here: gpt-5.2 (plan), bonsai, granite (no price)")
        );
        let all = legend(&groups, ChartMetric::Requests, false);
        assert_eq!(all.shown, [0, 1, 2, 3]);
        assert_eq!(legend_foot(&all, ChartMetric::Requests, "model"), None);
        // A bar is 6 to 40 wide, and dates thin out past 14 bars.
        assert_eq!(bar_width(118.0), BAR_MAX_W);
        assert_eq!(bar_width(12.0), 7.0);
        assert_eq!(bar_width(9.0), BAR_MIN_W);
        assert_eq!((date_step(14), date_step(15), date_step(92)), (1, 2, 7));
        assert_eq!(bar_date("2026-11-23", SeriesUnit::Day), "Mon 23");
        assert_eq!(per_turn_cell(&UsageTotals::default()), "—");
    }

    #[test]
    fn bars_are_whole_points_and_the_highest_fills_the_chart() {
        let s = summary("by_model");
        for metric in ChartMetric::ALL {
            for width in [832.0, 831.5, 400.0, 97.0, 7.0] {
                let b = bars(&s.series, metric, false, None, width, 96.0);
                assert_eq!(b.slots.len(), s.series.len());
                for r in &b.rects {
                    for v in [r.x, r.y, r.w, r.h] {
                        assert_eq!(v, v.round(), "{metric:?} at {width}: {r:?}");
                    }
                    assert!(r.h >= 1.0 && r.y >= 0.0 && r.y + r.h <= 96.0);
                    assert!(r.x >= 0.0 && r.x + r.w <= width.floor());
                    assert!(r.w <= BAR_MAX_W);
                }
                assert!(b.rects.len() <= 4 * s.series.len());
                let top = b.rects.iter().map(|r| r.y).fold(f32::MAX, f32::min);
                assert_eq!(top, 0.0, "{metric:?} at {width}: the highest is 96 high");
                assert_eq!(b.highest, Some(2), "{metric:?}");
                // The columns sit side by side over the whole width.
                let (x, w) = *b.slots.last().unwrap();
                assert_eq!(x + w, width.floor());
            }
        }
        // Tokens: four parts, 2 pt apart, cached at the bottom, the top one rounded.
        let b = bars(&s.series, ChartMetric::Tokens, false, None, 832.0, 96.0);
        let col: Vec<&BarRect> = b.rects.iter().filter(|r| r.bucket == 2).collect();
        assert_eq!(
            col.iter().map(|r| r.part).collect::<Vec<_>>(),
            [
                BarPart::Cached,
                BarPart::Fresh,
                BarPart::CacheWrite,
                BarPart::Output
            ]
        );
        assert_eq!(col[0].y + col[0].h, 96.0);
        for w in col.windows(2) {
            assert_eq!(w[1].y + w[1].h + SEGMENT_GAP, w[0].y);
        }
        assert_eq!(col[3].y, 0.0);
        assert_eq!(
            col.iter().map(|r| r.top).collect::<Vec<_>>(),
            [false, false, false, true]
        );
        // Neighbouring parts take neighbouring slots, bottom up.
        let inks: Vec<Ink> = col.iter().map(|r| r.part.ink()).collect();
        assert_eq!(
            inks,
            [
                Ink::Series(0),
                Ink::Series(1),
                Ink::Series(2),
                Ink::Series(3)
            ]
        );
        // Seven days at 832: bars 24 thick, centred in columns of 118 or 119.
        let b = bars(&s.series, ChartMetric::Cost, false, None, 832.0, 96.0);
        assert!(b.rects.iter().all(|r| r.w == BAR_MAX_W));
        let (sx, sw) = b.slots[0];
        let r = b.rects.iter().find(|r| r.bucket == 0).unwrap();
        assert_eq!(r.x, sx + ((sw - BAR_MAX_W) / 2.0).floor());
        // Nothing to show, nothing drawn.
        assert!(
            bars(&[], ChartMetric::Cost, false, None, 832.0, 96.0)
                .rects
                .is_empty()
        );
    }

    #[test]
    fn a_stacked_chart_draws_each_group_in_its_slot_and_hides_what_the_legend_hides() {
        let s = summary("by_model_stacked");
        assert_eq!(s.series_groups.len(), 4);
        let hidden = BTreeSet::new();
        let stack = Stack {
            groups: &s.series_groups,
            hidden: &hidden,
        };
        let b = bars(
            &s.series,
            ChartMetric::Tokens,
            false,
            Some(&stack),
            832.0,
            96.0,
        );
        let col: Vec<&BarRect> = b.rects.iter().filter(|r| r.bucket == 2).collect();
        assert_eq!(
            col.iter().map(|r| r.part).collect::<Vec<_>>(),
            [
                BarPart::Group(0),
                BarPart::Group(1),
                BarPart::Group(2),
                BarPart::Group(3)
            ]
        );
        assert_eq!(col[3].y, 0.0, "the highest bucket fills the chart");
        // The legend hides Claude: its segments go, and the scale is what is left.
        let hidden: BTreeSet<String> = ["anthropic/claude-opus-5-5".to_string()].into();
        let stack = Stack {
            groups: &s.series_groups,
            hidden: &hidden,
        };
        let b = bars(
            &s.series,
            ChartMetric::Tokens,
            false,
            Some(&stack),
            832.0,
            96.0,
        );
        assert!(b.rects.iter().all(|r| r.part != BarPart::Group(0)));
        assert_eq!(b.rects.iter().map(|r| r.y).fold(f32::MAX, f32::min), 0.0);
        // The tooltip lists every shown group, then the total.
        let (head, lines) = bucket_tip(
            &s.series[2],
            SeriesUnit::Day,
            ChartMetric::Cost,
            false,
            Some(&stack),
        );
        assert_eq!(head, "Wed 25 Nov");
        let names: Vec<&str> = lines.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names[..3], ["gpt-6.2-sol", "bonsai-2.5-27b", "gpt-x"]);
        assert_eq!(
            lines[0].ink,
            Some(Ink::Series(1)),
            "colour follows the group"
        );
        assert_eq!(lines.len(), 4);
        // A summary without groups (an older host) draws unstacked.
        let plain = summary("by_model");
        let b = bars(
            &plain.series,
            ChartMetric::Cost,
            false,
            Some(&stack),
            832.0,
            96.0,
        );
        assert!(b.rects.iter().all(|r| r.part == BarPart::Cost));
    }

    /// 92 days of six groups would be 552 segments: the smallest of each bar go into Other,
    /// and the chart stays within its 400 rectangles.
    #[test]
    fn a_crowded_chart_stays_within_its_rectangles() {
        let s = summary("by_model_stacked");
        let mut groups = s.series_groups.clone();
        for k in ["a", "other"] {
            let mut g = groups[0].clone();
            g.key = k.into();
            groups.push(g);
        }
        let p = &s.series[2];
        let mut point = p.clone();
        point.groups = (0..6).map(|i| p.groups[i % 4].clone()).collect();
        let hidden = BTreeSet::new();
        let stack = Stack {
            groups: &groups,
            hidden: &hidden,
        };
        for n in [92, 105, 131, 200] {
            let series = vec![point.clone(); n];
            for metric in ChartMetric::ALL {
                for st in [None, Some(&stack)] {
                    let b = bars(&series, metric, false, st, 832.0, 96.0);
                    assert!(
                        b.rects.len() + OVERLAY_RECTS <= CHART_RECTS,
                        "{n} {metric:?}: {}",
                        b.rects.len()
                    );
                }
            }
        }
        // At 92 a bar keeps four parts; what went is Other, at the top.
        let b = bars(
            &vec![point.clone(); 92],
            ChartMetric::Tokens,
            false,
            Some(&stack),
            832.0,
            200.0,
        );
        let col: Vec<BarPart> = b
            .rects
            .iter()
            .filter(|r| r.bucket == 0)
            .map(|r| r.part)
            .collect();
        assert_eq!(col.len(), 4);
        assert_eq!(col.last(), Some(&BarPart::Other));
        // The waterfall too.
        let page: UsagePage =
            serde_json::from_value(fixture("usage-summary.json")["records"].clone()).unwrap();
        let mut many = Vec::new();
        for i in 0..300 {
            let mut r = page.records[0].clone();
            r.at_ms -= i * 1000;
            r.cache_expect = 100_000;
            many.push(r);
        }
        let w = waterfall(&many, 832.0, 96.0);
        assert!(
            w.rects.len() + OVERLAY_RECTS <= CHART_RECTS,
            "{}",
            w.rects.len()
        );
    }

    #[test]
    fn a_year_by_the_day_is_charted_by_the_week() {
        let mut s = summary("by_model");
        let day = s.series[0].clone();
        s.from = "2025-11-30".into();
        s.series = (0..365)
            .map(|i| UsagePoint {
                key: day_of_number(day_number("2025-11-30").unwrap() + i),
                ..day.clone()
            })
            .collect();
        let (series, unit) = chart_series(&s);
        assert_eq!(unit, SeriesUnit::Week);
        assert_eq!(series.len(), 53);
        assert_eq!(series[0].key, "2025-W48");
        assert_eq!(series.last().unwrap().key, "2026-W48");
        let week = &series[1];
        assert_eq!(week.totals.requests, 7 * day.totals.requests);
        assert_eq!(
            week.totals.ttft_ms, day.totals.ttft_ms,
            "a mean stays a mean"
        );
        assert!(chart_name(&s, ChartMetric::Cost, false).starts_with("Cost per week"));
        // The calendar has every day of the last 53 weeks up to the range's end.
        let c = calendar(&s, ChartMetric::Cost, false).unwrap();
        assert_eq!(c.days.last().unwrap().day, "2026-11-29");
        assert!(c.days.iter().all(|d| d.col < CALENDAR_WEEKS && d.row < 7));
        assert_eq!(c.days.last().unwrap().row, 6, "29 Nov 2026 is a Sunday");
        assert_eq!(c.active, 365);
        assert_eq!(c.months.first().map(|m| m.1), Some("Dec"));
        // A week by the day: no calendar of a year, but its days are there.
        let s = summary("by_model");
        let c = calendar(&s, ChartMetric::Cost, false).unwrap();
        assert_eq!(c.active, 7);
        assert_eq!(
            calendar_spoken(&c, ChartMetric::Cost),
            "7 active days. Busiest: Wed 25 Nov, $0.534"
        );
        let levels: Vec<u8> = c.days.iter().map(|d| d.level).collect();
        assert!(levels.iter().all(|l| (1..=4).contains(l)));
        assert_eq!(c.days[c.busiest.unwrap()].level, 4);
    }

    #[test]
    fn the_tiles_read_spend_tokens_cache_speed_and_work() {
        let s = summary("by_model");
        let t = tiles(&s, false);
        let words: Vec<(&str, &str, &str)> = t
            .iter()
            .map(|c| (c.label, c.value.as_str(), c.note.as_str()))
            .collect();
        let cost = format::money(2.445);
        assert_eq!(
            words,
            [
                (
                    "Spend",
                    cost.as_str(),
                    "ChatGPT plan: about $0.548 at API prices"
                ),
                ("Tokens", "6.1M", "5.9M input · 185K output"),
                ("Cache", "62 % cached", "saved $13.95"),
                ("Speed", "27 tok/s", "1.4 s to first token"),
                ("Work", "412 requests", "1 h 27 min · 3 retried"),
            ]
        );
        assert_eq!(
            t[0].spoken(),
            format!("{cost}, ChatGPT plan: about $0.548 at API prices")
        );
        assert_eq!(t[2].spoken(), "62 percent cached, saved $13.95, writes 61K");
        assert_eq!(t[2].note2, "writes 61K");
        // No turns in this summary: no per-turn lines.
        assert!(t[0].note2.is_empty() && t[1].note2.is_empty() && t[4].note2.is_empty());
        let d = total_details(&s.total, None, false);
        let get = |k: &str| d.iter().find(|(l, _)| l == k).map(|(_, v)| v.as_str());
        assert_eq!(get("Input tokens"), Some("5,921,000"));
        assert_eq!(get("Cached tokens"), Some("3,680,000 · 62 %"));
        assert_eq!(get("Cache writes"), Some("61,000"));
        assert_eq!(get("Output tokens"), Some("185,000"));
        assert_eq!(get("Reasoning tokens"), Some("21,000"));
        assert_eq!(get("First token"), Some("1.4 s"));
        assert_eq!(get("Output speed"), Some("27 tok/s"));
        assert_eq!(cached_share(&s.rows[0].totals), "94 %");
        assert_eq!(cached_share(&UsageTotals::default()), "\u{2013}");
        for tile in &t {
            assert_eq!(tile.spark.len(), 7, "{}", tile.label);
        }
        // The sparkline: the highest at the top, zero on the bottom edge, gaps kept.
        let runs = spark(&[Some(0.0), Some(2.0), None, Some(1.0)], 30.0, 10.0);
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0], [(0.0, 10.0), (10.0, 0.0)]);
        assert_eq!(runs[1].len(), 2, "a lone point is a short line");
        let long: Vec<Option<f64>> = (0..365).map(|i| Some(i as f64)).collect();
        let n: usize = spark(&long, 100.0, 10.0).iter().map(|r| r.len()).sum();
        assert!(n <= SPARK_POINTS);
    }

    #[test]
    fn where_it_went_is_largest_first_with_its_share() {
        let s = summary("by_model");
        let rows = where_rows(&s, ChartMetric::Cost, false, 8);
        let got: Vec<(&str, String)> = rows
            .iter()
            .map(|r| (r.label.as_str(), r.spoken()))
            .collect();
        let cost = format::money(2.445);
        assert_eq!(
            got,
            [
                ("claude-opus-5-5", format!("{cost}, 100 percent")),
                ("gpt-6.2-sol", "Plan · ~$0.548".into()),
                ("bonsai-2.5-27b", "Local".into()),
                ("gpt-x", "no price".into()),
            ]
        );
        let rows = where_rows(&s, ChartMetric::Tokens, false, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "claude-opus-5-5");
        assert_eq!(rows[1].label, "bonsai-2.5-27b");
        assert_eq!(rows[1].spoken(), "2M tokens, 33 percent");
    }

    #[test]
    fn cache_health_says_the_share_the_misses_and_what_they_re_read() {
        let s = summary("by_model");
        let h = cache_health(&s).unwrap();
        assert_eq!(
            h.line,
            "62 % of input cached · 6 avoidable misses · $1.08 re-read"
        );
        assert_eq!(
            h.spoken(),
            "62 percent of input cached, 6 avoidable misses, $1.08 re-read"
        );
        let names: Vec<&str> = h.miss_rows.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Expired", "Effort changed", "Model changed"]);
        assert_eq!(
            h.miss_rows[0].detail,
            "4 requests · 192K tok re-read · $0.864"
        );
        assert!(!h.unknown);
        let mut s = summary("by_model");
        s.cache_misses.clear();
        assert_eq!(
            cache_health(&s).unwrap().line,
            "62 % of input cached · no avoidable misses"
        );
        s.total.usage = Default::default();
        assert_eq!(cache_health(&s), None);
        // The Cache chart: read from the cache, and what was expected and missed on top.
        let s = summary("by_model");
        let ps = parts(&s.series[2], ChartMetric::Cache, false, None);
        assert_eq!(
            ps,
            [(BarPart::Cached, 803_883.0), (BarPart::Missed, 43_689.0)]
        );
    }

    #[test]
    fn the_waterfall_has_a_bar_a_request_and_marks_a_miss() {
        let page: UsagePage =
            serde_json::from_value(fixture("usage-summary.json")["records"].clone()).unwrap();
        let mut r = page.records.clone();
        assert_eq!(waterfall_spoken(&r), "5 requests. None missed the cache");
        // The oldest first; the compaction (seq 8) missed what the request before sent.
        r[2].cache_expect = 90_000;
        r[2].cache_miss = Some(low_types::CacheMiss::Expired);
        let shown = waterfall_records(&r);
        assert_eq!(shown[0].seq, 6);
        assert_eq!(
            waterfall_spoken(&r),
            "5 requests. Request 3 missed the cache: expired"
        );
        let b = waterfall(&r, 400.0, 96.0);
        let flags: Vec<&BarRect> = b.rects.iter().filter(|x| x.part == BarPart::Flag).collect();
        assert_eq!(flags.len(), 1);
        assert_eq!(flags[0].bucket, 2);
        assert_eq!(flags[0].part.ink(), Ink::Warning);
        let top = b
            .rects
            .iter()
            .filter(|x| x.bucket == 2 && x.part != BarPart::Flag)
            .map(|x| x.y)
            .fold(f32::MAX, f32::min);
        assert!(
            flags[0].y + flags[0].h <= top,
            "the mark sits above its bar"
        );
        let (head, lines) = request_tip(shown[2], 3, 0);
        assert_eq!(lines[0].value, "46,000");
        assert!(head.starts_with("Request 3 · Compaction · "), "{head}");
        assert_eq!(
            lines.last().map(|l| l.name.as_str()),
            Some("missed the cache: expired")
        );
    }

    #[test]
    fn a_range_of_dates_reads_short() {
        assert_eq!(range_words("2026-11-23", "2026-11-29"), "23 to 29 Nov");
        assert_eq!(range_words("2026-11-23", "2026-12-05"), "23 Nov to 5 Dec");
        assert_eq!(
            range_words("2025-12-23", "2026-01-05"),
            "23 Dec 2025 to 5 Jan 2026"
        );
        assert_eq!(range_words("2026-11-29", "2026-11-29"), "29 Nov");
        assert_eq!(date_weekday("2026-11-25"), "Wed 25 Nov");
        assert_eq!(days_in("2026-11-23", "2026-11-29"), Some(7));
        assert_eq!(
            bucket_days("2026-W48"),
            Some(("2026-11-23".into(), "2026-11-29".into()))
        );
        assert_eq!(
            bucket_days("2026-W01"),
            Some(("2025-12-29".into(), "2026-01-04".into()))
        );
        assert_eq!(
            bucket_days("2026-02"),
            Some(("2026-02-01".into(), "2026-02-28".into()))
        );
        assert_eq!(
            bucket_days("2026-11-25"),
            Some(("2026-11-25".into(), "2026-11-25".into()))
        );
        assert_eq!(clock_time(1_796_117_400_000, 0), "09:30");
        assert_eq!(today(1_796_117_400, 0), "2026-12-01");
        assert_eq!(today(1_796_083_199, 0), "2026-11-30");
        assert_eq!(clock_time(1_796_117_400_000, 19_800), "15:00");
    }

    #[test]
    fn numbers_read_as_7_9_says_with_millions() {
        assert_eq!(tokens(412), "412");
        assert_eq!(tokens(18_200), "18.2K");
        assert_eq!(tokens(999_999), "1000K");
        assert_eq!(tokens(5_921_000), "5.9M");
        assert_eq!(tokens(2_000_000), "2M");
        assert_eq!(tokens(12_345_678), "12.3M");
        assert_eq!(tokens(128_400_000), "128M");
        assert_eq!(duration(45_000), "45 s");
        assert_eq!(duration(3_480_000), "58 min");
        assert_eq!(duration(5_220_000), "1 h 27 min");
        assert_eq!(duration(7_200_000), "2 h");
        assert_eq!(
            prices_updated(&low_types::PricesUpdated {
                as_of: "2026-12-15".into(),
                changed: 3,
                added: 2,
                removed: 0
            }),
            "3 prices changed, 2 added."
        );
    }

    #[test]
    fn a_sessions_requests_read_by_kind() {
        let page: UsagePage =
            serde_json::from_value(fixture("usage-summary.json")["records"].clone()).unwrap();
        let r = &page.records;
        assert_eq!(kind_chip(&r[0]), "Turn 4");
        assert_eq!(kind_chip(&r[1]), "Sub-agent");
        assert_eq!(kind_chip(&r[2]), "Compaction");
        assert_eq!(record_read(&r[0]), "1.2K · 48K cached · 900 cache writes");
        assert_eq!(record_written(&r[0]), "412");
        let c = request_cells(&r[0], 0);
        assert_eq!(
            (c.input.as_str(), c.cached.as_str(), c.output.as_str()),
            ("50,100", "48,000 · 95 %", "412")
        );
        assert_eq!((c.took.as_str(), c.ttft.as_str()), ("8.4 s", "0.9 s"));
        assert_eq!(c.tps, "55 tok/s");
        assert_eq!(request_cells(&r[3], 0).input, "800");
        assert_eq!(request_cells(&r[3], 0).tps, "");
        assert_eq!(record_took(&r[0]), "8.4 s · first token 0.9 s");
        assert_eq!(record_cost(&r[0]).cell, "$0.027");
        // A partial request whose provider reported only its prompt, without a price.
        assert_eq!(record_read(&r[3]), "800");
        assert_eq!(record_cost(&r[3]).cell, NO_PRICE);
        assert_eq!(
            rate_words(&Rate {
                input: 4.0,
                output: 20.0,
                as_of: Some("2026-11-29".into()),
                ..Default::default()
            }),
            "$4 in / $20 out per million tokens · as of 29 Nov 2026"
        );
        assert!(price_snippet(Some("openai/gpt-x")).contains("model = \"gpt-x\""));
        let _ = UsageGroup::Model;
    }
}
