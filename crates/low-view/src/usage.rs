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
    Billing, Rate, SeriesUnit, SessionStats, UsageKind, UsagePoint, UsageRecord, UsageSummary,
    UsageTotals,
};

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

/// Tokens as 7.9 says, and from a million one decimal and M: `5.9M`, `12M`.
pub fn tokens(n: u64) -> String {
    if n < 1_000_000 {
        return format::tokens(n);
    }
    let tenths = (n + 50_000) / 100_000;
    if tenths >= 100 {
        format!("{}M", (n + 500_000) / 1_000_000)
    } else if tenths.is_multiple_of(10) {
        format!("{}M", tenths / 10)
    } else {
        format!("{}.{}M", tenths / 10, tenths % 10)
    }
}

/// Time spent on requests: `45 s`, `58 min`, `1 h 27`.
pub fn duration(ms: u64) -> String {
    let secs = (ms + 500) / 1000;
    if secs < 60 {
        return format!("{secs} s");
    }
    let minutes = (secs + 30) / 60;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02}", minutes / 60, minutes % 60)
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

/// Cost, Tokens read, Tokens written, Requests, Time.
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
            label: "Tokens read",
            value: tokens(t.usage.prompt_total()),
            note: format!("{} from cache", tokens(t.usage.cache_read)),
        },
        TotalCell {
            label: "Tokens written",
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
    /// "1.9M read, 88K written", "124K tokens"; may be empty.
    pub detail: String,
}

/// Local, the plan, then the requests without a price.
pub fn class_lines(s: &UsageSummary) -> Vec<ClassLine> {
    let mut out = Vec::new();
    let rw = |t: &UsageTotals| {
        format!(
            "{} read, {} written",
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

/// What a request read: "1.2K · 48K cached · 900 written to cache".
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
        s.push_str(&format!(" · {} written to cache", tokens(u.cache_write)));
    }
    s
}

/// What a request wrote: "412", "1.9K · 120 reasoning".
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
// The chart

/// What the chart shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChartMetric {
    /// One `accent` bar per bucket: what was billed.
    #[default]
    Cost,
    /// Three stacked segments: cached read, fresh input, written.
    Tokens,
}

impl ChartMetric {
    pub const ALL: [ChartMetric; 2] = [ChartMetric::Cost, ChartMetric::Tokens];

    pub fn label(self) -> &'static str {
        match self {
            ChartMetric::Cost => "Cost",
            ChartMetric::Tokens => "Tokens",
        }
    }
}

/// A part of a bar, which decides its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BarPart {
    /// `accent`.
    Cost,
    /// Cached read, `tool`; at the bottom of a stack.
    Cached,
    /// Fresh input (and what was written to the cache), `accent`.
    Fresh,
    /// Written, `user`; at the top.
    Written,
}

/// One flat rectangle of the chart, in whole points from the chart's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarRect {
    pub bucket: usize,
    pub part: BarPart,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// The chart's geometry for one width, height and metric.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bars {
    /// Each bucket's column, `(x, w)`: what a click or the hover hits.
    pub slots: Vec<(f32, f32)>,
    pub rects: Vec<BarRect>,
    /// The highest bucket's value, and which bucket it is.
    pub max: f64,
    pub highest: Option<usize>,
}

/// A bucket's value for the metric: its cost (at today's prices with `now`, when the
/// summary has them), or its tokens read and written.
pub fn point_value(p: &UsagePoint, metric: ChartMetric, now: bool) -> f64 {
    match metric {
        ChartMetric::Cost => {
            let t = &p.totals;
            let v = if now {
                t.cost_now_usd.or(t.cost_usd)
            } else {
                t.cost_usd
            };
            v.unwrap_or(0.0).max(0.0)
        }
        ChartMetric::Tokens => (p.totals.usage.prompt_total() + p.totals.usage.output) as f64,
    }
}

/// The gap between bars for the room each has.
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

/// The bars of `series` in a chart `width` x `height` points: whole points everywhere, at
/// most three rectangles a bucket, no grid.
pub fn bars(
    series: &[UsagePoint],
    metric: ChartMetric,
    now: bool,
    width: f32,
    height: f32,
) -> Bars {
    let n = series.len();
    let (width, height) = (width.floor().max(0.0), height.floor().max(0.0));
    if n == 0 || width < 1.0 || height < 1.0 {
        return Bars::default();
    }
    let gap = bar_gap(width / n as f32);
    let w = ((width - gap * (n as f32 - 1.0)) / n as f32)
        .floor()
        .max(1.0);
    let used = w * n as f32 + gap * (n as f32 - 1.0);
    let x0 = ((width - used) / 2.0).floor().max(0.0);
    let values: Vec<f64> = series.iter().map(|p| point_value(p, metric, now)).collect();
    let (highest, max) = values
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
    for (i, (p, v)) in series.iter().zip(&values).enumerate() {
        let x = x0 + i as f32 * (w + gap);
        out.slots.push((x, w));
        if max <= 0.0 || *v <= 0.0 {
            continue;
        }
        let h = ((f64::from(height) * v / max).round() as f32).clamp(1.0, height);
        match metric {
            ChartMetric::Cost => out.rects.push(BarRect {
                bucket: i,
                part: BarPart::Cost,
                x,
                y: height - h,
                w,
                h,
            }),
            ChartMetric::Tokens => {
                let u = &p.totals.usage;
                let parts = [
                    (BarPart::Cached, u.cache_read as f64),
                    (BarPart::Fresh, (u.input + u.cache_write) as f64),
                    (BarPart::Written, u.output as f64),
                ];
                let shown: Vec<(BarPart, f64)> =
                    parts.into_iter().filter(|(_, v)| *v > 0.0).collect();
                let gaps = shown.len().saturating_sub(1) as f32;
                // Too short for each part and the 1 pt between them: the largest alone.
                if h < shown.len() as f32 + gaps {
                    let (part, _) = shown
                        .iter()
                        .copied()
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .unwrap_or((BarPart::Fresh, 0.0));
                    out.rects.push(BarRect {
                        bucket: i,
                        part,
                        x,
                        y: height - h,
                        w,
                        h,
                    });
                    continue;
                }
                let vals: Vec<f64> = shown.iter().map(|(_, v)| *v).collect();
                let hs = split(h - gaps, &vals);
                let mut bottom = height;
                for ((part, _), sh) in shown.iter().zip(hs) {
                    out.rects.push(BarRect {
                        bucket: i,
                        part: *part,
                        x,
                        y: bottom - sh,
                        w,
                        h: sh,
                    });
                    bottom -= sh + 1.0;
                }
            }
        }
    }
    out
}

