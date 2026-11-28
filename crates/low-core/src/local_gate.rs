//! One local model answers one request at a time: the gate of each llama-server.
//!
//! A session's turn takes the model's lease before its first request ([`ModelGate::acquire`])
//! and keeps it for the whole turn; the host gives it back when the turn finishes
//! ([`ModelGate::release`]). Another session that wants the model meanwhile waits in line
//! and shows as `Queued`. When the holder waits on its user (an approval, a question) and
//! someone is queued, the lease moves on after a grace period.
//!
//! Seam S2: GATE builds it. Until then every acquire is granted at once and nothing is
//! recorded, as before: sessions do not wait for each other.

use crate::local_hub::UserKey;
use low_providers::CancellationToken;
use std::sync::Arc;

/// Who has a model and who waits for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateView {
    /// Whose turn has the model now.
    pub holder: Option<UserKey>,
    /// Who waits for it, first in line first.
    pub waiting: Vec<UserKey>,
    /// Who had it last: its prompt is the one in the server's cache.
    pub last_holder: Option<UserKey>,
}

/// The gate of one model's server.
#[derive(Debug, Default)]
pub struct ModelGate {}

/// A held lease: the model is this user's until it is released.
#[derive(Debug)]
pub struct Lease {
    pub user: UserKey,
}

impl ModelGate {
    pub fn new() -> Arc<ModelGate> {
        Arc::new(ModelGate::default())
    }

    /// Wait for the model, in line; `None` when `cancel` fires first. A user that holds
    /// the lease already gets it again at once.
    pub async fn acquire(&self, user: &UserKey, _cancel: &CancellationToken) -> Option<Lease> {
        Some(Lease { user: user.clone() })
    }

    /// Give the model back (the turn finished, failed or was interrupted); the next in
    /// line gets it.
    pub fn release(&self, _user: &UserKey) {}

    /// The holder waits on its user (`true`), or goes on (`false`): while it waits and
    /// someone is queued, the lease moves after the grace period.
    pub fn waiting_on_user(&self, _user: &UserKey, _waiting: bool) {}

    /// Who has the model and who waits, now.
    pub fn view(&self) -> GateView {
        GateView::default()
    }
}
