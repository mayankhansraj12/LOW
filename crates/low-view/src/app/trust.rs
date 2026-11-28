//! Workspace trust: the dialog shown before the first session of a folder that is
//! undecided and has something to trust (`Project::trust_pending`), and the open it holds
//! until the user answers.
//!
//! Seam S2: TRUST builds it. Until then nothing is asked and nothing is held.

use super::action::Effect;
use super::model::AppModel;
use low_types::{OpenSession, ProjectId};

/// The trust dialog's state ([`AppModel::trust`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrustState {
    /// The folder being asked about, with the open that waits for the answer.
    pub asking: Option<TrustAsk>,
}

/// A folder the dialog asks about.
#[derive(Clone, Debug, PartialEq)]
pub struct TrustAsk {
    pub project: ProjectId,
    /// What opens once the user has answered.
    pub open: OpenSession,
}

/// What the user did in the trust dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustAction {
    /// "Trust" (`true`) or "Don't trust" (`false`, the default, also Esc).
    Answer(bool),
}

pub(crate) fn reduce(_m: &mut AppModel, _a: TrustAction) -> Vec<Effect> {
    Vec::new()
}
