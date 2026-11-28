//! The Usage screen (ui-spec.md 6.13): the route, what the page asks the host, and what
//! came back. Both the egui page and (mirrored in Swift) the Mac page work from this model.
//!
//! Cheap by rule (10): the page asks once when it opens, and again on a change of range,
//! filter or grouping, on refresh, when the import job ends, and when a session's status
//! leaves "running" while the page is the route (at most once every 5 seconds). One ask
//! is in flight at a time: what changes meanwhile is asked once the answer comes, and an
//! answer to an older question is not shown. Nothing here runs on a timer.

use super::action::Effect;
use super::model::{AppModel, Route};
use crate::usage::{self as words, ChartMetric};
use low_types::{
    ExportFormat, ExportWhat, JobEvent, JobId, Level, PriceList, PricesUpdated, SessionId,
    SessionStatus, UsageExported, UsageGroup, UsageKind, UsagePage, UsageQuery, UsageRange,
    UsageRecordsQuery, UsageRow, UsageSummary,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The table shows this many rows, then "Show more" adds as many again.
pub const ROWS_PAGE: usize = 200;
/// The drill-down asks for this many requests a page ("Show earlier").
pub const RECORDS_PAGE: u32 = 100;
/// A session that stops running asks again at most this often, in seconds.
pub const STATUS_REFRESH_SECS: f64 = 5.0;

/// A column of the table, for sorting.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    Name,
    Requests,
    Read,
    Written,
    Time,
    Cost,
}

impl Column {
    pub const ALL: [Column; 6] = [
        Column::Name,
        Column::Requests,
        Column::Read,
        Column::Written,
        Column::Time,
        Column::Cost,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Requests => "Requests",
            Column::Read => "Read",
            Column::Written => "Written",
            Column::Time => "Time",
            Column::Cost => "Cost",
        }
    }
}

/// The table's order: a header click sorts by its column; a second click turns it round.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

/// The `usage_import` job while it runs: the banner of 6.13's "Importing" state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Import {
    /// `None` until the host says it started.
    pub job: Option<JobId>,
    pub done: u64,
    pub total: u64,
}

impl Import {
    /// "Reading 212 older sessions · 64 %. Totals grow until it ends."
    pub fn words(&self) -> String {
        if self.total == 0 {
            return "Reading older sessions. Totals grow until it ends.".into();
        }
        format!(
            "Reading {} older sessions · {}. Totals grow until it ends.",
            crate::format::count(self.total),
            crate::format::percent(self.done as f64, self.total as f64)
        )
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

/// The filters' choices the page has seen, from the summaries' rows: a picker lists them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    pub projects: BTreeSet<String>,
    /// `provider/model`.
    pub models: BTreeSet<String>,
    pub providers: BTreeSet<String>,
}

impl Known {
    fn learn(&mut self, s: &UsageSummary) {
        for r in &s.rows {
            match s.group {
                UsageGroup::Model => {
                    self.models.insert(r.key.clone());
                }
                UsageGroup::Project => {
                    self.projects
                        .insert(r.project.clone().unwrap_or_else(|| r.key.clone()));
                }
                UsageGroup::Provider => {
                    self.providers.insert(r.key.clone());
                }
                UsageGroup::Session => {
                    if let Some(p) = &r.project {
                        self.projects.insert(p.clone());
                    }
                    for m in r.models.iter().flatten() {
                        self.models.insert(m.clone());
                    }
                }
                _ => {}
            }
            if let Some(p) = &r.provider {
                self.providers.insert(p.clone());
            }
        }
        for m in &self.models {
            if let Some((p, _)) = m.split_once('/') {
                self.providers.insert(p.to_string());
            }
        }
    }
}

/// What the page shows ([`AppModel::usage`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageModel {
    /// What `usage.summary` is asked with: range, filters, grouping, `reprice`.
    pub query: UsageQuery,
    /// The last summary, once one came.
    pub summary: Option<UsageSummary>,
    /// Why the last ask failed ("Could not read the usage history.").
    pub error: Option<String>,
    /// An ask is under way.
    pub loading: bool,
    /// The session whose drill-down is open, and its pages of records.
    pub session: Option<SessionId>,
    pub records: Option<UsagePage>,
    /// The Prices dialog's rows, once read.
    pub prices: Option<PriceList>,
    /// The chart's metric.
    pub metric: ChartMetric,
    /// The table's order; `None`: as the host sent it.
    pub sort: Option<Sort>,
    /// How many rows the table shows.
    pub shown: usize,
    /// Changes whenever the summary does: the chart's geometry is cached by it.
    pub version: u64,
    /// The import job, while it runs.
    pub import: Option<Import>,
    /// The Prices dialog is open.
    pub prices_open: bool,
    /// "Check for latest prices" is under way, and what it said.
    pub updating: bool,
    pub update_note: Option<Result<String, String>>,
    /// The drill-down is asking for a page of requests.
    pub records_loading: bool,
    /// The filters' choices seen so far.
    pub known: Known,
    /// The question in flight, and whether another is due once it is answered.
    asked: Option<UsageQuery>,
    again: bool,
    /// When the last ask went (`AppModel::now`), for the 5 second rule.
    last_ask: Option<f64>,
    /// A session stopped running within the 5 seconds: ask at the next chance.
    stale: bool,
    /// The import was started once in this run of the app.
    import_started: bool,
    /// The next records page is appended ("Show earlier").
    appending: bool,
}

