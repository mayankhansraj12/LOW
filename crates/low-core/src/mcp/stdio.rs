//! The stdio transport: a server process, one JSON-RPC message per line on its stdin and
//! stdout.
//!
//! - The reader matches answers to requests by id. A line that is not JSON is skipped and
//!   counted; after 100 of them the server is taken as broken. A line over 8 MiB ends
//!   the connection.
//! - stderr goes to a ring of the last 200 lines, shown in Settings, and is never an
//!   error by itself.
//! - A legacy server's `ping` is answered; any other request from it gets `-32601`. A
//!   modern server is never sent a response.
//! - A request given up (its time ran out, or it was cancelled) is followed by
//!   `notifications/cancelled`, and a late answer to it is dropped.
//! - [`Stdio::shutdown`]: close stdin, wait 2 s, SIGTERM the process group, wait 2 s,
//!   SIGKILL it.

use super::era::{CallError, CallOpts, Era, MAX_MESSAGE, Transport};
use super::jsonrpc::{self, Incoming};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, watch};

/// Lines of stderr kept.
pub const LOG_LINES: usize = 200;
/// Non-JSON stdout lines after which the server is taken as broken.
const JUNK_LIMIT: u32 = 100;

type Writer = Box<dyn AsyncWrite + Send + Unpin>;
type Answer = Result<Value, CallError>;

/// What the reader tells its owner.
pub type OnEvent = Arc<dyn Fn(StdioEvent) + Send + Sync>;

#[derive(Clone, Debug, PartialEq)]
pub enum StdioEvent {
    /// `notifications/tools/list_changed`.
    ToolsChanged,
    /// The server's stdout ended (it exited, or closed it), with why.
    Closed(String),
}

struct Shared {
    pending: Mutex<HashMap<u64, oneshot::Sender<Answer>>>,
    writer: tokio::sync::Mutex<Option<Writer>>,
    /// Why the connection ended; `None` while it is open.
    closed: Mutex<Option<String>>,
    closed_tx: watch::Sender<bool>,
    legacy: AtomicBool,
    junk: AtomicU32,
    on_event: OnEvent,
}

impl Shared {
    async fn write(&self, msg: &Value) -> Result<(), CallError> {
        let mut line = serde_json::to_string(msg).expect("a JSON value serialises");
        line.push('\n');
        let mut w = self.writer.lock().await;
        let Some(w) = w.as_mut() else {
            return Err(self.closed_error());
        };
        let r = async {
            w.write_all(line.as_bytes()).await?;
            w.flush().await
        }
        .await;
        r.map_err(|e| CallError::Closed(format!("could not write to the server: {e}")))
    }

    fn closed_error(&self) -> CallError {
        CallError::Closed(
            self.closed
                .lock()
                .unwrap()
                .clone()
                .unwrap_or_else(|| "the server is stopped".into()),
        )
    }

    fn close(&self, why: String) {
        {
            let mut c = self.closed.lock().unwrap();
            if c.is_some() {
                return;
            }
            *c = Some(why.clone());
        }
        let _ = self.closed_tx.send(true);
        for (_, tx) in self.pending.lock().unwrap().drain() {
            let _ = tx.send(Err(CallError::Closed(why.clone())));
        }
        (self.on_event)(StdioEvent::Closed(why));
    }
}

/// A connection to one server over a pair of byte streams: a child process's, or an
/// in-memory pair in tests.
pub struct Stdio {
    shared: Arc<Shared>,
    next_id: AtomicU64,
    child: Mutex<Option<tokio::process::Child>>,
    #[cfg_attr(not(unix), allow(dead_code))]
    pgid: Option<u32>,
}

/// Removes a request from the pending ones when its future ends or is dropped.
struct PendingGuard<'a> {
    shared: &'a Shared,
    id: u64,
}

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        self.shared.pending.lock().unwrap().remove(&self.id);
    }
}

impl Stdio {
    /// A connection over `read` (the server's stdout) and `write` (its stdin).
    pub fn over(
        read: impl AsyncRead + Send + Unpin + 'static,
        write: impl AsyncWrite + Send + Unpin + 'static,
        on_event: OnEvent,
    ) -> Arc<Stdio> {
        Arc::new(Self::build(read, write, on_event))
    }

