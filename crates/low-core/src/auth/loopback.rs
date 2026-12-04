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

#[cfg(test)]
mod tests {
    use super::*;

    /// Send one raw request and read the whole answer.
    async fn raw(port: u16, request: String) -> String {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(request.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out
    }

    fn get(port: u16, target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n")
    }

    /// Whether this sign-in's page still answers on `port`: its start link redirects to
    /// `authorize`. A refused connection does not; nor does a server of another test that
    /// was given the same port number after this one closed, which knows nothing of the
    /// start link (checking only that the port refuses was flaky when tests run at once).
    async fn still_served(port: u16, start: &str, authorize: &str) -> bool {
        let wait = Duration::from_millis(500);
        let Ok(Ok(mut s)) =
            tokio::time::timeout(wait, TcpStream::connect(("127.0.0.1", port))).await
        else {
            return false;
        };
        let path = start.trim_start_matches(&format!("http://127.0.0.1:{port}"));
        if s.write_all(get(port, path).as_bytes()).await.is_err() {
            return false;
        }
        let mut out = Vec::new();
        let _ = tokio::time::timeout(wait, s.read_to_end(&mut out)).await;
        let out = String::from_utf8_lossy(&out);
        out.starts_with("HTTP/1.1 302") && out.contains(&format!("Location: {authorize}\r\n"))
    }

    #[tokio::test]
    async fn it_listens_on_127_0_0_1_only_at_a_fixed_path() {
        let lb = Loopback::bind(None).await.unwrap();
        let addr = lb.listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback() && addr.is_ipv4(), "{addr}");
        assert_ne!(lb.port(), 0);
        assert_eq!(
            lb.redirect_uri(),
            format!("http://127.0.0.1:{}/auth/callback", lb.port())
        );
        assert!(
            lb.start_url()
                .starts_with(&format!("http://127.0.0.1:{}/auth/start?a=", lb.port()))
        );
        assert!(!lb.start_url().contains("localhost"));
    }

    #[tokio::test]
    async fn start_forwards_a_wrong_state_waits_and_the_right_one_ends_it() {
        let lb = Loopback::bind(None).await.unwrap();
        let port = lb.port();
        let start = lb.start_url();
        let start_path = start.trim_start_matches(&format!("http://127.0.0.1:{port}"));
        let cancel = CancellationToken::new();
        let waiting = tokio::spawn(async move {
            lb.wait(
                "https://auth.example/authorize?x=1".into(),
                "the-state",
                &cancel,
                Duration::from_secs(10),
            )
            .await
        });

        let page = raw(port, get(port, start_path)).await;
        assert!(page.starts_with("HTTP/1.1 302"), "{page}");
        assert!(page.contains("Location: https://auth.example/authorize?x=1\r\n"));
        assert!(page.contains("Cache-Control: no-store"));
        assert!(page.contains("Referrer-Policy: no-referrer"));
        assert!(page.contains("Content-Security-Policy: default-src 'none'"));
        // A start link from another attempt goes nowhere.
        let page = raw(port, get(port, "/auth/start?a=guess")).await;
        assert!(page.starts_with("HTTP/1.1 404"), "{page}");
        assert!(!page.contains("auth.example"));
        // Another Host (DNS rebinding) is refused, even with the right state.
        let page = raw(
            port,
            "GET /auth/callback?state=the-state&code=c HTTP/1.1\r\nHost: evil.example\r\n\r\n"
                .into(),
        )
        .await;
        assert!(page.starts_with("HTTP/1.1 400"), "{page}");
        let page = raw(port, get(port, "/auth/callback?state=old&code=c")).await;
        assert!(page.starts_with("HTTP/1.1 400"), "{page}");
        let page = raw(port, get(port, "/callback?state=the-state&code=c")).await;
        assert!(
            page.starts_with("HTTP/1.1 404"),
            "only /auth/callback: {page}"
        );
        assert!(!waiting.is_finished(), "still waiting");

        let page = raw(
            port,
            get(
                port,
                "/auth/callback?code=c-1&scope=openid+email&state=the-state&client_id=oaiapp_9",
            ),
        )
        .await;
        assert!(page.starts_with("HTTP/1.1 200"), "{page}");
        assert!(!page.contains("OpenAI"), "LOW's own page");
        let cb = waiting.await.unwrap().unwrap();
        assert_eq!(cb.code.as_deref(), Some("c-1"));
        assert_eq!(cb.client_id.as_deref(), Some("oaiapp_9"));
        assert_eq!(cb.scope.as_deref(), Some("openid email"));
        assert_eq!(cb.error, None);
        assert!(!format!("{cb:?}").contains("c-1"), "Debug hides the code");
        // One callback is consumed: the port is closed now.
        assert!(!still_served(port, &start, "https://auth.example/authorize?x=1").await);
    }

    #[tokio::test]
    async fn cancel_and_timeout_close_the_port() {
        let lb = Loopback::bind(None).await.unwrap();
        let port = lb.port();
        let start = lb.start_url();
        let cancel = CancellationToken::new();
        let c = cancel.clone();
        let waiting =
            tokio::spawn(
                async move { lb.wait("x".into(), "s", &c, Duration::from_secs(30)).await },
            );
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            still_served(port, &start, "x").await,
            "served while it waits"
        );
        cancel.cancel();
        assert!(matches!(waiting.await.unwrap(), Err(LoginError::Cancelled)));
        assert!(!still_served(port, &start, "x").await);

        let lb = Loopback::bind(None).await.unwrap();
        let port = lb.port();
        let start = lb.start_url();
        let r = lb
            .wait(
                "x".into(),
                "s",
                &CancellationToken::new(),
                Duration::from_millis(100),
            )
            .await;
        assert!(matches!(r, Err(LoginError::Timeout)));
        assert!(!still_served(port, &start, "x").await);
    }

    #[tokio::test]
    async fn a_declined_sign_in_ends_the_wait_with_its_error() {
        let lb = Loopback::bind(None).await.unwrap();
        let port = lb.port();
        let cancel = CancellationToken::new();
        let waiting = tokio::spawn(async move {
            lb.wait("x".into(), "s1", &cancel, Duration::from_secs(10))
                .await
        });
        let page = raw(
            port,
            get(port, "/auth/callback?error=access_denied&state=s1"),
        )
        .await;
        assert!(page.contains("declined"), "{page}");
        let cb = waiting.await.unwrap().unwrap();
        assert_eq!(cb.error.as_deref(), Some("access_denied"));
        assert_eq!(cb.code, None);
    }
}