impl UsageModel {
    /// The range segment shown: `None` while a custom range (a day, a bar) is in effect.
    pub fn range(&self) -> Option<UsageRange> {
        match (&self.query.range, &self.query.from) {
            (Some(r), _) => Some(*r),
            (None, None) => Some(UsageRange::Week),
            (None, Some(_)) => None,
        }
    }

    /// The rows in the table's order, at most [`UsageModel::shown`] of them.
    pub fn rows(&self) -> Vec<&UsageRow> {
        let Some(s) = &self.summary else {
            return Vec::new();
        };
        let mut rows: Vec<&UsageRow> = s.rows.iter().collect();
        if let Some(sort) = self.sort {
            let now = self.query.reprice;
            rows.sort_by(|a, b| {
                let o = match sort.column {
                    Column::Name => a.label.to_lowercase().cmp(&b.label.to_lowercase()),
                    c => sort_value(a, c, now).total_cmp(&sort_value(b, c, now)),
                };
                if sort.descending { o.reverse() } else { o }
            });
        }
        rows.truncate(self.shown.max(ROWS_PAGE));
        rows
    }

    /// Whether "Show more" has something to show.
    pub fn more(&self) -> bool {
        self.summary.as_ref().is_some_and(|s| {
            s.rows.len() > self.shown.max(ROWS_PAGE) || s.more_rows.unwrap_or(0) > 0
        })
    }

    /// Nothing has been recorded in the range (and nothing failed).
    pub fn empty(&self) -> bool {
        self.error.is_none() && self.summary.as_ref().is_some_and(|s| s.total.requests == 0)
    }
}

fn sort_value(r: &UsageRow, c: Column, now: bool) -> f64 {
    let t = &r.totals;
    match c {
        Column::Name => 0.0,
        Column::Requests => t.requests as f64,
        Column::Read => t.usage.prompt_total() as f64,
        Column::Written => t.usage.output as f64,
        Column::Time => t.wall_ms as f64,
        Column::Cost => {
            let c = if now {
                t.cost_now_usd.or(t.cost_usd)
            } else {
                t.cost_usd
            };
            c.or(t.api_equiv_usd).unwrap_or(0.0)
        }
    }
}

/// What the user did on the page, or how it was reached.
#[derive(Clone, Debug, PartialEq)]
pub enum UsageAction {
    /// Open the page (the sidebar foot, Mod+Shift+U, the palette, View › Usage). `range`:
    /// what `/usage` was given (`day`, `week`, `month`, `all`); `session`: open that
    /// session's drill-down (`/usage session`, the inspector's "Open in Usage").
    Open {
        range: Option<UsageRange>,
        session: Option<SessionId>,
    },
    /// Ask again (refresh, "Try again").
    Refresh,
    /// The range control.
    Range(UsageRange),
    /// The table's grouping.
    Group(UsageGroup),
    /// The four pickers; `None`: all.
    Project(Option<String>),
    Model(Option<String>),
    Provider(Option<String>),
    Kind(Option<UsageKind>),
    /// "Current prices".
    Reprice(bool),
    /// The chart's Cost or Tokens.
    Metric(ChartMetric),
    /// A header click.
    Sort(Column),
    /// "Show more".
    ShowMore,
    /// A row clicked, by its key: a Model, Project, Provider or Kind row sets that filter,
    /// a Day, Week or Month row the range, a Session row opens the drill-down.
    Row(String),
    /// A bar clicked (or Enter on it): the range narrows to its bucket.
    Bar(usize),
    /// "‹ Usage": leave the drill-down.
    Back,
    /// "Show earlier" in the drill-down.
    ShowEarlier,
    /// "Prices…" opens the dialog, closing it closes it.
    Prices(bool),
    /// "Check for latest prices".
    UpdatePrices,
    /// "Export…": the save dialog, then the export.
    Export {
        what: ExportWhat,
        format: ExportFormat,
    },
    /// The import banner's Cancel.
    CancelImport,
    /// "Open folder": the usage history's folder.
    OpenFolder,
    /// "Open config.toml" in "Add a price…".
    OpenConfig,
}

