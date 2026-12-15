//! A fake of OpenAI's sign-in and API servers on `127.0.0.1`, for tests in this crate and,
//! through the `testkit` feature, in the others. It never reaches the network.
//!
//! [`FakeOpenAi`] serves OpenID discovery, the JWKS, the authorize page (scripted with
//! [`AuthorizeScript`]), the token endpoint (PKCE checked, refresh tokens rotating, errors
//! scripted with [`FakeOpenAi::fail_token`] and [`FakeOpenAi::fail_refresh`]), revocation,
//! `GET /v1/models` and `POST /v1/responses` (scripted with [`FakeOpenAi::push_response`]).
//! Every request is recorded ([`FakeOpenAi::requests`]); [`FakeOpenAi::set_delay`] makes a
//! path's answers slow.
//!
//! The "browser" is [`FakeOpenAi::browse`]: it opens the start page a sign-in reports and
//! follows the redirects through the fake authorize page back to LOW's loopback listener.
//!
//! ID tokens are signed with a P-256 key made at start (ES256) or with the embedded test
//! RSA key (RS256), which signs nothing but these fake tokens.
//!
//! ```ignore
//! let fake = FakeOpenAi::start().await;
//! let ep = fake.endpoints();          // or `Endpoints::all_at(&fake.url)` for a host
//! // Start a sign-in (a job, or `auth::chatgpt::login`); when it reports its page:
//! fake.browse(&open_url).await;       // the user approves in the browser
//! ```

use super::oauth::{AuthEndpoints, CALLBACK_PATH, REGISTRATION_CLIENT_ID, RESOURCE, SCOPES};
use super::pkce::{b64url, challenge};
use base64::Engine;
use ring::rand::SystemRandom;
use ring::signature::{self, EcdsaKeyPair, KeyPair, RsaKeyPair};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// The default account at the fake authorize page.
pub const FAKE_EMAIL: &str = "ada@example.com";
pub const FAKE_SUBJECT: &str = "user-ada";
/// What the fake's `/v1/models` lists by default (and one hidden model).
pub const FAKE_MODELS: &str = r#"{"models":[
 {"slug":"gpt-6.2-sol","display_name":"GPT-6.2 Sol","visibility":"list","context_window":400000,
  "supported_reasoning_levels":[{"effort":"none","description":"No reasoning"},
   {"effort":"low","description":"Fast"},{"effort":"medium","description":"Balanced"},
   {"effort":"high","description":"Deep"},{"effort":"xhigh","description":"Deepest"}]},
 {"slug":"gpt-6.1-sol","display_name":"GPT-6.1 Sol","visibility":"list","context_window":200000},
 {"slug":"gpt-internal","display_name":"Internal","visibility":"hide"}]}"#;

/// What the fake authorize page does with the next sign-ins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthorizeScript {
    /// The user approves: back to the callback with a code (and the issued client id on a
    /// first registration).
    Approve,
    /// The user declines: `error=access_denied`.
    Deny,
    /// Back with a `state` from no attempt (the listener should answer 400 and keep waiting).
    WrongState,
    /// Back with another client id than the one asked about.
    OtherClient,
    /// Back without a client id, even on a first registration.
    OmitClient,
}

/// Which key signs the next ID tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alg {
    Es256,
    Rs256,
}

/// A scripted answer.
#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Reply {
    pub fn new(status: u16, content_type: &str, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), content_type.into())],
            body: body.into(),
        }
    }

    pub fn json(status: u16, body: &Value) -> Self {
        Self::new(status, "application/json", body.to_string())
    }

    /// An OAuth error body, `{"error": code, "error_description": …}`.
    pub fn oauth_error(status: u16, code: &str) -> Self {
        Self::json(
            status,
            &json!({"error": code, "error_description": format!("fake {code}")}),
        )
    }

    /// The other error shape, `{"error": {"code": code, "message": …}}`.
    pub fn nested_error(status: u16, code: &str) -> Self {
        Self::json(
            status,
            &json!({"error": {"code": code, "message": format!("fake {code}")}}),
        )
    }

    /// A Responses error (`{"error": {code, param, message}}`).
    pub fn api_error(status: u16, code: &str, param: Option<&str>) -> Self {
        Self::json(
            status,
            &json!({"error": {"code": code, "param": param, "message": format!("fake {code}"), "type": "invalid_request_error"}}),
        )
    }

    /// A server-sent event stream: each value's `type` names its event.
    pub fn sse(events: &[Value]) -> Self {
        let mut body = String::new();
        for e in events {
            let kind = e["type"].as_str().unwrap_or("message");
            body.push_str(&format!("event: {kind}\ndata: {e}\n\n"));
        }
        Self::new(200, "text/event-stream", body)
    }

    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }

    fn redirect(location: &str) -> Self {
        Self::new(302, "text/plain", "").header("location", location)
    }
}

