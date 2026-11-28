//! A scripted MCP server for tests (here and, with the `testkit` feature, in other
//! crates): over any pair of byte streams (stdio framing) or over HTTP on 127.0.0.1, as a
//! modern, legacy or dual-era server. It records what it was sent.

use super::jsonrpc::{self, MODERN};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeEra {
    Modern,
    Legacy,
    /// Both: `server/discover` and `initialize`.
    Dual,
}

/// How a tool call is answered.
#[derive(Clone, Debug)]
pub enum Reply {
    Result(Value),
    Error(i64, String),
    /// No answer at all.
    Never,
}

type CallFn = dyn Fn(&str, &Value) -> Reply + Send + Sync;

/// One message the server was sent, with its HTTP headers (lowercase names) when over HTTP.
#[derive(Clone, Debug)]
pub struct Seen {
    pub body: Value,
    pub headers: Vec<(String, String)>,
    pub http_method: String,
}

impl Seen {
    pub fn method(&self) -> &str {
        self.body["method"].as_str().unwrap_or_default()
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub struct Fake {
    pub era: FakeEra,
    /// The version a legacy `initialize` answers with.
    pub legacy_version: String,
    /// `supportedVersions` of `server/discover` (default: `2026-07-28`, plus the legacy one
    /// when dual-era).
    pub supported: Option<Vec<String>>,
    pub discover_delay: Duration,
    /// Answer `server/discover` with `-32022` listing these versions.
    pub refuse_modern: Option<Vec<String>>,
    pub name: String,
    pub tools: Mutex<Vec<Value>>,
    /// Tools per `tools/list` page (0: all on one).
    pub page: usize,
    pub call: Box<CallFn>,
    /// HTTP: the header every request must carry (`authorization`, `Bearer k`).
    pub key: Option<(String, String)>,
    /// HTTP: a missing key is answered with `WWW-Authenticate: Bearer resource_metadata=…`.
    pub oauth: bool,
    /// HTTP: answer requests with an SSE stream instead of JSON.
    pub sse: bool,
    /// HTTP: answer every POST with this bare status (an old HTTP+SSE server).
    pub bare: Option<u16>,
    pub seen: Mutex<Vec<Seen>>,
    session: Mutex<Option<String>>,
}

impl Fake {
    pub fn new(era: FakeEra) -> Fake {
        Fake {
            era,
            legacy_version: jsonrpc::LEGACY.into(),
            supported: None,
            discover_delay: Duration::ZERO,
            refuse_modern: None,
            name: "fake-mcp".into(),
            tools: Mutex::new(vec![json!({"name": "echo", "description": "Say it back.",
                "inputSchema": {"type": "object", "properties": {"text": {"type": "string"}}}})]),
            page: 0,
            call: Box::new(|name, args| {
                Reply::Result(json!({"content": [{"type": "text",
                    "text": format!("{name}: {}", args["text"].as_str().unwrap_or_default())}]}))
            }),
            key: None,
            oauth: false,
            sse: false,
            bare: None,
            seen: Mutex::new(Vec::new()),
            session: Mutex::new(None),
        }
    }

    pub fn methods(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .map(|s| s.method().to_string())
            .collect()
    }

    /// End the legacy HTTP session, as a server that restarted would: requests with the
    /// old id get `404`.
    pub fn end_session(&self) {
        *self.session.lock().unwrap() = None;
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// The answer to one message (`None` for a notification, or no answer).
    async fn answer(&self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned()?;
        let method = msg["method"].as_str().unwrap_or_default();
        let params = &msg["params"];
        let err = |code: i64, m: &str| Some(jsonrpc::error_response(&id, code, m));
        match method {
            "server/discover" => {
                if self.era == FakeEra::Legacy {
                    return err(-32601, "Method not found");
                }
                tokio::time::sleep(self.discover_delay).await;
                if let Some(v) = &self.refuse_modern {
                    return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32022,
                        "message": "Unsupported protocol version",
                        "data": {"supported": v, "requested": MODERN}}}));
                }
                let supported = self.supported.clone().unwrap_or_else(|| {
                    let mut v = vec![MODERN.to_string()];
                    if self.era == FakeEra::Dual {
                        v.push(self.legacy_version.clone());
                    }
                    v
                });
                Some(jsonrpc::response(
                    &id,
                    json!({"resultType": "complete", "supportedVersions": supported,
                        "capabilities": {"tools": {"listChanged": true}},
                        "_meta": {"io.modelcontextprotocol/serverInfo":
                            {"name": self.name, "version": "1.0.0"}},
                        "ttlMs": 300000, "cacheScope": "private"}),
                ))
            }
            "initialize" => {
                if self.era == FakeEra::Modern {
                    return err(
                        -32601,
                        "initialize is not supported; this server speaks 2026-07-28",
                    );
                }
                Some(jsonrpc::response(
                    &id,
                    json!({"protocolVersion": self.legacy_version,
                        "capabilities": {"tools": {"listChanged": true}},
                        "serverInfo": {"name": self.name, "version": "0.6.2"}}),
                ))
            }
            "tools/list" => {
                let tools = self.tools.lock().unwrap().clone();
                let start: usize = params["cursor"]
                    .as_str()
                    .and_then(|c| c.parse().ok())
                    .unwrap_or(0);
                let n = if self.page == 0 {
                    tools.len()
                } else {
                    self.page
                };
                let end = (start + n).min(tools.len());
                let mut r = json!({"tools": tools[start.min(end)..end]});
                if end < tools.len() {
                    r["nextCursor"] = json!(end.to_string());
                }
                if params.get("_meta").is_some() {
                    r["resultType"] = json!("complete");
                    r["ttlMs"] = json!(300000);
                }
                Some(jsonrpc::response(&id, r))
            }
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                match (self.call)(name, &params["arguments"]) {
                    Reply::Result(v) => Some(jsonrpc::response(&id, v)),
                    Reply::Error(code, m) => err(code, &m),
                    Reply::Never => None,
                }
            }
            "ping" => Some(jsonrpc::response(&id, json!({}))),
            _ => err(-32601, "Method not found"),
        }
    }

    /// Serve stdio framing over `read` and `write` until `read` ends.
    pub async fn serve_lines(
        self: Arc<Self>,
        read: impl AsyncRead + Unpin + Send + 'static,
        write: impl AsyncWrite + Unpin + Send + 'static,
    ) {
        let write = Arc::new(tokio::sync::Mutex::new(write));
        let mut lines = BufReader::new(read).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            let Ok(msg) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            self.seen.lock().unwrap().push(Seen {
                body: msg.clone(),
                headers: Vec::new(),
                http_method: String::new(),
            });
            let me = self.clone();
            let w = write.clone();
            tokio::spawn(async move {
                if let Some(a) = me.answer(&msg).await {
                    let mut line = a.to_string();
                    line.push('\n');
                    let mut w = w.lock().await;
                    let _ = w.write_all(line.as_bytes()).await;
                    let _ = w.flush().await;
                }
            });
        }
    }

    /// Serve HTTP on 127.0.0.1; the MCP endpoint is `<url>/mcp`.
    pub async fn serve_http(self: Arc<Self>) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((sock, _)) = listener.accept().await {
                let me = self.clone();
                tokio::spawn(async move { me.http_conn(sock).await });
            }
        });
        format!("http://{addr}")
    }

    async fn http_conn(self: Arc<Self>, mut sock: tokio::net::TcpStream) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            // Read one request: headers, then Content-Length bytes.
            let head_end = loop {
                if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i;
                }
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            };
            let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
            let mut lines = head.split("\r\n");
            let first: Vec<&str> = lines.next().unwrap_or("").split_whitespace().collect();
            let http_method = first.first().copied().unwrap_or("").to_string();
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    Some((k.trim().to_ascii_lowercase(), v.trim().to_string()))
                })
                .collect();
            let len: usize = headers
                .iter()
                .find(|(k, _)| k == "content-length")
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(0);
            let body_start = head_end + 4;
            while buf.len() < body_start + len {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let body: Value =
                serde_json::from_slice(&buf[body_start..body_start + len]).unwrap_or(Value::Null);
            buf.drain(..body_start + len);
            let (status, extra, out) = self.http_answer(&http_method, &headers, body).await;
            let mut resp = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\n", out.len());
            for (k, v) in extra {
                resp.push_str(&format!("{k}: {v}\r\n"));
            }
            resp.push_str("\r\n");
            if sock.write_all(resp.as_bytes()).await.is_err()
                || sock.write_all(out.as_bytes()).await.is_err()
            {
                return;
            }
        }
    }

    async fn http_answer(
        &self,
        http_method: &str,
        headers: &[(String, String)],
        body: Value,
    ) -> (u16, Vec<(String, String)>, String) {
        self.seen.lock().unwrap().push(Seen {
            body: body.clone(),
            headers: headers.to_vec(),
            http_method: http_method.to_string(),
        });
        let header = |n: &str| {
            headers
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.as_str())
        };
        if let Some(status) = self.bare {
            return (status, Vec::new(), String::new());
        }
        if let Some((k, v)) = &self.key
            && header(&k.to_ascii_lowercase()) != Some(v.as_str())
        {
            let mut extra = Vec::new();
            if self.oauth {
                extra.push((
                    "www-authenticate".to_string(),
                    "Bearer resource_metadata=\"http://127.0.0.1/.well-known/oauth-protected-resource\"".to_string(),
                ));
            }
            return (401, extra, String::new());
        }
        if http_method == "DELETE" {
            *self.session.lock().unwrap() = None;
            return (200, Vec::new(), String::new());
        }
        let json_ct = ("content-type".to_string(), "application/json".to_string());
        let method = body["method"].as_str().unwrap_or_default().to_string();
        let modern = body["params"]["_meta"]["io.modelcontextprotocol/protocolVersion"]
            .as_str()
            .map(str::to_string);
        if let Some(v) = &modern {
            // Modern requests must mirror their body in headers.
            let name = header("mcp-name").map(decode);
            let mismatch = header("mcp-protocol-version") != Some(v)
                || header("mcp-method") != Some(method.as_str())
                || (method == "tools/call" && name.as_deref() != body["params"]["name"].as_str());
            if mismatch && self.era != FakeEra::Legacy {
                let e = jsonrpc::error_response(&body["id"], -32020, "Header mismatch");
                return (400, vec![json_ct], e.to_string());
            }
        }
        if self.era == FakeEra::Legacy && method != "initialize" {
            if modern.is_some() {
                // A legacy server: the modern request is a bad request, with a plain error.
                let e = jsonrpc::error_response(&body["id"], -32600, "Bad Request: no session");
                return (400, vec![json_ct], e.to_string());
            }
            let session = self.session.lock().unwrap().clone();
            if header("mcp-session-id") != session.as_deref() {
                return (404, Vec::new(), String::new());
            }
        }
        if body.get("id").is_none() {
            return (202, Vec::new(), String::new());
        }
        let mut extra = Vec::new();
        if method == "initialize" && self.era != FakeEra::Modern {
            let s = format!("s-{}", fastrand::u32(..));
            *self.session.lock().unwrap() = Some(s.clone());
            extra.push(("mcp-session-id".to_string(), s));
        }
        let Some(answer) = self.answer(&body).await else {
            tokio::time::sleep(Duration::from_secs(3600)).await;
            return (500, Vec::new(), String::new());
        };
        let status = if answer.get("error").is_some() && modern.is_some() {
            match answer["error"]["code"].as_i64() {
                Some(-32601) => 404,
                _ => 400,
            }
        } else {
            200
        };
        if self.sse && status == 200 {
            extra.push(("content-type".into(), "text/event-stream".into()));
            let note = json!({"jsonrpc": "2.0", "method": "notifications/progress",
                "params": {"progress": 1}});
            let out = format!(": keep-alive\n\nevent: message\ndata: {note}\n\ndata: {answer}\n\n");
            return (status, extra, out);
        }
        extra.push(json_ct);
        (status, extra, answer.to_string())
    }
}

/// A header value as sent: the `=?base64?…?=` form decoded.
pub fn decode(v: &str) -> String {
    use base64::Engine;
    match v
        .strip_prefix("=?base64?")
        .and_then(|r| r.strip_suffix("?="))
    {
        Some(b) => base64::engine::general_purpose::STANDARD
            .decode(b)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default(),
        None => v.to_string(),
    }
}
