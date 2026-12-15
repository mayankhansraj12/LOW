//! A client for the host's protocol, for tests: the real server (`low_bridge::serve`) on
//! one end of a `tokio::io::duplex`, requests and replies matched by id, notifications
//! kept in arrival order, and a mirror of a session's cells that applies updates the way
//! `docs/bridge-protocol.md` section 9 says (written apart from the host's own code).

#![allow(dead_code)]

use low_bridge::wire::{Cell, CellKind, CellPatch, SessionState, SessionUpdate, TOOL_TEXT_TAIL};
use low_bridge::{BridgeConfig, MockScript};
use low_core::config::Paths;
use low_core::host::HostConfig;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

/// How long a test waits for any one message.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// A temporary `LOW_HOME`, removed when dropped.
pub struct Home {
    pub root: PathBuf,
    pub paths: Paths,
}

impl Home {
    pub fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("low-bridge-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // Canonical, so paths the host reports (it canonicalises projects) start with it.
        let root = low_types::fs::canonicalize(&root).unwrap();
        let r = root.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| r.join("home")), None);
        Self { root, paths }
    }

    /// Paths laid out the way a real home has them (`~/.config/low`, ...), under `root`,
    /// each written in the system's own form.
    pub fn like_a_mac(tag: &str) -> Self {
        let mut h = Self::new(tag);
        let under = |parts: &[&str]| parts.iter().fold(h.root.clone(), |p, part| p.join(part));
        h.paths = Paths {
            config: under(&[".config", "low"]),
            data: under(&[".local", "share", "low"]),
            state: under(&[".local", "state", "low"]),
            cache: under(&[".cache", "low"]),
        };
        h
    }

    /// A project folder (created) under the root.
    pub fn folder(&self, rel: &str) -> PathBuf {
        let p = self.root.join(rel);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    pub fn write(&self, rel: &str, text: &str) -> PathBuf {
        let p = self.root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, text).unwrap();
        p
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// `path` as a TOML string, for a config.toml a test writes: a Windows path's backslashes
/// would be escapes in a plain `"..."`.
pub fn toml_str(path: &Path) -> String {
    toml::Value::String(path.to_str().unwrap().into()).to_string()
}

/// Turns what a host wrote under a temporary home into what a recording made on a Mac with
/// its home at `demo` (`/Users/demo`) has.
pub struct Recorded {
    demo: String,
    /// The home as the host writes it: its path, and as LOW shows a path (`~/…`, when the
    /// temporary folder is under the user's home, as it is on Windows).
    forms: Vec<String>,
    /// The host writes paths with `\`: the rest of a path under the home takes `/`.
    windows: bool,
}

impl Recorded {
    pub fn new(root: &Path, demo: &str) -> Self {
        let mut forms = vec![root.display().to_string()];
        let shown = low_core::config::Paths::pretty(root);
        if !forms.contains(&shown) {
            forms.push(shown);
        }
        Self::with(forms, demo, cfg!(windows))
    }

    /// With the forms and the system given, so that a test on one system checks another's.
    pub fn with(forms: Vec<String>, demo: &str, windows: bool) -> Self {
        Self {
            demo: demo.into(),
            forms,
            windows,
        }
    }

    pub fn text(&self, s: &str) -> String {
        let mut s = s.to_string();
        for form in &self.forms {
            if s.contains(form.as_str()) {
                s = s.replace(form.as_str(), &self.demo);
            }
        }
        if !self.windows || !s.contains(&self.demo) {
            return s;
        }
        // Each path under the home runs to a space, a quote or a colon (`… config.toml:
        // TOML parse error`); a Windows path has no colon past its drive.
        let mut out = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(i) = rest.find(&self.demo) {
            let (head, tail) = rest.split_at(i + self.demo.len());
            out.push_str(head);
            let end = tail
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ':'))
                .unwrap_or(tail.len());
            out.push_str(&tail[..end].replace('\\', "/"));
            rest = &tail[end..];
        }
        out.push_str(rest);
        out
    }

    /// Every string in `v`, as [`Recorded::text`].
    pub fn value(&self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.text(s)),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.value(x)).collect()),
            Value::Object(o) => {
                Value::Object(o.iter().map(|(k, x)| (k.clone(), self.value(x))).collect())
            }
            other => other.clone(),
        }
    }
}

