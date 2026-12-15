//! Sign in with ChatGPT: signing in and out of a slot, renewing its tokens for requests,
//! and listing the models its plan offers.
//!
//! LOW never switches account or billing path by itself: a slot is used only when the
//! user picks a model under it.

use super::host_id::{self, auth_dir, private_dir};
use super::jwt::{IdTokenError, validate_id_token};
use super::loopback::Loopback;
use super::oauth::{
    AuthEndpoints, AuthorizeParams, PLAN_SCOPE, REGISTRATION_CLIENT_ID, TokenError, authorize_url,
    exchange_code, refresh, revoke,
};
use super::pkce::{challenge, random_b64url};
use super::record::{AccountRecord, AccountStore, now};
use crate::config::Paths;
use crate::secrets::Keys;
use async_trait::async_trait;
use low_providers::auth::{AuthError, TokenSource};
use low_providers::http::Secret;
use serde_json::Value;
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

/// Renew this long before the access token expires.
pub const REFRESH_MARGIN: i64 = 300;
/// How long to wait for another LOW renewing the same sign-in.
const LOCK_WAIT: Duration = Duration::from_secs(30);
/// Pauses between attempts to revoke when OpenAI cannot be reached.
const REVOKE_RETRIES: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_millis(1000),
    Duration::from_millis(2000),
];

/// `LOW_AUTH_PORT`, the port the sign-in listens on (else the OS chooses one).
pub fn auth_port_from_env() -> Option<u16> {
    std::env::var("LOW_AUTH_PORT")
        .ok()
        .and_then(|p| p.trim().parse().ok())
        .filter(|p| *p != 0)
}

/// Held while a slot's tokens are renewed or replaced: an OS lock on
/// `<state>/auth/<slot>.lock`, released when dropped.
struct SlotLock {
    _file: std::fs::File,
}

fn lock_path(paths: &Paths, slot: &str) -> std::path::PathBuf {
    let safe: String = slot
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    auth_dir(paths).join(format!("{safe}.lock"))
}

async fn lock_slot(paths: &Paths, slot: &str) -> std::io::Result<SlotLock> {
    private_dir(&auth_dir(paths))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock_path(paths, slot))?;
    let deadline = std::time::Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(SlotLock { _file: file }),
            Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(std::fs::TryLockError::WouldBlock) => {
                return Err(std::io::Error::other(
                    "another LOW is still renewing this ChatGPT sign-in",
                ));
            }
            Err(std::fs::TryLockError::Error(e)) => return Err(e),
        }
    }
}

/// `earliest_refresh_at`, read leniently: Unix seconds or milliseconds, seconds from now,
/// or an RFC 3339 time.
fn earliest_refresh(v: Option<&Value>, now: i64) -> Option<i64> {
    let n = match v? {
        Value::Number(n) => n.as_f64()?,
        Value::String(s) => match s.trim().parse::<f64>() {
            Ok(n) => n,
            Err(_) => {
                return s
                    .trim()
                    .parse::<jiff::Timestamp>()
                    .ok()
                    .map(|t| t.as_second());
            }
        },
        _ => return None,
    };
    let n = n as i64;
    Some(if n > 100_000_000_000 {
        n / 1000
    } else if n > 1_000_000_000 {
        n
    } else {
        now + n.max(0)
    })
}