/// The stream the fake answers `POST /v1/responses` with when nothing is scripted: the
/// text "Hello, world!" and `response.completed`.
pub fn hello_stream(model: &str) -> Reply {
    Reply::sse(&[
        json!({"type":"response.created","sequence_number":0,
               "response":{"id":"resp_1","model":model,"status":"in_progress"}}),
        json!({"type":"response.output_item.added","sequence_number":1,"output_index":0,
               "item":{"type":"message","id":"msg_1","role":"assistant","status":"in_progress","content":[]}}),
        json!({"type":"response.output_text.delta","sequence_number":2,"item_id":"msg_1",
               "output_index":0,"content_index":0,"delta":"Hello, world!"}),
        json!({"type":"response.output_item.done","sequence_number":3,"output_index":0,
               "item":{"type":"message","id":"msg_1","role":"assistant","status":"completed",
                       "content":[{"type":"output_text","text":"Hello, world!","annotations":[]}]}}),
        json!({"type":"response.completed","sequence_number":4,
               "response":{"id":"resp_1","model":model,"status":"completed",
                           "usage":{"input_tokens":12,"input_tokens_details":{"cached_tokens":0},
                                    "output_tokens":4,"output_tokens_details":{"reasoning_tokens":0},
                                    "total_tokens":16}}}),
    ])
}

/// One request the fake received.
#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    /// Without the query.
    pub path: String,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Recorded {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// A query parameter.
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// The form-encoded body's fields, in order.
    pub fn form(&self) -> Vec<(String, String)> {
        form_urlencoded::parse(self.body.as_bytes())
            .into_owned()
            .collect()
    }

    /// One field of the form-encoded body.
    pub fn field(&self, name: &str) -> Option<String> {
        self.form()
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }

    /// The bearer token sent.
    pub fn bearer(&self) -> Option<&str> {
        self.header("authorization")?.strip_prefix("Bearer ")
    }
}

struct Code {
    client_id: String,
    redirect_uri: String,
    challenge: String,
    nonce: String,
    scope: String,
    sub: String,
    email: String,
}

struct Grant {
    client_id: String,
    scope: String,
}

struct State {
    next: u64,
    sub: String,
    email: String,
    script: AuthorizeScript,
    grant_plan: bool,
    clients: BTreeSet<String>,
    codes: BTreeMap<String, Code>,
    /// Live refresh tokens.
    refresh: BTreeMap<String, Grant>,
    /// Rotated away (sending one again is `refresh_token_reused`).
    used: BTreeSet<String>,
    revoked: BTreeSet<String>,
    /// Access token → Unix expiry.
    access: BTreeMap<String, i64>,
    access_lifetime: i64,
    earliest_refresh_in: Option<i64>,
    token_errors: VecDeque<Reply>,
    refresh_errors: VecDeque<Reply>,
    revoke_status: Option<u16>,
    alg: Alg,
    /// kid → key; the last one signs.
    ec: Vec<(String, EcdsaKeyPair)>,
    rsa: RsaKeyPair,
    models: String,
    responses: VecDeque<Reply>,
    seen: Vec<Recorded>,
    /// Path → how long its answers take.
    delays: BTreeMap<String, std::time::Duration>,
}

/// The fake OpenAI. Dropping it leaves the server running until the runtime ends.
#[derive(Clone)]
pub struct FakeOpenAi {
    /// `http://127.0.0.1:<port>`
    pub url: String,
    st: Arc<Mutex<State>>,
}

