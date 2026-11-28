//! Checking an ID token: its signature against the JWKS (RS256 or ES256, through `ring`;
//! the keys are fetched again once for an unknown `kid`), then `iss`, `aud`, `exp` (60 s of
//! skew), `nonce` and `sub`.

use super::oauth::AuthEndpoints;
use super::pkce::{b64url_decode, same};
use ring::signature;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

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

/// How long fetched keys are trusted before they are fetched again.
const KEYS_FOR: Duration = Duration::from_secs(3600);
/// Clock skew allowed on `exp` and `nbf`.
const SKEW: i64 = 60;

/// The JWKS of each address, as fetched last.
static KEY_CACHE: Mutex<BTreeMap<String, (Instant, Vec<Value>)>> = Mutex::new(BTreeMap::new());

async fn fetch_keys(url: &str) -> Result<Vec<Value>, IdTokenError> {
    let resp = low_providers::http::client(Duration::from_secs(10))
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| IdTokenError::Keys(e.without_url().to_string()))?;
    if !resp.status().is_success() {
        return Err(IdTokenError::Keys(format!(
            "HTTP {}",
            resp.status().as_u16()
        )));
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|e| IdTokenError::Keys(e.without_url().to_string()))?;
    let keys = v["keys"].as_array().cloned().unwrap_or_default();
    KEY_CACHE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(url.to_string(), (Instant::now(), keys.clone()));
    Ok(keys)
}

fn cached_keys(url: &str) -> Option<Vec<Value>> {
    let cache = KEY_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let (at, keys) = cache.get(url)?;
    (at.elapsed() < KEYS_FOR).then(|| keys.clone())
}

/// The key that may have signed a token with `alg` and `kid`.
fn find_key<'a>(keys: &'a [Value], alg: &str, kid: Option<&str>) -> Option<&'a Value> {
    let kty = if alg == "RS256" { "RSA" } else { "EC" };
    keys.iter().find(|k| {
        k["kty"].as_str() == Some(kty)
            && k["alg"].as_str().is_none_or(|a| a == alg)
            && k["use"].as_str().is_none_or(|u| u == "sig")
            && match kid {
                Some(kid) => k["kid"].as_str() == Some(kid),
                None => true,
            }
    })
}

fn verify(alg: &str, key: &Value, message: &[u8], sig: &[u8]) -> Result<(), IdTokenError> {
    let part = |name: &str| {
        key[name]
            .as_str()
            .and_then(b64url_decode)
            .ok_or_else(|| IdTokenError::Keys(format!("a signing key has no `{name}`")))
    };
    let ok = match alg {
        "RS256" => signature::RsaPublicKeyComponents {
            n: part("n")?,
            e: part("e")?,
        }
        .verify(&signature::RSA_PKCS1_2048_8192_SHA256, message, sig)
        .is_ok(),
        _ => {
            if key["crv"].as_str() != Some("P-256") {
                return Err(IdTokenError::Keys("a signing key is not on P-256".into()));
            }
            let mut point = vec![0x04];
            point.extend(part("x")?);
            point.extend(part("y")?);
            signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                .verify(message, sig)
                .is_ok()
        }
    };
    ok.then_some(()).ok_or(IdTokenError::Signature)
}