fn scopes_of(scope: Option<&str>) -> Vec<String> {
    scope
        .unwrap_or("")
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

/// An OAuth `error` code from the browser, kept to safe characters for messages.
fn plain_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(64)
        .collect()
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
    let slot = opts.slot.as_str();
    let store = AccountStore::new(keys.clone(), paths);
    let existing = store.load(slot).map(|(r, _)| r);
    let host_id = host_id::ensure(paths, keys).map_err(LoginError::Store)?;
    let saved_client = existing
        .as_ref()
        .map(|r| r.client_id.clone())
        .filter(|c| !c.is_empty() && c != REGISTRATION_CLIENT_ID);
    let registering = opts.fresh || saved_client.is_none();
    let asked_client = match (&saved_client, registering) {
        (Some(c), false) => c.clone(),
        _ => REGISTRATION_CLIENT_ID.to_string(),
    };
    let listener = Loopback::bind(opts.port)
        .await
        .map_err(|e| LoginError::Port(e.to_string()))?;
    let redirect_uri = listener.redirect_uri();
    let state = random_b64url(32);
    let nonce = random_b64url(32);
    let verifier = random_b64url(64);
    let code_challenge = challenge(&verifier);
    let known = existing.as_ref().filter(|_| !registering);
    let url = authorize_url(
        ep,
        &AuthorizeParams {
            client_id: &asked_client,
            first_registration: registering,
            host_id: &host_id,
            redirect_uri: &redirect_uri,
            state: &state,
            nonce: &nonce,
            code_challenge: &code_challenge,
            id_token_hint: known.and_then(|r| r.id_token.as_deref()),
            login_hint: known.and_then(|r| r.email.as_deref()),
            consent: opts.consent,
        },
    );
    tracing::debug!(
        slot,
        registering,
        port = listener.port(),
        "waiting for the browser to finish signing in to ChatGPT"
    );
    on(LoginProgress::OpenUrl(listener.start_url()));
    let cb = listener.wait(url, &state, &cancel, opts.timeout).await?;

    if let Some(e) = &cb.error {
        tracing::debug!(slot, error = %plain_code(e), "the sign-in came back with an error");
        return Err(match e.as_str() {
            "access_denied" => LoginError::Denied,
            other => LoginError::Authorize(plain_code(other)),
        });
    }
    let client_id = if registering {
        match cb.client_id {
            Some(c) if c != REGISTRATION_CLIENT_ID => c,
            _ => return Err(LoginError::RegistrationIncomplete),
        }
    } else {
        match cb.client_id {
            Some(c) if c != asked_client => return Err(LoginError::ClientMismatch),
            _ => asked_client,
        }
    };
    // An empty slot keeps the issued client id at once, so a failed exchange signs in
    // with it next time instead of registering again.
    if registering
        && existing
            .as_ref()
            .is_none_or(|r| r.subject.is_none() && !r.has_tokens())
    {
        let pending = AccountRecord {
            v: AccountRecord::VERSION,
            issuer: ep.issuer.clone(),
            client_id: client_id.clone(),
            host_id: host_id.clone(),
            token_type: "Bearer".into(),
            ..AccountRecord::default()
        };
        store.save(slot, &pending).map_err(LoginError::Store)?;
    }
    let Some(code) = cb.code.as_deref() else {
        return Err(LoginError::Authorize("no code".into()));
    };

    on(LoginProgress::Exchanging);
    let tokens = exchange_code(ep, &client_id, code, &verifier, &redirect_uri)
        .await
        .map_err(LoginError::Exchange)?;

    on(LoginProgress::Checking);
    let Some(id_token) = tokens.id_token.clone() else {
        return Err(LoginError::IdToken(IdTokenError::Malformed(
            "the token answer holds no ID token".into(),
        )));
    };
    let claims = validate_id_token(ep, &id_token, &client_id, &nonce, now())
        .await
        .map_err(LoginError::IdToken)?;
    if !registering
        && let Some(expected) = existing.as_ref().and_then(|r| r.subject.as_deref())
        && expected != claims.sub
    {
        if let Some(rt) = tokens.refresh_token.as_deref()
            && let Err(e) = revoke(ep, &client_id, rt).await
        {
            tracing::debug!("could not revoke the other account's new sign-in: {e}");
        }
        let old = existing.as_ref().unwrap();
        return Err(LoginError::IdentityMismatch {
            expected: old.email.clone().unwrap_or_else(|| expected.to_string()),
            got: claims.email.clone().unwrap_or_else(|| claims.sub.clone()),
        });
    }

    let scopes = scopes_of(tokens.scope.as_deref().or(cb.scope.as_deref()));
    let plan = scopes.iter().any(|s| s == PLAN_SCOPE);
    let welcomed = existing.as_ref().is_some_and(|r| r.welcomed);
    let t = now();
    let record = AccountRecord {
        v: AccountRecord::VERSION,
        issuer: ep.issuer.clone(),
        client_id,
        subject: Some(claims.sub),
        email: claims.email,
        host_id,
        scopes,
        access_token: Some(tokens.access_token.clone()),
        refresh_token: tokens.refresh_token.clone(),
        id_token: Some(id_token),
        token_type: if tokens.token_type.is_empty() {
            "Bearer".into()
        } else {
            tokens.token_type.clone()
        },
        expires_at: t + tokens.expires_in.unwrap_or(3600),
        earliest_refresh_at: earliest_refresh(tokens.earliest_refresh_at.as_ref(), t),
        saved_at: t,
        welcomed: welcomed || plan,
    };
    {
        let _lock = lock_slot(paths, slot).await.map_err(LoginError::Store)?;
        store.save(slot, &record).map_err(LoginError::Store)?;
    }
    tracing::debug!(slot, plan, "signed in to ChatGPT");
    Ok(low_types::SignInResult {
        provider: slot.to_string(),
        account: record.info(slot),
        first_time: plan && !welcomed,
    })
}