impl std::fmt::Debug for FakeOpenAi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeOpenAi")
            .field("url", &self.url)
            .finish()
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn new_ec_key() -> EcdsaKeyPair {
    let rng = SystemRandom::new();
    let alg = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(alg, &rng).expect("a P-256 key");
    EcdsaKeyPair::from_pkcs8(alg, pkcs8.as_ref(), &rng).expect("a P-256 key")
}

/// A 2048-bit RSA key for tests only (PKCS#8): it signs nothing but the fake's ID tokens.
const TEST_RSA_PKCS8: &str = concat!(
    "MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQDGyHBWD0zmWwmNvQcx0KWI2UiCg8WmcjER76Mxqb8L",
    "1qpIOjlcnBtst/WmeEoC+8oUix79VSJtjSQmGgasfk26GuYnd/Ng1I8QtEuUHCtsOQcofkny70uAeY2BXRjwyptL8yA+",
    "fENV6wSGLPMLFbon4OHRbeZSDkkDndX8Pwye61JBeGYLqk79YsSj2F1xf+4MPB0h1HhpYdkMBUdT26t+nuJQG34+xo8m",
    "qWIydSHzClNAxf3G6hq9xfA7Nhtdd3fEf2Ys8+MG1M2EhHeM+gBsL/ARVOJuF4wX1AJufRx9ofkA6+8WbdUQf9p9Xd7E",
    "bm21hO9tXbDwwE8dJywK2J2JAgMBAAECggEBAIsBfXTg7DCl9s9UIWTXd/pzn34NMbkMX34gaql+/2cC7T7m4Ff/njnv",
    "hmur8G2Xr5+gDcKvtwyOx3mRd5tGE4qR5uIwwlOzMHxI6BUhgcgDNRs+/O1SIyUrWyXceWVg+SoqUSEA+oFpgFdntWnJ",
    "/syGOMOgK5C0BqDtzcbAPE4gG2mN8IE1WIMzM9iTV6ADKrha0uWutVCErmI5Aj6f659zJlK1ay1wR+YsiuFP4y+RP3zZ",
    "2a0CrEpmWyyZ+sGuxvUhnIWIBlOhP1TlBPs4RlKVRCtV2LpBie+ox5odL301m7xoNmf6kHYkZU1j2VGNXUBPUZ60IY4Z",
    "Jsqb81BgllECgYEA5nqDVPmJsIF3Pu2v9w8hsbsNBMfDRZGmfFUxmZpckYHt6mMsooChBcnVnFz3M2oC0ofDVP596Txx",
    "Fl8dh8ZGqDa9Zy7dT3O/+/t5gnwFQRWJQcbQ6uMnWfJKX9TIHmrjwiWZyVZg8jhnO5odmSYPlCQXVLpw1ji8L1uF8O6T",
    "uV0CgYEA3MtvbtHM0dmGojT20r6nwRTz7r0v41SfkR3nHu00e4niRBo0CplJqjHI5vQ9DD0uL3lZw6FB4irF5ZzmosZx",
    "8gDFHt2HsBTsncwSmBHIBePmiomUxluKKrXosLvJzAD8EXPw/0GRLS2uCDOQwxJtOUTaMMtNx+jW2D2Ir7/fNh0CgYBI",
    "3vmBN3i6TuTWB664LZeYqyx9k2+BIoECFKmfCDg2ZV9E2WB2bLb8rokUbCxYnC8SQ4yV5fUHdm3HBgG/OQiEDPKrmhyt",
    "D0rnL+aGRBIhNt7z5hmN+o4pmTq8u/kd7OvgKaVLDD2QuBajuKGdF3SbgSHDT0N35+5QBt79g2E/nQKBgHIzArLV7tNH",
    "aFxzeopsNEYouTZtQdyaA2JCji0v0SpomdBRoUMuH6zYzSmvf/fZmQ7S/Du0J2h8aRkm+x+L9pmODma1fB315KCFUcS3",
    "xbZONwrGuF2UMTWAGxd2OZy7kaTRTAAqgJVWgCIb0a8j07yAQT5lmRhh9OWphg4o9qF9AoGBAMoxSDnjwEYRnSUcjq+C",
    "VPIwWS8qoDhTbBQ8x9N/cP+vftGYBWamZ3OBZdH0UgvlXGQGBHJJ5w10oY5SfGN6p8voDR1ACY1F1b/4DXfYlsmGHHci",
    "01PTVItAZcKKZGaIu/W8d5jjWnO89olzW3z+uDO5Cpy3KzGoQz4f1Tr1pGol",
);