    fn build(
        read: impl AsyncRead + Send + Unpin + 'static,
        write: impl AsyncWrite + Send + Unpin + 'static,
        on_event: OnEvent,
    ) -> Stdio {
        let (closed_tx, _) = watch::channel(false);
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            writer: tokio::sync::Mutex::new(Some(Box::new(write))),
            closed: Mutex::new(None),
            closed_tx,
            legacy: AtomicBool::new(true),
            junk: AtomicU32::new(0),
            on_event,
        });
        tokio::spawn(read_loop(BufReader::new(read), shared.clone()));
        Stdio {
            shared,
            next_id: AtomicU64::new(1),
            child: Mutex::new(None),
            pgid: None,
        }
    }

    /// Start `command` with `args` in `cwd`, with exactly the environment `env`.
    pub fn spawn(
        command: &str,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(String, String)],
        log: Arc<Mutex<VecDeque<String>>>,
        on_event: OnEvent,
    ) -> Result<Arc<Stdio>, String> {
        let mut cmd = tokio::process::Command::new(command);
        cmd.args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        let mut child = cmd.spawn().map_err(|e| {
            let path = env
                .iter()
                .find(|(k, _)| k == "PATH")
                .map_or("", |(_, v)| v.as_str());
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("could not start `{command}`: it is not on the PATH ({path})")
            } else {
                format!("could not start `{command}`: {e}")
            }
        })?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let stderr = child.stderr.take().expect("stderr is piped");
        let ring = log.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut r = ring.lock().unwrap();
                if r.len() == LOG_LINES {
                    r.pop_front();
                }
                r.push_back(line);
            }
        });
        let pgid = child.id();
        let mut s = Stdio::build(stdout, stdin, on_event);
        s.pgid = pgid;
        *s.child.get_mut().unwrap() = Some(child);
        Ok(Arc::new(s))
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.lock().unwrap().is_some()
    }

    /// Requests waiting for an answer.
    pub fn in_flight(&self) -> usize {
        self.shared.pending.lock().unwrap().len()
    }

    /// Stop the server: close its stdin, then SIGTERM and SIGKILL its process group if it
    /// does not exit.
    pub async fn shutdown(&self) {
        self.shared.writer.lock().await.take();
        let child = self.child.lock().unwrap().take();
        if let Some(mut child) = child {
            let wait = Duration::from_secs(2);
            if tokio::time::timeout(wait, child.wait()).await.is_err() {
                self.signal(false, &mut child);
                if tokio::time::timeout(wait, child.wait()).await.is_err() {
                    self.signal(true, &mut child);
                    let _ = child.wait().await;
                }
            }
        }
        self.shared.close("the server was stopped".into());
    }

    #[cfg(unix)]
    fn signal(&self, kill: bool, child: &mut tokio::process::Child) {
        match self.pgid {
            Some(pg) => {
                let sig = if kill { libc::SIGKILL } else { libc::SIGTERM };
                // SAFETY: killpg only sends a signal to the group the child leads.
                unsafe {
                    libc::killpg(pg as libc::pid_t, sig);
                }
            }
            None => {
                let _ = child.start_kill();
            }
        }
    }

    #[cfg(not(unix))]
    fn signal(&self, _kill: bool, child: &mut tokio::process::Child) {
        let _ = child.start_kill();
    }
}

async fn read_loop(mut r: BufReader<impl AsyncRead + Unpin>, shared: Arc<Shared>) {
    let mut buf = Vec::new();
    let why = loop {
        buf.clear();
        match read_line(&mut r, &mut buf, MAX_MESSAGE).await {
            Ok(None) => break "the server exited".to_string(),
            Ok(Some(false)) => break "the server sent a message over 8 MiB".to_string(),
            Err(e) => break format!("could not read from the server: {e}"),
            Ok(Some(true)) => {}
        }
        let text = String::from_utf8_lossy(&buf);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        let Some(msg) = serde_json::from_str::<Value>(text)
            .ok()
            .and_then(jsonrpc::parse)
        else {
            if shared.junk.fetch_add(1, Ordering::SeqCst) + 1 > JUNK_LIMIT {
                break format!(
                    "the server wrote more than {JUNK_LIMIT} lines on stdout that are not MCP messages"
                );
            }
            continue;
        };
        match msg {
            Incoming::Response { id, result } => {
                let tx = shared.pending.lock().unwrap().remove(&id);
                if let Some(tx) = tx {
                    let _ = tx.send(result.map_err(CallError::Rpc));
                }
            }
            Incoming::Stray(_) => {}
            Incoming::Notification { method, .. } => {
                if method == "notifications/tools/list_changed" {
                    (shared.on_event)(StdioEvent::ToolsChanged);
                }
            }
            Incoming::Request { id, method, .. } => {
                if shared.legacy.load(Ordering::SeqCst) {
                    let answer = if method == "ping" {
                        jsonrpc::response(&id, json!({}))
                    } else {
                        jsonrpc::error_response(&id, jsonrpc::METHOD_NOT_FOUND, "Method not found")
                    };
                    let _ = shared.write(&answer).await;
                }
            }
        }
    };
    shared.close(why);
}

