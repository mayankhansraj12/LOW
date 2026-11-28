//! Checking an ID token: its signature against the JWKS (RS256 or ES256, through `ring`;
//! the keys are fetched again once for an unknown `kid`), then `iss`, `aud`, `exp` (60 s of
//! skew), `nonce` and `sub`.

use super::oauth::AuthEndpoints;

/// What LOW keeps from a valid ID token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdClaims {
    /// The account's identity for this client.
    pub sub: String,
    pub email: Option<String>,
}

/// Why an ID token was refused. Never holds the token.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdTokenError {
    #[error("the ID token is malformed: {0}")]
    Malformed(String),
    /// `alg` is not RS256 or ES256 (`none` included).
    #[error("the ID token uses an unsupported algorithm ({0})")]
    Algorithm(String),
    #[error("cannot read OpenAI's signing keys: {0}")]
    Keys(String),
    #[error("the ID token's signature does not match OpenAI's keys")]
    Signature,
    #[error("the ID token comes from another issuer")]
    Issuer,
    #[error("the ID token is for another client")]
    Audience,
    #[error("the ID token has expired")]
    Expired,
    #[error("the ID token answers another sign-in attempt")]
    Nonce,
    #[error("the ID token names no account")]
    Subject,
}

/// Validate `id_token` for `client_id` and this attempt's `nonce`, at `now` (Unix seconds).
pub async fn validate_id_token(
    ep: &AuthEndpoints,
    id_token: &str,
    client_id: &str,
    nonce: &str,
    now: i64,
) -> Result<IdClaims, IdTokenError> {
    let _ = (ep, id_token, client_id, nonce, now);
    Err(IdTokenError::Keys("not implemented".into()))
}