fn test_rsa_key() -> RsaKeyPair {
    let der = base64::engine::general_purpose::STANDARD
        .decode(TEST_RSA_PKCS8)
        .expect("the test RSA key is base64");
    RsaKeyPair::from_pkcs8(&der).expect("the test RSA key parses")
}

/// `n` and `e` of a DER `RSAPublicKey` (`SEQUENCE { INTEGER n, INTEGER e }`).
fn rsa_n_e(der: &[u8]) -> (Vec<u8>, Vec<u8>) {
    fn item(b: &[u8]) -> (u8, &[u8], &[u8]) {
        let tag = b[0];
        let (len, head) = match b[1] {
            l if l < 0x80 => (l as usize, 2),
            l => {
                let n = (l & 0x7f) as usize;
                let len = b[2..2 + n]
                    .iter()
                    .fold(0usize, |a, x| (a << 8) | *x as usize);
                (len, 2 + n)
            }
        };
        (tag, &b[head..head + len], &b[head + len..])
    }
    let (_, seq, _) = item(der);
    let (_, n, rest) = item(seq);
    let (_, e, _) = item(rest);
    let strip = |v: &[u8]| v.iter().skip_while(|x| **x == 0).copied().collect();
    (strip(n), strip(e))
}

/// The JWS `header.payload.signature` for `claims`.
fn sign(st: &State, alg: Alg, kid: Option<&str>, claims: &Value) -> String {
    let rng = SystemRandom::new();
    let (name, default_kid) = match alg {
        Alg::Es256 => ("ES256", st.ec.last().map(|(k, _)| k.clone()).unwrap()),
        Alg::Rs256 => ("RS256", "rs-1".to_string()),
    };
    let kid = kid.map(str::to_string).unwrap_or(default_kid);
    let header = json!({"alg": name, "kid": kid, "typ": "JWT"});
    let input = format!(
        "{}.{}",
        b64url(header.to_string().as_bytes()),
        b64url(claims.to_string().as_bytes())
    );
    let sig = match alg {
        Alg::Es256 => {
            let key = st
                .ec
                .iter()
                .find(|(k, _)| *k == kid)
                .map(|(_, k)| k)
                .unwrap_or(&st.ec.last().unwrap().1);
            key.sign(&rng, input.as_bytes())
                .expect("ES256 signs")
                .as_ref()
                .to_vec()
        }
        Alg::Rs256 => {
            let mut sig = vec![0u8; st.rsa.public().modulus_len()];
            st.rsa
                .sign(
                    &signature::RSA_PKCS1_SHA256,
                    &rng,
                    input.as_bytes(),
                    &mut sig,
                )
                .expect("RS256 signs");
            sig
        }
    };
    format!("{input}.{}", b64url(&sig))
}

fn jwks(st: &State) -> Value {
    let mut keys: Vec<Value> = st
        .ec
        .iter()
        .map(|(kid, k)| {
            let p = k.public_key().as_ref();
            json!({"kty":"EC","crv":"P-256","alg":"ES256","use":"sig","kid":kid,
                   "x": b64url(&p[1..33]), "y": b64url(&p[33..65])})
        })
        .collect();
    let (n, e) = rsa_n_e(st.rsa.public().as_ref());
    keys.push(
        json!({"kty":"RSA","alg":"RS256","use":"sig","kid":"rs-1","n":b64url(&n),"e":b64url(&e)}),
    );
    json!({ "keys": keys })
}

fn page(status: u16, text: &str) -> Reply {
    Reply::new(
        status,
        "text/html; charset=utf-8",
        format!("<!doctype html><title>Fake OpenAI</title><p>{text}</p>"),
    )
}