/// Work the page asks of the frontend.
#[derive(Clone, Debug, PartialEq)]
pub enum UsageEffect {
    /// `Host::usage_summary` / `usage.summary`; answered with [`UsageOutcome::Summary`].
    Summary(UsageQuery),
    /// `Host::usage_records` / `usage.records`; answered with [`UsageOutcome::Records`].
    Records(UsageRecordsQuery),
    /// `Host::usage_prices` / `usage.prices`; answered with [`UsageOutcome::Prices`].
    Prices,
    /// `Host::update_prices` / `usage.update_prices`; answered with
    /// [`UsageOutcome::PricesUpdated`].
    UpdatePrices,
    /// `Host::usage_export` / `usage.export`, after the save dialog; answered with
    /// [`UsageOutcome::Exported`].
    Export {
        query: UsageQuery,
        what: ExportWhat,
        format: ExportFormat,
        path: String,
    },
    /// Start the `usage_import` job (`JobSpec::UsageImport`); its end comes as a job event.
    Import,
    /// The save dialog for an export, suggesting `name`; answered with
    /// [`UsageOutcome::ExportPicked`].
    PickExport {
        what: ExportWhat,
        format: ExportFormat,
        name: String,
    },
    /// Find the usage folder (or config.toml), answered with [`UsageOutcome::Reveal`].
    OpenFolder,
    OpenConfig,
}

/// What came of a [`UsageEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum UsageOutcome {
    Summary(Result<Box<UsageSummary>, String>),
    Records(Result<Box<UsagePage>, String>),
    Prices(Result<Box<PriceList>, String>),
    PricesUpdated(Result<PricesUpdated, String>),
    Exported(Result<UsageExported, String>),
    /// The `usage_import` job started; its events follow as `AppEvent::Job`.
    Importing(low_types::JobId),
    /// Where the export goes; `None`: the dialog was cancelled.
    ExportPicked {
        what: ExportWhat,
        format: ExportFormat,
        path: Option<String>,
    },
    /// A file or folder to show in the file manager.
    Reveal(PathBuf),
}

pub(crate) fn reduce(m: &mut AppModel, a: UsageAction) -> Vec<Effect> {
    let now = m.now;
    let u = &mut m.usage;
    match a {
        UsageAction::Open { range, session } => {
            if matches!(m.route, Route::Onboarding(_)) {
                return Vec::new();
            }
            m.route = Route::Usage;
            m.layout.drawer = None;
            let u = &mut m.usage;
            if let Some(r) = range {
                set_range(u, r);
            }
            u.session = session;
            u.records = None;
            u.stale = false;
            let mut fx = ask(u, now);
            fx.extend(ask_records(u, None));
            fx
        }
        UsageAction::Refresh => {
            let mut fx = ask(u, now);
            if u.session.is_some() {
                fx.extend(ask_records(u, None));
            }
            fx
        }
        UsageAction::Range(r) => {
            set_range(u, r);
            ask(u, now)
        }
        UsageAction::Group(g) => {
            if u.query.group == g {
                return Vec::new();
            }
            u.query.group = g;
            u.sort = None;
            u.shown = ROWS_PAGE;
            ask(u, now)
        }
        UsageAction::Project(p) => filter(u, now, |q| q.project = p),
        UsageAction::Model(v) => filter(u, now, |q| q.model = v),
        UsageAction::Provider(v) => filter(u, now, |q| q.provider = v),
        UsageAction::Kind(k) => filter(u, now, |q| q.kind = k),
        UsageAction::Reprice(on) => filter(u, now, |q| q.reprice = on),
        UsageAction::Metric(metric) => {
            u.metric = metric;
            Vec::new()
        }
        UsageAction::Sort(column) => {
            u.sort = match u.sort {
                Some(s) if s.column == column => Some(Sort {
                    column,
                    descending: !s.descending,
                }),
                // Names A to Z first, numbers largest first.
                _ => Some(Sort {
                    column,
                    descending: column != Column::Name,
                }),
            };
            Vec::new()
        }
        UsageAction::ShowMore => {
            u.shown = u.shown.max(ROWS_PAGE) + ROWS_PAGE;
            let Some(s) = &u.summary else {
                return Vec::new();
            };
            if s.rows.len() < u.shown && s.more_rows.unwrap_or(0) > 0 {
                u.query.limit = Some(u.shown as u32);
                return ask(u, now);
            }
            Vec::new()
        }
        UsageAction::Row(key) => row(u, now, key),
        UsageAction::Bar(i) => {
            let key = u
                .summary
                .as_ref()
                .and_then(|s| s.series.get(i))
                .map(|p| p.key.clone());
            match key.and_then(|k| words::bucket_days(&k)) {
                Some((from, to)) => set_days(u, now, from, to),
                None => Vec::new(),
            }
        }
        UsageAction::Back => {
            u.session = None;
            u.records = None;
            u.records_loading = false;
            Vec::new()
        }
        UsageAction::ShowEarlier => {
            let before = u
                .records
                .as_ref()
                .filter(|p| p.more)
                .and_then(|p| p.next.clone());
            match before {
                Some(b) => ask_records(u, Some(b)),
                None => Vec::new(),
            }
        }
        UsageAction::Prices(open) => {
            u.prices_open = open;
            u.update_note = None;
            if open {
                vec![Effect::Usage(UsageEffect::Prices)]
            } else {
                Vec::new()
            }
        }
        UsageAction::UpdatePrices => {
            if u.updating {
                return Vec::new();
            }
            u.updating = true;
            u.update_note = None;
            vec![Effect::Usage(UsageEffect::UpdatePrices)]
        }
        UsageAction::Export { what, format } => {
            let ext = match format {
                ExportFormat::Csv => "csv",
                ExportFormat::Json => "json",
            };
            let (from, to) = u
                .summary
                .as_ref()
                .map(|s| (s.from.clone(), s.to.clone()))
                .unwrap_or_default();
            let name = if from.is_empty() {
                format!("low-usage.{ext}")
            } else {
                format!("low-usage-{from}-to-{to}.{ext}")
            };
            vec![Effect::Usage(UsageEffect::PickExport {
                what,
                format,
                name,
            })]
        }
        UsageAction::CancelImport => match u.import.take().and_then(|i| i.job) {
            Some(job) => vec![Effect::CancelJob(job)],
            None => Vec::new(),
        },
        UsageAction::OpenFolder => vec![Effect::Usage(UsageEffect::OpenFolder)],
        UsageAction::OpenConfig => vec![Effect::Usage(UsageEffect::OpenConfig)],
    }
}

