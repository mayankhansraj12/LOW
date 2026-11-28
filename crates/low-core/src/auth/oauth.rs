//! OpenAI's sign-in endpoints for open-source agents: the authorize URL, and the token
//! requests (exchange, refresh, revoke). Public client: no secret, PKCE always.
//!
//! The first sign-in on a slot registers LOW with [`REGISTRATION_CLIENT_ID`] and saves the
//! client id OpenAI issues in the callback; every later request uses that id.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The client id that asks OpenAI to register LOW as a new agent client.
pub const REGISTRATION_CLIENT_ID: &str = "dynamic_agent_client";
/// The agent name sent with a first registration. It stays the same for good.
pub const AGENT_NAME_HINT: &str = "LOW";
pub const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
/// The scope that allows requests on the user's ChatGPT plan.
pub const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
/// The resource every token is for.
pub const RESOURCE: &str = "https://api.openai.com/v1";
/// The loopback callback's path. Only the port may vary between sign-ins.
pub const CALLBACK_PATH: &str = "/auth/callback";

/// Where the sign-in and the API live. [`Default`] is production; tests point
/// [`AuthEndpoints::all_at`] at a local fake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthEndpoints {
    /// The ID token's expected `iss`.
    pub issuer: String,
    pub authorize: String,
    pub token: String,
    pub jwks: String,
    /// OpenID discovery, which names the revocation endpoint.
    pub discovery: String,
    /// The API base, ending in `/v1` (`/models`, `/responses`).
    pub api: String,
}

impl Default for AuthEndpoints {
    fn default() -> Self {
        Self::at("https://auth.openai.com", "https://api.openai.com/v1")
    }
}

impl AuthEndpoints {
    /// Everything on one server, each under its production path (for tests).
    pub fn all_at(root: &str) -> Self {
        let r = root.trim_end_matches('/');
        Self::at(r, &format!("{r}/v1"))
    }

    fn at(auth: &str, api: &str) -> Self {
        Self {
            issuer: auth.to_string(),
            authorize: format!("{auth}/api/accounts/authorize"),
            token: format!("{auth}/api/accounts/oauth/token"),
            jwks: format!("{auth}/.well-known/jwks.json"),
            discovery: format!("{auth}/.well-known/openid-configuration"),
            api: api.to_string(),
        }
    }
}

/// What goes into one authorize request. No `Debug`: the hints identify the user.
#[derive(Clone, Copy)]
pub struct AuthorizeParams<'a> {
    /// [`REGISTRATION_CLIENT_ID`] for a first registration, else the saved client id.
    pub client_id: &'a str,
    /// Registering: sends `agent_name_hint` and no hints.
    pub first_registration: bool,
    pub host_id: &'a str,
    pub redirect_uri: &'a str,
    pub state: &'a str,
    pub nonce: &'a str,
    pub code_challenge: &'a str,
    pub id_token_hint: Option<&'a str>,
    pub login_hint: Option<&'a str>,
    /// Ask for the consent page again (`prompt=consent`).
    pub consent: bool,
}

/// The authorize URL for `p`. It is sent to the browser only through the loopback
/// server's redirect, never shown or logged.
pub fn authorize_url(ep: &AuthEndpoints, p: &AuthorizeParams<'_>) -> String {
    let _ = (ep, p);
    unimplemented!("not implemented")
}

/// The token endpoint's answer. `Debug` shows no token.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
    #[serde(default)]
    pub token_type: String,
    /// Seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<i64>,
    /// The granted scopes, space-separated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Not before this, unless the token has expired (read leniently).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earliest_refresh_at: Option<Value>,
}

impl std::fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let hide = |t: &Option<String>| t.as_ref().map(|_| "***");
        f.debug_struct("TokenResponse")
            .field("access_token", &"***")
            .field("refresh_token", &hide(&self.refresh_token))
            .field("id_token", &hide(&self.id_token))
            .field("token_type", &self.token_type)
            .field("expires_in", &self.expires_in)
            .field("scope", &self.scope)
            .field("earliest_refresh_at", &self.earliest_refresh_at)
            .finish()
    }
}

/// Why a token request failed. Never holds a token or code.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// An OAuth `error` code, e.g. `invalid_grant` or `refresh_token_expired`.
    #[error("the sign-in server refused the request ({code})")]
    Grant { code: String },
    /// OpenAI no longer knows this client id.
    #[error("the sign-in server no longer recognises LOW's registration")]
    InvalidClient,
    #[error("the sign-in server answered HTTP {status}{}", request_id.as_ref().map(|r| format!(" (request {r})")).unwrap_or_default())]
    Status {
        status: u16,
        request_id: Option<String>,
    },
    #[error("cannot reach the sign-in server: {0}")]
    Unreachable(String),
    #[error("unexpected answer from the sign-in server: {0}")]
    BadReply(String),
}

impl TokenError {
    /// A refresh that failed for good: the session expired or was revoked, so the access
    /// and refresh tokens are cleared and the user signs in again.
    pub fn refresh_is_terminal(&self) -> bool {
        matches!(
            self,
            TokenError::Grant { code } if matches!(
                code.as_str(),
                "invalid_grant"
                    | "invalid_refresh_token"
                    | "token_expired"
                    | "refresh_token_expired"
                    | "refresh_token_invalidated"
                    | "refresh_token_reused"
            )
        )
    }
}

/// Exchange an authorization code (with its PKCE verifier and the same redirect URI).
pub async fn exchange_code(
    ep: &AuthEndpoints,
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<TokenResponse, TokenError> {
    let _ = (ep, client_id, code, verifier, redirect_uri);
    Err(TokenError::BadReply("not implemented".into()))
}

/// Renew the tokens. The refresh token rotates: the answer's replaces it.
pub async fn refresh(
    ep: &AuthEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, TokenError> {
    let _ = (ep, client_id, refresh_token);
    Err(TokenError::BadReply("not implemented".into()))
}

/// Revoke a refresh token at the endpoint discovery names. `Ok` once OpenAI confirmed.
pub async fn revoke(
    ep: &AuthEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<(), TokenError> {
    let _ = (ep, client_id, refresh_token);
    Err(TokenError::BadReply("not implemented".into()))
}