/// One message from the host and when it arrived.
#[derive(Clone, Debug)]
pub struct Got {
    pub at: Instant,
    pub msg: Value,
}

impl Got {
    pub fn method(&self) -> Option<&str> {
        self.msg.get("method").and_then(Value::as_str)
    }
}

pub struct Client {
    write: WriteHalf<DuplexStream>,
    rx: mpsc::UnboundedReceiver<Got>,
    /// Notifications not taken yet, in order.
    pub queue: VecDeque<Got>,
    /// Every line the host wrote, in order.
    pub log: Vec<Got>,
    next_id: u64,
    reading: watch::Sender<bool>,
    pub server: tokio::task::JoinHandle<anyhow::Result<()>>,
}

impl Client {
    /// Start a host with `script` as its model, `buffer` bytes of pipe between the two.
    pub fn start_with(paths: &Paths, script: MockScript, buffer: usize) -> Self {
        let cfg = BridgeConfig {
            host: HostConfig::new(paths.clone()),
            mock: Some(script),
        };
        Self::start_cfg(cfg, buffer)
    }

    pub fn start(home: &Home, script: MockScript) -> Self {
        Self::start_with(&home.paths, script, 1 << 20)
    }

    pub fn start_cfg(cfg: BridgeConfig, buffer: usize) -> Self {
        let (ours, theirs) = tokio::io::duplex(buffer);
        let (their_read, their_write) = tokio::io::split(theirs);
        let server = tokio::spawn(low_bridge::serve(cfg, their_read, their_write));
        let (our_read, write) = tokio::io::split(ours);
        let (tx, rx) = mpsc::unbounded_channel();
        let (reading, mut gate) = watch::channel(true);
        tokio::spawn(async move {
            let mut lines = BufReader::new(our_read).lines();
            loop {
                if gate.wait_for(|on| *on).await.is_err() {
                    return;
                }
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        let msg: Value = serde_json::from_str(&line).unwrap_or_else(|e| {
                            panic!("host wrote a line that is not JSON: {e}: {line}")
                        });
                        if tx
                            .send(Got {
                                at: Instant::now(),
                                msg,
                            })
                            .is_err()
                        {
                            return;
                        }
                    }
                    _ => return,
                }
            }
        });
        Self {
            write,
            rx,
            queue: VecDeque::new(),
            log: Vec::new(),
            next_id: 1,
            reading,
            server,
        }
    }

    /// Stop or resume reading the host's output (a stalled app).
    pub fn reading(&self, on: bool) {
        self.reading.send_replace(on);
    }

    pub async fn send_line(&mut self, line: &str) {
        self.write.write_all(line.as_bytes()).await.unwrap();
        self.write.write_all(b"\n").await.unwrap();
        self.write.flush().await.unwrap();
    }

    /// Send a request and return its id without waiting.
    pub async fn send(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send_as(id, method, params).await;
        id
    }

    /// Send a request with the given id (a recorded conversation's own numbering).
    pub async fn send_as(&mut self, id: u64, method: &str, params: Value) {
        self.next_id = self.next_id.max(id + 1);
        let line = json!({"id": id, "method": method, "params": params}).to_string();
        self.send_line(&line).await;
    }

    /// The next message, within `wait`.
    pub async fn next(&mut self, wait: Duration) -> Option<Got> {
        let got = tokio::time::timeout(wait, self.rx.recv()).await.ok()??;
        self.log.push(got.clone());
        Some(got)
    }

    /// Wait for the reply to `id`: `Ok(result)` or `Err(error)`. Notifications that arrive
    /// meanwhile are queued.
    pub async fn reply(&mut self, id: u64) -> Result<Value, Value> {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let got = self
                .next(left)
                .await
                .unwrap_or_else(|| panic!("no reply to request {id}"));
            if got.msg.get("id").and_then(Value::as_u64) == Some(id) {
                return match got.msg.get("result") {
                    Some(r) => Ok(r.clone()),
                    None => Err(got.msg["error"].clone()),
                };
            }
            if got.method().is_some() {
                self.queue.push_back(got);
            } else {
                panic!("a reply to a request not asked: {}", got.msg);
            }
        }
    }

    pub async fn call(&mut self, method: &str, params: Value) -> Result<Value, Value> {
        let id = self.send(method, params).await;
        self.reply(id).await
    }

    /// A request that must succeed.
    pub async fn ok(&mut self, method: &str, params: Value) -> Value {
        match self.call(method, params).await {
            Ok(v) => v,
            Err(e) => panic!("{method} failed: {e}"),
        }
    }

    /// A request that must fail; returns the error kind.
    pub async fn fails(&mut self, method: &str, params: Value) -> (String, String) {
        match self.call(method, params).await {
            Ok(v) => panic!("{method} answered {v}"),
            Err(e) => (
                e["kind"].as_str().unwrap().to_string(),
                e["message"].as_str().unwrap().to_string(),
            ),
        }
    }

    /// The next notification that satisfies `pred`, within `wait` (queued ones first);
    /// the ones skipped stay queued.
    pub async fn wait_for(&mut self, wait: Duration, pred: impl Fn(&Got) -> bool) -> Option<Got> {
        if let Some(i) = self.queue.iter().position(&pred) {
            return self.queue.remove(i);
        }
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let got = self.next(left).await?;
            if pred(&got) {
                return Some(got);
            }
            self.queue.push_back(got);
        }
    }

    /// Everything that arrives within `wait`, queued first.
    pub async fn drain(&mut self, wait: Duration) -> Vec<Got> {
        let mut out: Vec<Got> = self.queue.drain(..).collect();
        let deadline = Instant::now() + wait;
        while let Some(got) = self
            .next(deadline.saturating_duration_since(Instant::now()))
            .await
        {
            out.push(got);
        }
        out
    }

    /// Take the queued notifications of one method.
    pub fn take(&mut self, method: &str) -> Vec<Got> {
        let (mine, rest): (Vec<Got>, Vec<Got>) = self
            .queue
            .drain(..)
            .partition(|g| g.method() == Some(method));
        self.queue = rest.into();
        mine
    }

    pub async fn hello(&mut self) -> Value {
        self.ok(
            "hello",
            json!({"protocol": 1, "client": {"name": "test", "version": "0"}}),
        )
        .await
    }

    /// Add a project and open a new session in it: (project id, session id).
    pub async fn new_session(&mut self, folder: &Path) -> (String, String) {
        let p = self
            .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
            .await;
        let project = p["id"].as_str().unwrap().to_string();
        let s = self
            .ok(
                "session.open",
                json!({"new": {"project": project, "model": null}}),
            )
            .await;
        (project, s["id"].as_str().unwrap().to_string())
    }

    /// Attach with `window`, keeping a mirror of the session.
    pub async fn attach(&mut self, id: &str, window: u32) -> Mirror {
        let state = self
            .ok("session.attach", json!({"id": id, "window": window}))
            .await;
        Mirror::new(serde_json::from_value(state).unwrap())
    }

    /// Apply `session.update`s for `m`'s session until `done(m)` holds; returns how many
    /// updates it took.
    pub async fn follow(&mut self, m: &mut Mirror, done: impl Fn(&Mirror) -> bool) -> usize {
        let mut n = 0;
        while !done(m) {
            let id = m.state.id.0.clone();
            let got = self
                .wait_for(PATIENCE, |g| {
                    g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
                })
                .await
                .unwrap_or_else(|| {
                    panic!("no update for {id}; the mirror has {:#?}", m.state.cells)
                });
            m.apply(&serde_json::from_value(got.msg["params"].clone()).unwrap());
            n += 1;
        }
        n
    }

    pub async fn shutdown(mut self) {
        let _ = self.call("shutdown", json!({})).await;
        let _ = tokio::time::timeout(PATIENCE, self.server).await;
    }
}

