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
use super::pkce::{random_b64url, same};
use std::net::Ipv4Addr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_util::sync::CancellationToken;

/// The page that forwards the browser to OpenAI.
pub const START_PATH: &str = "/auth/start";

/// A bound listener, waiting to be used once.
pub struct Loopback {
    listener: TcpListener,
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

/// One HTTP answer from the listener.
struct Page {
    status: u16,
    location: Option<String>,
    body: String,
}

impl Page {
    fn html(status: u16, title: &str, text: &str) -> Self {
        Self {
            status,
            location: None,
            body: format!(
                "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
                 <title>LOW: {title}</title></head><body style=\"font-family:system-ui,\
                 sans-serif;max-width:32em;margin:4em auto;padding:0 1em\"><h1>{title}</h1>\
                 <p>{text}</p></body></html>"
            ),
        }
    }

    fn redirect(to: String) -> Self {
        Self {
            status: 302,
            location: Some(to),
            body: String::new(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
        let reason = match self.status {
            200 => "OK",
            302 => "Found",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            _ => "Error",
        };
        let mut head = format!("HTTP/1.1 {} {reason}\r\n", self.status);
        if let Some(l) = &self.location {
            head.push_str(&format!("Location: {l}\r\n"));
        }
        head.push_str(&format!(
            "Content-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nPragma: no-cache\r\nReferrer-Policy: no-referrer\r\n\
             Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
             X-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
            self.body.len()
        ));
        let mut out = head.into_bytes();
        out.extend_from_slice(self.body.as_bytes());
        out
    }
}

/// The longest request head read.
const MAX_HEAD: usize = 16 * 1024;
/// How long one connection may take to send its request.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

/// The request line's target and the `Host` header of one request.
async fn read_request(sock: &mut TcpStream) -> Option<(String, String, Option<String>)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    let read = async {
        while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = sock.read(&mut chunk).await.ok()?;
            if n == 0 || buf.len() + n > MAX_HEAD {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        Some(())
    };
    tokio::time::timeout(READ_TIMEOUT, read).await.ok()??;
    let head = String::from_utf8_lossy(&buf).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let target = first.next()?.to_string();
    let host = lines
        .take_while(|l| !l.is_empty())
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("host"))
        .map(|(_, v)| v.trim().to_string());
    Some((method, target, host))
}

impl Loopback {
    /// What one request gets, and the callback when it ends the wait.
    fn answer(
        &self,
        method: &str,
        target: &str,
        host: Option<&str>,
        authorize_url: &str,
        state: &str,
    ) -> (Page, Option<Callback>) {
        let expected_host = format!("127.0.0.1:{}", self.port);
        if host != Some(expected_host.as_str()) {
            let page = Page::html(400, "Wrong address", "Open the address LOW showed you.");
            return (page, None);
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let params: Vec<(String, String)> = form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let param = |k: &str| {
            params
                .iter()
                .find(|(name, _)| name == k)
                .map(|(_, v)| v.clone())
        };
        if path != START_PATH && path != CALLBACK_PATH {
            return (Page::html(404, "Not found", "There is nothing here."), None);
        }
        if method != "GET" {
            return (
                Page::html(405, "Not allowed", "Only GET is served here."),
                None,
            );
        }
        if path == START_PATH {
            return match param("a") {
                Some(a) if same(&a, &self.start_token) => {
                    (Page::redirect(authorize_url.to_string()), None)
                }
                _ => (
                    Page::html(
                        404,
                        "Not found",
                        "This sign-in link is not LOW's current one.",
                    ),
                    None,
                ),
            };
        }
        // The callback: `state` first, so nothing else from another attempt is trusted.
        match param("state") {
            Some(s) if same(&s, state) => {}
            _ => {
                let page = Page::html(
                    400,
                    "Sign-in link out of date",
                    "This answer is not for the sign-in LOW is waiting for. Start the \
                     sign-in again from LOW.",
                );
                return (page, None);
            }
        }
        let cb = Callback {
            code: param("code").filter(|c| !c.is_empty()),
            state: state.to_string(),
            client_id: param("client_id").filter(|c| !c.is_empty()),
            scope: param("scope"),
            error: param("error").filter(|e| !e.is_empty()),
        };
        let page = match cb.error.as_deref() {
            Some("access_denied") => Page::html(
                200,
                "Not connected",
                "You declined to connect LOW. Nothing was changed. You can close this tab.",
            ),
            Some(_) => Page::html(
                200,
                "Sign-in did not finish",
                "Go back to LOW to see what happened. You can close this tab.",
            ),
            None => Page::html(
                200,
                "Back to LOW",
                "LOW has the answer from your browser and is finishing the sign-in. You can \
                 close this tab and return to LOW.",
            ),
        };
        (page, Some(cb))
    }

    /// Bind `127.0.0.1:<port>`, or an OS-chosen port.
    pub async fn bind(port: Option<u16>) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port.unwrap_or(0))).await?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            port,
            start_token: random_b64url(16),
        })
    }

    /// The port listened on.
    pub fn port(&self) -> u16 {
        self.port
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
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            let mut sock = tokio::select! {
                accepted = self.listener.accept() => match accepted {
                    Ok((sock, _)) => sock,
                    Err(e) => {
                        tracing::debug!("the sign-in listener could not accept: {e}");
                        continue;
                    }
                },
                _ = cancel.cancelled() => return Err(LoginError::Cancelled),
                _ = &mut deadline => return Err(LoginError::Timeout),
            };
            let request = tokio::select! {
                r = read_request(&mut sock) => r,
                _ = cancel.cancelled() => return Err(LoginError::Cancelled),
            };
            let Some((method, target, host)) = request else {
                continue;
            };
            let (page, done) =
                self.answer(&method, &target, host.as_deref(), &authorize_url, state);
            let _ = sock.write_all(&page.bytes()).await;
            let _ = sock.flush().await;
            let _ = sock.shutdown().await;
            if let Some(cb) = done {
                return Ok(cb);
            }
        }
    }
}
