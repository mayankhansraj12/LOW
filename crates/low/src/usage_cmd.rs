//! `low usage`: tokens and cost over time, from the usage history kept on this computer
//! (docs/usage.md).
//!
//! - `low usage [range] [--by …] [filters] [--records] [--reprice] [--format …]`: a table,
//!   the summary as JSON, or CSV rows (or records). The first run reads older sessions in,
//!   with a progress line on stderr.
//! - `low usage prices [--format table|json|toml] [--update]`: the price book; `--update`
//!   asks LOW's own price table once, and only then.
//! - `low usage rebuild [--from-logs]`: fold the ledgers again; read the session logs too.
//!
//! `--model PROVIDER/MODEL` is LOW's global `-m/--model`.

use clap::{Args, Subcommand, ValueEnum};
use low_core::config::{Config, Paths};
use low_core::pricing::{PRICES_URL, PriceBook};
use low_core::usage::{self, Store};
use low_providers::CancellationToken;
use low_types::{
    Billing, ExportFormat, ExportWhat, PriceOrigin, SessionId, UsageGroup, UsageKind, UsageQuery,
    UsageRange, UsageRecordsQuery, UsageRow, UsageSummary, UsageTotals,
};
use low_view::{format, usage as words};
use std::io::Write;
use std::process::ExitCode;

#[derive(Clone, Debug, Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct UsageArgs {
    #[command(subcommand)]
    pub cmd: Option<UsageCmd>,
    /// Today.
    #[arg(long, group = "range")]
    pub day: bool,
    /// The last 7 days (the default).
    #[arg(long, group = "range")]
    pub week: bool,
    /// The last 30 days.
    #[arg(long, group = "range")]
    pub month: bool,
    /// The last 365 days.
    #[arg(long, group = "range")]
    pub year: bool,
    /// Everything recorded.
    #[arg(long, group = "range")]
    pub all: bool,
    /// The first day, YYYY-MM-DD.
    #[arg(long, value_name = "DATE")]
    pub from: Option<String>,
    /// The last day, YYYY-MM-DD (default: today).
    #[arg(long, value_name = "DATE")]
    pub to: Option<String>,
    /// How rows are grouped.
    #[arg(long, value_enum, default_value_t = By::Model)]
    pub by: By,
    /// Only this project folder (`.` is the current one).
    #[arg(long, value_name = "PATH")]
    pub project: Option<String>,
    /// Only this provider.
    #[arg(long, value_name = "ID")]
    pub provider: Option<String>,
    /// Only requests of this kind.
    #[arg(long, value_enum)]
    pub kind: Option<Kind>,
    /// Only this session and its sub-agents.
    #[arg(long, value_name = "ID")]
    pub session: Option<String>,
    /// List the requests themselves, newest first.
    #[arg(long)]
    pub records: bool,
    /// Also price every request with today's prices.
    #[arg(long)]
    pub reprice: bool,
    #[arg(long, value_enum, default_value_t = Format::Table)]
    pub format: Format,
}