/// The client's copy of one attached session.
#[derive(Clone, Debug)]
pub struct Mirror {
    pub state: SessionState,
    pub updates: usize,
}

impl Mirror {
    pub fn new(state: SessionState) -> Self {
        Self { state, updates: 0 }
    }

    pub fn cell(&self, index: u32) -> Option<&Cell> {
        self.state.cells.iter().find(|c| c.index == index)
    }

    pub fn last(&self) -> Option<&Cell> {
        self.state.cells.last()
    }

    pub fn kinds(&self) -> Vec<CellKind> {
        self.state.cells.iter().map(|c| c.kind).collect()
    }

    /// Apply one update as section 9.1 says.
    pub fn apply(&mut self, u: &SessionUpdate) {
        let s = &mut self.state;
        assert_eq!(u.seq, s.seq + 1, "updates arrive one by one: {u:?}");
        s.seq = u.seq;
        self.updates += 1;
        if let Some(n) = u.truncate {
            s.cells.retain(|c| c.index < n);
            s.total_cells = s.total_cells.min(n);
        }
        for p in &u.cells {
            match p {
                CellPatch::Put { cell } => {
                    if cell.index == s.total_cells {
                        s.cells.push(cell.clone());
                        s.total_cells += 1;
                    } else if let Some(c) = s.cells.iter_mut().find(|c| c.index == cell.index) {
                        *c = cell.clone();
                    } else {
                        assert!(cell.index < s.total_cells, "a put past the end: {cell:?}");
                    }
                }
                CellPatch::Append {
                    index,
                    version,
                    text,
                } => {
                    if let Some(c) = s.cells.iter_mut().find(|c| c.index == *index) {
                        c.text.push_str(text);
                        c.text_len += text.len() as u32;
                        if c.kind == CellKind::Tool && c.text.len() > TOOL_TEXT_TAIL {
                            let mut cut = c.text.len() - TOOL_TEXT_TAIL;
                            while !c.text.is_char_boundary(cut) {
                                cut += 1;
                            }
                            c.text.drain(..cut);
                        }
                        c.version = *version;
                    }
                }
                CellPatch::Blocks {
                    index,
                    version,
                    from,
                    blocks,
                    text_len,
                    streaming,
                } => {
                    if let Some(c) = s.cells.iter_mut().find(|c| c.index == *index) {
                        assert!(*from as usize <= c.blocks.len(), "blocks from past the end");
                        c.blocks.truncate(*from as usize);
                        c.blocks.extend(blocks.iter().cloned());
                        c.text_len = *text_len;
                        c.streaming = *streaming;
                        c.version = *version;
                    }
                }
                CellPatch::Meta {
                    index,
                    version,
                    streaming,
                    summary,
                    elapsed_ms,
                    lines,
                } => {
                    if let Some(c) = s.cells.iter_mut().find(|c| c.index == *index) {
                        c.streaming = *streaming;
                        if summary.is_some() {
                            c.summary = summary.clone();
                        }
                        if elapsed_ms.is_some() {
                            c.elapsed_ms = *elapsed_ms;
                        }
                        if lines.is_some() {
                            c.lines = *lines;
                        }
                        c.version = *version;
                    }
                }
            }
        }
        if let Some(st) = &u.status {
            s.status = st.clone();
        }
        if let Some(p) = &u.pending {
            s.pending = p.clone();
        }
        if let Some(t) = &u.todos {
            s.todos = t.clone();
        }
        if let Some(c) = &u.changes {
            s.changes = c.clone();
        }
        for p in u.processes.iter().flatten() {
            match s.processes.iter_mut().find(|q| q.node.id == p.node.id) {
                Some(q) => *q = p.clone(),
                None => s.processes.push(p.clone()),
            }
        }
    }

    /// The plain text of an assistant cell's blocks.
    pub fn plain(&self, index: u32) -> String {
        let c = self.cell(index).expect("cell");
        c.blocks
            .iter()
            .map(|b| b.spans.iter().map(|s| s.t.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
