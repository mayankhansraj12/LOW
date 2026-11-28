//! The running side of [`super::Manager`]: one [`Instance`] per server (by name and
//! [`Def::hash`]), shared by every session that uses it.
//!
//! - An instance starts its process (or HTTP session) only for a listing or a call, and
//!   stops it after `mcp.idle_minutes` without a call (3 in low-memory mode).
//! - An unexpected exit is restarted by the next call, at most 3 times in 5 minutes;
//!   calls in flight fail and are not retried.
//! - Each (re)connect lists the tools again in the background and rewrites the cache.
//! - [`Source`] is a session's [`ToolSource`]: the offered tools from the caches.

use super::McpEvent;
use super::config::{self, Def, Gate, SavedKey};
use super::era::{self, CallError, CallOpts, Era, Session, Transport};
use super::http::Http;
use super::jsonrpc;
use super::list::{self, Cache};
use super::specs::{self, Caps, Listed, Verdict};
use super::stdio::{Stdio, StdioEvent};
use super::tool::McpTool;
use crate::config::{Config, McpConfig, Paths};
use crate::secrets::{KeySource, Keys};
use crate::tools::{Profile, Tool, ToolSet, ToolSource};
use async_trait::async_trait;
use low_types::{
    Level, McpCounts, McpKeySource, McpProfile, McpServerInfo, McpState, McpToolInfo, McpTransport,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// Restarts after unexpected exits allowed in [`CRASH_WINDOW`].
const MAX_RESTARTS: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(300);
/// A failed start is not tried again by the first turn of an epoch for this long
/// (Refresh and calls still try).
const RETRY_AFTER: Duration = Duration::from_secs(300);

/// What every instance of a manager shares.
pub(crate) struct Ctx {
    pub paths: Paths,
    pub keys: Keys,
    pub events: tokio::sync::broadcast::Sender<McpEvent>,
    /// Bumped whenever a tool list changes.
    pub stamp: AtomicU64,
    /// How long a server may go without a call before it is stopped.
    pub idle: Mutex<Duration>,
    pub instances: Mutex<HashMap<String, Arc<Instance>>>,
}

impl Ctx {
    pub fn changed(&self) {
        let _ = self.events.send(McpEvent::Changed);
    }

    pub fn idle(&self) -> Duration {
        *self.idle.lock().unwrap()
    }

    /// Note `cfg`'s idle time (3 minutes in low-memory mode).
    pub fn configure(&self, cfg: &Config) {
        let minutes = if cfg.app.low_memory == crate::config::LowMemory::On {
            3
        } else {
            cfg.mcp.idle_minutes.max(1)
        };
        let mut idle = self.idle.lock().unwrap();
        // A shorter time set by a test stays.
        if *idle >= Duration::from_secs(60) {
            *idle = Duration::from_secs(u64::from(minutes) * 60);
        }
    }

    /// The instance for `def`, made on first use.
    pub fn instance(self: &Arc<Self>, def: &Def) -> Arc<Instance> {
        let id = format!("{}-{}", def.name, def.hash());
        let mut all = self.instances.lock().unwrap();
        all.entry(id)
            .or_insert_with(|| {
                let cache_file = list::cache_file(&self.paths.cache, &def.name, &def.hash());
                let ctx = self.clone();
                Arc::new_cyclic(|me| Instance {
                    ctx,
                    name: def.name.clone(),
                    cache_file,
                    st: Mutex::new(St::default()),
                    start_lock: tokio::sync::Mutex::new(()),
                    log: Arc::default(),
                    me: me.clone(),
                })
            })
            .clone()
    }
}

/// A live connection.
pub(crate) struct Conn {
    transport: Arc<dyn Transport>,
    stdio: Option<Arc<Stdio>>,
    http: Option<Arc<Http>>,
    session: Session,
    generation: u64,
}

impl Conn {
    fn closed(&self) -> bool {
        self.stdio.as_ref().is_some_and(|s| s.is_closed())
    }

    async fn stop(&self) {
        if let Some(s) = &self.stdio {
            s.shutdown().await;
        }
        if let Some(h) = &self.http {
            h.shutdown().await;
        }
    }
}

#[derive(Default)]
struct St {
    /// The cache file as last read or written (`None`: not read yet).
    cache: Option<Option<Cache>>,
    conn: Option<Arc<Conn>>,
    starting: bool,
    /// The last start's failure: the state it gives, its words, and when.
    failure: Option<(McpState, String, Instant)>,
    /// The process ended by itself, and why (shown until the next start).
    exited: Option<String>,
    crashes: VecDeque<Instant>,
    last_used: Option<Instant>,
    generation: u64,
    calls: usize,
    /// The server's config as last used, for listing again in the background.
    def: Option<Def>,
}

/// Why a start failed.
#[derive(Clone, Debug)]
pub(crate) struct Failure {
    pub state: McpState,
    pub message: String,
    pub cancelled: bool,
}

impl Failure {
    fn failed(message: impl Into<String>) -> Failure {
        Failure {
            state: McpState::Failed,
            message: message.into(),
            cancelled: false,
        }
    }

    fn call_error(self) -> CallError {
        if self.cancelled {
            CallError::Cancelled
        } else {
            CallError::Closed(format!("the server did not start: {}", self.message))
        }
    }
}

/// Where a server's key comes from, and the key.
pub(crate) struct KeyInfo {
    pub source: McpKeySource,
    pub key: Option<String>,
    /// A saved key bound to another origin or command.
    pub elsewhere: Option<String>,
}

/// One server, shared by the sessions that use it.
pub struct Instance {
    ctx: Arc<Ctx>,
    pub(crate) name: String,
    cache_file: PathBuf,
    st: Mutex<St>,
    start_lock: tokio::sync::Mutex<()>,
    log: Arc<Mutex<VecDeque<String>>>,
    me: Weak<Instance>,
}

/// Counts a call in flight while it lives.
struct CallGuard<'a>(&'a Instance);

