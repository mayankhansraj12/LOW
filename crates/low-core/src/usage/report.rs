//! `/usage` in a session: a short text report (plan section 4.2).
//!
//! STORE lane.

use crate::config::{Config, Paths};
use low_types::SessionId;

/// Stub: says the history cannot be shown yet.
pub(super) fn report(
    _paths: &Paths,
    _cfg: &Config,
    _range: Option<&str>,
    _session: Option<&SessionId>,
) -> String {
    "The usage history cannot be shown in this version yet.".into()
}