fn set_range(u: &mut UsageModel, r: UsageRange) {
    u.query.range = Some(r);
    u.query.from = None;
    u.query.to = None;
}

fn set_days(u: &mut UsageModel, now: f64, from: String, to: String) -> Vec<Effect> {
    u.query.range = None;
    u.query.from = Some(from);
    u.query.to = Some(to);
    ask(u, now)
}

fn filter(u: &mut UsageModel, now: f64, set: impl FnOnce(&mut UsageQuery)) -> Vec<Effect> {
    let before = u.query.clone();
    set(&mut u.query);
    if u.query == before {
        return Vec::new();
    }
    u.shown = ROWS_PAGE;
    ask(u, now)
}

/// A row clicked: what it sets by the grouping it is a row of.
fn row(u: &mut UsageModel, now: f64, key: String) -> Vec<Effect> {
    let Some(s) = &u.summary else {
        return Vec::new();
    };
    let project = s
        .rows
        .iter()
        .find(|r| r.key == key)
        .and_then(|r| r.project.clone());
    match s.group {
        UsageGroup::Model => filter(u, now, |q| q.model = Some(key)),
        UsageGroup::Project => filter(u, now, |q| q.project = Some(project.unwrap_or(key))),
        UsageGroup::Provider => filter(u, now, |q| q.provider = Some(key)),
        UsageGroup::Kind => {
            let kind = serde_json::from_value(serde_json::Value::String(key)).ok();
            filter(u, now, |q| q.kind = kind)
        }
        UsageGroup::Day | UsageGroup::Week | UsageGroup::Month => match words::bucket_days(&key) {
            Some((from, to)) => set_days(u, now, from, to),
            None => Vec::new(),
        },
        UsageGroup::Session => {
            u.session = Some(SessionId(key));
            u.records = None;
            ask_records(u, None)
        }
    }
}

/// Ask for the summary, unless a question is in flight: then once its answer comes.
fn ask(u: &mut UsageModel, now: f64) -> Vec<Effect> {
    u.loading = true;
    u.last_ask = Some(now);
    u.stale = false;
    if u.asked.is_some() {
        u.again = true;
        return Vec::new();
    }
    u.asked = Some(u.query.clone());
    vec![Effect::Usage(UsageEffect::Summary(u.query.clone()))]
}

/// Ask for the drill-down's requests: the newest page, or the page before `before`.
fn ask_records(u: &mut UsageModel, before: Option<String>) -> Vec<Effect> {
    let Some(id) = &u.session else {
        return Vec::new();
    };
    u.records_loading = true;
    u.appending = before.is_some();
    vec![Effect::Usage(UsageEffect::Records(UsageRecordsQuery {
        session: Some(id.clone()),
        before,
        limit: RECORDS_PAGE,
        ..Default::default()
    }))]
}

