//! Sign in with ChatGPT: signing in and out of a slot, renewing its tokens for requests,
//! and listing the models its plan offers.
//!
//! LOW never switches account or billing path by itself: a slot is used only when the
//! user picks a model under it.

use super::jwt::IdTokenError;
use super::oauth::{AuthEndpoints, TokenError};
use super::record::AccountStore;
use crate::config::Paths;
use crate::secrets::Keys;
use async_trait::async_trait;
use low_providers::auth::{AuthError, TokenSource};
use low_providers::http::Secret;
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// How long a sign-in waits for the browser.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);

/// One sign-in attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginOptions {
    /// `chatgpt`, or a `[providers]` slot of that type.
    pub slot: String,
    /// Ask for the consent page again (to enable plan use).
    pub consent: bool,
    /// Register LOW again instead of reusing the saved client id.
    pub fresh: bool,
    /// `LOW_AUTH_PORT`; otherwise the OS chooses.
    pub port: Option<u16>,
    pub timeout: Duration,
}

impl Default for LoginOptions {
    fn default() -> Self {
        Self {
            slot: "chatgpt".into(),
            consent: false,
            fresh: false,
            port: None,
            timeout: LOGIN_TIMEOUT,
        }
    }
}

/// What a sign-in is doing, for the job's events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginProgress {
    /// The page for the user to open: an address on this computer, holding no token.
    OpenUrl(String),
    /// The browser came back; the code is being exchanged.
    Exchanging,
    /// Checking the ID token.
    Checking,
}

/// Why a sign-in did not finish. [`LoginError::user_message`] is the sentence to show.
#[derive(Debug)]
pub enum LoginError {
    /// The user declined in the browser (`access_denied`).
    Denied,
    /// Another `error` from the authorize step.
    Authorize(String),
    Timeout,
    Cancelled,
    /// No port to listen on.
    Port(String),
    /// A first registration came back without an issued client id.
    RegistrationIncomplete,
    /// The callback named another client id than the saved one.
    ClientMismatch,
    /// Signed in as another account than the slot's.
    IdentityMismatch {
        expected: String,
        got: String,
    },
    Exchange(TokenError),
    IdToken(IdTokenError),
    Store(std::io::Error),
}

impl LoginError {
    /// The sentence for the user. Never holds a token or code.
    pub fn user_message(&self) -> String {
        match self {
            LoginError::Denied => {
                "You declined to connect LOW to your ChatGPT plan. Nothing was changed.".into()
            }
            LoginError::Authorize(e) => format!("OpenAI could not complete the sign-in ({e})."),
            LoginError::Timeout => "Sign-in timed out. Try again. If the browser showed an error \
                                    from OpenAI, choose Register again."
                .into(),
            LoginError::Cancelled => "Cancelled.".into(),
            LoginError::Port(e) => {
                format!("LOW could not listen for the browser on this computer ({e}).")
            }
            LoginError::RegistrationIncomplete => {
                "OpenAI did not finish registering LOW. Try again.".into()
            }
            LoginError::ClientMismatch => {
                "The sign-in came back for a different registration. Nothing was changed.".into()
            }
            LoginError::IdentityMismatch { expected, got } => format!(
                "You signed in as {got}, but this account is {expected}. Nothing was changed. \
                 To add another account: `low auth login chatgpt --as <name>`."
            ),
            LoginError::Exchange(TokenError::Grant { code }) if code == "invalid_grant" => {
                "The sign-in could not be completed. Try again.".into()
            }
            LoginError::Exchange(e) => {
                format!("The sign-in could not be completed ({e}). Try again.")
            }
            LoginError::IdToken(_) => {
                "LOW could not verify the sign-in from OpenAI. Nothing was saved.".into()
            }
            LoginError::Store(e) => format!("The sign-in worked, but LOW could not save it: {e}"),
        }
    }
}

impl std::fmt::Display for LoginError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.user_message())
    }
}

impl std::error::Error for LoginError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoginError::Exchange(e) => Some(e),
            LoginError::IdToken(e) => Some(e),
            LoginError::Store(e) => Some(e),
            _ => None,
        }
    }
}

/// Sign in to `opts.slot` in the browser. `on` hears the progress (the page to open first).
/// The slot's saved record is replaced only once the new sign-in is validated.
pub async fn login(
    keys: &Keys,
    paths: &Paths,
    ep: &AuthEndpoints,
    opts: LoginOptions,
    on: &(dyn Fn(LoginProgress) + Send + Sync),
    cancel: CancellationToken,
) -> Result<low_types::SignInResult, LoginError> {
    let _ = (keys, paths, ep, opts, on, cancel);
    Err(LoginError::Authorize("not implemented".into()))
}

/// Revoke `slot`'s refresh token, then clear its tokens (always). The client id, subject,
/// email and host id stay for the next sign-in.
pub async fn sign_out(
    keys: &Keys,
    paths: &Paths,
    ep: &AuthEndpoints,
    slot: &str,
) -> std::io::Result<low_types::SignOutResult> {
    let _ = (keys, paths, ep, slot);
    Err(std::io::Error::other("not implemented"))
}

/// A slot's tokens for requests: renewed when about to expire, one renewal at a time
/// across tasks and processes, saved before use.
pub struct ChatGptAuth {
    slot: String,
    store: AccountStore,
    ep: AuthEndpoints,
    /// Held while renewing, so tasks of this process renew once.
    renewing: tokio::sync::Mutex<()>,
}

impl ChatGptAuth {
    pub fn new(slot: &str, keys: Keys, paths: &Paths, ep: AuthEndpoints) -> Arc<Self> {
        Arc::new(Self {
            slot: slot.to_string(),
            store: AccountStore::new(keys, paths),
            ep,
            renewing: tokio::sync::Mutex::new(()),
        })
    }

    /// Who is signed in on this slot, read from the store now.
    pub fn account(&self) -> Option<low_types::AccountInfo> {
        self.store.status(&self.slot).map(|(a, _)| a)
    }
}

#[async_trait]
impl TokenSource for ChatGptAuth {
    async fn token(&self) -> Result<Secret, AuthError> {
        let _ = (&self.ep, &self.renewing);
        Err(AuthError::Other("not implemented".into()))
    }

    async fn rejected(&self, rejected: &Secret) -> Result<Secret, AuthError> {
        let _ = rejected;
        Err(AuthError::Other("not implemented".into()))
    }
}

/// The models the slot's plan offers (`GET {api}/models`), in the server's order:
/// `display_name` shown, `slug` sent.
pub async fn models(
    auth: &ChatGptAuth,
    ep: &AuthEndpoints,
) -> Result<Vec<low_types::ListedModel>, String> {
    let _ = (auth, ep);
    Err("not implemented".into())
}
