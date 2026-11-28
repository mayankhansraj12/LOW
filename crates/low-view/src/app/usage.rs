//! The Usage screen (ui-spec.md 6.13): the route, what the page asks the host, and what
//! came back. Both the egui page and (mirrored in Swift) the Mac page work from this model.
//!
//! A seam: the VIEW lane builds the reducer (debounce, filters from a row click, the
//! drill-down, the import banner) and the page. Until then opening the page asks for the
//! week's summary once, and the page shows it, or that there is no usage yet.

use super::action::Effect;
use super::model::{AppModel, Route};
use low_types::{
    ExportFormat, ExportWhat, PriceList, PricesUpdated, SessionId, UsageExported, UsagePage,
    UsageQuery, UsageRange, UsageRecordsQuery, UsageSummary,
};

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
    /// Ask again (refresh, a session that stopped running while the page is shown).
    Refresh,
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
}

pub(crate) fn reduce(m: &mut AppModel, a: UsageAction) -> Vec<Effect> {
    match a {
        UsageAction::Open { range, session } => {
            if matches!(m.route, Route::Onboarding(_)) {
                return Vec::new();
            }
            m.route = Route::Usage;
            m.layout.drawer = None;
            let u = &mut m.usage;
            if let Some(r) = range {
                u.query.range = Some(r);
            }
            u.session = session;
            ask(u)
        }
        UsageAction::Refresh => ask(&mut m.usage),
    }
}

fn ask(u: &mut UsageModel) -> Vec<Effect> {
    u.loading = true;
    let mut fx = vec![Effect::Usage(UsageEffect::Summary(u.query.clone()))];
    if let Some(id) = &u.session {
        fx.push(Effect::Usage(UsageEffect::Records(UsageRecordsQuery {
            session: Some(id.clone()),
            limit: 100,
            ..Default::default()
        })));
    }
    fx
}

pub(crate) fn done(m: &mut AppModel, o: UsageOutcome) -> Vec<Effect> {
    let u = &mut m.usage;
    match o {
        UsageOutcome::Summary(r) => {
            u.loading = false;
            match r {
                Ok(s) => {
                    u.summary = Some(*s);
                    u.error = None;
                }
                Err(e) => u.error = Some(e),
            }
        }
        UsageOutcome::Records(r) => u.records = r.ok().map(|p| *p),
        UsageOutcome::Prices(r) => u.prices = r.ok().map(|p| *p),
        UsageOutcome::PricesUpdated(_) | UsageOutcome::Exported(_) | UsageOutcome::Importing(_) => {
        }
    }
    Vec::new()
}
