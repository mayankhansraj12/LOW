//! `/usage` in a session: a short text report (plan section 4.2): the totals of a range,
//! the top five models and this session's line. It reads the month indexes only, and
//! never runs the import of older sessions.

use super::Store;
use super::query::{date, days_in};
use crate::config::{Config, Paths};
use crate::pricing::PriceBook;
use low_types::{
    Billing, SessionId, UsageGroup, UsageQuery, UsageRange, UsageSummary, UsageTotals,
};
use std::fmt::Write;

/// How many models the report lists.
const TOP: usize = 5;

/// Past this many days, the prices' date says they may have changed.
const STALE_DAYS: i64 = 180;

pub(super) fn report(
    paths: &Paths,
    cfg: &Config,
    range: Option<&str>,
    session: Option<&SessionId>,
) -> String {
    let store = Store::open(paths);
    let (book, _) = PriceBook::load(cfg, paths);
    let today = super::today();
    let arg = range.unwrap_or("week").trim();
    let only_session = arg == "session";
    let range = match UsageRange::parse(arg) {
        Some(r) => r,
        None if only_session => UsageRange::All,
        None => {
            return format!("Unknown range `{arg}`: use day, week, month, year, all or session.");
        }
    };
    let q = UsageQuery {
        range: Some(range),
        group: UsageGroup::Model,
        session: session.filter(|_| only_session).cloned(),
        ..Default::default()
    };
    let s = match store.summary(&q, &book, &today) {
        Ok(s) => s,
        Err(e) => return format!("Could not read the usage history: {e}"),
    };
    let mut out = String::new();
    let o = &mut out;
    let what = if only_session {
        "this session".to_string()
    } else {
        range_words(range, &s)
    };
    let _ = writeln!(o, "Usage, {what} · {}", prices_words(&s, &today));
    if s.total.requests == 0 {
        let _ = writeln!(o, "No requests yet.");
    } else {
        let _ = writeln!(o, "{}", totals_line(&s.total, true));
        for line in class_lines(&s) {
            let _ = writeln!(o, "{line}");
        }
        let _ = writeln!(o, "Top models:");
        let width = s
            .rows
            .iter()
            .take(TOP)
            .map(|r| r.key.chars().count())
            .max()
            .unwrap_or(0);
        for r in s.rows.iter().take(TOP) {
            let _ = writeln!(
                o,
                "  {:width$}  {:>6} {}  {}",
                r.key,
                count(r.totals.requests),
                if r.totals.requests == 1 {
                    "request "
                } else {
                    "requests"
                },
                cost_long(r.billing, &r.totals),
            );
        }
        if s.rows.len() > TOP {
            let _ = writeln!(o, "  and {} more", s.rows.len() - TOP);
        }
    }
    if !only_session && let Some(id) = session {
        let q = UsageQuery {
            range: Some(UsageRange::All),
            group: UsageGroup::Model,
            session: Some(id.clone()),
            ..Default::default()
        };
        if let Ok(t) = store.summary(&q, &book, &today)
            && t.total.requests > 0
        {
            let billing = (t.billing.len() == 1).then(|| t.billing[0].billing);
            let _ = writeln!(
                o,
                "This session: {} · {}",
                totals_line(&t.total, false),
                cost_long(billing, &t.total)
            );
        }
    }
    if !s.imported {
        let _ = writeln!(
            o,
            "Older sessions are not counted yet: run `low usage` once."
        );
    }
    let _ = write!(
        o,
        "Costs are estimates from list prices. Your provider's invoice is what you pay."
    );
    out
}

/// `the last 7 days (23 to 29 Nov 2026)`.
fn range_words(range: UsageRange, s: &UsageSummary) -> String {
    let span = span_words(&s.from, &s.to);
    match range {
        UsageRange::Day => format!("today ({span})"),
        UsageRange::Week => format!("the last 7 days ({span})"),
        UsageRange::Month => format!("the last 30 days ({span})"),
        UsageRange::Year => format!("the last 365 days ({span})"),
        UsageRange::All => format!("everything recorded ({span})"),
    }
}

/// `23 to 29 Nov 2026`, `30 Nov to 6 Dec 2026`, `29 Nov 2026`.
pub(super) fn span_words(from: &str, to: &str) -> String {
    let (Ok(a), Ok(b)) = (date(from), date(to)) else {
        return format!("{from} to {to}");
    };
    if a == b {
        return a.strftime("%-d %b %Y").to_string();
    }
    let first = if a.year() != b.year() {
        a.strftime("%-d %b %Y")
    } else if a.month() != b.month() {
        a.strftime("%-d %b")
    } else {
        a.strftime("%-d")
    };
    format!("{first} to {}", b.strftime("%-d %b %Y"))
}

/// `prices as of 29 Nov 2026`, and whether they may have changed.
pub(super) fn prices_words(s: &UsageSummary, today: &str) -> String {
    let Some(as_of) = s.prices.as_of.as_deref() else {
        return "no prices are dated".into();
    };
    let day = date(as_of)
        .map(|d| d.strftime("%-d %b %Y").to_string())
        .unwrap_or_else(|_| as_of.to_string());
    let old = match (date(as_of), date(today)) {
        (Ok(a), Ok(t)) => days_in(a, t) - 1 > STALE_DAYS,
        _ => false,
    };
    if old {
        format!("prices as of {day}; they may have changed")
    } else {
        format!("prices as of {day}")
    }
}