impl Drop for CallGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.0.st.lock().unwrap();
        st.calls -= 1;
        st.last_used = Some(Instant::now());
    }
}

impl Instance {
    /// The cached tool list (read from disk once).
    pub(crate) fn cache(&self) -> Option<Cache> {
        let mut st = self.st.lock().unwrap();
        if st.cache.is_none() {
            st.cache = Some(list::read_cache(&self.cache_file));
        }
        st.cache.clone().flatten()
    }

    pub(crate) fn running(&self) -> bool {
        self.st
            .lock()
            .unwrap()
            .conn
            .as_ref()
            .is_some_and(|c| !c.closed())
    }

    /// The state as the host knows it now; reading it starts nothing.
    pub(crate) fn state(&self) -> (McpState, Option<String>) {
        let has_cache = self.cache().is_some();
        let st = self.st.lock().unwrap();
        if st.starting {
            return (McpState::Starting, None);
        }
        if st.conn.as_ref().is_some_and(|c| !c.closed()) {
            return (McpState::Running, None);
        }
        if let Some((state, why, _)) = &st.failure {
            return (*state, Some(why.clone()));
        }
        let state = if has_cache {
            McpState::Listed
        } else {
            McpState::NeverListed
        };
        (state, st.exited.clone())
    }

    /// The server has never been listed, and its last start did not just fail.
    pub(crate) fn wants_listing(&self) -> bool {
        if self.cache().is_some() {
            return false;
        }
        let st = self.st.lock().unwrap();
        !st.starting
            && st
                .failure
                .as_ref()
                .is_none_or(|(_, _, at)| at.elapsed() >= RETRY_AFTER)
    }

