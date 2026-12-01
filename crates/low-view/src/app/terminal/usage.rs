//! Usage (plan-tui-settings 3.16): the apps' Usage page, full width. The state is
//! [`UsageModel`] and every word is [`crate::usage`]'s, which `usage-format.json` locks;
//! what only the terminal keeps (the tile and the bar under the cursor, the span being
//! drawn, which popup is open) is in [`TerminalState::open`] as `usage.<name>=<value>`.
//!
//! The parts are items in order: the range, the five tiles, "Not in the total", the chart,
//! "Where it went", "When you work" (Year and All), Cache health, the table's controls and
//! its rows, the foot. A session's requests and the Prices box replace them while open.
//! The screen in `low-tui` draws the chart, the bars and the table's columns from the same
//! model; ← and → reach [`input`] as `Input::Act('←')` and `Input::Act('→')`.

use super::{Act, Ask, Detail, Does, Editor, Input, Item, Kind, Step, TerminalState};
use crate::app::action::{Effect, UiAction};
use crate::app::model::AppModel;
use crate::app::usage::{Column, UsageAction, UsageEffect, UsageModel};
use crate::usage::{self as u, ChartMetric};
use crate::words;
use low_types::{
    ExportFormat, ExportWhat, Level, PriceOrigin, SeriesBy, UsageGroup, UsageKind, UsageRange,
};

// ---------------------------------------------------------------------------------------
// The words only the terminal's Usage has (plan-tui-settings 3.16)
// ---------------------------------------------------------------------------------------

pub(crate) const LOADING: &str = "◌ Loading";
pub(crate) const EMPTY_NOTE: &str = "The tokens and cost of every request appear here.";
pub(crate) const CHECK_PRICES: &str = "Check for latest prices";
pub(crate) const CHECKING_PRICES: &str = "Checking…";
pub(crate) const PROMPT_CACHING: &str = "Prompt caching";
pub(crate) const FILTERS: &str = "Filters";
pub(crate) const ALL_PROJECTS: &str = "All projects";
pub(crate) const ALL_MODELS: &str = "All models";
pub(crate) const ALL_PROVIDERS: &str = "All providers";
pub(crate) const ALL_KINDS: &str = "All kinds";
pub(crate) const SORT_BY: &str = "Sort by";
pub(crate) const LEGEND: &str = "Legend";
pub(crate) const SAVE_TO: &str = "Save to";
pub(crate) const OPEN_IN_TERMINAL: &str =
    "This terminal shows one session. Resume it with the command.";
pub(crate) const PRICE_COPIED: &str = "Copied the price row";
pub(crate) const PLAN_LIMITS_URL: &str = low_types::CHATGPT_USAGE_URL;
pub(crate) const LAST_SHOWN: &str = "The last series shown cannot be hidden.";
pub(crate) const APPROXIMATE: &str = "Approximate";

/// The ranges of the head, in order (`1` to `5`).
pub const RANGES: [(UsageRange, &str); 5] = [
    (UsageRange::Day, words::RANGE_TODAY),
    (UsageRange::Week, words::RANGE_7_DAYS),
    (UsageRange::Month, words::RANGE_30_DAYS),
    (UsageRange::Year, words::RANGE_YEAR),
    (UsageRange::All, words::RANGE_ALL),
];

/// The groupings of the table, in order (`g` goes to the next).
pub const GROUPS: [(UsageGroup, &str); 5] = [
    (UsageGroup::Model, "Model"),
    (UsageGroup::Project, "Project"),
    (UsageGroup::Provider, "Provider"),
    (UsageGroup::Day, "Day"),
    (UsageGroup::Session, "Session"),
];

/// The stackings of the chart (`k` goes to the next).
pub const STACKS: [(Option<SeriesBy>, &str); 4] = [
    (None, words::NONE),
    (Some(SeriesBy::Model), "Model"),
    (Some(SeriesBy::Project), "Project"),
    (Some(SeriesBy::Kind), "Kind"),
];

/// The four exports, as the apps' menu lists them.
pub const EXPORTS: [(ExportWhat, ExportFormat, &str); 4] = [
    (ExportWhat::Rows, ExportFormat::Csv, words::EXPORT_ROWS_CSV),
    (
        ExportWhat::Rows,
        ExportFormat::Json,
        words::EXPORT_ROWS_JSON,
    ),
    (
        ExportWhat::Records,
        ExportFormat::Csv,
        words::EXPORT_REQUESTS_CSV,
    ),
    (
        ExportWhat::Records,
        ExportFormat::Json,
        words::EXPORT_REQUESTS_JSON,
    ),
];

/// A key of [`TerminalState::open`]'s `usage.` entries.
pub(crate) mod key {
    /// The chart's bar under the cursor.
    pub const BAR: &str = "usage.bar";
    /// Where a span started (`v`).
    pub const SPAN: &str = "usage.span";
    /// Which popup is open: `export`, `path:<n>`, `filters`, `filter:<n>`, `sort`, `legend`.
    pub const POPUP: &str = "usage.popup";
}