/// Revoke `slot`'s refresh token, then clear its tokens (always). The client id, subject,
/// email and host id stay for the next sign-in.
pub async fn sign_out(
    keys: &Keys,
    paths: &Paths,
    ep: &AuthEndpoints,
    slot: &str,
) -> std::io::Result<low_types::SignOutResult> {
    let store = AccountStore::new(keys.clone(), paths);
    let _lock = lock_slot(paths, slot).await?;
    let Some((mut record, _)) = store.load(slot) else {
        return Ok(low_types::SignOutResult {
            provider: slot.to_string(),
            revoked: false,
            account: low_types::AccountInfo::default(),
        });
    };
    let mut revoked = false;
    if let Some(rt) = record.refresh_token.clone() {
        let mut pauses = REVOKE_RETRIES.iter();
        loop {
            match revoke(ep, &record.client_id, &rt).await {
                Ok(()) => {
                    revoked = true;
                    break;
                }
                Err(e @ (TokenError::Unreachable(_) | TokenError::Status { .. })) if !matches!(e, TokenError::Status { status, .. } if status < 500) => {
                    match pauses.next() {
                        Some(p) => tokio::time::sleep(*p).await,
                        None => {
                            tracing::debug!("OpenAI did not confirm the sign-out: {e}");
                            break;
                        }
                    }
                }
                Err(e) => {
                    tracing::debug!("OpenAI did not confirm the sign-out: {e}");
                    break;
                }
            }
        }
    }
    record.clear_tokens();
    store.save(slot, &record)?;
    Ok(low_types::SignOutResult {
        provider: slot.to_string(),
        revoked,
        account: record.info(slot),
    })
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

impl ChatGptAuth {
    fn not_signed_in(&self) -> AuthError {
        AuthError::SignInRequired(format!(
            "Not signed in to ChatGPT. Run `low auth login {}`.",
            self.slot
        ))
    }

    fn expired(&self) -> AuthError {
        AuthError::SignInRequired(format!(
            "Your ChatGPT sign-in has expired or was disconnected. Sign in again: \
             `low auth login {}`.",
            self.slot
        ))
    }

    fn plan_off(&self, r: &AccountRecord) -> AuthError {
        let who = r
            .email
            .clone()
            .map(|e| format!("Signed in as {e}, but "))
            .unwrap_or_else(|| "Signed in, but ".into());
        AuthError::Other(format!(
            "{who}ChatGPT plan use isn't enabled for LOW. Enable it (`low auth login {} \
             --consent`), or use an API key.",
            self.slot
        ))
    }

    /// The slot's record, if it can make requests on the plan.
    fn usable_record(&self) -> Result<AccountRecord, AuthError> {
        let Some((r, _)) = self.store.load(&self.slot) else {
            return Err(self.not_signed_in());
        };
        if !r.has_tokens() {
            return Err(if r.id_token.is_some() {
                self.expired()
            } else {
                self.not_signed_in()
            });
        }
        if !r.plan_scope() {
            return Err(self.plan_off(&r));
        }
        Ok(r)
    }

    /// The saved access token, if it need not be renewed yet.
    fn fresh(r: &AccountRecord, now: i64) -> Option<Secret> {
        let at = r.access_token.as_deref()?;
        let not_yet = r.earliest_refresh_at.is_some_and(|e| now < e);
        (now < r.expires_at - REFRESH_MARGIN || (now < r.expires_at && not_yet))
            .then(|| Secret::new(at))
    }

    /// Renew the tokens, one renewal at a time across tasks and processes. With
    /// `rejected`, the server refused that token, so it is renewed whatever its expiry.
    async fn renew(&self, rejected: Option<&Secret>) -> Result<Secret, AuthError> {
        let _task = self.renewing.lock().await;
        let _process = lock_slot(self.store.paths(), &self.slot)
            .await
            .map_err(|e| AuthError::Temporary(e.to_string()))?;
        // Read again: another task or process may have renewed while this one waited.
        let mut r = self.usable_record()?;
        let t = now();
        match rejected {
            None => {
                if let Some(token) = Self::fresh(&r, t) {
                    return Ok(token);
                }
            }
            Some(bad) => {
                if let Some(at) = r.access_token.as_deref()
                    && at != bad.expose()
                    && t < r.expires_at
                {
                    return Ok(Secret::new(at));
                }
            }
        }
        let Some(refresh_token) = r.refresh_token.clone() else {
            return Err(self.expired());
        };
        match refresh(&self.ep, &r.client_id, &refresh_token).await {
            Ok(tokens) => {
                let t = now();
                r.access_token = Some(tokens.access_token.clone());
                if let Some(rt) = tokens.refresh_token {
                    r.refresh_token = Some(rt);
                }
                if let Some(id) = tokens.id_token {
                    r.id_token = Some(id);
                }
                if tokens.scope.is_some() {
                    r.scopes = scopes_of(tokens.scope.as_deref());
                }
                if !tokens.token_type.is_empty() {
                    r.token_type = tokens.token_type;
                }
                r.expires_at = t + tokens.expires_in.unwrap_or(3600);
                r.earliest_refresh_at = earliest_refresh(tokens.earliest_refresh_at.as_ref(), t);
                // Saved before use: the old refresh token no longer works.
                self.store.save(&self.slot, &r).map_err(|e| {
                    AuthError::Other(format!(
                        "LOW renewed the ChatGPT sign-in but could not save it: {e}"
                    ))
                })?;
                tracing::debug!(slot = %self.slot, "renewed the ChatGPT sign-in");
                if !r.plan_scope() {
                    return Err(self.plan_off(&r));
                }
                Ok(Secret::new(tokens.access_token))
            }
            Err(e) if e.refresh_is_terminal() => {
                tracing::debug!(slot = %self.slot, "the ChatGPT sign-in ended: {e}");
                // The identity and the ID token stay, for signing in again.
                r.access_token = None;
                r.refresh_token = None;
                r.expires_at = 0;
                r.earliest_refresh_at = None;
                if let Err(e) = self.store.save(&self.slot, &r) {
                    tracing::warn!("could not save the ended ChatGPT sign-in: {e}");
                }
                Err(self.expired())
            }
            Err(TokenError::InvalidClient) => Err(AuthError::Other(format!(
                "OpenAI no longer recognises LOW's registration for this account. Choose \
                 Register again (`low auth login {} --new`).",
                self.slot
            ))),
            Err(e @ (TokenError::Unreachable(_) | TokenError::Status { .. })) if !matches!(e, TokenError::Status { status, .. } if status < 500) =>
            {
                tracing::debug!(slot = %self.slot, "could not renew the ChatGPT sign-in: {e}");
                if rejected.is_none()
                    && let Some(at) = r.access_token.as_deref()
                    && now() < r.expires_at
                {
                    return Ok(Secret::new(at));
                }
                Err(AuthError::Temporary(
                    "Could not reach OpenAI to renew the sign-in; retrying.".into(),
                ))
            }
            Err(e) => Err(AuthError::Other(format!(
                "Could not renew the ChatGPT sign-in: {e}."
            ))),
        }
    }
}

#[async_trait]
impl TokenSource for ChatGptAuth {
    async fn token(&self) -> Result<Secret, AuthError> {
        let r = self.usable_record()?;
        if let Some(token) = Self::fresh(&r, now()) {
            return Ok(token);
        }
        self.renew(None).await
    }

    async fn rejected(&self, rejected: &Secret) -> Result<Secret, AuthError> {
        self.renew(Some(rejected)).await
    }
}

/// `GET {api}/models` with the slot's token (renewed once on a 401).
pub(crate) async fn catalog(auth: &ChatGptAuth, ep: &AuthEndpoints) -> Result<Value, String> {
    let http = low_providers::http::client(Duration::from_secs(10));
    let mut token = auth.token().await.map_err(|e| e.to_string())?;
    let mut renewed = false;
    loop {
        let resp = http
            .get(format!("{}/models", ep.api.trim_end_matches('/')))
            .bearer_auth(token.expose())
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| format!("cannot reach OpenAI: {}", e.without_url()))?;
        let status = resp.status().as_u16();
        if status == 401 && !renewed {
            renewed = true;
            token = auth.rejected(&token).await.map_err(|e| e.to_string())?;
            continue;
        }
        let rid = super::oauth::request_id(resp.headers());
        let text = resp.text().await.unwrap_or_default();
        if !(200..300).contains(&status) {
            let code = super::oauth::error_code(&text)
                .map(|c| format!(" {c}"))
                .unwrap_or_default();
            let rid = rid.map(|r| format!(", request {r}")).unwrap_or_default();
            tracing::debug!(status, "OpenAI refused the model list{code}{rid}");
            return Err(format!(
                "OpenAI refused the model list (HTTP {status}{code}{rid})"
            ));
        }
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| "OpenAI's model list does not parse".to_string())?;
        save_catalog(auth.store.paths(), &auth.slot, &v);
        return Ok(v);
    }
}

