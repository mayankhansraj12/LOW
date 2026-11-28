//! The words of cost and usage (ui-spec.md 7.9, plan sections 2.3 and 4.4), shared by the
//! TUI, the egui app and, mirrored, the Mac app, and checked against
//! `tests/fixtures/ui/usage-format.json`.
//!
//! A seam: [`session_cost`] is frozen; the VIEW lane words it by billing class (a ChatGPT
//! plan, a local model, requests without a price). Until then it says what the apps
//! said before: the cost when there is one.

use crate::format;
use low_types::{Billing, Rate, SessionStats};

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
pub fn session_cost(
    stats: &SessionStats,
    billing: Option<Billing>,
    rate: Option<&Rate>,
) -> CostWords {
    let _ = (billing, rate);
    CostWords {
        status: (stats.cost_usd > 0.0).then(|| format::money(stats.cost_usd)),
        inspector: Some(format::money(stats.cost_usd)),
    }
}