    pub(crate) fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().iter().cloned().collect()
    }

    /// The key for `def`: `key_env` in LOW's environment first, then the saved one when it
    /// was saved for this server's address or command.
    pub(crate) fn key(&self, def: &Def) -> KeyInfo {
        if let Some(var) = &def.server.key_env
            && let Ok(v) = std::env::var(var)
            && !v.trim().is_empty()
        {
            return KeyInfo {
                source: McpKeySource::Env,
                key: Some(v.trim().to_string()),
                elsewhere: None,
            };
        }
        let saved = self.ctx.keys.secret_get(&config::key_name(&def.name));
        let mut elsewhere = None;
        for (value, from) in saved {
            let Ok(k) = serde_json::from_str::<SavedKey>(&value) else {
                continue;
            };
            if k.bound == def.key_binding() {
                return KeyInfo {
                    source: match from {
                        KeySource::File => McpKeySource::File,
                        _ => McpKeySource::Keychain,
                    },
                    key: Some(k.key),
                    elsewhere: None,
                };
            }
            elsewhere.get_or_insert(k.bound);
        }
        KeyInfo {
            source: if def.expects_key() || elsewhere.is_some() {
                McpKeySource::Missing
            } else {
                McpKeySource::None
            },
            key: None,
            elsewhere,
        }
    }

    /// Forget the start failures and exits (Refresh).
    pub(crate) fn reset(&self) {
        let mut st = self.st.lock().unwrap();
        st.failure = None;
        st.exited = None;
        st.crashes.clear();
    }

    /// Forget the cache (the key changed: the list may differ by key).
    pub(crate) fn forget_cache(&self) {
        let _ = std::fs::remove_file(&self.cache_file);
        let mut st = self.st.lock().unwrap();
        if st.cache.as_ref().is_some_and(Option::is_some) {
            self.ctx.stamp.fetch_add(1, Ordering::SeqCst);
        }
        st.cache = Some(None);
        st.failure = None;
    }

    /// The live connection, started when there is none.
    async fn conn(
        &self,
        def: &Def,
        cancel: &CancellationToken,
    ) -> Result<(Arc<Conn>, bool), Failure> {
        if let Some(c) = self.live() {
            return Ok((c, false));
        }
        let _one = self.start_lock.lock().await;
        if let Some(c) = self.live() {
            return Ok((c, false));
        }
        let generation = {
            let mut st = self.st.lock().unwrap();
            let now = Instant::now();
            while st
                .crashes
                .front()
                .is_some_and(|t| now.duration_since(*t) > CRASH_WINDOW)
            {
                st.crashes.pop_front();
            }
            if st.crashes.len() > MAX_RESTARTS {
                let f = Failure::failed(format!(
                    "the server stopped unexpectedly {} times in 5 minutes; use Refresh tools to start it again",
                    st.crashes.len()
                ));
                st.failure = Some((f.state, f.message.clone(), now));
                return Err(f);
            }
            st.starting = true;
            st.generation += 1;
            st.def = Some(def.clone());
            st.generation
        };
        self.ctx.changed();
        let r = self.start(def, generation, cancel).await;
        {
            let mut st = self.st.lock().unwrap();
            st.starting = false;
            match &r {
                Ok(c) => {
                    st.conn = Some(c.clone());
                    st.failure = None;
                    st.exited = None;
                    st.last_used = Some(Instant::now());
                }
                Err(f) if !f.cancelled => {
                    st.failure = Some((f.state, f.message.clone(), Instant::now()));
                }
                Err(_) => {}
            }
        }
        self.ctx.changed();
        let c = r?;
        self.watch_idle(generation);
        Ok((c, true))
    }

    fn live(&self) -> Option<Arc<Conn>> {
        let st = self.st.lock().unwrap();
        st.conn.clone().filter(|c| !c.closed())
    }

    fn on_event(&self, generation: u64, ev: StdioEvent) {
        match ev {
            StdioEvent::ToolsChanged => {
                if let Some(me) = self.me.upgrade() {
                    tokio::spawn(async move { me.relist().await });
                }
            }
            StdioEvent::Closed(why) => {
                let mut st = self.st.lock().unwrap();
                if st.conn.as_ref().is_some_and(|c| c.generation == generation) {
                    st.conn = None;
                    st.crashes.push_back(Instant::now());
                    st.exited = Some(format!("{why}; it starts again at the next call"));
                    drop(st);
                    self.ctx.changed();
                }
            }
        }
    }

    async fn start(
        &self,
        def: &Def,
        generation: u64,
        cancel: &CancellationToken,
    ) -> Result<Arc<Conn>, Failure> {
        def.check().map_err(Failure::failed)?;
        let key = self.key(def);
        if key.key.is_none() && (def.expects_key() || key.elsewhere.is_some()) {
            let why = match &key.elsewhere {
                Some(other) => format!("the saved key was for {other}"),
                None => "it needs a key: use Set key, or `low mcp key`".into(),
            };
            return Err(Failure {
                state: McpState::NeedsKey,
                message: why,
                cancelled: false,
            });
        }
        let weak = self.me.clone();
        let on_event: super::stdio::OnEvent = Arc::new(move |ev| {
            if let Some(me) = weak.upgrade() {
                me.on_event(generation, ev);
            }
        });
        let s = &def.server;
        let (transport, stdio, http): (Arc<dyn Transport>, _, _) = match def.transport() {
            McpTransport::Stdio => {
                let command = s.command.clone().unwrap_or_default();
                let env = config::child_env(def, key.key.as_deref(), std::env::vars());
                self.log.lock().unwrap().clear();
                let p = Stdio::spawn(
                    &command,
                    &s.args,
                    &def.cwd,
                    &env,
                    self.log.clone(),
                    on_event,
                )
                .map_err(Failure::failed)?;
                (p.clone(), Some(p), None)
            }
            McpTransport::Http => {
                let mut headers: Vec<(String, String)> = s
                    .headers
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if let Some(k) = &key.key {
                    match &s.key_header {
                        Some(h) => headers.push((h.clone(), k.clone())),
                        None => headers.push(("Authorization".into(), format!("Bearer {k}"))),
                    }
                }
                let h = Arc::new(Http::new(
                    s.url.as_deref().unwrap_or_default(),
                    headers,
                    on_event,
                ));
                (h.clone(), None, Some(h))
            }
        };
        let known = match &s.protocol {
            Some(v) if v == jsonrpc::MODERN => Some((Era::Modern, v.clone())),
            Some(v) => Some((Era::Legacy, v.clone())),
            None => self.cache().map(|c| (c.era, c.protocol)),
        };
        let start = Duration::from_secs(u64::from(s.start_timeout_secs));
        match era::connect(transport.as_ref(), known, start, cancel).await {
            Ok(agreed) => Ok(Arc::new(Conn {
                transport,
                stdio,
                http,
                session: Session { agreed },
                generation,
            })),
            Err(e) => {
                if let Some(p) = &stdio {
                    p.shutdown().await;
                }
                Err(match e {
                    CallError::Cancelled => Failure {
                        state: McpState::Failed,
                        message: "cancelled".into(),
                        cancelled: true,
                    },
                    CallError::Auth { oauth: true, .. } => Failure {
                        state: McpState::NeedsOauth,
                        message: e.to_string(),
                        cancelled: false,
                    },
                    CallError::Auth { .. } => Failure {
                        state: McpState::NeedsKey,
                        message: e.to_string(),
                        cancelled: false,
                    },
                    CallError::Timeout => Failure::failed(format!(
                        "it did not answer within {} s",
                        s.start_timeout_secs
                    )),
                    e => Failure::failed(e.to_string()),
                })
            }
        }
    }

    /// Stop the connection `generation` (or any, with `None`) if it is still the live one.
    pub(crate) async fn stop(&self, generation: Option<u64>) {
        let conn = {
            let mut st = self.st.lock().unwrap();
            match &st.conn {
                Some(c) if generation.is_none_or(|g| g == c.generation) => st.conn.take(),
                _ => None,
            }
        };
        if let Some(c) = conn {
            c.stop().await;
            self.ctx.changed();
        }
    }

    fn watch_idle(&self, generation: u64) {
        let weak = self.me.clone();
        tokio::spawn(async move {
            loop {
                let Some(me) = weak.upgrade() else { return };
                let idle = me.ctx.idle();
                drop(me);
                tokio::time::sleep((idle / 4).max(Duration::from_millis(20))).await;
                let Some(me) = weak.upgrade() else { return };
                let (live, calls, last) = {
                    let st = me.st.lock().unwrap();
                    (
                        st.conn.as_ref().is_some_and(|c| c.generation == generation),
                        st.calls,
                        st.last_used,
                    )
                };
                if !live {
                    return;
                }
                if calls == 0 && last.is_none_or(|t| t.elapsed() >= idle) {
                    me.stop(Some(generation)).await;
                    return;
                }
            }
        });
    }

    /// Start the server if needed and list its tools; the cache is rewritten.
    pub(crate) async fn list(
        &self,
        def: &Def,
        cancel: &CancellationToken,
    ) -> Result<Cache, Failure> {
        let (conn, _) = self.conn(def, cancel).await?;
        let timeout = Duration::from_secs(u64::from(def.server.timeout_secs));
        let fetched =
            match list::fetch(conn.transport.as_ref(), &conn.session, timeout, cancel).await {
                Err(CallError::SessionGone) => {
                    self.stop(Some(conn.generation)).await;
                    let (conn, _) = self.conn(def, cancel).await?;
                    list::fetch(conn.transport.as_ref(), &conn.session, timeout, cancel)
                        .await
                        .map(|r| (r, conn))
                }
                r => r.map(|r| (r, conn)),
            };
        let ((tools, ttl), conn) = match fetched {
            Ok(x) => x,
            Err(CallError::Cancelled) => {
                return Err(Failure {
                    state: McpState::Failed,
                    message: "cancelled".into(),
                    cancelled: true,
                });
            }
            Err(e) => {
                let f = Failure::failed(format!("listing its tools failed: {e}"));
                self.st.lock().unwrap().failure =
                    Some((f.state, f.message.clone(), Instant::now()));
                self.ctx.changed();
                return Err(f);
            }
        };
        if def.transport() == McpTransport::Http {
            for t in &tools {
                if let Some(schema) = t.get("inputSchema")
                    && let Err(why) = super::headers::param_headers(schema)
                {
                    tracing::warn!(
                        "MCP server {}: tool {} is left out: {why}",
                        def.name,
                        t["name"].as_str().unwrap_or_default()
                    );
                }
            }
        }
        let a = &conn.session.agreed;
        let cache = Cache {
            v: config::CACHE_VERSION,
            server: def.name.clone(),
            fetched: jiff::Timestamp::from_second(jiff::Timestamp::now().as_second())
                .unwrap_or_else(|_| jiff::Timestamp::now())
                .to_string(),
            era: a.era,
            protocol: a.version.clone(),
            server_info: a.server.clone(),
            list_changed: a.list_changed,
            ttl_ms: ttl.or(a.ttl_ms),
            tools,
        };
        if let Err(e) = list::write_cache(&self.cache_file, &cache) {
            tracing::warn!("could not save MCP server {}'s tool list: {e}", def.name);
        }
        let changed = {
            let mut st = self.st.lock().unwrap();
            let before = st.cache.clone().flatten().map(|c| c.tools);
            st.cache = Some(Some(cache.clone()));
            st.failure = None;
            before.as_ref() != Some(&cache.tools)
        };
        if changed {
            self.ctx.stamp.fetch_add(1, Ordering::SeqCst);
        }
        self.ctx.changed();
        Ok(cache)
    }

    /// List again in the background (a reconnect, or the server said its tools changed).
    async fn relist(&self) {
        let def = self.st.lock().unwrap().def.clone();
        if let Some(def) = def {
            let _ = self.list(&def, &CancellationToken::new()).await;
        }
    }

    /// Call `tool` with `args`: the server is started when it is not running. A
    /// `HeaderMismatch` lists the tools again and tries once more; nothing else is retried.
    pub(crate) async fn call(
        &self,
        def: &Def,
        tool: &str,
        args: Value,
        headers: Vec<(String, String)>,
        cancel: &CancellationToken,
    ) -> Result<Value, CallError> {
        {
            let mut st = self.st.lock().unwrap();
            st.calls += 1;
            st.last_used = Some(Instant::now());
        }
        let _guard = CallGuard(self);
        let args = if args.is_object() { args } else { json!({}) };
        let (conn, fresh) = self.conn(def, cancel).await.map_err(Failure::call_error)?;
        if fresh
            && self.cache().is_some()
            && let Some(me) = self.me.upgrade()
        {
            tokio::spawn(async move { me.relist().await });
        }
        let timeout = Duration::from_secs(u64::from(def.server.timeout_secs.clamp(1, 600)));
        let send = |conn: Arc<Conn>, headers: Vec<(String, String)>| {
            let params = json!({"name": tool, "arguments": args});
            let opts = CallOpts {
                timeout,
                cancel: Some(cancel.clone()),
                headers,
                cancellable: true,
            };
            async move {
                conn.session
                    .call(conn.transport.as_ref(), "tools/call", params, opts)
                    .await
            }
        };
        match send(conn.clone(), headers).await {
            Err(CallError::Rpc(e)) if e.code == jsonrpc::HEADER_MISMATCH => {
                let cache = self.list(def, cancel).await.map_err(Failure::call_error)?;
                let headers = cache
                    .tools
                    .iter()
                    .find(|t| t["name"] == tool)
                    .and_then(|t| super::headers::param_headers(&t["inputSchema"]).ok())
                    .map(|h| super::headers::param_values(&h, &args))
                    .unwrap_or_default();
                let conn = self.live().unwrap_or(conn);
                send(conn, headers).await
            }
            Err(CallError::SessionGone) => {
                self.stop(Some(conn.generation)).await;
                Err(CallError::Closed(
                    "the server ended the session; the call was not repeated".into(),
                ))
            }
            r => r,
        }
    }
}