/// `<cache>/chatgpt-models.json`: the model list each slot's plan gave last, by slot.
fn catalog_file(paths: &Paths) -> std::path::PathBuf {
    paths.cache.join("chatgpt-models.json")
}

fn read_catalogs(paths: &Paths) -> serde_json::Map<String, Value> {
    std::fs::read_to_string(catalog_file(paths))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Keep what a `/models` answer says of each model that LOW reads (its slug, name,
/// visibility, window and efforts), for [`cached_catalog`].
fn save_catalog(paths: &Paths, slot: &str, v: &Value) {
    let models: Vec<Value> = v["models"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let keys = [
                "slug",
                "display_name",
                "visibility",
                "context_window",
                "supported_reasoning_levels",
            ];
            Value::Object(
                keys.iter()
                    .filter(|k| !m[**k].is_null())
                    .map(|k| (k.to_string(), m[*k].clone()))
                    .collect(),
            )
        })
        .collect();
    let mut all = read_catalogs(paths);
    all.insert(slot.to_string(), serde_json::json!({ "models": models }));
    let f = catalog_file(paths);
    if let Some(dir) = f.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let tmp = f.with_extension(format!("json.{}", std::process::id()));
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &f);
        }
    }
}

/// The model list `slot`'s plan gave when it was last read ([`catalog`] keeps it), in the
/// shape of a `/models` answer. Reads no network, so opening a session can learn its
/// model's window at once.
pub(crate) fn cached_catalog(paths: &Paths, slot: &str) -> Option<Value> {
    read_catalogs(paths).remove(slot)
}

