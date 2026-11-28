//! The Streamable HTTP transport, both eras: every message its own POST, each answered
//! with JSON or an SSE stream.
//!
//! - Modern requests carry `MCP-Protocol-Version` (equal to their `_meta`), `Mcp-Method`,
//!   `Mcp-Name` for `tools/call`, and the call's `Mcp-Param-*` headers.
//! - Legacy requests carry `MCP-Protocol-Version` and `Mcp-Session-Id` once `initialize`
//!   has agreed them. A `404` to a request with a session id is [`CallError::SessionGone`].
//!   [`Http::shutdown`] ends the session with `DELETE`.
//! - Redirects are not followed. `401` and `403` are auth states, never a fallback.
//! - Giving up a modern request drops its response (closing the stream is the
//!   cancellation); a legacy one also gets `notifications/cancelled`.
//! - A body over 8 MiB is given up.

use super::era::{CallError, CallOpts, Era, MAX_MESSAGE, Transport};
use super::jsonrpc::{self, Incoming};
use super::stdio::{OnEvent, StdioEvent};
use async_trait::async_trait;
use futures_util::StreamExt;
use serde_json::{Value, json};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

#[derive(Default)]
struct State {
    era: Option<Era>,
    version: Option<String>,
    session: Option<String>,
}

pub struct Http {
    client: reqwest::Client,
    url: String,
    /// The static headers and the key's.
    headers: Vec<(String, String)>,
    next_id: AtomicU64,
    state: Mutex<State>,
    on_event: OnEvent,
}

impl Http {
    pub fn new(url: &str, headers: Vec<(String, String)>, on_event: OnEvent) -> Http {
        low_providers::http::install_crypto();
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .user_agent(low_providers::http::USER_AGENT)
            .build()
            .expect("an HTTP client builds");
        Http {
            client,
            url: url.to_string(),
            headers,
            next_id: AtomicU64::new(1),
            state: Mutex::new(State::default()),
            on_event,
        }
    }

    fn post(
        &self,
        body: &Value,
        modern: Option<(&str, &str, Option<&str>)>,
    ) -> reqwest::RequestBuilder {
        let mut b = self
            .client
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        for (k, v) in &self.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        match modern {
            Some((version, method, name)) => {
                b = b
                    .header("MCP-Protocol-Version", version)
                    .header("Mcp-Method", method);
                if let Some(name) = name {
                    b = b.header("Mcp-Name", super::headers::encode(name));
                }
            }
            None => {
                let st = self.state.lock().unwrap();
                if st.era == Some(Era::Legacy) {
                    if let Some(v) = &st.version {
                        b = b.header("MCP-Protocol-Version", v.as_str());
                    }
                    if let Some(s) = &st.session {
                        b = b.header("Mcp-Session-Id", s.as_str());
                    }
                }
            }
        }
        b.body(serde_json::to_vec(body).expect("a JSON value serialises"))
    }

    fn legacy_session(&self) -> Option<String> {
        let st = self.state.lock().unwrap();
        (st.era == Some(Era::Legacy))
            .then(|| st.session.clone())
            .flatten()
    }

    /// End a legacy session (`DELETE`, 2 s; a `405` is fine).
    pub async fn shutdown(&self) {
        let Some(session) = self.legacy_session() else {
            return;
        };
        let mut b = self
            .client
            .delete(&self.url)
            .header("Mcp-Session-Id", session);
        for (k, v) in &self.headers {
            b = b.header(k.as_str(), v.as_str());
        }
        let _ = tokio::time::timeout(Duration::from_secs(2), b.send()).await;
        self.state.lock().unwrap().session = None;
    }

    async fn exchange(
        &self,
        id: u64,
        method: &str,
        body: Value,
        modern: Option<(String, Option<String>)>,
        extra: &[(String, String)],
    ) -> Result<Value, CallError> {
        let had_session = modern.is_none() && self.legacy_session().is_some();
        let mut req = self.post(
            &body,
            modern
                .as_ref()
                .map(|(v, name)| (v.as_str(), method, name.as_deref())),
        );
        if modern.is_some() {
            for (k, v) in extra {
                req = req.header(k.as_str(), v.as_str());
            }
        }
        let resp = req.send().await.map_err(|e| {
            CallError::Closed(format!("could not reach the server: {}", without_url(e)))
        })?;
        let status = resp.status().as_u16();
        if status == 401 || status == 403 {
            let oauth = resp
                .headers()
                .get_all("www-authenticate")
                .iter()
                .any(|v| v.to_str().is_ok_and(|v| v.contains("resource_metadata")));
            return Err(CallError::Auth { status, oauth });
        }
        if status == 404 && had_session {
            self.state.lock().unwrap().session = None;
            return Err(CallError::SessionGone);
        }
        if method == "initialize"
            && (200..300).contains(&status)
            && let Some(s) = resp
                .headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
        {
            self.state.lock().unwrap().session = Some(s.to_string());
        }
        let sse = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/event-stream"));
        if sse && (200..300).contains(&status) {
            return self.read_sse(id, resp).await;
        }
        let bytes = read_capped(resp).await?;
        let msg = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .and_then(jsonrpc::parse);
        match msg {
            Some(Incoming::Response { id: got, result }) if got == id => {
                result.map_err(CallError::Rpc)
            }
            Some(Incoming::Response { result: Err(e), .. }) | Some(Incoming::Stray(Some(e))) => {
                Err(CallError::Rpc(e))
            }
            _ if !(200..300).contains(&status) => Err(CallError::Http(status)),
            _ => Err(CallError::Invalid(format!(
                "the server's answer to {method} is not a JSON-RPC response"
            ))),
        }
    }

