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

#[cfg(test)]
mod tests {
    use super::*;

    fn query(url: &str) -> Vec<(String, String)> {
        let (_, q) = url.split_once('?').unwrap();
        form_urlencoded::parse(q.as_bytes()).into_owned().collect()
    }

    fn get<'a>(q: &'a [(String, String)], k: &str) -> Option<&'a str> {
        q.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    fn params<'a>(client_id: &'a str, first: bool) -> AuthorizeParams<'a> {
        AuthorizeParams {
            client_id,
            first_registration: first,
            host_id: "urn:ietf:params:oauth:jwk-thumbprint:sha-256:abc",
            redirect_uri: "http://127.0.0.1:49152/auth/callback",
            state: "st",
            nonce: "no",
            code_challenge: "ch",
            id_token_hint: Some("eyJ.hint.sig"),
            login_hint: Some("ada@example.com"),
            consent: false,
        }
    }

    #[test]
    fn the_production_endpoints_are_openais() {
        let ep = AuthEndpoints::default();
        assert_eq!(ep.issuer, "https://auth.openai.com");
        assert_eq!(
            ep.authorize,
            "https://auth.openai.com/api/accounts/authorize"
        );
        assert_eq!(ep.token, "https://auth.openai.com/api/accounts/oauth/token");
        assert_eq!(ep.jwks, "https://auth.openai.com/.well-known/jwks.json");
        assert_eq!(
            ep.discovery,
            "https://auth.openai.com/.well-known/openid-configuration"
        );
        assert_eq!(ep.api, "https://api.openai.com/v1");
        assert_eq!(RESOURCE, "https://api.openai.com/v1");
        assert_eq!(REGISTRATION_CLIENT_ID, "dynamic_agent_client");
        assert_eq!(AGENT_NAME_HINT, "LOW");
        assert_eq!(CALLBACK_PATH, "/auth/callback");
        assert_eq!(
            AuthEndpoints::all_at("http://127.0.0.1:9/").token,
            "http://127.0.0.1:9/api/accounts/oauth/token"
        );
    }

    #[test]
    fn a_first_registration_names_lows_agent_and_sends_no_hints() {
        let url = authorize_url(
            &AuthEndpoints::default(),
            &params(REGISTRATION_CLIENT_ID, true),
        );
        assert!(url.starts_with("https://auth.openai.com/api/accounts/authorize?"));
        let q = query(&url);
        assert_eq!(get(&q, "client_id"), Some("dynamic_agent_client"));
        assert_eq!(get(&q, "agent_name_hint"), Some("LOW"));
        assert_eq!(
            get(&q, "ext_agent_host_id"),
            Some("urn:ietf:params:oauth:jwk-thumbprint:sha-256:abc")
        );
        assert_eq!(get(&q, "response_type"), Some("code"));
        assert_eq!(
            get(&q, "redirect_uri"),
            Some("http://127.0.0.1:49152/auth/callback")
        );
        let scopes: Vec<&str> = get(&q, "scope").unwrap().split(' ').collect();
        assert_eq!(
            scopes,
            [
                "openid",
                "profile",
                "email",
                "offline_access",
                "resource.invoke",
                "chatgpt.tokens.use.direct"
            ]
        );
        assert_eq!(get(&q, "resource"), Some("https://api.openai.com/v1"));
        assert_eq!(get(&q, "state"), Some("st"));
        assert_eq!(get(&q, "nonce"), Some("no"));
        assert_eq!(get(&q, "code_challenge"), Some("ch"));
        assert_eq!(get(&q, "code_challenge_method"), Some("S256"));
        for absent in ["id_token_hint", "login_hint", "prompt"] {
            assert_eq!(get(&q, absent), None, "{absent}");
        }
    }

    #[test]
    fn a_returning_sign_in_sends_the_saved_client_and_hints_and_no_agent_name() {
        let url = authorize_url(&AuthEndpoints::default(), &params("oaiapp_1", false));
        let q = query(&url);
        assert_eq!(get(&q, "client_id"), Some("oaiapp_1"));
        assert_eq!(get(&q, "agent_name_hint"), None);
        assert_eq!(get(&q, "id_token_hint"), Some("eyJ.hint.sig"));
        assert_eq!(get(&q, "login_hint"), Some("ada@example.com"));
        assert!(url.contains("login_hint=ada%40example.com"));
        assert!(get(&q, "ext_agent_host_id").is_some());
        assert_eq!(get(&q, "prompt"), None, "consent is not forced");
        let mut p = params("oaiapp_1", false);
        p.consent = true;
        p.id_token_hint = None;
        let q = query(&authorize_url(&AuthEndpoints::default(), &p));
        assert_eq!(get(&q, "prompt"), Some("consent"));
        assert_eq!(get(&q, "id_token_hint"), None);
        assert!(
            get(&q, "scope").unwrap().contains(PLAN_SCOPE),
            "the whole scope set"
        );
    }

    #[test]
    fn the_token_bodies_are_exact() {
        assert_eq!(
            exchange_body("oaiapp_1", "c/1", "ver", "http://127.0.0.1:5/auth/callback"),
            "grant_type=authorization_code&client_id=oaiapp_1&code=c%2F1&code_verifier=ver\
             &redirect_uri=http%3A%2F%2F127.0.0.1%3A5%2Fauth%2Fcallback\
             &resource=https%3A%2F%2Fapi.openai.com%2Fv1"
        );
        let refresh = refresh_body("oaiapp_1", "rt-1");
        assert_eq!(
            refresh,
            "grant_type=refresh_token&client_id=oaiapp_1&refresh_token=rt-1\
             &resource=https%3A%2F%2Fapi.openai.com%2Fv1"
        );
        assert!(!refresh.contains("scope"), "the grant stays as it is");
    }

    #[test]
    fn both_error_shapes_give_their_code() {
        assert_eq!(
            error_code(r#"{"error":"invalid_grant","error_description":"x"}"#).as_deref(),
            Some("invalid_grant")
        );
        assert_eq!(
            error_code(r#"{"error":{"code":"refresh_token_expired","message":"x"}}"#).as_deref(),
            Some("refresh_token_expired")
        );
        assert_eq!(
            error_code(r#"{"code":"token_expired"}"#).as_deref(),
            Some("token_expired")
        );
        assert_eq!(error_code("<html>"), None);
        assert_eq!(
            failure(401, r#"{"error":"invalid_client"}"#, None),
            TokenError::InvalidClient
        );
        assert_eq!(
            failure(400, r#"{"error":{"code":"refresh_token_reused"}}"#, None),
            TokenError::Grant {
                code: "refresh_token_reused".into()
            }
        );
        assert_eq!(
            failure(
                503,
                r#"{"error":"temporarily_unavailable"}"#,
                Some("req_1".into())
            ),
            TokenError::Status {
                status: 503,
                request_id: Some("req_1".into())
            }
        );
        let terminal = [
            "invalid_grant",
            "invalid_refresh_token",
            "token_expired",
            "refresh_token_expired",
            "refresh_token_invalidated",
            "refresh_token_reused",
        ];
        for code in terminal {
            assert!(TokenError::Grant { code: code.into() }.refresh_is_terminal());
        }
        assert!(!TokenError::InvalidClient.refresh_is_terminal());
        assert!(!TokenError::Unreachable("x".into()).refresh_is_terminal());
    }

    #[test]
    fn a_token_answer_prints_no_token() {
        let t = TokenResponse {
            access_token: "at-secret-1".into(),
            refresh_token: Some("rt-secret-2".into()),
            id_token: Some("id-secret-3".into()),
            token_type: "Bearer".into(),
            expires_in: Some(3600),
            scope: Some(SCOPES.into()),
            earliest_refresh_at: None,
        };
        let shown = format!("{t:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("3600"));
    }
}