/// The efforts ChatGPT plan model `model` takes under slot `slot`, as the plan's model
/// list as last read names them; `None` when the list is not kept or does not say. Read
/// again only when the list's file changed, so a request may ask each time.
pub(crate) fn efforts(
    paths: &Paths,
    slot: &str,
    model: &str,
) -> Option<low_providers::responses::Efforts> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    type Kept = (
        Option<std::time::SystemTime>,
        serde_json::Map<String, Value>,
    );
    static KEPT: OnceLock<Mutex<HashMap<std::path::PathBuf, Kept>>> = OnceLock::new();
    let file = catalog_file(paths);
    let changed = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    let mut kept = KEPT
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (at, all) = kept
        .entry(file)
        .or_insert_with(|| (None, serde_json::Map::new()));
    if changed.is_none() || *at != changed {
        *at = changed;
        *all = read_catalogs(paths);
    }
    efforts_in(all.get(slot)?, model)
}

/// The efforts a `/models` answer gives `model`.
pub(crate) fn efforts_in(v: &Value, model: &str) -> Option<low_providers::responses::Efforts> {
    v["models"]
        .as_array()?
        .iter()
        .find(|m| m["slug"].as_str() == Some(model))
        .and_then(low_providers::responses::Efforts::listed)
}

/// The context window a `/models` answer gives `model`.
pub(crate) fn window_in(v: &Value, model: &str) -> Option<u32> {
    v["models"]
        .as_array()?
        .iter()
        .find(|m| m["slug"].as_str() == Some(model))
        .and_then(|m| m["context_window"].as_u64())
        .and_then(|w| u32::try_from(w).ok())
        .filter(|w| *w > 0)
}

/// The models of a `/models` answer meant for a picker (`visibility: "list"`), in the
/// server's order.
pub(crate) fn listed(v: &Value) -> Vec<low_types::ListedModel> {
    v["models"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|m| m["visibility"].as_str() == Some("list"))
        .filter_map(|m| {
            let slug = m["slug"].as_str().filter(|s| !s.is_empty())?;
            Some(low_types::ListedModel {
                id: slug.to_string(),
                name: m["display_name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .map(str::to_string),
                detail: None,
            })
        })
        .collect()
}

/// The models the slot's plan offers (`GET {api}/models`), in the server's order:
/// `display_name` shown, `slug` sent.
pub async fn models(
    auth: &ChatGptAuth,
    ep: &AuthEndpoints,
) -> Result<Vec<low_types::ListedModel>, String> {
    Ok(listed(&catalog(auth, ep).await?))
}

#[cfg(test)]
#[path = "chatgpt_tests.rs"]
mod tests;