pub(crate) fn done(m: &mut AppModel, o: UsageOutcome) -> Vec<Effect> {
    let now = m.now;
    let u = &mut m.usage;
    match o {
        UsageOutcome::Summary(r) => {
            let asked = u.asked.take();
            if u.again {
                // Something changed while it was asked: what it answers is not shown.
                u.again = false;
                if asked.as_ref() != Some(&u.query) {
                    return ask(u, now);
                }
            }
            u.loading = false;
            match r {
                Ok(s) => {
                    u.known.learn(&s);
                    u.summary = Some(*s);
                    u.version += 1;
                    u.error = None;
                    return start_import(u);
                }
                Err(e) => u.error = Some(e),
            }
        }
        UsageOutcome::Records(r) => {
            u.records_loading = false;
            let append = std::mem::take(&mut u.appending);
            match r {
                Ok(p) => {
                    // A page for a drill-down that was left, or another session's, is late.
                    let ours = p.records.iter().all(|r| {
                        u.session
                            .as_ref()
                            .is_some_and(|s| r.root_session() == Some(s))
                    });
                    if u.session.is_none() || !ours {
                        return Vec::new();
                    }
                    match (append, &mut u.records) {
                        (true, Some(page)) => {
                            page.records.extend(p.records);
                            page.more = p.more;
                            page.next = p.next;
                            if p.session.is_some() {
                                page.session = p.session;
                            }
                        }
                        _ => u.records = Some(*p),
                    }
                }
                Err(e) => {
                    m.toast(Level::Error, format!("{} {e}", words::FAILED));
                }
            }
        }
        UsageOutcome::Prices(r) => match r {
            Ok(p) => u.prices = Some(*p),
            Err(e) => u.update_note = Some(Err(e)),
        },
        UsageOutcome::PricesUpdated(r) => {
            u.updating = false;
            match r {
                Ok(p) => {
                    u.update_note = Some(Ok(words::prices_updated(&p)));
                    // Costs at today's prices may have changed: read both again.
                    let mut fx = vec![Effect::Usage(UsageEffect::Prices)];
                    if u.query.reprice {
                        fx.extend(ask(u, now));
                    }
                    return fx;
                }
                Err(e) => u.update_note = Some(Err(e)),
            }
        }
        UsageOutcome::Exported(r) => match r {
            Ok(e) => {
                let rows = if e.rows == 1 {
                    "1 row".to_string()
                } else {
                    format!("{} rows", crate::format::count(e.rows))
                };
                m.toast(Level::Info, format!("Exported {rows} to {}", e.path));
            }
            Err(e) => {
                m.toast(Level::Error, format!("Could not export the usage: {e}"));
            }
        },
        UsageOutcome::Importing(id) => {
            // It may have ended before the app heard it started.
            if let Some(JobEvent::Finished { .. }) = m.early.remove(&id) {
                m.usage.import = None;
                return ask(&mut m.usage, now);
            }
            m.usage.import.get_or_insert_with(Import::default).job = Some(id);
        }
        UsageOutcome::ExportPicked { what, format, path } => {
            if let Some(path) = path {
                return vec![Effect::Usage(UsageEffect::Export {
                    query: u.query.clone(),
                    what,
                    format,
                    path,
                })];
            }
        }
        UsageOutcome::Reveal(path) => return vec![Effect::Reveal(path)],
    }
    Vec::new()
}

/// The first summary that says older sessions were not read starts the import, once.
fn start_import(u: &mut UsageModel) -> Vec<Effect> {
    let due = u.summary.as_ref().is_some_and(|s| !s.imported);
    if !due || u.import_started {
        return Vec::new();
    }
    u.import_started = true;
    u.import = Some(Import::default());
    vec![Effect::Usage(UsageEffect::Import)]
}

/// A job's event, when it is the import's: its progress for the banner, and its end asks
/// again. `None`: another job's.
pub fn job_event(m: &mut AppModel, id: JobId, event: &JobEvent) -> Option<Vec<Effect>> {
    let now = m.now;
    let on_page = m.route == Route::Usage;
    let u = &mut m.usage;
    let import = u.import.as_mut().filter(|i| i.job == Some(id))?;
    Some(match event {
        JobEvent::Progress { done, total, .. } => {
            import.done = *done;
            import.total = *total;
            Vec::new()
        }
        JobEvent::Finished { .. } => {
            u.import = None;
            if on_page {
                ask(u, now)
            } else {
                u.stale = true;
                Vec::new()
            }
        }
        _ => Vec::new(),
    })
}