/// `412 requests · 4.1M read (3.9M from cache) · 88.4K written · $7.41`.
fn totals_line(t: &UsageTotals, cost: bool) -> String {
    let mut s = format!(
        "{} {} · {} read",
        count(t.requests),
        if t.requests == 1 {
            "request"
        } else {
            "requests"
        },
        tokens(t.usage.prompt_total())
    );
    if t.usage.cache_read > 0 {
        let _ = write!(s, " ({} from cache)", tokens(t.usage.cache_read));
    }
    let _ = write!(s, " · {} written", tokens(t.usage.output));
    if cost && let Some(c) = t.cost_usd {
        let _ = write!(s, " · {}", money(c));
    }
    s
}

/// The lines under the totals: requests without a price, the plan at API prices, local.
fn class_lines(s: &UsageSummary) -> Vec<String> {
    let mut out = Vec::new();
    for b in &s.billing {
        let t = &b.totals;
        match b.billing {
            Billing::Metered => {
                if let Some(n) = t.unpriced {
                    out.push(format!("{} without a price.", requests(n)));
                }
            }
            Billing::Plan => out.push(match t.api_equiv_usd {
                Some(c) => format!(
                    "Included in your ChatGPT plan: {} · about {} at API prices.",
                    requests(t.requests),
                    money(c)
                ),
                None => format!("Included in your ChatGPT plan: {}.", requests(t.requests)),
            }),
            Billing::Local => out.push(format!("Local: {}.", requests(t.requests))),
        }
    }
    out
}

fn requests(n: u64) -> String {
    match n {
        1 => "1 request".into(),
        n => format!("{} requests", count(n)),
    }
}

/// The long words of a cost (ui-spec 7.9): `$2.45 · 12 requests have no price`, `Included
/// in your ChatGPT plan · about $0.548 at API prices`, `Local`.
pub(super) fn cost_long(billing: Option<Billing>, t: &UsageTotals) -> String {
    match billing {
        Some(Billing::Local) => "Local".into(),
        Some(Billing::Plan) => match t.api_equiv_usd {
            Some(c) => format!(
                "Included in your ChatGPT plan · about {} at API prices",
                money(c)
            ),
            None => "Included in your ChatGPT plan".into(),
        },
        _ => match (t.cost_usd, t.unpriced) {
            (Some(c), Some(n)) => format!(
                "{} · {n} {} no price",
                money(c),
                if n == 1 {
                    "request has"
                } else {
                    "requests have"
                }
            ),
            (Some(c), None) => money(c),
            (None, Some(_)) => "No price for this model".into(),
            (None, None) => money(0.0),
        },
    }
}

/// `$0.042` below a dollar, `$1.37` from one.
pub(super) fn money(usd: f64) -> String {
    let mills = (usd.max(0.0) * 1000.0).round() as u64;
    if mills < 1000 {
        format!("$0.{mills:03}")
    } else {
        let cents = (usd * 100.0).round() as u64;
        format!("${}.{:02}", cents / 100, cents % 100)
    }
}

/// `950`, `18.2K`, `128K`, `4.1M`.
pub(super) fn tokens(n: u64) -> String {
    let tenths = |v: u64| {
        if v.is_multiple_of(10) {
            (v / 10).to_string()
        } else {
            format!("{}.{}", v / 10, v % 10)
        }
    };
    if n < 1000 {
        n.to_string()
    } else if n < 100_000 {
        format!("{}K", tenths((n + 50) / 100))
    } else if n < 999_500 {
        format!("{}K", (n + 500) / 1000)
    } else if n < 100_000_000 {
        format!("{}M", tenths((n + 50_000) / 100_000))
    } else {
        format!("{}M", (n + 500_000) / 1_000_000)
    }
}

/// `1,240`.
pub(super) fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        assert_eq!(tokens(950), "950");
        assert_eq!(tokens(18_200), "18.2K");
        assert_eq!(tokens(64_000), "64K");
        assert_eq!(tokens(128_400), "128K");
        assert_eq!(tokens(4_100_000), "4.1M");
        assert_eq!(tokens(999_700), "1M");
        assert_eq!(money(0.0421), "$0.042");
        assert_eq!(money(7.41), "$7.41");
        assert_eq!(count(1240), "1,240");
        assert_eq!(span_words("2026-11-23", "2026-11-29"), "23 to 29 Nov 2026");
        assert_eq!(
            span_words("2026-11-30", "2026-12-06"),
            "30 Nov to 6 Dec 2026"
        );
        assert_eq!(
            span_words("2026-12-30", "2027-01-05"),
            "30 Dec 2026 to 5 Jan 2027"
        );
        let t = UsageTotals {
            cost_usd: Some(2.45),
            unpriced: Some(12),
            ..Default::default()
        };
        assert_eq!(
            cost_long(Some(Billing::Metered), &t),
            "$2.45 · 12 requests have no price"
        );
        let plan = UsageTotals {
            api_equiv_usd: Some(0.548),
            ..Default::default()
        };
        assert_eq!(
            cost_long(Some(Billing::Plan), &plan),
            "Included in your ChatGPT plan · about $0.548 at API prices"
        );
        let none = UsageTotals {
            unpriced: Some(3),
            ..Default::default()
        };
        assert_eq!(
            cost_long(Some(Billing::Metered), &none),
            "No price for this model"
        );
    }
}