/// A value as the chart labels it: "$0.534", "1.3M".
pub fn chart_value(v: f64, metric: ChartMetric) -> String {
    match metric {
        ChartMetric::Cost => format::money(v),
        ChartMetric::Tokens => tokens(v.max(0.0).round() as u64),
    }
}

/// The chart's accessible name: "Cost per day, 23 to 29 Nov. Highest $0.534 on Wed 25
/// Nov".
pub fn chart_name(s: &UsageSummary, metric: ChartMetric, now: bool) -> String {
    let unit = match s.series_unit {
        SeriesUnit::Hour => "hour",
        SeriesUnit::Day => "day",
        SeriesUnit::Week => "week",
        SeriesUnit::Month => "month",
    };
    let mut name = format!(
        "{} per {unit}, {}",
        metric.label(),
        range_words(&s.from, &s.to)
    );
    let b = bars(&s.series, metric, now, 1.0, 1.0);
    if let Some(i) = b.highest {
        name.push_str(&format!(
            ". Highest {} {}",
            chart_value(b.max, metric),
            bucket_when(&s.series[i].key, s.series_unit)
        ));
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;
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
                ("Tokens read", "5.9M", "3.7M from cache"),
                ("Tokens written", "185K", "21K reasoning"),
                ("Requests", "412", "3 retried"),
                ("Time", "1 h 27", ""),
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
                ("Local".into(), "1.9M read, 88K written".into()),
                (PLAN.into(), "620K read, 41K written".into()),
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
                .starts_with("Tokens per day, 23 to 29 Nov. Highest 1.3M on Wed 25 Nov")
        );
    }

    #[test]
    fn bars_are_whole_points_and_the_highest_fills_the_chart() {
        let s = summary("by_model");
        for metric in ChartMetric::ALL {
            for width in [832.0, 831.5, 400.0, 97.0, 7.0] {
                let b = bars(&s.series, metric, false, width, 96.0);
                assert_eq!(b.slots.len(), s.series.len());
                for r in &b.rects {
                    for v in [r.x, r.y, r.w, r.h] {
                        assert_eq!(v, v.round(), "{metric:?} at {width}: {r:?}");
                    }
                    assert!(r.h >= 1.0 && r.y >= 0.0 && r.y + r.h <= 96.0);
                    assert!(r.x >= 0.0 && r.x + r.w <= width.floor());
                }
                assert!(b.rects.len() <= 3 * s.series.len());
                let top = b.rects.iter().map(|r| r.y).fold(f32::MAX, f32::min);
                assert_eq!(top, 0.0, "{metric:?} at {width}: the highest is 96 high");
                assert_eq!(b.highest, Some(2));
            }
        }
        // Tokens: three parts, 1 pt apart, cached at the bottom.
        let b = bars(&s.series, ChartMetric::Tokens, false, 832.0, 96.0);
        let col: Vec<&BarRect> = b.rects.iter().filter(|r| r.bucket == 2).collect();
        assert_eq!(
            col.iter().map(|r| r.part).collect::<Vec<_>>(),
            [BarPart::Cached, BarPart::Fresh, BarPart::Written]
        );
        assert_eq!(col[0].y + col[0].h, 96.0);
        assert_eq!(col[1].y + col[1].h + 1.0, col[0].y);
        assert_eq!(col[2].y + col[2].h + 1.0, col[1].y);
        assert_eq!(col[2].y, 0.0);
        // Seven days at 832: 8 between bars.
        let b = bars(&s.series, ChartMetric::Cost, false, 832.0, 96.0);
        assert_eq!(b.slots[1].0 - b.slots[0].0 - b.slots[0].1, 8.0);
        // Nothing to show, nothing drawn.
        assert!(
            bars(&[], ChartMetric::Cost, false, 832.0, 96.0)
                .rects
                .is_empty()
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
        assert_eq!(tokens(12_345_678), "12M");
        assert_eq!(duration(45_000), "45 s");
        assert_eq!(duration(3_480_000), "58 min");
        assert_eq!(duration(5_220_000), "1 h 27");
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
        assert_eq!(
            record_read(&r[0]),
            "1.2K · 48K cached · 900 written to cache"
        );
        assert_eq!(record_written(&r[0]), "412");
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
