//! One saved ChatGPT account per provider slot, as one JSON record through
//! [`Keys::secret_set`]: the keychain first, `credentials.toml` (0600) otherwise.
//!
//! - The record's name is `<slot>#oauth@<8 hex of sha256(state dir)>`. `#` cannot occur in
//!   a provider id, and the suffix keeps another `LOW_HOME` from overwriting this one's
//!   session in the shared keychain.
//! - [`AccountStore::load`] takes the copy with the newest `saved_at`; [`AccountStore::save`]
//!   removes the other copy, since a stale one would replay a used refresh token.

use super::oauth::PLAN_SCOPE;
use crate::config::Paths;
use crate::secrets::{KeySource, Keys, Saved};
use low_types::{AccountInfo, SignInState};
use serde::{Deserialize, Serialize};

/// What LOW keeps for one slot. `Debug` shows no token.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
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
    #[serde(rename = "ext_agent_host_id", alias = "host_id")]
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

impl AccountRecord {
    /// The record format written now.
    pub const VERSION: u32 = 1;

    /// The granted scopes allow requests on the user's ChatGPT plan.
    pub fn plan_scope(&self) -> bool {
        self.scopes.iter().any(|s| s == PLAN_SCOPE)
    }

    /// There is a token to make requests with, or to renew one.
    pub fn has_tokens(&self) -> bool {
        self.access_token.is_some() || self.refresh_token.is_some()
    }

    /// Who is signed in, for `slot`. Never a token.
    pub fn info(&self, slot: &str) -> AccountInfo {
        let state = if self.has_tokens() {
            if self.refresh_token.is_none() && self.expires_at <= now() {
                SignInState::Expired
            } else {
                SignInState::SignedIn
            }
        } else if self.id_token.is_some() {
            // A refresh failed for good: the identity is kept for signing in again.
            SignInState::Expired
        } else if self.subject.is_some() {
            SignInState::SignedOut
        } else {
            // Registered, but no sign-in finished yet.
            SignInState::None
        };
        let label = self.email.as_ref().map(|e| {
            if slot == "chatgpt" {
                e.clone()
            } else {
                format!("{e} ({slot})")
            }
        });
        AccountInfo {
            plan_usage: state == SignInState::SignedIn && self.plan_scope(),
            state,
            label,
            email: self.email.clone(),
        }
    }

    /// Forget the access, refresh and ID tokens; the registration and identity stay.
    pub fn clear_tokens(&mut self) {
        self.access_token = None;
        self.refresh_token = None;
        self.id_token = None;
        self.expires_at = 0;
        self.earliest_refresh_at = None;
    }
}

pub(crate) fn now() -> i64 {
    crate::project::now_secs()
}

/// 8 hex digits of the SHA-256 of this `LOW_HOME`'s state directory: names in the shared
/// keychain carry it, so two homes never overwrite each other's sign-ins.
pub(crate) fn home_tag(paths: &Paths) -> String {
    let d = ring::digest::digest(
        &ring::digest::SHA256,
        paths.state.to_string_lossy().as_bytes(),
    );
    d.as_ref()[..4].iter().map(|b| format!("{b:02x}")).collect()
}

/// The name `slot`'s record is saved under.
pub fn record_name(paths: &Paths, slot: &str) -> String {
    format!("{slot}#oauth@{}", home_tag(paths))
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

    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    /// The newest saved copy of `slot`'s record, and where it is. A copy that does not
    /// parse is skipped.
    pub fn load(&self, slot: &str) -> Option<(AccountRecord, KeySource)> {
        self.keys
            .secret_get(&record_name(&self.paths, slot))
            .into_iter()
            .filter_map(|(text, source)| match serde_json::from_str::<AccountRecord>(&text) {
                Ok(r) => Some((r, source)),
                Err(e) => {
                    tracing::warn!(
                        "a saved ChatGPT sign-in for {slot} cannot be read (line {}, column {})",
                        e.line(),
                        e.column()
                    );
                    None
                }
            })
            // The keychain's copy comes first, so it wins a tie.
            .reduce(|best, next| if next.0.saved_at > best.0.saved_at { next } else { best })
    }

    /// Save `r` for `slot` in one write, removing any other copy. Its `saved_at` becomes
    /// now, and always later than the copy it replaces, so the newest copy wins a load.
    pub fn save(&self, slot: &str, r: &AccountRecord) -> std::io::Result<Saved> {
        let name = record_name(&self.paths, slot);
        let before = self.load(slot).map(|(r, _)| r.saved_at).unwrap_or(0);
        let mut r = r.clone();
        r.v = AccountRecord::VERSION;
        r.saved_at = now().max(before + 1);
        let text = serde_json::to_string(&r).map_err(std::io::Error::other)?;
        let saved = self.keys.secret_set(&name, &text)?;
        // `secret_set` removes the file's copy once the keychain has it; when the file got
        // it instead, an older keychain copy would replay a used refresh token.
        if matches!(saved, Saved::File { .. })
            && let Some(store) = self.keys.store()
            && let Err(e) = store.delete(&name)
        {
            tracing::debug!(
                "could not remove an older sign-in from {}: {e}",
                store.name()
            );
        }
        Ok(saved)
    }

    /// Who is signed in on `slot` and where the tokens are (`None` when they are gone);
    /// `None` when the slot has no record.
    pub fn status(&self, slot: &str) -> Option<(low_types::AccountInfo, Option<KeySource>)> {
        let (r, source) = self.load(slot)?;
        let info = r.info(slot);
        Some((info, r.has_tokens().then_some(source)))
    }
}