    async fn read_sse(&self, id: u64, resp: reqwest::Response) -> Result<Value, CallError> {
        let mut parser = low_providers::sse::SseParser::new();
        let mut stream = resp.bytes_stream();
        let mut seen = 0usize;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk
                .map_err(|e| CallError::Closed(format!("the stream broke: {}", without_url(e))))?;
            seen += chunk.len();
            if seen > MAX_MESSAGE {
                return Err(CallError::Invalid(
                    "the server sent a message over 8 MiB".into(),
                ));
            }
            for ev in parser.push(&chunk) {
                if let Some(r) = self.sse_event(id, &ev.data).await {
                    return r;
                }
            }
        }
        if let Some(ev) = parser.finish()
            && let Some(r) = self.sse_event(id, &ev.data).await
        {
            return r;
        }
        Err(CallError::Invalid(
            "the server's stream ended without an answer".into(),
        ))
    }

    async fn sse_event(&self, id: u64, data: &str) -> Option<Result<Value, CallError>> {
        let msg = serde_json::from_str::<Value>(data)
            .ok()
            .and_then(jsonrpc::parse)?;
        match msg {
            Incoming::Response { id: got, result } if got == id => {
                Some(result.map_err(CallError::Rpc))
            }
            Incoming::Notification { method, .. } => {
                if method == "notifications/tools/list_changed" {
                    (self.on_event)(StdioEvent::ToolsChanged);
                }
                None
            }
            Incoming::Request {
                id: their, method, ..
            } => {
                // Only legacy servers send requests; a modern one is never answered.
                if self.legacy_session().is_some()
                    || self.state.lock().unwrap().era == Some(Era::Legacy)
                {
                    let answer = if method == "ping" {
                        jsonrpc::response(&their, json!({}))
                    } else {
                        jsonrpc::error_response(
                            &their,
                            jsonrpc::METHOD_NOT_FOUND,
                            "Method not found",
                        )
                    };
                    let _ = self.post(&answer, None).send().await;
                }
                None
            }
            _ => None,
        }
    }
}

/// A reqwest error's words without the URL (which may carry a query the user typed).
fn without_url(e: reqwest::Error) -> String {
    let e = e.without_url();
    match std::error::Error::source(&e) {
        Some(src) => format!("{e}: {src}"),
        None => e.to_string(),
    }
}

async fn read_capped(resp: reqwest::Response) -> Result<Vec<u8>, CallError> {
    let mut out = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk
            .map_err(|e| CallError::Closed(format!("the answer broke off: {}", without_url(e))))?;
        out.extend_from_slice(&chunk);
        if out.len() > MAX_MESSAGE {
            return Err(CallError::Invalid(
                "the server sent a message over 8 MiB".into(),
            ));
        }
    }
    Ok(out)
}

#[async_trait]
impl Transport for Http {
    fn is_stdio(&self) -> bool {
        false
    }

    fn agreed(&self, era: Era, version: &str) {
        let mut st = self.state.lock().unwrap();
        st.era = Some(era);
        st.version = Some(version.to_string());
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        opts: CallOpts,
    ) -> Result<Value, CallError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let modern = params
            .get("_meta")
            .and_then(|m| m.get("io.modelcontextprotocol/protocolVersion"))
            .and_then(Value::as_str)
            .map(|v| {
                let name = (method == "tools/call")
                    .then(|| {
                        params
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    })
                    .flatten();
                (v.to_string(), name)
            });
        let is_modern = modern.is_some();
        let body = jsonrpc::request(id, method, params);
        let cancel = opts.cancel.clone().unwrap_or_default();
        let gave_up = tokio::select! {
            r = self.exchange(id, method, body, modern, &opts.headers) => return r,
            () = tokio::time::sleep(opts.timeout) => CallError::Timeout,
            () = cancel.cancelled() => CallError::Cancelled,
        };
        if opts.cancellable && !is_modern {
            let reason = match gave_up {
                CallError::Timeout => "The request took too long",
                _ => "The user stopped the turn",
            };
            let note = jsonrpc::notification(
                "notifications/cancelled",
                Some(json!({"requestId": id, "reason": reason})),
            );
            let _ =
                tokio::time::timeout(Duration::from_secs(2), self.post(&note, None).send()).await;
        }
        Err(gave_up)
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), CallError> {
        let note = jsonrpc::notification(method, params);
        let resp = tokio::time::timeout(Duration::from_secs(10), self.post(&note, None).send())
            .await
            .map_err(|_| CallError::Timeout)?
            .map_err(|e| {
                CallError::Closed(format!("could not reach the server: {}", without_url(e)))
            })?;
        match resp.status().as_u16() {
            200..=299 => Ok(()),
            401 | 403 => Err(CallError::Auth {
                status: resp.status().as_u16(),
                oauth: false,
            }),
            s => Err(CallError::Http(s)),
        }
    }
}