/// Read one line into `buf` (without its newline). `Ok(None)` at the end of the stream,
/// `Ok(Some(false))` when it is longer than `limit` (the stream is then not usable).
async fn read_line(
    r: &mut (impl AsyncBufRead + Unpin),
    buf: &mut Vec<u8>,
    limit: usize,
) -> std::io::Result<Option<bool>> {
    loop {
        let chunk = r.fill_buf().await?;
        if chunk.is_empty() {
            return Ok(if buf.is_empty() { None } else { Some(true) });
        }
        match chunk.iter().position(|&b| b == b'\n') {
            Some(i) => {
                buf.extend_from_slice(&chunk[..i]);
                r.consume(i + 1);
                return Ok(Some(buf.len() <= limit));
            }
            None => {
                let n = chunk.len();
                buf.extend_from_slice(chunk);
                r.consume(n);
                if buf.len() > limit {
                    return Ok(Some(false));
                }
            }
        }
    }
}

#[async_trait]
impl Transport for Stdio {
    fn is_stdio(&self) -> bool {
        true
    }

    fn agreed(&self, era: Era, _version: &str) {
        self.shared
            .legacy
            .store(era == Era::Legacy, Ordering::SeqCst);
    }

    async fn request(
        &self,
        method: &str,
        params: Value,
        opts: CallOpts,
    ) -> Result<Value, CallError> {
        if self.is_closed() {
            return Err(self.shared.closed_error());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.shared.pending.lock().unwrap().insert(id, tx);
        let _guard = PendingGuard {
            shared: &self.shared,
            id,
        };
        self.shared
            .write(&jsonrpc::request(id, method, params))
            .await?;
        let cancel = opts.cancel.clone().unwrap_or_default();
        let gave_up = tokio::select! {
            r = rx => return r.unwrap_or_else(|_| Err(self.shared.closed_error())),
            () = tokio::time::sleep(opts.timeout) => CallError::Timeout,
            () = cancel.cancelled() => CallError::Cancelled,
        };
        if opts.cancellable {
            let reason = match gave_up {
                CallError::Timeout => "The request took too long",
                _ => "The user stopped the turn",
            };
            let _ = self
                .shared
                .write(&jsonrpc::notification(
                    "notifications/cancelled",
                    Some(json!({"requestId": id, "reason": reason})),
                ))
                .await;
        }
        Err(gave_up)
    }

    async fn notify(&self, method: &str, params: Option<Value>) -> Result<(), CallError> {
        self.shared
            .write(&jsonrpc::notification(method, params))
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

    /// A connection to an in-memory server: what LOW writes arrives as lines, and the test
    /// writes the server's lines.
    type TheirLines = tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>;
    type TheirWrite = tokio::io::WriteHalf<tokio::io::DuplexStream>;
    type Events = Arc<Mutex<Vec<StdioEvent>>>;

    fn pair() -> (Arc<Stdio>, TheirLines, TheirWrite, Events) {
        let (ours, theirs) = tokio::io::duplex(1 << 16);
        let (our_r, our_w) = tokio::io::split(ours);
        let (their_r, their_w) = tokio::io::split(theirs);
        let events = Arc::new(Mutex::new(Vec::new()));
        let ev = events.clone();
        let s = Stdio::over(our_r, our_w, Arc::new(move |e| ev.lock().unwrap().push(e)));
        (s, BufReader::new(their_r).lines(), their_w, events)
    }

    #[tokio::test]
    async fn answers_match_by_id_and_junk_is_skipped() {
        let (s, mut from_low, mut to_low, events) = pair();
        let call = tokio::spawn({
            let s = s.clone();
            async move {
                s.request(
                    "tools/list",
                    json!({}),
                    CallOpts::within(Duration::from_secs(5)),
                )
                .await
            }
        });
        let line = from_low.next_line().await.unwrap().unwrap();
        let req: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(req["method"], "tools/list");
        let id = req["id"].as_u64().unwrap();
        to_low
            .write_all(
                format!(
                    "starting up...\n{{\"jsonrpc\":\"2.0\",\"method\":\"notifications/tools/list_changed\"}}\n\
                     {{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{\"late\":true}}}}\n\
                     {{\"jsonrpc\":\"2.0\",\"id\":{id},\"result\":{{\"tools\":[]}}}}\n",
                    id + 100
                )
                .as_bytes(),
            )
            .await
            .unwrap();
        assert_eq!(call.await.unwrap().unwrap(), json!({"tools": []}));
        assert_eq!(events.lock().unwrap()[0], StdioEvent::ToolsChanged);
        assert_eq!(s.in_flight(), 0);
    }

    #[tokio::test]
    async fn a_timeout_sends_cancelled_and_drops_the_late_answer() {
        let (s, mut from_low, mut to_low, _) = pair();
        let r = s
            .request(
                "tools/call",
                json!({"name":"slow"}),
                CallOpts::within(Duration::from_millis(50)),
            )
            .await;
        assert_eq!(r, Err(CallError::Timeout));
        let req: Value =
            serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        let cancel: Value =
            serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(cancel["method"], "notifications/cancelled");
        assert_eq!(cancel["params"]["requestId"], req["id"]);
        assert!(cancel.get("id").is_none());
        let late = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{},\"result\":{{}}}}\n",
            req["id"]
        );
        to_low.write_all(late.as_bytes()).await.unwrap();
        // Cancelled by the user: the same notification, with its own reason.
        let token = tokio_util::sync::CancellationToken::new();
        let t = token.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            t.cancel();
        });
        let r = s
            .request(
                "tools/call",
                json!({}),
                CallOpts {
                    cancel: Some(token),
                    ..CallOpts::within(Duration::from_secs(10))
                },
            )
            .await;
        assert_eq!(r, Err(CallError::Cancelled));
        from_low.next_line().await.unwrap();
        let cancel: Value =
            serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(cancel["params"]["reason"], "The user stopped the turn");
    }

    #[tokio::test]
    async fn a_legacy_servers_ping_is_answered_and_a_modern_one_never_gets_a_response() {
        let (s, mut from_low, mut to_low, _) = pair();
        to_low
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"p1\",\"method\":\"ping\"}\n{\"jsonrpc\":\"2.0\",\"id\":\"p2\",\"method\":\"sampling/createMessage\",\"params\":{}}\n")
            .await
            .unwrap();
        let a: Value = serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(a, json!({"jsonrpc":"2.0","id":"p1","result":{}}));
        let b: Value = serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(b["error"]["code"], -32601);
        s.agreed(Era::Modern, "2026-07-28");
        to_low
            .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":\"p3\",\"method\":\"ping\"}\n")
            .await
            .unwrap();
        s.notify("notifications/x", None).await.unwrap();
        let c: Value = serde_json::from_str(&from_low.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(
            c["method"], "notifications/x",
            "no answer to the modern ping"
        );
    }

    #[tokio::test]
    async fn an_exit_fails_what_is_in_flight_and_too_much_junk_is_a_failure() {
        let (s, mut from_low, to_low, events) = pair();
        let call = tokio::spawn({
            let s = s.clone();
            async move {
                s.request(
                    "tools/call",
                    json!({}),
                    CallOpts::within(Duration::from_secs(5)),
                )
                .await
            }
        });
        from_low.next_line().await.unwrap();
        drop((from_low, to_low));
        assert!(matches!(call.await.unwrap(), Err(CallError::Closed(_))));
        assert!(matches!(events.lock().unwrap()[0], StdioEvent::Closed(_)));
        assert!(matches!(
            s.request("x", json!({}), CallOpts::within(Duration::from_secs(1)))
                .await,
            Err(CallError::Closed(_))
        ));

        let (s, _from_low, mut to_low, _) = pair();
        for _ in 0..101 {
            to_low.write_all(b"not json\n").await.unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(s.is_closed());
    }

    #[tokio::test]
    async fn long_lines_are_cut_off() {
        let mut r = BufReader::new(&b"0123456789\nab\n"[..]);
        let mut buf = Vec::new();
        assert_eq!(read_line(&mut r, &mut buf, 4).await.unwrap(), Some(false));
        let mut r = BufReader::new(&b"ab\ncd"[..]);
        buf.clear();
        assert_eq!(read_line(&mut r, &mut buf, 4).await.unwrap(), Some(true));
        assert_eq!(buf, b"ab");
        buf.clear();
        assert_eq!(read_line(&mut r, &mut buf, 4).await.unwrap(), Some(true));
        buf.clear();
        assert_eq!(read_line(&mut r, &mut buf, 4).await.unwrap(), None);
    }
}
