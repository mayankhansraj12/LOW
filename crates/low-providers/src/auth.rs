//! Where a provider gets its bearer token. A key-based provider holds one [`StaticToken`];
//! a sign-in provider (ChatGPT) asks its account store before every request, which renews
//! the token when it is about to expire.

use crate::ProviderError;
use crate::http::Secret;
use async_trait::async_trait;

#[async_trait]
pub trait TokenSource: Send + Sync {
    /// A bearer token that is valid now. Called before every request.
    async fn token(&self) -> Result<Secret, AuthError>;
    /// The server answered 401 to `rejected`: a different token, or why there is none.
    async fn rejected(&self, rejected: &Secret) -> Result<Secret, AuthError>;
}

/// One token that never changes (an API key).
pub struct StaticToken(pub Secret);

#[async_trait]
impl TokenSource for StaticToken {
    async fn token(&self) -> Result<Secret, AuthError> {
        Ok(self.0.clone())
    }

    async fn rejected(&self, _rejected: &Secret) -> Result<Secret, AuthError> {
        Err(AuthError::SignInRequired(
            "the server refused the token".into(),
        ))
    }
}

/// Why there is no token. The text is for people and never holds a token.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// Nobody is signed in, or the sign-in expired or was disconnected.
    #[error("{0}")]
    SignInRequired(String),
    /// The token could not be renewed right now (network, or the server's 5xx).
    #[error("{0}")]
    Temporary(String),
    #[error("{0}")]
    Other(String),
}

impl From<AuthError> for ProviderError {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::SignInRequired(m) => ProviderError::SignIn(m),
            AuthError::Temporary(m) => ProviderError::Connect {
                url: "the sign-in server".into(),
                detail: m,
            },
            AuthError::Other(m) => ProviderError::Other(m),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_static_token_is_the_same_until_refused() {
        let t = StaticToken(Secret::new("sk-1"));
        assert_eq!(t.token().await.unwrap().expose(), "sk-1");
        let e = t.rejected(&Secret::new("sk-1")).await.unwrap_err();
        let e = ProviderError::from(e);
        assert!(matches!(e, ProviderError::SignIn(_)) && !e.retryable());
        assert_eq!(
            e.to_string(),
            "the server refused the token",
            "shown as it is"
        );
        assert!(
            ProviderError::from(AuthError::Temporary("offline".into())).retryable(),
            "a renewal that could not reach the server may be retried"
        );
    }
}