/// The servers a session uses that apply: enabled and valid, by name.
pub(crate) fn usable(defs: Vec<Def>) -> Vec<Def> {
    let mut v: Vec<Def> = defs
        .into_iter()
        .filter(|d| d.server.enabled && d.check().is_ok())
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

/// One tool of one server, as offered (or not) to each profile.
pub(crate) struct Offer {
    pub server: usize,
    pub raw: Value,
    pub exposed: String,
    pub full: Verdict,
    pub lean: Verdict,
}

/// What a set of servers offers: every tool of each, in order, with its verdict for each
/// profile under `mcp`'s caps. Built-in names are taken.
pub(crate) fn offers(
    defs: &[Def],
    caches: &[Option<Cache>],
    mcp: &McpConfig,
) -> (Vec<Offer>, McpCounts) {
    let builtin: Vec<String> = crate::tools::registry()
        .iter()
        .map(|t| t.name().to_string())
        .chain(["task".to_string()])
        .collect();
    let taken: Vec<&str> = builtin.iter().map(String::as_str).collect();
    let mut pairs = Vec::new();
    let mut raws = Vec::new();
    let mut rejected = Vec::new();
    for (i, (def, cache)) in defs.iter().zip(caches).enumerate() {
        let Some(cache) = cache else { continue };
        for raw in &cache.tools {
            let name = raw["name"].as_str().unwrap_or_default();
            pairs.push((def.name.as_str(), name));
            raws.push((i, raw.clone()));
            let filtered = (!def.server.tools.is_empty()
                && !def
                    .server
                    .tools
                    .iter()
                    .any(|g| crate::permissions::wildcard(g, name)))
                || def
                    .server
                    .exclude
                    .iter()
                    .any(|g| crate::permissions::wildcard(g, name));
            let why = if filtered {
                Some("left out by the server's `tools` or `exclude`".to_string())
            } else if def.transport() == McpTransport::Http {
                raw.get("inputSchema")
                    .and_then(|s| super::headers::param_headers(s).err())
            } else {
                None
            };
            rejected.push(why);
        }
    }
    let names = list::exposed_names(&pairs, &taken);
    let listed: Vec<Listed> = raws
        .iter()
        .zip(&names)
        .zip(&rejected)
        .map(|(((_, raw), exposed), why)| Listed {
            raw,
            exposed,
            rejected: why.clone(),
        })
        .collect();
    let (full, full_tokens) = specs::select(
        &listed,
        Profile::Full,
        Caps {
            tools: mcp.max_tools_full,
            tokens: mcp.max_tokens_full,
        },
    );
    let (lean, lean_tokens) = specs::select(
        &listed,
        Profile::Lean,
        Caps {
            tools: mcp.max_tools_lean,
            tokens: mcp.max_tokens_lean,
        },
    );
    let offers = raws
        .into_iter()
        .zip(names)
        .zip(full.into_iter().zip(lean))
        .map(|(((server, raw), exposed), (full, lean))| Offer {
            server,
            raw,
            exposed,
            full,
            lean,
        })
        .collect();
    (
        offers,
        McpCounts {
            full: full_tokens,
            lean: lean_tokens,
        },
    )
}

/// A session's MCP tools.
pub(crate) struct Source {
    pub ctx: Arc<Ctx>,
    pub defs: Vec<Def>,
    pub instances: Vec<Arc<Instance>>,
    pub mcp: McpConfig,
}

#[async_trait]
impl ToolSource for Source {
    fn tools(&self, profile: Profile) -> ToolSet {
        let stamp = self.stamp();
        let caches: Vec<Option<Cache>> = self.instances.iter().map(|i| i.cache()).collect();
        let (offers, _) = offers(&self.defs, &caches, &self.mcp);
        let tools = offers
            .into_iter()
            .filter_map(|o| {
                let spec = match (profile, o.full, o.lean) {
                    (Profile::Full, Verdict::Offered(s), _) => s,
                    (Profile::Lean, _, Verdict::Offered(s)) => s,
                    _ => return None,
                };
                let def = &self.defs[o.server];
                let params = if def.transport() == McpTransport::Http {
                    super::headers::param_headers(&o.raw["inputSchema"]).unwrap_or_default()
                } else {
                    Vec::new()
                };
                Some(Arc::new(McpTool {
                    server: def.name.clone(),
                    tool: o.raw["name"].as_str().unwrap_or_default().to_string(),
                    spec,
                    params,
                    def: def.clone(),
                    inst: self.instances[o.server].clone(),
                }) as Arc<dyn Tool>)
            })
            .collect();
        ToolSet { tools, stamp }
    }

    fn stamp(&self) -> u64 {
        self.ctx.stamp.load(Ordering::SeqCst)
    }

    fn wants_listing(&self) -> bool {
        self.instances.iter().any(|i| i.wants_listing())
    }

    async fn list(&self, cancel: &CancellationToken) -> Vec<(Level, String)> {
        let jobs = self
            .defs
            .iter()
            .zip(&self.instances)
            .filter(|(_, i)| i.wants_listing())
            .map(|(def, inst)| async move {
                let bound = Duration::from_secs(u64::from(def.server.start_timeout_secs));
                match tokio::time::timeout(bound, inst.list(def, cancel)).await {
                    Ok(Ok(_)) => None,
                    Ok(Err(f)) if f.cancelled => None,
                    Ok(Err(f)) => Some((
                        Level::Warn,
                        format!("MCP server `{}` did not start: {}", def.name, f.message),
                    )),
                    Err(_) => {
                        inst.stop(None).await;
                        let why = format!(
                            "it did not answer within {} s",
                            def.server.start_timeout_secs
                        );
                        inst.st.lock().unwrap().failure =
                            Some((McpState::Failed, why.clone(), Instant::now()));
                        inst.ctx.changed();
                        Some((
                            Level::Warn,
                            format!("MCP server `{}` did not start: {why}", def.name),
                        ))
                    }
                }
            });
        futures_util::future::join_all(jobs)
            .await
            .into_iter()
            .flatten()
            .collect()
    }
}

/// Settings' line for each server of `entries`.
pub(crate) fn infos(ctx: &Arc<Ctx>, cfg: &Config, entries: Vec<(Def, Gate)>) -> Vec<McpServerInfo> {
    // The tools counted as a session would offer them: the usable servers, by name.
    let usable_defs = usable(
        entries
            .iter()
            .filter(|(_, g)| *g == Gate::Usable)
            .map(|(d, _)| d.clone())
            .collect(),
    );
    let instances: Vec<Arc<Instance>> = usable_defs.iter().map(|d| ctx.instance(d)).collect();
    let caches: Vec<Option<Cache>> = instances.iter().map(|i| i.cache()).collect();
    let (offers, _) = offers(&usable_defs, &caches, &cfg.mcp);
    let mut out = Vec::new();
    for (def, gate) in entries {
        let inst = ctx.instance(&def);
        let cache = inst.cache();
        let mut key = inst.key(&def);
        if gate != Gate::Usable {
            // Never used: whatever is saved under the name is another server's.
            key = KeyInfo {
                source: McpKeySource::None,
                key: None,
                elsewhere: None,
            };
        }
        let at = usable_defs
            .iter()
            .position(|d| d.name == def.name && gate == Gate::Usable);
        let mut info = McpServerInfo {
            name: def.name.clone(),
            scope: def.scope,
            transport: def.transport(),
            target: def.target(),
            enabled: def.server.enabled,
            key: key.source,
            log: inst.log(),
            ..Default::default()
        };
        if let Some(c) = &cache {
            info.protocol = Some(c.protocol.clone());
            info.server = c.server_info.clone();
            info.listed = c.listed_local();
        }
        let (state, error) = match (&gate, def.check()) {
            (Gate::Shadowed, _) => (McpState::Shadowed, None),
            (Gate::NeedsTrust(why), _) => (McpState::NeedsTrust, Some(why.clone())),
            (_, Err(why)) => (McpState::Failed, Some(why)),
            _ if !def.server.enabled => (McpState::Disabled, None),
            _ => {
                let (s, e) = inst.state();
                match (s, &key.elsewhere) {
                    (McpState::NeverListed | McpState::Listed, Some(other))
                        if key.key.is_none() =>
                    {
                        (
                            McpState::NeedsKey,
                            Some(format!("the saved key was for {other}")),
                        )
                    }
                    (McpState::NeverListed | McpState::Listed, None)
                        if key.source == McpKeySource::Missing =>
                    {
                        (McpState::NeedsKey, e)
                    }
                    _ => (s, e),
                }
            }
        };
        info.state = state;
        info.error = error.or_else(|| def.secret_warning());
        if let Some(c) = &cache {
            info.tools_total = c.tools.len() as u32;
            let mine: Vec<&Offer> = match at {
                Some(i) => offers.iter().filter(|o| o.server == i).collect(),
                None => Vec::new(),
            };
            let mut spec_tokens = McpCounts::default();
            for (n, raw) in c.tools.iter().enumerate() {
                let name = raw["name"].as_str().unwrap_or_default().to_string();
                let offer = mine.get(n);
                let mut t = McpToolInfo {
                    name: name.clone(),
                    exposed: offer.map_or_else(
                        || list::exposed_names(&[(&def.name, &name)], &[])[0].clone(),
                        |o| o.exposed.clone(),
                    ),
                    title: raw["title"].as_str().map(str::to_string),
                    description: raw["description"].as_str().map(|d| specs::sentence(d, 300)),
                    hints: specs::hints(raw),
                    ..Default::default()
                };
                if let Some(o) = offer {
                    for (profile, v, count, tokens) in [
                        (
                            McpProfile::Full,
                            &o.full,
                            &mut info.offered.full,
                            &mut spec_tokens.full,
                        ),
                        (
                            McpProfile::Lean,
                            &o.lean,
                            &mut info.offered.lean,
                            &mut spec_tokens.lean,
                        ),
                    ] {
                        match v {
                            Verdict::Offered(spec) => {
                                t.offered.push(profile);
                                *count += 1;
                                *tokens += specs::spec_tokens(spec);
                            }
                            Verdict::Rejected(why) => t.rejected = Some(why.clone()),
                            Verdict::Cap => {}
                        }
                    }
                } else if raw.get("inputSchema").and_then(|s| s.get("type"))
                    != Some(&json!("object"))
                {
                    t.rejected = Some("input schema is not an object".into());
                }
                info.tools.push(t);
            }
            info.spec_tokens = spec_tokens;
        }
        out.push(info);
    }
    out
}