/// A session's status changed: when one stops running while the page is the route, the
/// totals are asked again, at most once every [`STATUS_REFRESH_SECS`]. Within that a note
/// is kept, and the next change or opening asks.
pub fn status_changed(
    m: &mut AppModel,
    previous: SessionStatus,
    status: SessionStatus,
) -> Vec<Effect> {
    let stopped = previous.is_active() && !status.is_active();
    if !stopped && !m.usage.stale {
        return Vec::new();
    }
    if m.route != Route::Usage {
        m.usage.stale |= stopped;
        return Vec::new();
    }
    let now = m.now;
    let u = &mut m.usage;
    match u.last_ask {
        Some(t) if now - t < STATUS_REFRESH_SECS => {
            u.stale = true;
            Vec::new()
        }
        _ => {
            let mut fx = ask(u, now);
            if u.session.is_some() {
                fx.extend(ask_records(u, None));
            }
            fx
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppAction, Outcome, UiAction, reduce as app};
    use low_types::UsageRecord;
    use serde_json::Value;

    fn fixture() -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/usage-summary.json");
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }

    fn summary(key: &str) -> Box<UsageSummary> {
        Box::new(serde_json::from_value(fixture()[key].clone()).unwrap())
    }

    fn page(key: &str) -> Box<UsagePage> {
        Box::new(serde_json::from_value(fixture()[key].clone()).unwrap())
    }

    fn model() -> AppModel {
        let mut m = AppModel::new(true);
        m.route = Route::Workspace;
        m
    }

    fn act(m: &mut AppModel, a: UsageAction) -> Vec<Effect> {
        app(m, AppAction::Ui(UiAction::Usage(a)))
    }

    fn answer(m: &mut AppModel, o: UsageOutcome) -> Vec<Effect> {
        app(m, AppAction::Done(Outcome::Usage(o)))
    }

    fn open() -> Effect {
        Effect::Usage(UsageEffect::Summary(UsageQuery::default()))
    }

    /// The page opened and answered with the week by model.
    fn shown() -> AppModel {
        let mut m = model();
        assert_eq!(
            act(
                &mut m,
                UsageAction::Open {
                    range: None,
                    session: None
                }
            ),
            [open()]
        );
        assert!(answer(&mut m, UsageOutcome::Summary(Ok(summary("by_model")))).is_empty());
        m
    }

    fn summaries(fx: &[Effect]) -> Vec<UsageQuery> {
        fx.iter()
            .filter_map(|e| match e {
                Effect::Usage(UsageEffect::Summary(q)) => Some(q.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn opening_asks_once_and_shows_the_answer() {
        let m = shown();
        assert_eq!(m.route, Route::Usage);
        let u = &m.usage;
        assert!(!u.loading && u.error.is_none());
        assert_eq!(u.summary.as_ref().unwrap().rows.len(), 4);
        assert_eq!(u.version, 1);
        assert_eq!(u.range(), Some(UsageRange::Week));
        assert!(u.known.models.contains("openai/gpt-x"));
        assert!(u.known.providers.contains("chatgpt"));
    }

    #[test]
    fn changes_while_an_ask_is_in_flight_are_asked_once_after_it() {
        let mut m = model();
        act(
            &mut m,
            UsageAction::Open {
                range: None,
                session: None,
            },
        );
        // Three changes before the first answer: nothing more is asked yet.
        assert!(act(&mut m, UsageAction::Range(UsageRange::Month)).is_empty());
        assert!(act(&mut m, UsageAction::Group(UsageGroup::Day)).is_empty());
        assert!(act(&mut m, UsageAction::Reprice(true)).is_empty());
        assert!(m.usage.loading);
        // The first answer is for an older question: not shown, and the last is asked.
        let fx = answer(&mut m, UsageOutcome::Summary(Ok(summary("by_model"))));
        let asked = summaries(&fx);
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].range, Some(UsageRange::Month));
        assert_eq!(asked[0].group, UsageGroup::Day);
        assert!(asked[0].reprice);
        assert!(m.usage.summary.is_none() && m.usage.loading);
        assert!(answer(&mut m, UsageOutcome::Summary(Ok(summary("by_day_reprice")))).is_empty());
        assert!(!m.usage.loading);
        assert_eq!(m.usage.summary.as_ref().unwrap().group, UsageGroup::Day);
        // Choosing what is already chosen asks nothing.
        assert!(act(&mut m, UsageAction::Group(UsageGroup::Day)).is_empty());
        assert!(act(&mut m, UsageAction::Reprice(true)).is_empty());
    }

    #[test]
    fn a_row_click_sets_its_filter_or_range() {
        let mut m = shown();
        let fx = act(&mut m, UsageAction::Row("openai/gpt-x".into()));
        assert_eq!(summaries(&fx)[0].model.as_deref(), Some("openai/gpt-x"));
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_model"))));
        // A Day row narrows the range to that day.
        act(&mut m, UsageAction::Group(UsageGroup::Day));
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_day_reprice"))));
        let fx = act(&mut m, UsageAction::Row("2026-11-25".into()));
        let q = &summaries(&fx)[0];
        assert_eq!(
            (q.range, q.from.as_deref(), q.to.as_deref()),
            (None, Some("2026-11-25"), Some("2026-11-25"))
        );
        assert_eq!(m.usage.range(), None);
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_day_reprice"))));
        // A bar does the same for its bucket; the range control goes back to a range.
        let fx = act(&mut m, UsageAction::Bar(0));
        assert_eq!(summaries(&fx)[0].from.as_deref(), Some("2026-11-23"));
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_day_reprice"))));
        let fx = act(&mut m, UsageAction::Range(UsageRange::Year));
        let q = &summaries(&fx)[0];
        assert_eq!((q.range, q.from.clone()), (Some(UsageRange::Year), None));
    }

    #[test]
    fn a_session_row_opens_its_drill_down_with_pages_of_requests() {
        let mut m = shown();
        act(&mut m, UsageAction::Group(UsageGroup::Session));
        let mut s = summary("by_model");
        s.group = UsageGroup::Session;
        s.rows[0].key = "20261129-0915-k3f9aq".into();
        answer(&mut m, UsageOutcome::Summary(Ok(s)));
        let fx = act(&mut m, UsageAction::Row("20261129-0915-k3f9aq".into()));
        let id = SessionId("20261129-0915-k3f9aq".into());
        assert_eq!(
            fx,
            [Effect::Usage(UsageEffect::Records(UsageRecordsQuery {
                session: Some(id.clone()),
                limit: RECORDS_PAGE,
                ..Default::default()
            }))]
        );
        assert_eq!(m.usage.session.as_ref(), Some(&id));
        answer(&mut m, UsageOutcome::Records(Ok(page("records"))));
        assert_eq!(m.usage.records.as_ref().unwrap().records.len(), 5);
        // "Show earlier" asks for the page before the last one, and adds it.
        let fx = act(&mut m, UsageAction::ShowEarlier);
        assert!(matches!(
            &fx[..],
            [Effect::Usage(UsageEffect::Records(q))] if q.before.as_deref() == Some("c1795944290000-202611-1180418")
        ));
        answer(&mut m, UsageOutcome::Records(Ok(page("records_earlier"))));
        let p = m.usage.records.as_ref().unwrap();
        assert_eq!(p.records.len(), 7);
        assert!(!p.more);
        assert!(act(&mut m, UsageAction::ShowEarlier).is_empty());
        // "‹ Usage" leaves it; a late page is not shown.
        act(&mut m, UsageAction::Back);
        answer(&mut m, UsageOutcome::Records(Ok(page("records"))));
        assert!(m.usage.session.is_none() && m.usage.records.is_none());
    }

    #[test]
    fn usage_session_opens_this_sessions_drill_down() {
        let mut m = model();
        let id = SessionId("20261129-0915-k3f9aq".into());
        let fx = act(
            &mut m,
            UsageAction::Open {
                range: Some(UsageRange::Day),
                session: Some(id.clone()),
            },
        );
        assert_eq!(fx.len(), 2);
        assert_eq!(summaries(&fx)[0].range, Some(UsageRange::Day));
        assert!(matches!(
            &fx[1],
            Effect::Usage(UsageEffect::Records(q)) if q.session.as_ref() == Some(&id)
        ));
    }

    #[test]
    fn the_first_summary_of_unread_sessions_starts_the_import_once() {
        let mut m = model();
        act(
            &mut m,
            UsageAction::Open {
                range: None,
                session: None,
            },
        );
        let mut s = summary("by_model");
        s.imported = false;
        let fx = answer(&mut m, UsageOutcome::Summary(Ok(s.clone())));
        assert_eq!(fx, [Effect::Usage(UsageEffect::Import)]);
        assert!(m.usage.import.is_some());
        answer(&mut m, UsageOutcome::Importing(JobId(7)));
        // Its progress shows in the banner.
        let p = JobEvent::Progress {
            done: 136,
            total: 212,
            note: "136 of 212 sessions".into(),
        };
        assert_eq!(job_event(&mut m, JobId(7), &p), Some(Vec::new()));
        assert_eq!(
            m.usage.import.as_ref().unwrap().words(),
            "Reading 212 older sessions · 64 %. Totals grow until it ends."
        );
        // Another job's events are not its.
        assert_eq!(job_event(&mut m, JobId(8), &p), None);
        // Its end asks again, and a summary that still says "not imported" starts nothing.
        let end = JobEvent::Finished {
            ok: true,
            message: String::new(),
            data: None,
        };
        let fx = job_event(&mut m, JobId(7), &end).unwrap();
        assert_eq!(summaries(&fx).len(), 1);
        assert!(m.usage.import.is_none());
        assert!(answer(&mut m, UsageOutcome::Summary(Ok(s))).is_empty());
        // Cancel stops the job.
        let mut m = model();
        act(
            &mut m,
            UsageAction::Open {
                range: None,
                session: None,
            },
        );
        let mut s = summary("by_model");
        s.imported = false;
        answer(&mut m, UsageOutcome::Summary(Ok(s)));
        answer(&mut m, UsageOutcome::Importing(JobId(9)));
        assert_eq!(
            act(&mut m, UsageAction::CancelImport),
            [Effect::CancelJob(JobId(9))]
        );
        assert!(m.usage.import.is_none());
    }

    #[test]
    fn a_session_that_stops_running_asks_again_at_most_every_5_seconds() {
        let mut m = shown();
        m.now = 100.0;
        let (run, idle) = (SessionStatus::Running, SessionStatus::Idle);
        assert_eq!(summaries(&status_changed(&mut m, run, idle)).len(), 1);
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_model"))));
        // Again within 5 seconds: a note, no ask; a session that starts asks nothing.
        m.now = 102.0;
        assert!(status_changed(&mut m, run, idle).is_empty());
        assert!(status_changed(&mut m, idle, run).is_empty());
        // The next change after 5 seconds asks, as the note says.
        m.now = 105.5;
        assert_eq!(
            summaries(&status_changed(&mut m, SessionStatus::Starting, run)).len(),
            1
        );
        answer(&mut m, UsageOutcome::Summary(Ok(summary("by_model"))));
        // Off the page, nothing is asked.
        m.route = Route::Workspace;
        m.now = 200.0;
        assert!(status_changed(&mut m, run, idle).is_empty());
    }

    #[test]
    fn the_table_sorts_by_a_header_and_shows_200_rows_at_a_time() {
        let mut m = shown();
        let names = |m: &AppModel| -> Vec<String> {
            m.usage.rows().iter().map(|r| r.label.clone()).collect()
        };
        assert_eq!(
            names(&m),
            ["claude-opus-5-5", "gpt-6.2-sol", "bonsai-2.5-27b", "gpt-x"]
        );
        act(&mut m, UsageAction::Sort(Column::Requests));
        assert_eq!(names(&m)[0], "claude-opus-5-5");
        act(&mut m, UsageAction::Sort(Column::Requests));
        assert_eq!(names(&m)[0], "gpt-x");
        act(&mut m, UsageAction::Sort(Column::Name));
        assert_eq!(names(&m)[0], "bonsai-2.5-27b");
        assert!(!m.usage.more());
        // A long table asks for more once it has shown what it holds.
        let mut s = summary("by_model");
        let row = s.rows[0].clone();
        s.rows = (0..200).map(|_| row.clone()).collect();
        s.more_rows = Some(40);
        answer(&mut m, UsageOutcome::Summary(Ok(s)));
        assert!(m.usage.more());
        let fx = act(&mut m, UsageAction::ShowMore);
        assert_eq!(summaries(&fx)[0].limit, Some(400));
    }

    #[test]
    fn prices_open_read_and_update() {
        let mut m = shown();
        assert_eq!(
            act(&mut m, UsageAction::Prices(true)),
            [Effect::Usage(UsageEffect::Prices)]
        );
        let list: PriceList = serde_json::from_value(fixture()["prices"].clone()).unwrap();
        answer(&mut m, UsageOutcome::Prices(Ok(Box::new(list))));
        assert!(m.usage.prices_open && m.usage.prices.is_some());
        assert_eq!(
            act(&mut m, UsageAction::UpdatePrices),
            [Effect::Usage(UsageEffect::UpdatePrices)]
        );
        assert!(act(&mut m, UsageAction::UpdatePrices).is_empty());
        let fx = answer(
            &mut m,
            UsageOutcome::PricesUpdated(Ok(PricesUpdated {
                as_of: "2026-12-15".into(),
                changed: 3,
                added: 2,
                removed: 0,
            })),
        );
        assert_eq!(fx, [Effect::Usage(UsageEffect::Prices)]);
        assert_eq!(
            m.usage.update_note,
            Some(Ok("3 prices changed, 2 added.".into()))
        );
        answer(
            &mut m,
            UsageOutcome::PricesUpdated(Err(words::NOT_CONFIGURED.into())),
        );
        assert_eq!(m.usage.update_note, Some(Err(words::NOT_CONFIGURED.into())));
        act(&mut m, UsageAction::Prices(false));
        assert!(!m.usage.prices_open && m.usage.update_note.is_none());
    }

    #[test]
    fn export_asks_where_then_writes_there() {
        let mut m = shown();
        let fx = act(
            &mut m,
            UsageAction::Export {
                what: ExportWhat::Rows,
                format: ExportFormat::Csv,
            },
        );
        assert_eq!(
            fx,
            [Effect::Usage(UsageEffect::PickExport {
                what: ExportWhat::Rows,
                format: ExportFormat::Csv,
                name: "low-usage-2026-11-23-to-2026-11-29.csv".into(),
            })]
        );
        let picked = |path: Option<&str>| UsageOutcome::ExportPicked {
            what: ExportWhat::Rows,
            format: ExportFormat::Csv,
            path: path.map(str::to_string),
        };
        assert!(answer(&mut m, picked(None)).is_empty());
        let fx = answer(&mut m, picked(Some("/tmp/u.csv")));
        assert!(matches!(
            &fx[..],
            [Effect::Usage(UsageEffect::Export { path, .. })] if path == "/tmp/u.csv"
        ));
        answer(
            &mut m,
            UsageOutcome::Exported(Ok(UsageExported {
                path: "/tmp/u.csv".into(),
                rows: 4,
                bytes: 512,
            })),
        );
        assert_eq!(
            m.toasts.back().map(|t| t.text.as_str()),
            Some("Exported 4 rows to /tmp/u.csv")
        );
    }

    #[test]
    fn a_failed_ask_says_so_and_try_again_asks() {
        let mut m = model();
        act(
            &mut m,
            UsageAction::Open {
                range: None,
                session: None,
            },
        );
        answer(&mut m, UsageOutcome::Summary(Err("io".into())));
        assert_eq!(m.usage.error.as_deref(), Some("io"));
        assert!(!m.usage.empty());
        let fx = act(&mut m, UsageAction::Refresh);
        assert_eq!(summaries(&fx).len(), 1);
        let mut s = summary("by_model");
        s.total = Default::default();
        answer(&mut m, UsageOutcome::Summary(Ok(s)));
        assert!(m.usage.empty());
        let _: Option<UsageRecord> = None;
    }
}