pub fn get<'a>(t: &'a TerminalState, name: &str) -> Option<&'a str> {
    let lead = format!("{name}=");
    t.open.iter().find_map(|e| e.strip_prefix(&lead))
}

pub fn set(t: &mut TerminalState, name: &str, value: Option<&str>) {
    let lead = format!("{name}=");
    t.open.retain(|e| !e.starts_with(&lead));
    if let Some(v) = value {
        t.open.insert(format!("{lead}{v}"));
    }
}

fn num(t: &TerminalState, name: &str) -> Option<usize> {
    get(t, name)?.parse().ok()
}

/// "Today  [7 days]  30 days  Year  All".
pub fn range_line(m: &UsageModel) -> String {
    let on = m.range();
    RANGES
        .iter()
        .map(|(r, w)| {
            if on == Some(*r) {
                format!("[{w}]")
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

fn choices<T: PartialEq + Copy>(list: &[(T, &str)], on: T) -> String {
    list.iter()
        .map(|(v, w)| {
            if *v == on {
                format!("[{w}]")
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("  ")
}

/// The bar under the chart's cursor: the one chosen, else the highest, else the last.
pub fn cursor(m: &UsageModel, t: &TerminalState) -> Option<usize> {
    let s = m.summary.as_ref()?;
    let (series, _) = u::chart_series(s);
    if series.is_empty() {
        return None;
    }
    let chosen = num(t, key::BAR).filter(|i| *i < series.len());
    chosen.or_else(|| {
        let vals: Vec<f64> = series
            .iter()
            .map(|p| u::point_value(p, m.metric, m.query.reprice))
            .collect();
        let best = vals
            .iter()
            .enumerate()
            .fold(None, |b: Option<(usize, f64)>, (i, v)| match b {
                Some((_, m)) if m >= *v => b,
                _ if *v > 0.0 => Some((i, *v)),
                _ => b,
            });
        Some(best.map_or(series.len() - 1, |(i, _)| i))
    })
}

/// The chart's stacking, when it is stacked and the summary has groups.
fn stack(m: &UsageModel) -> Option<u::Stack<'_>> {
    let s = m.summary.as_ref()?;
    (m.query.series_by.is_some() && !s.series_groups.is_empty()).then_some(u::Stack {
        groups: &s.series_groups,
        hidden: &m.hidden,
    })
}

/// The tip on the chart's title line: "▲ Wed 25 Nov: $0.534".
pub fn cursor_words(m: &UsageModel, t: &TerminalState) -> Option<String> {
    let s = m.summary.as_ref()?;
    let (series, unit) = u::chart_series(s);
    let i = cursor(m, t)?;
    let st = stack(m);
    let mut w = u::bucket_spoken(&series[i], unit, m.metric, m.query.reprice, st.as_ref());
    if let Some(a) = num(t, key::SPAN) {
        let (x, y) = (a.min(i), a.max(i));
        w = format!(
            "{} to {}",
            u::bar_date(&series[x].key, unit),
            u::bar_date(&series[y].key, unit)
        );
    }
    Some(w)
}

fn text(id: &str, label: impl Into<String>) -> Item {
    Item {
        id: id.into(),
        kind: Kind::Text,
        label: label.into(),
        ..Item::default()
    }
}

pub(crate) fn items(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let um = &m.usage;
    if um.prices_open {
        return prices(m, t);
    }
    if um.session.is_some() {
        return session(m, t);
    }
    let mut out = Vec::new();
    out.push(Item {
        id: "range".into(),
        kind: Kind::Choice,
        label: words::USAGE.into(),
        value: range_line(um),
        acts: vec![Act::new('x', words::EXPORT, Does::Run)],
        ..Item::default()
    });
    if let Some(i) = &um.import {
        out.push(Item {
            id: "import".into(),
            kind: Kind::Progress((i.total > 0).then(|| i.fraction())),
            label: i.words(),
            acts: vec![Act::new('x', words::CANCEL, Does::Remove)],
            ..Item::default()
        });
    }
    if let Some(e) = &um.error {
        out.push(Item {
            id: "!usage".into(),
            kind: Kind::Banner(Level::Error),
            label: format!("{} {e}", u::FAILED),
            acts: vec![Act::new('\n', words::TRY_AGAIN, Does::Run)],
            ..Item::default()
        });
    }
    let Some(s) = &um.summary else {
        if um.loading || um.error.is_none() {
            out.push(text("loading", LOADING));
        }
        return out;
    };
    if um.empty() {
        out.push(text("empty", words::NO_USAGE));
        out.push(text("empty.note", EMPTY_NOTE));
        foot(m, &mut out);
        return out;
    }
    let now = um.query.reprice;
    // The tiles.
    for (n, tile) in u::tiles(s, now).iter().enumerate() {
        let on = um.metric == tile.metric.unwrap_or(ChartMetric::Cost) && tile.metric.is_some();
        out.push(Item {
            id: format!("tile:{n}"),
            kind: Kind::Block,
            label: tile.label.into(),
            value: tile.value.clone(),
            lines: [&tile.note, &tile.note2]
                .into_iter()
                .filter(|l| !l.is_empty())
                .cloned()
                .collect(),
            tag: on.then(|| "chart".to_string()),
            ..Item::default()
        });
    }
    // Not in the total.
    let classes = u::class_lines(s);
    if !classes.is_empty() {
        out.push(Item {
            id: "classes".into(),
            kind: Kind::Heading,
            label: words::NOT_IN_TOTAL.into(),
            ..Item::default()
        });
    }
    for c in classes {
        let (id, acts) = match c.kind {
            u::ClassKind::Local => ("class:local", Vec::new()),
            u::ClassKind::Plan => (
                "class:plan",
                vec![
                    Act::new('o', words::SEE_LIMITS, Does::Open),
                    Act::new('c', words::COPY, Does::Copy),
                ],
            ),
            u::ClassKind::NoPrice => (
                "class:noprice",
                vec![
                    Act::new('a', words::ADD_PRICE, Does::Run),
                    Act::new('c', words::COPY, Does::Copy),
                    Act::new('e', "Open config.toml", Does::Open),
                ],
            ),
        };
        let mut value = c.detail.clone();
        if c.kind == u::ClassKind::Plan {
            value = format!("{value} · {}", words::SEE_LIMITS);
        }
        if c.kind == u::ClassKind::NoPrice {
            value = if value.is_empty() {
                words::ADD_PRICE.to_string()
            } else {
                format!("{value} · {}", words::ADD_PRICE)
            };
        }
        out.push(Item {
            id: id.into(),
            kind: Kind::Fact,
            depth: 1,
            label: c.name,
            value,
            acts,
            ..Item::default()
        });
    }
    // The chart.
    let (series, _) = u::chart_series(s);
    let mut lines = vec![u::chart_name(s, um.metric, now)];
    if let Some(st) = stack(um) {
        let legend = u::legend(st.groups, um.metric, now);
        let names: Vec<String> = legend
            .shown
            .iter()
            .filter(|i| !um.hidden.contains(&st.groups[**i].key))
            .map(|i| {
                let g = &st.groups[*i];
                if g.key == low_types::OTHER_GROUP {
                    "Other".to_string()
                } else {
                    g.label.clone()
                }
            })
            .collect();
        lines.push(names.join(" · "));
        if let Some(noun) = u::stack_noun(um.query.series_by)
            && let Some(f) = u::legend_foot(&legend, um.metric, noun)
        {
            lines.push(f);
        }
    } else if matches!(um.metric, ChartMetric::Tokens | ChartMetric::Cache) {
        let parts: &[u::BarPart] = if um.metric == ChartMetric::Tokens {
            &[
                u::BarPart::Cached,
                u::BarPart::Fresh,
                u::BarPart::CacheWrite,
                u::BarPart::Output,
            ]
        } else {
            &[u::BarPart::Cached, u::BarPart::Missed]
        };
        lines.push(
            parts
                .iter()
                .map(|p| p.label())
                .collect::<Vec<_>>()
                .join(" · "),
        );
    }
    out.push(Item {
        id: "chart".into(),
        kind: Kind::Block,
        label: u::chart_title(um.metric, u::chart_series(s).1),
        value: if series.is_empty() {
            String::new()
        } else {
            format!("▲ {}", cursor_words(um, t).unwrap_or_default())
        },
        lines,
        acts: vec![
            Act::new('m', "Metric", Does::Run),
            Act::new('k', words::STACK_BY, Does::Run),
            Act::new('l', LEGEND, Does::Run),
            Act::new('v', "Span", Does::Run),
        ],
        tag: Some(choices(&STACKS, um.query.series_by)),
        ..Item::default()
    });
    // Where it went.
    let rows = u::where_rows(s, um.metric, now, u::WHERE_LIMIT);
    if !rows.is_empty() {
        out.push(Item {
            id: "where".into(),
            kind: Kind::Heading,
            label: words::WHERE_IT_WENT.into(),
            ..Item::default()
        });
    }
    for r in rows {
        out.push(Item {
            id: format!("where:{}", r.key),
            kind: Kind::Entry,
            depth: 1,
            label: r.label.clone(),
            value: r.text(),
            ..Item::default()
        });
    }
    // When you work.
    if matches!(um.range(), Some(UsageRange::Year | UsageRange::All))
        && let Some(c) = u::calendar(s, um.metric, now)
    {
        out.push(Item {
            id: "calendar".into(),
            kind: Kind::Fact,
            label: words::WHEN_YOU_WORK.into(),
            value: u::calendar_spoken(&c, um.metric),
            ..Item::default()
        });
    }
    // Cache health.
    if let Some(h) = u::cache_health(s) {
        let mut lines = Vec::new();
        lines.extend(h.expected.clone());
        lines.extend(h.saved.clone());
        for r in &h.miss_rows {
            let mut l = format!("{} · {}", r.name, r.detail);
            if r.reason == low_types::CacheMiss::Unknown {
                l = format!("! {l} · {}", u::UNKNOWN_MISS);
            }
            lines.push(l);
        }
        out.push(Item {
            id: "cache".into(),
            kind: Kind::Block,
            label: words::CACHE_HEALTH.into(),
            value: h.line.clone(),
            lines,
            acts: vec![Act::new('h', words::WHAT_IS_THIS, Does::Run)],
            ..Item::default()
        });
    }
    // The table.
    out.push(Item {
        id: "group".into(),
        kind: Kind::Choice,
        label: words::GROUP_BY.into(),
        value: choices(&GROUPS, um.query.group),
        acts: vec![Act::new('g', words::GROUP_BY, Does::Run)],
        ..Item::default()
    });
    out.push(Item {
        id: "filters".into(),
        kind: Kind::Choice,
        label: FILTERS.into(),
        value: filter_words(um).join("   "),
        acts: vec![Act::new('f', FILTERS, Does::Run)],
        ..Item::default()
    });
    for r in um.rows() {
        let cost = if now {
            u::cost_cell_now(r.billing, &r.totals)
        } else {
            u::cost_cell(r.billing, &r.totals)
        };
        let approx = r.totals.partial.unwrap_or(0) > 0;
        out.push(Item {
            id: format!("row:{}", r.key),
            kind: Kind::Entry,
            depth: 1,
            label: r.label.clone(),
            value: cost.cell,
            tag: approx.then(|| APPROXIMATE.to_string()),
            ..Item::default()
        });
    }
    if um.more() {
        out.push(Item {
            id: "more".into(),
            kind: Kind::Button,
            value: words::SHOW_MORE.into(),
            ..Item::default()
        });
    }
    foot(m, &mut out);
    out
}

/// "All projects ▾", or the one chosen, and "Current prices".
pub fn filter_words(um: &UsageModel) -> Vec<String> {
    let q = &um.query;
    let kind = q.kind.map(u::kind_name).map(str::to_string);
    vec![
        q.project.clone().unwrap_or_else(|| ALL_PROJECTS.into()),
        q.model.clone().unwrap_or_else(|| ALL_MODELS.into()),
        q.provider.clone().unwrap_or_else(|| ALL_PROVIDERS.into()),
        kind.unwrap_or_else(|| ALL_KINDS.into()),
        format!(
            "{} {}",
            if q.reprice { "[x]" } else { "[ ]" },
            words::CURRENT_PRICES
        ),
    ]
}

fn foot(m: &AppModel, out: &mut Vec<Item>) {
    let as_of = m
        .usage
        .summary
        .as_ref()
        .and_then(|s| s.prices.as_of.clone().or(Some(s.prices.version.clone())))
        .filter(|a| !a.is_empty());
    if let Some(a) = as_of {
        out.push(text("foot", u::estimate_foot(&a)));
    }
    out.push(Item {
        id: "+prices".into(),
        kind: Kind::Button,
        value: words::PRICES.into(),
        acts: vec![
            Act::new('p', words::PRICES, Does::Run),
            Act::new('O', words::OPEN_FOLDER, Does::Open),
        ],
        ..Item::default()
    });
}

// ---------------------------------------------------------------------------------------
// A session's requests
// ---------------------------------------------------------------------------------------

fn session(m: &AppModel, t: &TerminalState) -> Vec<Item> {
    let um = &m.usage;
    let Some(id) = um.session.clone() else {
        return Vec::new();
    };
    let page = um.records.as_ref();
    let row = page.and_then(|p| p.session.as_ref());
    let title = row
        .map(|r| r.label.clone())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| id.to_string());
    let mut lines = Vec::new();
    if let Some(r) = row {
        let mut facts = Vec::new();
        facts.extend(r.project.clone());
        if let Some(ms) = &r.models {
            facts.push(ms.join(", "));
        }
        if !facts.is_empty() {
            lines.push(facts.join(" · "));
        }
        lines.push(u::session_totals(&r.totals, r.billing));
    }
    let mut out = vec![Item {
        id: "back".into(),
        kind: Kind::Link,
        label: words::BACK_TO_USAGE.into(),
        value: title,
        lines,
        ..Item::default()
    }];
    let here = t.session.as_ref().and_then(|s| s.id.as_ref()) == Some(&id);
    out.push(Item {
        id: "resume".into(),
        kind: Kind::Button,
        value: words::COPY_RESUME.into(),
        lines: vec![format!(
            "{}: {}",
            words::OPEN_SESSION,
            if here {
                words::THIS_SESSION
            } else {
                OPEN_IN_TERMINAL
            }
        )],
        acts: vec![Act::new('c', words::COPY_RESUME, Does::Copy)],
        ..Item::default()
    });
    let Some(page) = page else {
        out.push(text("loading", LOADING));
        return out;
    };
    let shown = u::waterfall_records(&page.records);
    out.push(Item {
        id: "waterfall".into(),
        kind: Kind::Fact,
        label: u::waterfall_title(page.records.len()),
        value: u::waterfall_spoken(&page.records),
        ..Item::default()
    });
    let offset = m.clock.utc_offset;
    for (n, r) in page.records.iter().enumerate() {
        let cells = u::request_cells(r, offset);
        let number = shown
            .iter()
            .position(|x| std::ptr::eq(*x, r))
            .map(|i| i + 1);
        let mut label = format!("{} {}", cells.time, cells.kind);
        if let Some(k) = number {
            label = format!("{k}. {label}");
        }
        if r.missed_cache() {
            label = format!("! {label}");
        }
        out.push(Item {
            id: format!("req:{n}"),
            kind: Kind::Entry,
            depth: 1,
            label,
            value: cells.cost.clone(),
            ..Item::default()
        });
    }
    if page.more {
        out.push(Item {
            id: "earlier".into(),
            kind: Kind::Button,
            value: words::SHOW_EARLIER.into(),
            acts: vec![Act::new('e', words::SHOW_EARLIER, Does::Run)],
            ..Item::default()
        });
    }
    out
}

// ---------------------------------------------------------------------------------------
// Prices
// ---------------------------------------------------------------------------------------

fn origin_words(o: PriceOrigin) -> &'static str {
    match o {
        PriceOrigin::Shipped => "LOW's",
        PriceOrigin::User => "yours",
        PriceOrigin::Fetched => "fetched",
        PriceOrigin::Fixed => "fixed",
    }
}

fn prices(m: &AppModel, _t: &TerminalState) -> Vec<Item> {
    let um = &m.usage;
    let mut out = Vec::new();
    let Some(p) = &um.prices else {
        out.push(text("loading", LOADING));
        return out;
    };
    let today = u::today(m.clock.unix, m.clock.utc_offset);
    let as_of = p.as_of.clone().unwrap_or_else(|| p.version.clone());
    out.push(text(
        "prices.head",
        u::prices_as_of(&as_of, p.updated.as_deref(), &today),
    ));
    for (n, problem) in p.problems.iter().enumerate() {
        out.push(Item {
            id: format!("problem:{n}"),
            kind: Kind::Banner(Level::Warn),
            label: problem.clone(),
            ..Item::default()
        });
    }
    for (n, r) in p.prices.iter().enumerate() {
        out.push(Item {
            id: format!("price:{n}"),
            kind: Kind::Fact,
            label: format!("{}/{} · {}", r.provider, r.model, origin_words(r.origin)),
            lines: vec![u::rate_words(&r.rate)],
            tag: r.source.clone(),
            ..Item::default()
        });
    }
    let mut lines = Vec::new();
    match &um.update_note {
        Some(Ok(w)) => lines.push(w.clone()),
        Some(Err(e)) => lines.push(e.clone()),
        None => {}
    }
    out.push(Item {
        id: "update".into(),
        kind: Kind::Button,
        value: if um.updating {
            CHECKING_PRICES.into()
        } else {
            CHECK_PRICES.into()
        },
        lines,
        disabled: (!p.can_update).then(|| u::NOT_CONFIGURED.into()),
        acts: vec![Act::new('u', CHECK_PRICES, Does::Run)],
        ..Item::default()
    });
    out
}

// ---------------------------------------------------------------------------------------
// Detail and input
// ---------------------------------------------------------------------------------------

pub(crate) fn detail(m: &AppModel, t: &TerminalState, item: &Item) -> Detail {
    let um = &m.usage;
    let now = um.query.reprice;
    let mut d = Detail {
        title: item.label.clone(),
        acts: item.acts.clone(),
        ..Detail::default()
    };
    let s = um.summary.as_ref();
    let id = item.id.as_str();
    if let Some(key) = id.strip_prefix("row:")
        && let Some(r) = s.and_then(|s| s.rows.iter().find(|r| r.key == key))
    {
        d.facts = u::total_details(&r.totals, r.billing, now);
        if r.totals.partial.unwrap_or(0) > 0 {
            d.help = u::APPROX_TIP.into();
        }
        return d;
    }
    if let Some(n) = id
        .strip_prefix("tile:")
        .and_then(|n| n.parse::<usize>().ok())
        && let Some(s) = s
    {
        d.facts = u::total_details(&s.total, None, now);
        d.help = u::tiles(s, now)[n].spoken();
        return d;
    }
    if let Some(n) = id
        .strip_prefix("req:")
        .and_then(|n| n.parse::<usize>().ok())
        && let Some(r) = um.records.as_ref().and_then(|p| p.records.get(n))
    {
        let cells = u::request_cells(r, m.clock.utc_offset);
        d.facts = cells
            .by_column()
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(c, v)| (c.to_string(), v.to_string()))
            .collect();
        if r.missed_cache() {
            let why = r.cache_miss.unwrap_or(low_types::CacheMiss::Unknown);
            d.help = format!("Missed the cache: {}", u::miss_reason(why));
        }
        return d;
    }
    match id {
        "chart" => {
            d.help = item.lines.first().cloned().unwrap_or_default();
            d.notes = item.lines.iter().skip(1).cloned().collect();
        }
        "cache" => {
            d.help = item.value.clone();
            d.notes = item.lines.clone();
        }
        "update" => d.help = item.disabled.clone().unwrap_or_default(),
        _ => {
            d.help = item.value.clone();
            d.notes = item.lines.clone();
        }
    }
    let _ = t;
    d
}

fn usage(a: UsageAction) -> Step {
    Step::Do(vec![UiAction::Usage(a)])
}

/// The next of a list after the current one, round.
fn next<T: PartialEq + Copy>(list: &[(T, &str)], on: T) -> T {
    let at = list.iter().position(|(v, _)| *v == on).unwrap_or(0);
    list[(at + 1) % list.len()].0
}

/// The suggested name of an export, as the apps suggest it.
fn export_name(um: &UsageModel, format: ExportFormat) -> String {
    let ext = match format {
        ExportFormat::Csv => "csv",
        ExportFormat::Json => "json",
    };
    match &um.summary {
        Some(s) if !s.from.is_empty() => format!("./low-usage-{}-to-{}.{ext}", s.from, s.to),
        _ => format!("./low-usage.{ext}"),
    }
}

/// A popup's choice or a field's text, by the popup open.
fn answer(m: &AppModel, t: &mut TerminalState, input: &Input) -> Option<Step> {
    let um = &m.usage;
    if !matches!(input, Input::Pick(_) | Input::Text(_) | Input::Cancel) {
        return None;
    }
    let popup = get(t, key::POPUP)?.to_string();
    set(t, key::POPUP, None);
    if *input == Input::Cancel {
        return Some(Step::Nothing);
    }
    let step = match (popup.as_str(), input) {
        ("export", Input::Pick(n)) => {
            let (_, format, _) = EXPORTS.get(*n)?;
            set(t, key::POPUP, Some(&format!("path:{n}")));
            Step::Edit(Editor::Text {
                placeholder: SAVE_TO.into(),
                text: export_name(um, *format),
            })
        }
        (p, Input::Text(path)) if p.starts_with("path:") => {
            let n: usize = p[5..].parse().ok()?;
            let (what, format, _) = EXPORTS.get(n)?;
            let path = path.trim();
            if path.is_empty() {
                return Some(Step::Nothing);
            }
            let path = super::expand_home(path).to_string_lossy().into_owned();
            Step::Ask(Ask::Run(Effect::Usage(UsageEffect::Export {
                query: um.query.clone(),
                what: *what,
                format: *format,
                path,
            })))
        }
        ("filters", Input::Pick(4)) => usage(UsageAction::Reprice(!um.query.reprice)),
        ("filters", Input::Pick(n)) => {
            set(t, key::POPUP, Some(&format!("filter:{n}")));
            let list = filter_choices(um, *n);
            Step::Edit(Editor::Choice {
                title: filter_words(um)[*n].clone(),
                choices: list.into_iter().map(|(w, _)| (w, None)).collect(),
                at: 0,
                filter: true,
            })
        }
        (p, Input::Pick(c)) if p.starts_with("filter:") => {
            let n: usize = p[7..].parse().ok()?;
            let list = filter_choices(um, n);
            let (_, value) = list.get(*c)?.clone();
            match n {
                0 => usage(UsageAction::Project(value)),
                1 => usage(UsageAction::Model(value)),
                2 => usage(UsageAction::Provider(value)),
                _ => usage(UsageAction::Kind(value.and_then(|v| {
                    serde_json::from_value::<UsageKind>(serde_json::Value::String(v)).ok()
                }))),
            }
        }
        ("sort", Input::Pick(n)) => usage(UsageAction::Sort(*Column::ALL.get(*n)?)),
        ("legend", Input::Pick(n)) => {
            let s = um.summary.as_ref()?;
            let g = s.series_groups.get(*n)?;
            let shown = s
                .series_groups
                .iter()
                .filter(|g| !um.hidden.contains(&g.key))
                .count();
            if shown <= 1 && !um.hidden.contains(&g.key) {
                Step::Say(LAST_SHOWN.into())
            } else {
                usage(UsageAction::Series(g.key.clone()))
            }
        }
        _ => Step::Nothing,
    };
    Some(step)
}

/// A filter's choices: "All …" first, then what the page has seen; each its words and the
/// value it sets.
fn filter_choices(um: &UsageModel, n: usize) -> Vec<(String, Option<String>)> {
    let k = &um.known;
    let (all, list): (&str, Vec<String>) = match n {
        0 => (ALL_PROJECTS, k.projects.iter().cloned().collect()),
        1 => (ALL_MODELS, k.models.iter().cloned().collect()),
        2 => (ALL_PROVIDERS, k.providers.iter().cloned().collect()),
        _ => (
            ALL_KINDS,
            [
                UsageKind::Turn,
                UsageKind::SubAgent,
                UsageKind::Compaction,
                UsageKind::Prewarm,
                UsageKind::Bench,
            ]
            .iter()
            .map(|k| k.as_str().to_string())
            .collect(),
        ),
    };
    let mut out = vec![(all.to_string(), None)];
    for v in list {
        let words = if n == 3 {
            serde_json::from_value::<UsageKind>(serde_json::Value::String(v.clone()))
                .map(|k| u::kind_name(k).to_string())
                .unwrap_or_else(|_| v.clone())
        } else {
            v.clone()
        };
        out.push((words, Some(v)));
    }
    out
}

/// Letters every part of the page has.
fn page_input(m: &AppModel, t: &mut TerminalState, input: &Input) -> Option<Step> {
    let um = &m.usage;
    Some(match input {
        Input::Act(c @ '1'..='5') => {
            let (r, _) = RANGES[(*c as u8 - b'1') as usize];
            set(t, key::BAR, None);
            set(t, key::SPAN, None);
            usage(UsageAction::Range(r))
        }
        Input::Act('m') => {
            let at = ChartMetric::ALL
                .iter()
                .position(|x| *x == um.metric)
                .unwrap_or(0);
            usage(UsageAction::Metric(
                ChartMetric::ALL[(at + 1) % ChartMetric::ALL.len()],
            ))
        }
        Input::Act('k') => usage(UsageAction::Stack(next(&STACKS, um.query.series_by))),
        Input::Act('g') => usage(UsageAction::Group(next(&GROUPS, um.query.group))),
        Input::Act('x') if um.import.is_none() => {
            set(t, key::POPUP, Some("export"));
            Step::Edit(Editor::Choice {
                title: words::EXPORT.into(),
                choices: EXPORTS
                    .iter()
                    .map(|(_, _, w)| (w.to_string(), None))
                    .collect(),
                at: 0,
                filter: false,
            })
        }
        Input::Act('f') => {
            set(t, key::POPUP, Some("filters"));
            Step::Edit(Editor::Choice {
                title: FILTERS.into(),
                choices: filter_words(um).into_iter().map(|w| (w, None)).collect(),
                at: 0,
                filter: false,
            })
        }
        Input::Act('o') => {
            set(t, key::POPUP, Some("sort"));
            let at = um
                .sort
                .and_then(|s| Column::ALL.iter().position(|c| *c == s.column))
                .unwrap_or(0);
            Step::Edit(Editor::Choice {
                title: SORT_BY.into(),
                choices: Column::ALL
                    .iter()
                    .map(|c| (c.label().to_string(), None))
                    .collect(),
                at,
                filter: false,
            })
        }
        Input::Act('l') if stack(um).is_some() => {
            let s = um.summary.as_ref()?;
            set(t, key::POPUP, Some("legend"));
            Step::Edit(Editor::Choice {
                title: LEGEND.into(),
                choices: s
                    .series_groups
                    .iter()
                    .map(|g| {
                        let mark = if um.hidden.contains(&g.key) {
                            "[ ]"
                        } else {
                            "[x]"
                        };
                        (format!("{mark} {}", g.label), None)
                    })
                    .collect(),
                at: 0,
                filter: false,
            })
        }
        Input::Act('p') => usage(UsageAction::Prices(true)),
        Input::Act('O') => usage(UsageAction::OpenFolder),
        _ => return None,
    })
}

pub(crate) fn input(m: &AppModel, t: &mut TerminalState, item: &Item, input: Input) -> Step {
    if let Some(step) = answer(m, t, &input) {
        return step;
    }
    // Esc, when the screen found something on the page for it to undo.
    if input == Input::Act('\u{1b}') {
        return back(m, t).unwrap_or(Step::Nothing);
    }
    let um = &m.usage;
    // The Prices box.
    if um.prices_open {
        return match (item.id.as_str(), input) {
            (_, Input::Cancel) => usage(UsageAction::Prices(false)),
            (_, Input::Act('u')) | ("update", Input::Enter) => {
                if um.prices.as_ref().is_some_and(|p| p.can_update) {
                    usage(UsageAction::UpdatePrices)
                } else {
                    Step::Say(u::NOT_CONFIGURED.into())
                }
            }
            (id, Input::Enter) if id.starts_with("price:") => match &item.tag {
                Some(url) => Step::Ask(Ask::Open(url.clone())),
                None => Step::Nothing,
            },
            _ => Step::Nothing,
        };
    }
    // A session's requests.
    if let Some(id) = um.session.clone() {
        return match (item.id.as_str(), input) {
            ("back", Input::Enter) | (_, Input::Cancel) => usage(UsageAction::Back),
            ("resume", Input::Enter) | (_, Input::Act('c')) => {
                Step::Ask(Ask::Copy(format!("low --resume {id}")))
            }
            ("earlier", Input::Enter) | (_, Input::Act('e')) => usage(UsageAction::ShowEarlier),
            (_, Input::Act('x')) => page_input(m, t, &Input::Act('x')).unwrap_or(Step::Nothing),
            _ => Step::Nothing,
        };
    }
    if let Some(step) = page_input(m, t, &input) {
        return step;
    }
    let id = item.id.as_str();
    let s = um.summary.as_ref();
    if let Some(n) = id
        .strip_prefix("tile:")
        .and_then(|n| n.parse::<usize>().ok())
    {
        let Some(s) = s else {
            return Step::Nothing;
        };
        return match input {
            Input::Enter => match u::tiles(s, um.query.reprice)[n].metric {
                Some(metric) => usage(UsageAction::Metric(metric)),
                None => {
                    let lines = u::speed_lines(s);
                    Step::Show {
                        title: u::SPEED_TITLE.into(),
                        text: if lines.is_empty() {
                            u::NO_SPEEDS.into()
                        } else {
                            lines.join("\n")
                        },
                    }
                }
            },
            _ => Step::Nothing,
        };
    }
    if let Some(key) = id
        .strip_prefix("where:")
        .or_else(|| id.strip_prefix("row:"))
    {
        return match input {
            Input::Enter => usage(UsageAction::Row(key.into())),
            _ => Step::Nothing,
        };
    }
    match (id, input) {
        ("range", Input::Enter) => {
            let on = um.range().unwrap_or(UsageRange::Week);
            usage(UsageAction::Range(next(&RANGES, on)))
        }
        ("import", Input::Act('x')) => usage(UsageAction::CancelImport),
        ("!usage", Input::Enter) => usage(UsageAction::Refresh),
        ("class:plan", Input::Act('o') | Input::Enter) => {
            Step::Ask(Ask::Open(PLAN_LIMITS_URL.into()))
        }
        ("class:plan", Input::Act('c')) => Step::Ask(Ask::Copy(PLAN_LIMITS_URL.into())),
        ("class:noprice", Input::Act('a') | Input::Enter) => Step::Show {
            title: words::ADD_PRICE.into(),
            text: u::price_snippet(s.and_then(u::first_unpriced_model)),
        },
        ("class:noprice", Input::Act('c')) => Step::Do(vec![UiAction::Copy {
            text: u::price_snippet(s.and_then(u::first_unpriced_model)),
            said: PRICE_COPIED.into(),
        }]),
        ("class:noprice", Input::Act('e')) => usage(UsageAction::OpenConfig),
        ("chart", Input::Act(c @ ('←' | '→'))) => {
            let Some(s) = s else {
                return Step::Nothing;
            };
            let n = u::chart_series(s).0.len();
            let at = cursor(um, t).unwrap_or(0) as isize;
            let by = if c == '←' { -1 } else { 1 };
            let next = (at + by).clamp(0, n.saturating_sub(1) as isize);
            set(t, key::BAR, Some(&next.to_string()));
            Step::Nothing
        }
        ("chart", Input::Act('v')) => {
            match num(t, key::SPAN) {
                Some(_) => set(t, key::SPAN, None),
                None => {
                    let at = cursor(um, t).unwrap_or(0).to_string();
                    set(t, key::SPAN, Some(&at));
                }
            }
            Step::Nothing
        }
        ("chart", Input::Enter) => {
            let Some(at) = cursor(um, t) else {
                return Step::Nothing;
            };
            let step = match num(t, key::SPAN) {
                Some(a) => usage(UsageAction::Span {
                    first: a.min(at),
                    last: a.max(at),
                }),
                None => usage(UsageAction::Bar(at)),
            };
            set(t, key::SPAN, None);
            set(t, key::BAR, None);
            step
        }
        ("cache", Input::Act('h') | Input::Enter) => Step::Show {
            title: PROMPT_CACHING.into(),
            text: u::CACHE_HELP.join("\n\n"),
        },
        ("group", Input::Enter) => usage(UsageAction::Group(next(&GROUPS, um.query.group))),
        ("filters", Input::Enter) => page_input(m, t, &Input::Act('f')).unwrap_or(Step::Nothing),
        ("more", Input::Enter) => usage(UsageAction::ShowMore),
        ("+prices", Input::Enter) => usage(UsageAction::Prices(true)),
        _ => Step::Nothing,
    }
}

/// Esc on Usage, before it leaves the page: the Prices box closes, a session's requests
/// go back to the page, a span being drawn is dropped, a narrowing is undone. `None`: Esc
/// leaves.
pub(crate) fn back(m: &AppModel, t: &mut TerminalState) -> Option<Step> {
    let um = &m.usage;
    if um.prices_open {
        return Some(usage(UsageAction::Prices(false)));
    }
    if um.session.is_some() {
        return Some(usage(UsageAction::Back));
    }
    if num(t, key::SPAN).is_some() {
        set(t, key::SPAN, None);
        return Some(Step::Nothing);
    }
    if um.undo.is_some() {
        set(t, key::BAR, None);
        return Some(usage(UsageAction::Undo));
    }
    None
}

#[cfg(test)]
#[path = "usage_tests.rs"]
mod tests;