/// Validate `id_token` for `client_id` and this attempt's `nonce`, at `now` (Unix seconds).
pub async fn validate_id_token(
    ep: &AuthEndpoints,
    id_token: &str,
    client_id: &str,
    nonce: &str,
    now: i64,
) -> Result<IdClaims, IdTokenError> {
    let mut parts = id_token.split('.');
    let (Some(h), Some(p), Some(sig), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(IdTokenError::Malformed("not three parts".into()));
    };
    let json = |part: &str, what: &str| -> Result<Value, IdTokenError> {
        b64url_decode(part)
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .filter(Value::is_object)
            .ok_or_else(|| IdTokenError::Malformed(format!("its {what} is not JSON")))
    };
    let header = json(h, "header")?;
    let claims = json(p, "payload")?;
    let sig = b64url_decode(sig)
        .ok_or_else(|| IdTokenError::Malformed("bad signature encoding".into()))?;
    let alg = header["alg"].as_str().unwrap_or("none");
    if !matches!(alg, "RS256" | "ES256") {
        return Err(IdTokenError::Algorithm(alg.chars().take(16).collect()));
    }
    let kid = header["kid"].as_str();

    // The cached keys first; an unknown `kid` (or a key that no longer matches) fetches
    // them again, once.
    let message = format!("{h}.{p}");
    let check = |keys: &[Value]| match find_key(keys, alg, kid) {
        Some(key) => verify(alg, key, message.as_bytes(), &sig),
        None => Err(IdTokenError::Keys("none of them signed this token".into())),
    };
    match cached_keys(&ep.jwks) {
        Some(keys) if check(&keys).is_ok() => {}
        _ => check(&fetch_keys(&ep.jwks).await?)?,
    }

    if claims["iss"].as_str() != Some(ep.issuer.as_str()) {
        return Err(IdTokenError::Issuer);
    }
    let aud_ok = match &claims["aud"] {
        Value::String(a) => a == client_id,
        Value::Array(list) => list.iter().any(|a| a.as_str() == Some(client_id)),
        _ => false,
    };
    if !aud_ok {
        return Err(IdTokenError::Audience);
    }
    match claims["exp"].as_i64() {
        Some(exp) if now <= exp + SKEW => {}
        _ => return Err(IdTokenError::Expired),
    }
    if let Some(nbf) = claims["nbf"].as_i64()
        && now + SKEW < nbf
    {
        return Err(IdTokenError::Expired);
    }
    match claims["nonce"].as_str() {
        Some(n) if same(n, nonce) => {}
        _ => return Err(IdTokenError::Nonce),
    }
    let sub = claims["sub"].as_str().unwrap_or("");
    if sub.is_empty() {
        return Err(IdTokenError::Subject);
    }
    Ok(IdClaims {
        sub: sub.to_string(),
        email: claims["email"]
            .as_str()
            .filter(|e| !e.is_empty())
            .map(str::to_string),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::fake::{Alg, FakeOpenAi};
    use crate::auth::pkce::b64url;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000;

    fn claims(fake: &FakeOpenAi) -> Value {
        json!({"iss": fake.url, "aud": "oaiapp_1", "sub": "user-1", "email": "a@example.com",
               "nonce": "n-1", "iat": NOW, "exp": NOW + 3600})
    }

    async fn check(fake: &FakeOpenAi, token: &str) -> Result<IdClaims, IdTokenError> {
        validate_id_token(&fake.endpoints(), token, "oaiapp_1", "n-1", NOW).await
    }

    #[tokio::test]
    async fn good_es256_and_rs256_tokens_pass() {
        let fake = FakeOpenAi::start().await;
        let got = check(&fake, &fake.id_token(&claims(&fake))).await.unwrap();
        assert_eq!(
            got,
            IdClaims {
                sub: "user-1".into(),
                email: Some("a@example.com".into())
            }
        );
        fake.sign_with(Alg::Rs256);
        assert!(check(&fake, &fake.id_token(&claims(&fake))).await.is_ok());
        // An audience list that names the client, and a little clock skew, are fine.
        let mut c = claims(&fake);
        c["aud"] = json!(["https://api.openai.com/v1", "oaiapp_1"]);
        c["exp"] = json!(NOW - 30);
        assert!(check(&fake, &fake.id_token(&c)).await.is_ok());
    }

    #[tokio::test]
    async fn every_wrong_claim_is_refused() {
        let fake = FakeOpenAi::start().await;
        let with = |k: &str, v: Value| {
            let mut c = claims(&fake);
            c[k] = v;
            fake.id_token(&c)
        };
        let cases = [
            (
                with("iss", json!("https://auth.example")),
                IdTokenError::Issuer,
            ),
            (with("aud", json!("oaiapp_other")), IdTokenError::Audience),
            (with("aud", json!(["oaiapp_other"])), IdTokenError::Audience),
            (with("exp", json!(NOW - 61)), IdTokenError::Expired),
            (with("nbf", json!(NOW + 120)), IdTokenError::Expired),
            (with("nonce", json!("n-2")), IdTokenError::Nonce),
            (with("sub", json!("")), IdTokenError::Subject),
        ];
        for (token, want) in cases {
            assert_eq!(check(&fake, &token).await, Err(want));
        }
        let mut c = claims(&fake);
        c.as_object_mut().unwrap().remove("exp");
        assert_eq!(
            check(&fake, &fake.id_token(&c)).await,
            Err(IdTokenError::Expired)
        );
    }

    #[tokio::test]
    async fn a_bad_signature_or_no_algorithm_is_refused() {
        let fake = FakeOpenAi::start().await;
        let token = fake.id_token(&claims(&fake));
        // Another payload under the same signature.
        let mut parts: Vec<String> = token.split('.').map(str::to_string).collect();
        let mut c = claims(&fake);
        c["sub"] = json!("user-2");
        parts[1] = b64url(c.to_string().as_bytes());
        assert_eq!(
            check(&fake, &parts.join(".")).await,
            Err(IdTokenError::Signature)
        );
        // `alg: none`, unsigned.
        let none = format!(
            "{}.{}.",
            b64url(br#"{"alg":"none","typ":"JWT"}"#),
            b64url(claims(&fake).to_string().as_bytes())
        );
        assert!(matches!(
            check(&fake, &none).await,
            Err(IdTokenError::Algorithm(a)) if a == "none"
        ));
        // HS256 with the public key as the secret is not accepted either.
        let hs = format!(
            "{}.{}.c2ln",
            b64url(br#"{"alg":"HS256","kid":"es-1"}"#),
            b64url(claims(&fake).to_string().as_bytes())
        );
        assert!(matches!(
            check(&fake, &hs).await,
            Err(IdTokenError::Algorithm(_))
        ));
        // An RSA signature presented as the EC key's.
        let rs = fake.id_token_with(Alg::Rs256, "es-1", &claims(&fake));
        assert!(check(&fake, &rs).await.is_err());
        assert!(matches!(
            check(&fake, "not.a-token").await,
            Err(IdTokenError::Malformed(_))
        ));
    }

    #[tokio::test]
    async fn an_unknown_kid_fetches_the_keys_again_once() {
        let fake = FakeOpenAi::start().await;
        let fetches = || fake.requests_to("/.well-known/jwks.json").len();
        assert!(check(&fake, &fake.id_token(&claims(&fake))).await.is_ok());
        assert!(check(&fake, &fake.id_token(&claims(&fake))).await.is_ok());
        assert_eq!(fetches(), 1, "cached");
        fake.rotate_keys();
        assert!(check(&fake, &fake.id_token(&claims(&fake))).await.is_ok());
        assert_eq!(fetches(), 2, "fetched again for the new kid");
        let ghost = fake.id_token_with(Alg::Es256, "es-404", &claims(&fake));
        assert!(matches!(
            check(&fake, &ghost).await,
            Err(IdTokenError::Keys(_))
        ));
        assert_eq!(fetches(), 3, "once per token, not in a loop");
    }
}
