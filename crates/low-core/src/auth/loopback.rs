//! The browser's way back: a one-shot HTTP/1.1 listener on `127.0.0.1` (never `localhost`
//! or `::1`) at an OS-chosen port, or `LOW_AUTH_PORT`.
//!
//! - `GET /auth/start?a=<start token>` answers with a 302 to the authorize URL, so the
//!   address shown, sent over the bridge or logged never holds a hint.
//! - `GET /auth/callback` checks the `Host` header, then `state` (in constant time; a wrong
//!   one gets a 400 page and the wait goes on), and ends the wait.
//! - Anything else is 404. Pages are LOW's own, with `Cache-Control: no-store`,
//!   `Referrer-Policy: no-referrer` and `Content-Security-Policy: default-src 'none'`.
//! - The listener closes on success, cancel, or after the timeout.

use super::chatgpt::LoginError;
use super::oauth::CALLBACK_PATH;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// A bound listener, waiting to be used once.
pub struct Loopback {
    listener: tokio::net::TcpListener,
    port: u16,
    /// The `a` of `/auth/start`.
    start_token: String,
}

/// What the callback brought back, its `state` already checked. `Debug` hides the code.
#[derive(Clone, PartialEq, Eq)]
pub struct Callback {
    pub code: Option<String>,
    pub state: String,
    /// The client id OpenAI issued (first registration), or echoed.
    pub client_id: Option<String>,
    pub scope: Option<String>,
    /// An OAuth `error`, e.g. `access_denied`.
    pub error: Option<String>,
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Callback")
            .field("code", &self.code.as_ref().map(|_| "***"))
            .field("state", &"***")
            .field("client_id", &self.client_id)
            .field("scope", &self.scope)
            .field("error", &self.error)
            .finish()
    }
}

impl Loopback {
    /// Bind `127.0.0.1:<port>`, or an OS-chosen port.
    pub async fn bind(port: Option<u16>) -> std::io::Result<Self> {
        let _ = port;
        Err(std::io::Error::other("not implemented"))
    }

    /// `http://127.0.0.1:<port>/auth/callback`, the same in the authorize request and the
    /// exchange.
    pub fn redirect_uri(&self) -> String {
        format!("http://127.0.0.1:{}{CALLBACK_PATH}", self.port)
    }

    /// The page the user opens: `http://127.0.0.1:<port>/auth/start?a=<start token>`.
    pub fn start_url(&self) -> String {
        format!(
            "http://127.0.0.1:{}/auth/start?a={}",
            self.port, self.start_token
        )
    }

    /// Serve until a callback with `state` arrives, `cancel` fires or `timeout` passes.
    pub async fn wait(
        self,
        authorize_url: String,
        state: &str,
        cancel: &CancellationToken,
        timeout: Duration,
    ) -> Result<Callback, LoginError> {
        let _ = (&self.listener, authorize_url, state, cancel, timeout);
        Err(LoginError::Authorize("not implemented".into()))
    }
}
