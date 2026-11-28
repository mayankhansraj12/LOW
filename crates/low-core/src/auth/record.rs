//! One saved ChatGPT account per provider slot, as one JSON record through
//! [`Keys::secret_set`]: the keychain first, `credentials.toml` (0600) otherwise.
//!
//! - The record's name is `<slot>#oauth@<8 hex of sha256(state dir)>`. `#` cannot occur in
//!   a provider id, and the suffix keeps another `LOW_HOME` from overwriting this one's
//!   session in the shared keychain.
//! - [`AccountStore::load`] takes the copy with the newest `saved_at`; [`AccountStore::save`]
//!   removes the other copy, since a stale one would replay a used refresh token.

use crate::config::Paths;
use crate::secrets::{KeySource, Keys, Saved};
use serde::{Deserialize, Serialize};

/// What LOW keeps for one slot. `Debug` shows no token.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountRecord {
    /// The record's format, 1.
    pub v: u32,
    pub issuer: String,
    /// The client id OpenAI issued at registration.
    pub client_id: String,
    /// The validated ID token's `sub`.
    pub subject: Option<String>,
    pub email: Option<String>,
    /// A copy of `<state>/auth/host-id`, for information only.
    pub host_id: String,
    pub scopes: Vec<String>,
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    pub token_type: String,
    /// Unix seconds.
    pub expires_at: i64,
    pub earliest_refresh_at: Option<i64>,
    /// Unix seconds of this write.
    pub saved_at: i64,
    /// The first-time notice about plan use was shown.
    pub welcomed: bool,
}

impl std::fmt::Debug for AccountRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hide = |t: &Option<String>| t.as_ref().map(|_| "***");
        f.debug_struct("AccountRecord")
            .field("v", &self.v)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("subject", &self.subject)
            .field("email", &self.email)
            .field("host_id", &self.host_id)
            .field("scopes", &self.scopes)
            .field("access_token", &hide(&self.access_token))
            .field("refresh_token", &hide(&self.refresh_token))
            .field("id_token", &hide(&self.id_token))
            .field("token_type", &self.token_type)
            .field("expires_at", &self.expires_at)
            .field("earliest_refresh_at", &self.earliest_refresh_at)
            .field("saved_at", &self.saved_at)
            .field("welcomed", &self.welcomed)
            .finish()
    }
}

/// The saved accounts of this `LOW_HOME`.
#[derive(Clone)]
pub struct AccountStore {
    keys: Keys,
    paths: Paths,
}

impl AccountStore {
    pub fn new(keys: Keys, paths: &Paths) -> Self {
        Self {
            keys,
            paths: paths.clone(),
        }
    }

    /// The newest saved copy of `slot`'s record, and where it is.
    pub fn load(&self, slot: &str) -> Option<(AccountRecord, KeySource)> {
        let _ = (&self.keys, &self.paths, slot);
        // Not implemented yet: nothing is saved.
        None
    }

    /// Save `r` for `slot` in one write, removing any other copy.
    pub fn save(&self, slot: &str, r: &AccountRecord) -> std::io::Result<Saved> {
        let _ = (slot, r);
        Err(std::io::Error::other("not implemented"))
    }

    /// Who is signed in on `slot` and where the tokens are (`None` when they are gone);
    /// `None` when the slot has no record.
    pub fn status(&self, slot: &str) -> Option<(low_types::AccountInfo, Option<KeySource>)> {
        let _ = slot;
        // Not implemented yet: nothing is saved.
        None
    }
}
