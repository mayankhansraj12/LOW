//! Requests from other LOW processes (`low app PATH`, `low app --resume ID`, `/app` in a
//! terminal): open what they name, or come to the front.
//!
//! Seam S2: LAUNCH builds it. Until then a request changes nothing.

use super::action::Effect;
use super::model::AppModel;
use low_types::ExternalRequest;

/// Apply one request from outside the app.
pub(crate) fn reduce(_m: &mut AppModel, _request: ExternalRequest) -> Vec<Effect> {
    Vec::new()
}