#[derive(Clone, Debug, Subcommand)]
pub enum UsageCmd {
    /// The prices LOW costs requests with: yours, fetched, and LOW's own.
    Prices {
        #[arg(long, value_enum, default_value_t = PricesFormat::Table)]
        format: PricesFormat,
        /// Ask LOW's price table for newer prices (one request).
        #[arg(long)]
        update: bool,
    },
    /// Fold the usage ledgers again from their first line.
    Rebuild {
        /// Also read the session logs again, adding what the ledgers lack.
        #[arg(long)]
        from_logs: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum By {
    Day,
    Week,
    Month,
    Project,
    Model,
    Provider,
    Kind,
    Session,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Kind {
    Turn,
    Compaction,
    SubAgent,
    Prewarm,
    Bench,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Table,
    Json,
    Csv,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum PricesFormat {
    Table,
    Json,
    Toml,
}

pub async fn run(
    args: UsageArgs,
    model: Option<&str>,
    paths: &Paths,
    cfg: &Config,
) -> anyhow::Result<ExitCode> {
    match &args.cmd {
        Some(UsageCmd::Prices { format, update }) => prices(paths, cfg, *format, *update).await,
        Some(UsageCmd::Rebuild { from_logs }) => rebuild(paths, cfg, *from_logs),
        None => show(&args, model, paths, cfg),
    }
}

fn query(args: &UsageArgs, model: Option<&str>) -> anyhow::Result<UsageQuery> {
    let range = [
        (args.day, UsageRange::Day),
        (args.week, UsageRange::Week),
        (args.month, UsageRange::Month),
        (args.year, UsageRange::Year),
        (args.all, UsageRange::All),
    ]
    .into_iter()
    .find_map(|(on, r)| on.then_some(r));
    let project = match args.project.as_deref() {
        Some(p) => {
            let path = std::path::absolute(p)?;
            let path = low_types::fs::canonicalize(&path).unwrap_or(path);
            Some(path.display().to_string())
        }
        None => None,
    };
    if let Some(m) = model
        && !m.contains('/')
    {
        anyhow::bail!("--model takes PROVIDER/MODEL, as `anthropic/claude-opus-5-5`");
    }
    Ok(UsageQuery {
        range,
        from: args.from.clone(),
        to: args.to.clone(),
        project,
        provider: args.provider.clone(),
        model: model.map(str::to_string),
        kind: args.kind.map(|k| match k {
            Kind::Turn => UsageKind::Turn,
            Kind::Compaction => UsageKind::Compaction,
            Kind::SubAgent => UsageKind::SubAgent,
            Kind::Prewarm => UsageKind::Prewarm,
            Kind::Bench => UsageKind::Bench,
        }),
        session: args.session.clone().map(SessionId),
        group: match args.by {
            By::Day => UsageGroup::Day,
            By::Week => UsageGroup::Week,
            By::Month => UsageGroup::Month,
            By::Project => UsageGroup::Project,
            By::Model => UsageGroup::Model,
            By::Provider => UsageGroup::Provider,
            By::Kind => UsageGroup::Kind,
            By::Session => UsageGroup::Session,
        },
        reprice: args.reprice,
        limit: None,
        series_by: None,
        unit: None,
    })
}

/// Read older sessions in, once, with a progress line on stderr.
fn import_once(paths: &Paths, cfg: &Config, store: &Store) -> anyhow::Result<()> {
    if store.imported() {
        return Ok(());
    }
    import(paths, cfg)
}

fn import(paths: &Paths, cfg: &Config) -> anyhow::Result<()> {
    let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
    let progress = |done: u64, total: u64| {
        if tty && total > 0 {
            eprint!("\rReading older sessions: {done} of {total}");
            let _ = std::io::stderr().flush();
        }
    };
    let r = usage::import(paths, cfg, &progress, &CancellationToken::new())?;
    if tty && r.logs > 0 {
        eprint!("\r\x1b[2K");
    }
    if r.records > 0 {
        eprintln!(
            "Read {} older {}: {} {} added ({} rebuilt from turn totals).",
            r.logs,
            if r.logs == 1 { "session" } else { "sessions" },
            format::count(r.records),
            if r.records == 1 {
                "request"
            } else {
                "requests"
            },
            format::count(r.approx)
        );
    }
    Ok(())
}

fn show(
    args: &UsageArgs,
    model: Option<&str>,
    paths: &Paths,
    cfg: &Config,
) -> anyhow::Result<ExitCode> {
    let q = query(args, model)?;
    let store = Store::open(paths);
    import_once(paths, cfg, &store)?;
    let (book, problems) = PriceBook::load(cfg, paths);
    for p in &problems {
        eprintln!("low: {p}");
    }
    let today = usage::today();
    let what = if args.records {
        ExportWhat::Records
    } else {
        ExportWhat::Rows
    };
    let mut out = std::io::stdout().lock();
    match args.format {
        Format::Json | Format::Csv => {
            let f = if args.format == Format::Json {
                ExportFormat::Json
            } else {
                ExportFormat::Csv
            };
            store.export(&q, what, f, &mut out, &book, &today)?;
        }
        Format::Table if args.records => {
            let s = store.summary(
                &UsageQuery {
                    limit: Some(0),
                    reprice: false,
                    ..q.clone()
                },
                &book,
                &today,
            )?;
            records_table(&store, &q, &s, &mut out)?;
        }
        Format::Table => {
            let s = store.summary(&q, &book, &today)?;
            write!(out, "{}", table(&s, &q, &today))?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The head line: `Usage, 23 to 29 Nov 2026 · all projects · prices as of 29 Nov 2026`.
fn head(s: &UsageSummary, q: &UsageQuery, today: &str) -> String {
    let mut scope = Vec::new();
    match &q.project {
        Some(p) => scope.push(p.clone()),
        None => scope.push("all projects".into()),
    }
    if let Some(m) = &q.model {
        scope.push(m.clone());
    }
    if let Some(p) = &q.provider {
        scope.push(p.clone());
    }
    if let Some(k) = q.kind {
        scope.push(words::kind_name(k).to_lowercase());
    }
    if let Some(id) = &q.session {
        scope.push(format!("session {}", id.0));
    }
    let span = if s.from == s.to {
        words::date_long(&s.from)
    } else {
        let w = words::range_words(&s.from, &s.to);
        if s.from[..4] == s.to[..4] && !w.contains(&s.to[..4]) {
            format!("{w} {}", &s.to[..4])
        } else {
            w
        }
    };
    let prices = s
        .prices
        .as_of
        .as_deref()
        .map(|a| {
            words::prices_as_of(a, s.prices.updated.as_deref(), today)
                .replacen("Prices", "prices", 1)
        })
        .unwrap_or_default();
    format!("Usage, {span} · {} · {prices}", scope.join(" · "))
}

fn group_name(g: UsageGroup) -> &'static str {
    match g {
        UsageGroup::Day => "Day",
        UsageGroup::Week => "Week",
        UsageGroup::Month => "Month",
        UsageGroup::Project => "Project",
        UsageGroup::Model => "Model",
        UsageGroup::Provider => "Provider",
        UsageGroup::Kind => "Kind",
        UsageGroup::Session => "Session",
    }
}

/// The rows as a table, then the total and the lines of each class.
fn table(s: &UsageSummary, q: &UsageQuery, today: &str) -> String {
    let mut out = format!("{}\n", head(s, q, today));
    if s.total.requests == 0 {
        out.push_str("No usage yet.\n");
        if !s.imported {
            out.push_str("Older sessions are not counted yet.\n");
        }
        return out;
    }
    let name = |r: &UsageRow| match q.group {
        UsageGroup::Model => format!("{}/{}", r.provider.as_deref().unwrap_or(""), r.label),
        UsageGroup::Session if r.label != r.key => format!("{} {}", r.key, r.label),
        _ => r.label.clone(),
    };
    let cost = |b: Option<Billing>, t: &UsageTotals| {
        let c = words::cost_cell(b, t).cell;
        if q.reprice {
            let now = words::cost_cell_now(b, t).cell;
            if now != c {
                return format!("{now} (recorded {c})");
            }
        }
        c
    };
    let mut lines: Vec<[String; 7]> = vec![[
        group_name(q.group).to_string(),
        "Requests".into(),
        "Input".into(),
        "Cached".into(),
        "Output".into(),
        "Time".into(),
        if q.reprice { "Cost now" } else { "Cost" }.into(),
    ]];
    let cells = |label: String, b: Option<Billing>, t: &UsageTotals| {
        [
            label,
            format::count(t.requests),
            words::tokens(t.usage.prompt_total()),
            words::tokens(t.usage.cache_read),
            words::tokens(t.usage.output),
            words::duration(t.wall_ms),
            cost(b, t),
        ]
    };
    for r in &s.rows {
        let mut label = name(r);
        if r.totals.approx.is_some() {
            label.push_str(" (approximate)");
        }
        lines.push(cells(label, r.billing, &r.totals));
    }
    let class = (s.billing.len() == 1).then(|| s.billing[0].billing);
    let mut total = cells("Total".into(), class, &s.total);
    total[6] = words::cost_cell(class, &s.total).long;
    lines.push(total);
    let widths: Vec<usize> = (0..7)
        .map(|i| {
            lines
                .iter()
                .map(|l| l[i].chars().count())
                .max()
                .unwrap_or(0)
        })
        .collect();
    for l in &lines {
        let mut row = format!("{:w$}", l[0], w = widths[0]);
        for i in 1..6 {
            row.push_str(&format!("  {:>w$}", l[i], w = widths[i]));
        }
        row.push_str(&format!("  {}", l[6]));
        out.push_str(row.trim_end());
        out.push('\n');
    }
    if let Some(line) = turns_line(&s.total) {
        out.push_str(&line);
        out.push('\n');
    }
    if let Some(n) = s.total.cache_write_unreported {
        out.push_str(&format!(
            "Cache writes: {} for {} whose route does not report them.\n",
            format::UNKNOWN,
            requests_words(n)
        ));
    }
    for b in &s.billing {
        let t = &b.totals;
        match b.billing {
            Billing::Plan => out.push_str(&format!(
                "{}: {} input, {} output{}\n",
                words::PLAN,
                words::tokens(t.usage.prompt_total()),
                words::tokens(t.usage.output),
                t.api_equiv_usd
                    .map(|c| format!(" · about {} at API prices", format::money(c)))
                    .unwrap_or_default()
            )),
            Billing::Local => out.push_str(&format!(
                "{}: {} input, {} output\n",
                words::LOCAL,
                words::tokens(t.usage.prompt_total()),
                words::tokens(t.usage.output)
            )),
            Billing::Metered => {
                if let Some(n) = t.unpriced {
                    out.push_str(&format!(
                        "{}: add a [[prices]] row to config.toml (`low usage prices`).\n",
                        words::have_no_price(n)
                    ));
                }
            }
        }
    }
    if let Some(line) = cache_line(s) {
        out.push_str(&line);
        out.push('\n');
    }
    if let Some(n) = s.skipped {
        out.push_str(&format!(
            "{n} {} of the ledger could not be read.\n",
            if n == 1 { "line" } else { "lines" }
        ));
    }
    if let Some(a) = &s.prices.as_of {
        out.push_str(&format!("{}\n", words::estimate_foot(a)));
    }
    out
}

/// The turns of `t` and what one cost on average: "12 turns · 4.2K per turn · $0.03 per
/// turn" (tokens are input and output). `None` without turns.
fn turns_line(t: &UsageTotals) -> Option<String> {
    let turns = t.turns?;
    let tokens = format::per_turn(t.usage.prompt_total() + t.usage.output, Some(turns))?;
    let mut line = format!(
        "{} {} · {tokens}",
        format::count(turns),
        if turns == 1 { "turn" } else { "turns" }
    );
    if let Some(c) = t.cost_usd {
        line.push_str(&format!(
            " · {} {}",
            format::money(c / turns as f64),
            format::PER_TURN
        ));
    }
    Some(line)
}

fn requests_words(n: u64) -> String {
    format!(
        "{} {}",
        format::count(n),
        if n == 1 { "request" } else { "requests" }
    )
}

/// The Cache health card's line (`low_view::usage::cache_health`): "93 % of input cached ·
/// 6 avoidable misses · $1.14 re-read". Left out when nothing was cached or expected to be
/// (a local model).
fn cache_line(s: &UsageSummary) -> Option<String> {
    let t = &s.total;
    if t.usage.cache_read == 0 && t.cache_expect.is_none() {
        return None;
    }
    words::cache_health(s).map(|h| h.line)
}

/// The requests themselves, newest first.
fn records_table(
    store: &Store,
    q: &UsageQuery,
    s: &UsageSummary,
    out: &mut dyn Write,
) -> anyhow::Result<()> {
    writeln!(out, "{}", head(s, q, &usage::today()))?;
    let mut rq = UsageRecordsQuery {
        session: q.session.clone(),
        from: Some(s.from.clone()),
        to: Some(s.to.clone()),
        project: q.project.clone(),
        provider: q.provider.clone(),
        model: q.model.clone(),
        kind: q.kind,
        before: None,
        limit: 1000,
    };
    let mut any = false;
    loop {
        let page = store.records(&rq)?;
        for r in &page.records {
            any = true;
            let served = r.served.as_deref().unwrap_or(&r.model);
            writeln!(
                out,
                "{} {}  {:<12} {}/{}  input {}  output {}  {}  {}",
                r.day,
                words::clock_time(r.at_ms, local_offset(r.at_ms)),
                words::kind_chip(r),
                r.provider,
                served,
                words::record_read(r),
                words::record_written(r),
                words::record_took(r),
                words::record_cost(r).cell,
            )?;
        }
        match page.next {
            Some(n) if page.more => rq.before = Some(n),
            _ => break,
        }
    }
    if !any {
        writeln!(out, "No requests.")?;
    }
    Ok(())
}

/// The local offset from UTC at `at_ms`, in seconds.
fn local_offset(at_ms: i64) -> i32 {
    low_core::clock::utc_offset(at_ms.div_euclid(1000))
}

async fn prices(
    paths: &Paths,
    cfg: &Config,
    format: PricesFormat,
    update: bool,
) -> anyhow::Result<ExitCode> {
    if update {
        let Some(url) = PRICES_URL else {
            eprintln!("{}", words::NOT_CONFIGURED);
            return Ok(ExitCode::from(1));
        };
        let (book, _) = PriceBook::load(cfg, paths);
        match low_core::host_usage::fetch_prices(paths, url, book.table()).await {
            Ok(u) => eprintln!("{}", words::prices_updated(&u)),
            Err(e) => {
                eprintln!("low: {e}");
                return Ok(ExitCode::from(1));
            }
        }
    }
    let (book, problems) = PriceBook::load(cfg, paths);
    let mut out = std::io::stdout().lock();
    match format {
        PricesFormat::Json => {
            let mut list = book.list(problems);
            list.can_update = PRICES_URL.is_some();
            serde_json::to_writer_pretty(&mut out, &list)?;
            writeln!(out)?;
        }
        PricesFormat::Toml => write!(out, "{}", low_core::host_usage::prices_toml(&book))?,
        PricesFormat::Table => {
            let info = book.info();
            let today = usage::today();
            if let Some(a) = &info.as_of {
                writeln!(
                    out,
                    "{}",
                    words::prices_as_of(a, info.updated.as_deref(), &today)
                )?;
            }
            writeln!(out, "Per million tokens, in {}.", info.currency)?;
            let rows = book.rows();
            let width = rows
                .iter()
                .map(|r| r.provider.len() + r.model.len() + 1)
                .max()
                .unwrap_or(0);
            for r in &rows {
                let origin = match r.origin {
                    PriceOrigin::User => "yours",
                    PriceOrigin::Fetched => "fetched",
                    PriceOrigin::Shipped => "LOW",
                    PriceOrigin::Fixed => "fixed",
                };
                let name = format!("{}/{}", r.provider, r.model);
                writeln!(
                    out,
                    "  {name:width$}  {origin:<7}  {}",
                    words::rate_words(&r.rate)
                )?;
            }
            for p in &problems {
                writeln!(out, "Problem: {p}")?;
            }
            if PRICES_URL.is_none() {
                writeln!(out, "{}", words::NOT_CONFIGURED)?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn rebuild(paths: &Paths, cfg: &Config, from_logs: bool) -> anyhow::Result<ExitCode> {
    let store = Store::open(paths);
    store.rebuild()?;
    if from_logs {
        import(paths, cfg)?;
    }
    let all = UsageQuery {
        range: Some(UsageRange::All),
        ..Default::default()
    };
    let s = store.summary(&all, PriceBook::shipped(), &usage::today())?;
    println!(
        "Rebuilt the usage history in {}: {} {}{}.",
        store.dir().display(),
        format::count(s.total.requests),
        if s.total.requests == 1 {
            "request"
        } else {
            "requests"
        },
        s.skipped
            .map(|n| format!(", {n} unreadable lines"))
            .unwrap_or_default()
    );
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{CacheMiss, CacheMissRow, PricesInfo, Usage};

    fn summary(cache_read: u64, expect: Option<u64>, misses: Vec<CacheMissRow>) -> UsageSummary {
        let mut s = UsageSummary::empty(
            "2026-11-29".into(),
            "2026-11-29".into(),
            UsageGroup::Model,
            PricesInfo::default(),
        );
        s.total.usage = Usage {
            input: 100_000 - cache_read,
            cache_read,
            ..Default::default()
        };
        s.total.cache_expect = expect;
        s.cache_misses = misses;
        s
    }

    fn miss(reason: CacheMiss, requests: u64, cost: Option<f64>) -> CacheMissRow {
        CacheMissRow {
            reason,
            requests,
            tokens: 24_000,
            cost_usd: cost,
        }
    }

    #[test]
    fn the_cache_line_says_the_share_the_misses_and_their_cost() {
        let s = summary(
            93_000,
            Some(99_000),
            vec![
                miss(CacheMiss::Expired, 4, Some(0.9)),
                miss(CacheMiss::Effort, 1, Some(0.24)),
                miss(CacheMiss::Model, 1, None),
            ],
        );
        assert_eq!(
            cache_line(&s).as_deref(),
            Some("93 % of input cached · 6 avoidable misses · $1.14 re-read")
        );
        let plan = summary(50_000, Some(60_000), vec![miss(CacheMiss::Model, 1, None)]);
        assert_eq!(
            cache_line(&plan).as_deref(),
            Some("50 % of input cached · 1 avoidable miss · 24K tok re-read")
        );
        let clean = summary(93_000, Some(93_000), Vec::new());
        assert_eq!(
            cache_line(&clean).as_deref(),
            Some("93 % of input cached · no avoidable misses")
        );
        // A local model's range: nothing cached, nothing expected.
        assert_eq!(cache_line(&summary(0, None, Vec::new())), None);
    }
}
