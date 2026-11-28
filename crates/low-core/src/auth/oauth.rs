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
    let mut q = form_urlencoded::Serializer::new(String::new());
    q.append_pair("response_type", "code")
        .append_pair("client_id", p.client_id)
        .append_pair("redirect_uri", p.redirect_uri)
        .append_pair("scope", SCOPES)
        .append_pair("resource", RESOURCE)
        .append_pair("state", p.state)
        .append_pair("nonce", p.nonce)
        .append_pair("code_challenge", p.code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("ext_agent_host_id", p.host_id);
    if p.first_registration {
        // Only on a first registration; the hints identify an account already registered.
        q.append_pair("agent_name_hint", AGENT_NAME_HINT);
    } else {
        if let Some(hint) = p.id_token_hint {
            q.append_pair("id_token_hint", hint);
        }
        if let Some(hint) = p.login_hint {
            q.append_pair("login_hint", hint);
        }
    }
    if p.consent {
        q.append_pair("prompt", "consent");
    }
    format!("{}?{}", ep.authorize, q.finish())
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

/// How long one request to the sign-in server may take.
const REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

fn http() -> reqwest::Client {
    low_providers::http::client(std::time::Duration::from_secs(10))
}

fn form(pairs: &[(&str, &str)]) -> String {
    form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// The form body of an authorization-code exchange.
pub(crate) fn exchange_body(
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> String {
    form(&[
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("code_verifier", verifier),
        ("redirect_uri", redirect_uri),
        ("resource", RESOURCE),
    ])
}

/// The form body of a refresh. No `scope`, so the grant stays as it is.
pub(crate) fn refresh_body(client_id: &str, refresh_token: &str) -> String {
    form(&[
        ("grant_type", "refresh_token"),
        ("client_id", client_id),
        ("refresh_token", refresh_token),
        ("resource", RESOURCE),
    ])
}

/// The request id OpenAI gave an answer, for messages and logs.
pub(crate) fn request_id(headers: &reqwest::header::HeaderMap) -> Option<String> {
    ["x-request-id", "openai-request-id"]
        .iter()
        .find_map(|h| headers.get(*h)?.to_str().ok())
        .map(str::to_string)
}

/// The OAuth error code in an error body: `{"error": "code"}`, `{"error": {"code": …}}`
/// or `{"code": …}`.
pub(crate) fn error_code(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let code = match &v["error"] {
        Value::String(s) => Some(s.as_str()),
        Value::Object(o) => o
            .get("code")
            .and_then(Value::as_str)
            .or_else(|| o.get("type").and_then(Value::as_str)),
        _ => None,
    }
    .or_else(|| v["code"].as_str())?;
    (!code.is_empty()).then(|| code.to_string())
}

/// Why a token request failed, from its answer. The body is read for its code only.
fn failure(status: u16, body: &str, request_id: Option<String>) -> TokenError {
    let code = error_code(body);
    tracing::debug!(
        status,
        code = code.as_deref().unwrap_or("-"),
        request_id = request_id.as_deref().unwrap_or("-"),
        "the sign-in server refused a token request"
    );
    match code {
        Some(c) if c == "invalid_client" => TokenError::InvalidClient,
        Some(code) if status < 500 => TokenError::Grant { code },
        _ => TokenError::Status { status, request_id },
    }
}

fn unreachable(e: reqwest::Error) -> TokenError {
    TokenError::Unreachable(e.without_url().to_string())
}

/// POST `body` to the token endpoint and read the tokens.
async fn token_request(ep: &AuthEndpoints, body: String) -> Result<TokenResponse, TokenError> {
    let resp = http()
        .post(&ep.token)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .header(reqwest::header::ACCEPT, "application/json")
        .timeout(REQUEST_TIMEOUT)
        .body(body)
        .send()
        .await
        .map_err(unreachable)?;
    let status = resp.status().as_u16();
    let rid = request_id(resp.headers());
    let text = resp.text().await.map_err(unreachable)?;
    if !(200..300).contains(&status) {
        return Err(failure(status, &text, rid));
    }
    let tokens: TokenResponse = serde_json::from_str(&text).map_err(|e| {
        TokenError::BadReply(format!(
            "the token answer does not parse ({})",
            parse_problem(&e)
        ))
    })?;
    if tokens.access_token.is_empty() {
        return Err(TokenError::BadReply(
            "the token answer holds no access token".into(),
        ));
    }
    Ok(tokens)
}

/// What kind of parse error, without the input (which would hold tokens).
fn parse_problem(e: &serde_json::Error) -> &'static str {
    match e.classify() {
        serde_json::error::Category::Io => "i/o",
        serde_json::error::Category::Syntax => "not JSON",
        serde_json::error::Category::Data => "unexpected fields",
        serde_json::error::Category::Eof => "cut off",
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
    token_request(ep, exchange_body(client_id, code, verifier, redirect_uri)).await
}

/// Renew the tokens. The refresh token rotates: the answer's replaces it.
pub async fn refresh(
    ep: &AuthEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<TokenResponse, TokenError> {
    token_request(ep, refresh_body(client_id, refresh_token)).await
}

/// Revoke a refresh token at the endpoint discovery names. `Ok` once OpenAI confirmed.
pub async fn revoke(
    ep: &AuthEndpoints,
    client_id: &str,
    refresh_token: &str,
) -> Result<(), TokenError> {
    let resp = http()
        .get(&ep.discovery)
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(unreachable)?;
    let status = resp.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(TokenError::Status {
            status,
            request_id: request_id(resp.headers()),
        });
    }
    let doc: Value = resp.json().await.map_err(unreachable)?;
    let Some(endpoint) = doc["revocation_endpoint"]
        .as_str()
        .filter(|u| !u.is_empty())
    else {
        return Err(TokenError::BadReply(
            "OpenID discovery names no revocation endpoint".into(),
        ));
    };
    let body = form(&[
        ("token", refresh_token),
        ("token_type_hint", "refresh_token"),
        ("client_id", client_id),
    ]);
    let resp = http()
        .post(endpoint)
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .timeout(REQUEST_TIMEOUT)
        .body(body)
        .send()
        .await
        .map_err(unreachable)?;
    let status = resp.status().as_u16();
    let rid = request_id(resp.headers());
    if status == 200 {
        return Ok(());
    }
    let text = resp.text().await.unwrap_or_default();
    Err(failure(status, &text, rid))
}