fn with_query(base: &str, params: &[(&str, &str)]) -> String {
    let q = form_urlencoded::Serializer::new(String::new())
        .extend_pairs(params)
        .finish();
    format!("{base}?{q}")
}

impl FakeOpenAi {
    /// Start the fake on `127.0.0.1` at an OS-chosen port.
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind 127.0.0.1");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let st = Arc::new(Mutex::new(State {
            next: 1,
            sub: FAKE_SUBJECT.into(),
            email: FAKE_EMAIL.into(),
            script: AuthorizeScript::Approve,
            grant_plan: true,
            clients: BTreeSet::new(),
            codes: BTreeMap::new(),
            refresh: BTreeMap::new(),
            used: BTreeSet::new(),
            revoked: BTreeSet::new(),
            access: BTreeMap::new(),
            access_lifetime: 3600,
            earliest_refresh_in: None,
            token_errors: VecDeque::new(),
            refresh_errors: VecDeque::new(),
            revoke_status: None,
            alg: Alg::Es256,
            ec: vec![("es-1".into(), new_ec_key())],
            rsa: test_rsa_key(),
            models: FAKE_MODELS.into(),
            responses: VecDeque::new(),
            seen: Vec::new(),
            delays: BTreeMap::new(),
        }));
        let fake = Self { url, st };
        let server = fake.clone();
        tokio::spawn(async move {
            loop {
                let Ok((sock, _)) = listener.accept().await else {
                    return;
                };
                let server = server.clone();
                tokio::spawn(async move { server.serve_one(sock).await });
            }
        });
        fake
    }

    /// The fake's sign-in endpoints and API (`<url>/v1`).
    pub fn endpoints(&self) -> AuthEndpoints {
        AuthEndpoints::all_at(&self.url)
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the authorize page does from now on.
    pub fn set_authorize(&self, script: AuthorizeScript) {
        self.state().script = script;
    }

    /// Who signs in at the authorize page from now on.
    pub fn sign_in_as(&self, sub: &str, email: &str) {
        let mut st = self.state();
        st.sub = sub.into();
        st.email = email.into();
    }

    /// Whether the user allows plan use (`chatgpt.tokens.use.direct`) from now on.
    pub fn grant_plan(&self, on: bool) {
        self.state().grant_plan = on;
    }

    /// Which key signs ID tokens from now on.
    pub fn sign_with(&self, alg: Alg) {
        self.state().alg = alg;
    }

    /// Add a P-256 key with a new `kid` and sign with it from now on. Returns the kid.
    pub fn rotate_keys(&self) -> String {
        let mut st = self.state();
        let kid = format!("es-{}", st.ec.len() + 1);
        st.ec.push((kid.clone(), new_ec_key()));
        st.alg = Alg::Es256;
        kid
    }

    /// Sign `claims` as an ID token with the current key.
    pub fn id_token(&self, claims: &Value) -> String {
        let st = self.state();
        sign(&st, st.alg, None, claims)
    }

    /// Sign `claims` with `alg` and the header's `kid`.
    pub fn id_token_with(&self, alg: Alg, kid: &str, claims: &Value) -> String {
        sign(&self.state(), alg, Some(kid), claims)
    }

    /// The next token-endpoint request (exchange or refresh) gets `reply`.
    pub fn fail_token(&self, reply: Reply) {
        self.state().token_errors.push_back(reply);
    }

    /// The next refresh gets `reply`.
    pub fn fail_refresh(&self, reply: Reply) {
        self.state().refresh_errors.push_back(reply);
    }

    /// Revocation answers `status` from now on (`None`: it works).
    pub fn revoke_answers(&self, status: Option<u16>) {
        self.state().revoke_status = status;
    }

    /// `expires_in` of the next access tokens.
    pub fn set_access_lifetime(&self, secs: i64) {
        self.state().access_lifetime = secs;
    }

    /// Send `earliest_refresh_at` (now + `secs`) with the next tokens.
    pub fn set_earliest_refresh_in(&self, secs: Option<i64>) {
        self.state().earliest_refresh_in = secs;
    }

    /// Make every access token issued so far invalid (the API answers 401).
    pub fn expire_access_tokens(&self) {
        for exp in self.state().access.values_mut() {
            *exp = 0;
        }
    }

    /// Revoke every refresh token issued so far (as a disconnect in ChatGPT settings).
    pub fn revoke_all(&self) {
        let mut st = self.state();
        let live: Vec<String> = st.refresh.keys().cloned().collect();
        st.revoked.extend(live);
        st.refresh.clear();
    }

    /// Answers to `path` take `delay` from now on (a slow network).
    pub fn set_delay(&self, path: &str, delay: std::time::Duration) {
        self.state().delays.insert(path.into(), delay);
    }

    /// The `/v1/models` body from now on.
    pub fn set_models(&self, body: &str) {
        self.state().models = body.into();
    }

    /// The next `POST /v1/responses` gets `reply` (else [`hello_stream`]).
    pub fn push_response(&self, reply: Reply) {
        self.state().responses.push_back(reply);
    }

    /// Every request so far.
    pub fn requests(&self) -> Vec<Recorded> {
        self.state().seen.clone()
    }

    /// The requests to `path` so far.
    pub fn requests_to(&self, path: &str) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| r.path == path)
            .collect()
    }

    /// How many refreshes reached the token endpoint.
    pub fn refresh_calls(&self) -> usize {
        self.requests_to("/api/accounts/oauth/token")
            .iter()
            .filter(|r| r.field("grant_type").as_deref() == Some("refresh_token"))
            .count()
    }

    /// The client ids registered so far.
    pub fn issued_clients(&self) -> Vec<String> {
        self.state().clients.iter().cloned().collect()
    }

    /// Whether `refresh_token` can still be used.
    pub fn refresh_is_live(&self, refresh_token: &str) -> bool {
        self.state().refresh.contains_key(refresh_token)
    }

    /// Whether `refresh_token` was revoked.
    pub fn was_revoked(&self, refresh_token: &str) -> bool {
        self.state().revoked.contains(refresh_token)
    }

    /// Open `url` as a browser would, following redirects. Returns the final status and
    /// page.
    pub async fn browse(&self, url: &str) -> Result<(u16, String), String> {
        low_providers::http::install_crypto();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| e.to_string())?;
        let resp = client
            .get(url)
            .send()
            .await
            .map_err(|e| e.without_url().to_string())?;
        let status = resp.status().as_u16();
        Ok((status, resp.text().await.unwrap_or_default()))
    }

    async fn serve_one(&self, mut sock: tokio::net::TcpStream) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        let head_end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        };
        let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
        let mut lines = head.split("\r\n");
        let mut first = lines.next().unwrap_or("").split_whitespace();
        let method = first.next().unwrap_or("").to_string();
        let target = first.next().unwrap_or("").to_string();
        let headers: Vec<(String, String)> = lines
            .take_while(|l| !l.is_empty())
            .filter_map(|l| {
                let (k, v) = l.split_once(':')?;
                Some((k.trim().to_string(), v.trim().to_string()))
            })
            .collect();
        let len = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
            .and_then(|(_, v)| v.parse::<usize>().ok())
            .unwrap_or(0);
        while buf.len() < head_end + len {
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
        }
        let body =
            String::from_utf8_lossy(&buf[head_end..buf.len().min(head_end + len)]).into_owned();
        let (path, query) = match target.split_once('?') {
            Some((p, q)) => (
                p.to_string(),
                form_urlencoded::parse(q.as_bytes()).into_owned().collect(),
            ),
            None => (target.clone(), Vec::new()),
        };
        let req = Recorded {
            method,
            path,
            query,
            headers,
            body,
        };
        let (reply, delay) = {
            let mut st = self.state();
            st.seen.push(req.clone());
            let delay = st.delays.get(&req.path).copied();
            (self.handle(&mut st, &req), delay)
        };
        if let Some(d) = delay {
            tokio::time::sleep(d).await;
        }
        let mut out = format!("HTTP/1.1 {} Fake\r\n", reply.status);
        for (k, v) in &reply.headers {
            out.push_str(&format!("{k}: {v}\r\n"));
        }
        out.push_str(&format!(
            "content-length: {}\r\nconnection: close\r\n\r\n",
            reply.body.len()
        ));
        out.push_str(&reply.body);
        let _ = sock.write_all(out.as_bytes()).await;
        let _ = sock.flush().await;
        let _ = sock.shutdown().await;
    }

    fn handle(&self, st: &mut State, req: &Recorded) -> Reply {
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/.well-known/openid-configuration") => Reply::json(
                200,
                &json!({
                    "issuer": self.url,
                    "authorization_endpoint": format!("{}/api/accounts/authorize", self.url),
                    "token_endpoint": format!("{}/api/accounts/oauth/token", self.url),
                    "jwks_uri": format!("{}/.well-known/jwks.json", self.url),
                    "revocation_endpoint": format!("{}/api/accounts/oauth/revoke", self.url),
                }),
            ),
            ("GET", "/.well-known/jwks.json") => Reply::json(200, &jwks(st)),
            ("GET", "/api/accounts/authorize") => self.authorize(st, req),
            ("POST", "/api/accounts/oauth/token") => self.token(st, req),
            ("POST", "/api/accounts/oauth/revoke") => {
                if let Some(s) = st.revoke_status {
                    return Reply::new(s, "text/plain", "");
                }
                if let Some(t) = req.field("token")
                    && st.refresh.remove(&t).is_some()
                {
                    st.revoked.insert(t);
                }
                Reply::new(200, "text/plain", "")
            }
            ("GET", "/v1/models") => match self.check_bearer(st, req) {
                Some(denied) => denied,
                None => Reply::new(200, "application/json", st.models.clone()),
            },
            ("POST", "/v1/responses") => match self.check_bearer(st, req) {
                Some(denied) => denied,
                None => st.responses.pop_front().unwrap_or_else(|| {
                    let model = serde_json::from_str::<Value>(&req.body)
                        .ok()
                        .and_then(|v| v["model"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    hello_stream(&model)
                }),
            },
            _ => page(404, "Not found"),
        }
    }

    fn check_bearer(&self, st: &State, req: &Recorded) -> Option<Reply> {
        let ok = req
            .bearer()
            .and_then(|t| st.access.get(t))
            .is_some_and(|exp| *exp > now());
        (!ok).then(|| {
            Reply::api_error(401, "invalid_token", None).header("x-request-id", "req_fake_401")
        })
    }

    fn authorize(&self, st: &mut State, req: &Recorded) -> Reply {
        let q = |k: &str| req.query(k).unwrap_or("").to_string();
        let redirect = q("redirect_uri");
        if q("response_type") != "code"
            || q("code_challenge_method") != "S256"
            || q("code_challenge").is_empty()
            || !redirect.starts_with("http://127.0.0.1:")
            || !redirect.ends_with(CALLBACK_PATH)
        {
            return page(400, "Bad authorize request");
        }
        let asked = q("client_id");
        let registering = asked == REGISTRATION_CLIENT_ID;
        let client = if registering {
            let id = format!("oaiapp_fake{}", st.next);
            st.next += 1;
            st.clients.insert(id.clone());
            id
        } else if st.clients.contains(&asked) {
            asked
        } else {
            return page(400, "Unknown client");
        };
        let state = q("state");
        if st.script == AuthorizeScript::Deny {
            return Reply::redirect(&with_query(
                &redirect,
                &[("error", "access_denied"), ("state", &state)],
            ));
        }
        let scope = if st.grant_plan {
            SCOPES.to_string()
        } else {
            SCOPES.replace(" chatgpt.tokens.use.direct", "")
        };
        let code = format!("code-{}", st.next);
        st.next += 1;
        st.codes.insert(
            code.clone(),
            Code {
                client_id: client.clone(),
                redirect_uri: redirect.clone(),
                challenge: q("code_challenge"),
                nonce: q("nonce"),
                scope: scope.clone(),
                sub: st.sub.clone(),
                email: st.email.clone(),
            },
        );
        let mut params: Vec<(&str, String)> = vec![("code", code), ("scope", scope)];
        match st.script {
            AuthorizeScript::WrongState => params.push(("state", "not-this-attempt".into())),
            _ => params.push(("state", state)),
        }
        match st.script {
            AuthorizeScript::OtherClient => params.push(("client_id", "oaiapp_other".into())),
            AuthorizeScript::OmitClient => {}
            _ if registering => params.push(("client_id", client)),
            _ => {}
        }
        let pairs: Vec<(&str, &str)> = params.iter().map(|(k, v)| (*k, v.as_str())).collect();
        Reply::redirect(&with_query(&redirect, &pairs))
    }

    fn issue(
        &self,
        st: &mut State,
        client_id: &str,
        scope: &str,
        id: Option<(&str, &str, &str)>,
    ) -> Reply {
        let n = st.next;
        st.next += 1;
        let access = format!("at-fake-{n}");
        let refresh = format!("rt-fake-{n}");
        let t = now();
        st.access.insert(access.clone(), t + st.access_lifetime);
        st.refresh.insert(
            refresh.clone(),
            Grant {
                client_id: client_id.into(),
                scope: scope.into(),
            },
        );
        let mut body = json!({
            "access_token": access,
            "refresh_token": refresh,
            "token_type": "Bearer",
            "expires_in": st.access_lifetime,
            "scope": scope,
        });
        if let Some(secs) = st.earliest_refresh_in {
            body["earliest_refresh_at"] = json!(t + secs);
        }
        if let Some((sub, email, nonce)) = id {
            let claims = json!({
                "iss": self.url, "aud": client_id, "sub": sub, "email": email,
                "email_verified": true, "nonce": nonce, "iat": t, "exp": t + 3600,
            });
            body["id_token"] = json!(sign(st, st.alg, None, &claims));
        }
        Reply::json(200, &body)
    }

    fn token(&self, st: &mut State, req: &Recorded) -> Reply {
        if let Some(r) = st.token_errors.pop_front() {
            return r;
        }
        let f = |k: &str| req.field(k).unwrap_or_default();
        let client = f("client_id");
        if !st.clients.contains(&client) {
            return Reply::oauth_error(401, "invalid_client");
        }
        if f("resource") != RESOURCE {
            return Reply::oauth_error(400, "invalid_target");
        }
        match f("grant_type").as_str() {
            "authorization_code" => {
                let Some(code) = st.codes.remove(&f("code")) else {
                    return Reply::oauth_error(400, "invalid_grant");
                };
                if code.client_id != client
                    || code.redirect_uri != f("redirect_uri")
                    || code.challenge != challenge(&f("code_verifier"))
                {
                    return Reply::oauth_error(400, "invalid_grant");
                }
                self.issue(
                    st,
                    &client,
                    &code.scope.clone(),
                    Some((&code.sub, &code.email, &code.nonce)),
                )
            }
            "refresh_token" => {
                if let Some(r) = st.refresh_errors.pop_front() {
                    return r;
                }
                let token = f("refresh_token");
                if st.used.contains(&token) {
                    return Reply::oauth_error(400, "refresh_token_reused");
                }
                if st.revoked.contains(&token) {
                    return Reply::oauth_error(400, "refresh_token_invalidated");
                }
                match st.refresh.get(&token) {
                    Some(g) if g.client_id == client => {
                        let scope = g.scope.clone();
                        st.refresh.remove(&token);
                        st.used.insert(token);
                        self.issue(st, &client, &scope, None)
                    }
                    _ => Reply::oauth_error(400, "invalid_grant"),
                }
            }
            _ => Reply::oauth_error(400, "unsupported_grant_type"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_fake_publishes_both_kinds_of_key() {
        let fake = FakeOpenAi::start().await;
        let (status, body) = fake
            .browse(&format!("{}/.well-known/jwks.json", fake.url))
            .await
            .unwrap();
        assert_eq!(status, 200);
        let v: Value = serde_json::from_str(&body).unwrap();
        let kinds: Vec<&str> = v["keys"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["kty"].as_str().unwrap())
            .collect();
        assert_eq!(kinds, ["EC", "RSA"]);
        assert_eq!(v["keys"][1]["e"], "AQAB");
        let n = super::super::pkce::b64url_decode(v["keys"][1]["n"].as_str().unwrap()).unwrap();
        assert_eq!(n.len(), 256, "a 2048-bit modulus");
    }
}
