//! `low host --mock <file>`: a scripted model instead of a real one, for the app's
//! self-test and the Swift integration tests. Package R1 defines the file format and
//! installs it as the host's `TargetFactory`.
//!
//! # The script
//!
//! Either one JSON document, `{"models": [...], "replies": [...]}` (both lists optional;
//! a reply may be a string), or JSON lines, described here: empty lines and lines starting
//! with `#` are skipped, and a line with a `model` member describes a model sessions can
//! open:
//!
//! ```text
//! {"model": "local/granite-4.2-3b", "window": 32768, "server": {"port": 41231}}
//! {"model": "local/slow-27b", "open_delay_ms": 60000}
//! {"model": "anthropic/claude-sonnet-5", "error": "no API key for anthropic"}
//! ```
//!
//! `window` (default 32768), `read_tps`, `server` (`{port, ctx?, model?, ready?}`: the
//! local server the status bar shows), `open_delay_ms` (`session.open` takes this long),
//! `load_ms` (the model loads this long before its first answer, as a local server
//! starting would: a `local/` model whose session's first turn waits that long through the
//! host's local models hub, with `loading` meanwhile, when the host's starter is
//! [`MockScript::starter`]), `vision` (a model that sets it, `true` or `false`, is listed
//! by the mock provider with that capability, so its sessions say whether they read
//! images; others are not listed and say nothing), `pdf` (with `vision`: the model reads a
//! PDF itself) and `error` (`session.open` fails with it). A session that names no model gets
//! `default_model` from config.toml, else the first model listed, else `mock/demo`; a model
//! that is not listed opens with the defaults.
//!
//! Every other line is one model reply, used in order by every session's requests (a JSON
//! string is short for `{"text": ...}`; a reply with `for` waits for its own request):
//!
//! ```text
//! {"thinking": "Let me look.", "text": "Hello **there**."}
//! {"tools": [{"name": "read", "input": {"path": "src/lib.rs"}}]}
//! {"text": ["Use ", "`map`", "."], "delay_ms": 100}
//! {"text": "a long answer ...", "chunk": 8, "delay_ms": 2}
//! {"reading": {"total": 152, "steps": [64, 128]}, "wait_ms": 300, "text": "..."}
//! {"echo": true, "repeat": true}
//! ```
//!
//! | Member | |
//! |---|---|
//! | `text`, `thinking` | The answer and the reasoning before it: a string, or a list of the pieces it streams in. |
//! | `tools` (or `tool`) | Tool calls `{name, input, id?}` after the text; the next reply answers their results. |
//! | `echo` | Answer with the user's last message. |
//! | `chunk` | Split pieces further, into at most this many bytes. |
//! | `wait_ms` | Pause before the first piece (after the request starts). |
//! | `delay_ms` | Pause before every later piece. |
//! | `reading` | Prompt-reading progress before the first block: `{total, cached?, steps}`, one event per step (each counts as a piece). |
//! | `error` | The request fails with this message. |
//! | `stop` | The stop reason: `end_turn` (default), `tool_use` (default with tools), `max_tokens`, `refusal`, `pause_turn`, or any other text. |
//! | `repeat` | This reply answers every request from here on. |
//! | `for` | Only a request whose first user message contains this text takes the reply (a sub-agent's prompt: several sub-agents running at once each take their own replies, in order). Requests that match no `for` take the replies without one, in order. |
//!
//! When the replies run out, a request fails with "the mock script has no more replies".

use anyhow::Context;
use async_trait::async_trait;
use low_core::config::Config;
use low_core::config::Paths;
use low_core::host::TargetFactory;
use low_core::local::{LocalSetupError, LocalTarget};
use low_core::local_hub::{LoadProgress, Starter};
use low_core::wiring::{ModelRequest, Target};
use low_local::server::ServerRecord;
use low_providers::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use low_types::{
    BlockKind, ContentBlock, ModelInfo, ProviderKind, Role, ServerStatus, StopReason, StreamEvent,
    Timings, Usage,
};
use serde::Deserialize;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// Scripted models and their replies (the format is in the module documentation).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MockScript {
    pub models: Vec<MockModel>,
    /// One per model request, in order.
    pub replies: Vec<MockReply>,
}

/// A model sessions can open.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockModel {
    /// `provider/model`, as the session shows it.
    pub model: String,
    #[serde(default)]
    pub window: Option<u32>,
    #[serde(default)]
    pub read_tps: Option<f32>,
    #[serde(default)]
    pub server: Option<MockServer>,
    #[serde(default)]
    pub open_delay_ms: u64,
    /// The model loads this long before its first answer, as a local model's server
    /// starting would (see [`MockScript::starter`]).
    #[serde(default)]
    pub load_ms: u64,
    /// Opening a session with this model fails with this message.
    #[serde(default)]
    pub error: Option<String>,
    /// The model reads images (`true`) or not (`false`): the mock provider lists it with
    /// that capability. Unset, it is not listed and its sessions' `vision` is unknown.
    #[serde(default)]
    pub vision: Option<bool>,
    /// The model reads a PDF itself; listed with `vision` (plan-attachments 6.1).
    #[serde(default)]
    pub pdf: bool,
}

/// The local server a model pretends to run on.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockServer {
    pub port: u16,
    #[serde(default)]
    pub ctx: Option<u32>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default = "yes")]
    pub ready: bool,
}

fn yes() -> bool {
    true
}

/// One model reply.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MockReply {
    /// The reasoning, in the pieces it streams in.
    pub thinking: Vec<String>,
    /// The answer, in the pieces it streams in.
    pub text: Vec<String>,
    pub tools: Vec<MockTool>,
    pub echo: bool,
    pub chunk: Option<usize>,
    pub wait_ms: u64,
    pub delay_ms: u64,
    pub reading: Option<MockReading>,
    pub error: Option<String>,
    pub stop: Option<String>,
    pub repeat: bool,
    /// Taken only by a request whose first user message contains this.
    pub for_: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockTool {
    pub name: String,
    #[serde(default = "empty_object")]
    pub input: Value,
    #[serde(default)]
    pub id: Option<String>,
}

fn empty_object() -> Value {
    Value::Object(Default::default())
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MockReading {
    pub total: u32,
    #[serde(default)]
    pub cached: u32,
    /// Tokens read at each step.
    pub steps: Vec<u32>,
}

impl MockReply {
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            text: vec![text.into()],
            ..Default::default()
        }
    }

    pub fn tool(name: &str, input: Value) -> Self {
        Self {
            tools: vec![MockTool {
                name: name.to_string(),
                input,
                id: None,
            }],
            ..Default::default()
        }
    }

    pub fn with_thinking(mut self, thinking: impl Into<String>) -> Self {
        self.thinking = vec![thinking.into()];
        self
    }

    /// Only for a request whose first user message contains `needle` (a sub-agent's
    /// prompt).
    pub fn for_prompt(mut self, needle: impl Into<String>) -> Self {
        self.for_ = Some(needle.into());
        self
    }

    /// Stream in pieces of at most `bytes`, `delay_ms` apart.
    pub fn chunked(mut self, bytes: usize, delay_ms: u64) -> Self {
        self.chunk = Some(bytes);
        self.delay_ms = delay_ms;
        self
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Pieces {
    One(String),
    Many(Vec<String>),
}

impl From<Pieces> for Vec<String> {
    fn from(p: Pieces) -> Self {
        match p {
            Pieces::One(s) => vec![s],
            Pieces::Many(v) => v,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyLine {
    #[serde(default)]
    text: Option<Pieces>,
    #[serde(default)]
    thinking: Option<Pieces>,
    #[serde(default)]
    tools: Vec<MockTool>,
    #[serde(default)]
    tool: Option<MockTool>,
    #[serde(default)]
    echo: bool,
    #[serde(default)]
    chunk: Option<usize>,
    #[serde(default)]
    wait_ms: u64,
    #[serde(default)]
    delay_ms: u64,
    #[serde(default)]
    reading: Option<MockReading>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    stop: Option<String>,
    #[serde(default)]
    repeat: bool,
    #[serde(default, rename = "for")]
    for_: Option<String>,
}

impl From<ReplyLine> for MockReply {
    fn from(l: ReplyLine) -> Self {
        let mut tools = l.tools;
        tools.extend(l.tool);
        Self {
            thinking: l.thinking.map(Vec::from).unwrap_or_default(),
            text: l.text.map(Vec::from).unwrap_or_default(),
            tools,
            echo: l.echo,
            chunk: l.chunk,
            wait_ms: l.wait_ms,
            delay_ms: l.delay_ms,
            reading: l.reading,
            error: l.error,
            stop: l.stop,
            repeat: l.repeat,
            for_: l.for_,
        }
    }
}

impl MockScript {
    /// Replies only, with the default model.
    pub fn replies(replies: impl IntoIterator<Item = MockReply>) -> Self {
        Self {
            models: Vec::new(),
            replies: replies.into_iter().collect(),
        }
    }

    /// A script in either form: one JSON document `{"models": [...], "replies": [...]}`, or
    /// JSON lines.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        if let Ok(Value::Object(doc)) = serde_json::from_str::<Value>(text.trim())
            && (doc.contains_key("replies") || doc.contains_key("models"))
            && !doc.contains_key("model")
        {
            return Self::document(doc);
        }
        let mut script = MockScript::default();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let at = || format!("mock script line {}", i + 1);
            let v: Value = serde_json::from_str(line).with_context(at)?;
            match v {
                Value::String(t) => script.replies.push(MockReply::text(t)),
                Value::Object(ref o) if o.contains_key("model") => {
                    script
                        .models
                        .push(serde_json::from_value(v).with_context(at)?);
                }
                v => {
                    let r: ReplyLine = serde_json::from_value(v).with_context(at)?;
                    script.replies.push(r.into());
                }
            }
        }
        Ok(script)
    }

    fn document(doc: serde_json::Map<String, Value>) -> anyhow::Result<Self> {
        let mut script = MockScript::default();
        for (key, value) in doc {
            let Value::Array(items) = value else {
                anyhow::bail!("mock script: `{key}` must be a list");
            };
            for (i, item) in items.into_iter().enumerate() {
                let at = || format!("mock script: {key}[{i}]");
                match key.as_str() {
                    "models" => script
                        .models
                        .push(serde_json::from_value(item).with_context(at)?),
                    "replies" => script.replies.push(match item {
                        Value::String(t) => MockReply::text(t),
                        v => serde_json::from_value::<ReplyLine>(v)
                            .with_context(at)?
                            .into(),
                    }),
                    other => anyhow::bail!("mock script: unknown member `{other}`"),
                }
            }
        }
        Ok(script)
    }

    /// The local models hub's starter for this script's `local/` models with a `load_ms`:
    /// each "loads" that long, then is ready on its `server` port (0 when none) with its
    /// window as the context. Install it as `HostConfig::starter` beside the mock's
    /// `TargetFactory`; other models do not go through the hub.
    pub fn starter(&self) -> Arc<dyn Starter> {
        Arc::new(MockStarter {
            models: self.models.clone(),
        })
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("cannot read the mock script {}", path.display()))?;
        Self::parse(&text)
    }

    /// The script's first model (or `default_model`, or `mock/demo`) as one target whose
    /// requests take the replies in order, `for` replies included: `low -p` and the
    /// terminal with `LOW_MOCK_REPLIES=<file>` (hidden), as `low host --mock` does.
    pub fn target(self, paths: Paths) -> anyhow::Result<Target> {
        Mock::new(self, paths).target(None)
    }
}

/// The script at work: the models and the shared queue of replies.
pub(crate) struct Mock {
    models: Vec<MockModel>,
    provider: Arc<Scripted>,
    paths: Paths,
}

impl Mock {
    pub fn new(script: MockScript, paths: Paths) -> Self {
        let listed = listed(&script.models);
        Self {
            models: script.models,
            provider: Arc::new(Scripted {
                replies: Mutex::new(script.replies.into()),
                calls: AtomicU64::new(0),
                listed,
            }),
            paths,
        }
    }

    fn resolve(&self, asked: Option<&str>) -> MockModel {
        let name = asked
            .map(str::to_string)
            .or_else(|| {
                low_core::config::load_user(&self.paths)
                    .ok()
                    .and_then(|c| c.default_model)
            })
            .or_else(|| self.models.first().map(|m| m.model.clone()))
            .unwrap_or_else(|| "mock/demo".to_string());
        self.models
            .iter()
            .find(|m| m.model == name)
            .cloned()
            .unwrap_or(MockModel {
                model: name,
                ..Default::default()
            })
    }

    /// See [`MockScript::starter`].
    pub fn starter(&self) -> Arc<dyn Starter> {
        MockScript {
            models: self.models.clone(),
            replies: Vec::new(),
        }
        .starter()
    }

    /// How long opening a session with this model takes.
    pub fn open_delay(&self, asked: Option<&str>) -> Duration {
        Duration::from_millis(self.resolve(asked).open_delay_ms)
    }

    pub fn factory(self: &Arc<Self>) -> TargetFactory {
        let mock = self.clone();
        Arc::new(move |req: &ModelRequest| mock.target(req.model.as_deref()))
    }

    fn target(&self, asked: Option<&str>) -> anyhow::Result<Target> {
        let m = self.resolve(asked);
        if let Some(e) = &m.error {
            anyhow::bail!("{e}");
        }
        let window = m.window.unwrap_or(32_768);
        let model = m
            .model
            .split_once('/')
            .map_or(m.model.as_str(), |(_, id)| id)
            .to_string();
        Ok(Target {
            provider: self.provider.clone(),
            // A model that loads has no server until it has.
            server: m
                .server
                .as_ref()
                .filter(|_| m.load_ms == 0)
                .map(|s| ServerStatus {
                    model: s.model.clone().unwrap_or_else(|| model.clone()),
                    port: s.port,
                    ctx: s.ctx.unwrap_or(window),
                    ready: s.ready,
                }),
            model,
            kind: ProviderKind::Mock,
            label: m.model.clone(),
            thinking: None,
            sampling: Default::default(),
            window,
            read_tps: m.read_tps,
            owned_server: None,
            pricing: None,
        })
    }
}

/// Local models that take `load_ms` to load (see [`MockScript::starter`]).
struct MockStarter {
    models: Vec<MockModel>,
}

impl MockStarter {
    fn find(&self, id: &str) -> Option<&MockModel> {
        self.models
            .iter()
            .find(|m| m.load_ms > 0 && m.model.strip_prefix("local/") == Some(id))
    }
}

#[async_trait]
impl Starter for MockStarter {
    async fn ensure(
        &self,
        _cfg: &Config,
        model: &str,
        progress: &dyn LoadProgress,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let m = self
            .find(model)
            .ok_or_else(|| LocalSetupError::Msg(format!("unknown local model `{model}`")))?;
        progress.event(low_types::ServerEvent::Loading {
            model: model.to_string(),
        });
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(m.load_ms)) => {}
            _ = cancel.cancelled() => return Err(LocalSetupError::Cancelled),
        }
        let window = m.window.unwrap_or(32_768);
        let port = m.server.as_ref().map_or(0, |s| s.port);
        Ok(LocalTarget {
            record: ServerRecord {
                model_id: model.to_string(),
                pid: std::process::id(),
                port,
                api_key: String::new(),
                base_url: format!("http://127.0.0.1:{port}/v1"),
                model_path: Default::default(),
                spec_hash: "mock".into(),
                log: Default::default(),
                started_unix: 0,
                n_ctx: Some(m.server.as_ref().and_then(|s| s.ctx).unwrap_or(window)),
            },
            owned: true,
            thinking: None,
            sampling: Default::default(),
            recurrent: false,
            read_tps: m.read_tps,
        })
    }

    async fn stop(&self, _model: &str) -> Result<bool, LocalSetupError> {
        Ok(false)
    }

    fn list(&self) -> Vec<ServerRecord> {
        Vec::new()
    }

    fn manages(&self, model: &str) -> bool {
        self.find(model).is_some()
    }
}

struct Scripted {
    replies: Mutex<VecDeque<MockReply>>,
    calls: AtomicU64,
    /// What `list_models` answers: the models that say whether they read images.
    listed: Vec<ModelInfo>,
}

/// The script's models that set `vision`, as the provider lists them (by the id without
/// the provider, as the engine asks for it).
fn listed(models: &[MockModel]) -> Vec<ModelInfo> {
    models
        .iter()
        .filter_map(|m| {
            let vision = m.vision?;
            let id = m
                .model
                .split_once('/')
                .map_or(m.model.as_str(), |(_, id)| id);
            let mut info = ModelInfo::simple(id, m.window.unwrap_or(32_768));
            info.caps.vision = vision;
            info.caps.pdf = m.pdf;
            Some(info)
        })
        .collect()
}

type Sink = mpsc::Sender<Result<StreamEvent, ProviderError>>;

#[async_trait]
impl Provider for Scripted {
    fn id(&self) -> &str {
        "mock"
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Mock
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(self.listed.clone())
    }

    /// Claude's limits, like the providers' own mock: images and PDFs as the session's
    /// capabilities say, else as the script lists the model (text only when unlisted).
    fn input_limits(
        &self,
        model: &str,
        caps: Option<&low_types::Capabilities>,
    ) -> low_types::InputLimits {
        let id = model.split_once('/').map_or(model, |(_, id)| id);
        let listed = self.listed.iter().find(|m| m.id == id).map(|m| &m.caps);
        let caps = caps.or(listed);
        let (vision, pdf) = (caps.is_some_and(|c| c.vision), caps.is_some_and(|c| c.pdf));
        // A text model's limits stay the text-only ones every other text provider gives.
        if !vision && !pdf {
            return low_types::InputLimits::text_only();
        }
        let mut l = low_providers::anthropic::input_limits("claude-mock", None);
        l.route = low_types::Route::Other;
        l.vision = vision;
        l.pdf = pdf;
        l
    }

    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let reply = {
            let mut q = self.replies.lock().unwrap();
            // Its own reply first (`for`), else the next without one.
            let first = first_user_text(&req);
            let at = q
                .iter()
                .position(|r| r.for_.as_deref().is_some_and(|n| first.contains(n)))
                .or_else(|| q.iter().position(|r| r.for_.is_none()));
            match at {
                Some(i) if q[i].repeat => q[i].clone(),
                Some(i) => q.remove(i).expect("a reply"),
                None => {
                    return Err(ProviderError::Other(
                        "the mock script has no more replies".into(),
                    ));
                }
            }
        };
        if let Some(e) = &reply.error {
            return Err(ProviderError::Other(e.clone()));
        }
        let call = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
        let prompt = rough_tokens(&req);
        let last_user = last_user_text(&req);
        let (tx, rx) = mpsc::channel(64);
        tokio::spawn(play(reply, call, prompt, last_user, tx, cancel));
        Ok(Box::pin(futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|e| (e, rx)) },
        )))
    }

    fn cache_profile(&self) -> CacheProfile {
        CacheProfile {
            kind: CacheKind::LocalKv,
            read_tps: 1000.0,
            strict_history: false,
            recurrent: false,
        }
    }
}

fn rough_tokens(req: &ChatRequest) -> u64 {
    let bytes = req.system.len()
        + req
            .messages
            .iter()
            .map(|m| serde_json::to_string(m).map_or(0, |s| s.len()))
            .sum::<usize>();
    (bytes / 4) as u64
}

/// The text of the request's first user message (a sub-agent's: its prompt).
fn first_user_text(req: &ChatRequest) -> String {
    req.messages
        .iter()
        .find(|m| m.role == Role::User)
        .map(|m| {
            m.content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn last_user_text(req: &ChatRequest) -> String {
    req.messages
        .iter()
        .rev()
        .filter(|m| m.role == Role::User)
        .find_map(|m| {
            m.content.iter().find_map(|b| match b {
                ContentBlock::Text { text } => Some(text.clone()),
                _ => None,
            })
        })
        .unwrap_or_default()
}

/// Split `pieces` further into at most `chunk` bytes, at character boundaries.
fn split(pieces: &[String], chunk: Option<usize>) -> Vec<String> {
    let Some(n) = chunk.filter(|n| *n > 0) else {
        return pieces.to_vec();
    };
    let mut out = Vec::new();
    for p in pieces {
        let mut rest = p.as_str();
        while !rest.is_empty() {
            let mut end = n.min(rest.len());
            while !rest.is_char_boundary(end) {
                end += 1;
            }
            out.push(rest[..end].to_string());
            rest = &rest[end..];
        }
    }
    out
}

fn stop_reason(s: &str) -> StopReason {
    match s {
        "end_turn" => StopReason::EndTurn,
        "tool_use" => StopReason::ToolUse,
        "max_tokens" => StopReason::MaxTokens,
        "refusal" => StopReason::Refusal { category: None },
        "pause_turn" => StopReason::PauseTurn,
        other => StopReason::Other {
            detail: other.to_string(),
        },
    }
}

/// Paces the stream: the first piece after `wait_ms`, every later one after `delay_ms`.
struct Pace {
    wait: Duration,
    delay: Duration,
    first: bool,
    cancel: CancellationToken,
}

impl Pace {
    /// False when the request was cancelled meanwhile.
    async fn next(&mut self) -> bool {
        let d = if std::mem::take(&mut self.first) {
            self.wait
        } else {
            self.delay
        };
        if !d.is_zero() {
            tokio::select! {
                _ = self.cancel.cancelled() => return false,
                _ = tokio::time::sleep(d) => {}
            }
        }
        !self.cancel.is_cancelled()
    }
}

async fn play(
    r: MockReply,
    call: u64,
    prompt: u64,
    last_user: String,
    tx: Sink,
    cancel: CancellationToken,
) {
    let mut pace = Pace {
        wait: Duration::from_millis(r.wait_ms),
        delay: Duration::from_millis(r.delay_ms),
        first: true,
        cancel: cancel.clone(),
    };
    macro_rules! emit {
        ($e:expr) => {
            if tx.send(Ok($e)).await.is_err() {
                return;
            }
        };
    }
    macro_rules! step {
        () => {
            if !pace.next().await {
                let _ = tx.send(Err(ProviderError::Cancelled)).await;
                return;
            }
        };
    }
    emit!(StreamEvent::Started {
        model: "mock".into(),
        notes: false,
    });
    if let Some(rd) = &r.reading {
        for (k, processed) in rd.steps.iter().enumerate() {
            step!();
            emit!(StreamEvent::ReadProgress {
                processed: *processed,
                total: rd.total,
                cached: rd.cached,
                ms: (k + 1) as f64 * 100.0,
            });
        }
    }
    let mut index = 0u32;
    let mut out_tokens = 0u64;
    if !r.thinking.is_empty() {
        let mut first = true;
        for piece in split(&r.thinking, r.chunk) {
            step!();
            if std::mem::take(&mut first) {
                emit!(StreamEvent::BlockStart {
                    index,
                    kind: BlockKind::Thinking,
                });
            }
            emit!(StreamEvent::ThinkingDelta { index, text: piece });
        }
        let text = r.thinking.concat();
        out_tokens += (text.len() / 4) as u64 + 1;
        emit!(StreamEvent::BlockStop {
            index,
            block: ContentBlock::Thinking {
                text,
                signature: None,
                origin: ProviderKind::Mock,
            },
        });
        index += 1;
    }
    let text = if r.echo { vec![last_user] } else { r.text };
    if !text.is_empty() {
        let mut first = true;
        for piece in split(&text, r.chunk) {
            step!();
            if std::mem::take(&mut first) {
                emit!(StreamEvent::BlockStart {
                    index,
                    kind: BlockKind::Text,
                });
            }
            emit!(StreamEvent::TextDelta { index, text: piece });
        }
        let text = text.concat();
        out_tokens += (text.len() / 4) as u64 + 1;
        emit!(StreamEvent::BlockStop {
            index,
            block: ContentBlock::Text { text },
        });
        index += 1;
    }
    for (k, tool) in r.tools.iter().enumerate() {
        step!();
        let id = tool
            .id
            .clone()
            .unwrap_or_else(|| format!("call_{call}_{k}"));
        let json = tool.input.to_string();
        out_tokens += (json.len() / 4) as u64 + 1;
        emit!(StreamEvent::BlockStart {
            index,
            kind: BlockKind::ToolUse {
                id: id.clone(),
                name: tool.name.clone(),
            },
        });
        emit!(StreamEvent::ToolInputDelta {
            index,
            json: json.clone(),
        });
        emit!(StreamEvent::BlockStop {
            index,
            block: ContentBlock::ToolUse {
                id,
                name: tool.name.clone(),
                input: tool.input.clone(),
                raw: Some(json),
            },
        });
        index += 1;
    }
    let stop = match &r.stop {
        Some(s) => stop_reason(s),
        None if !r.tools.is_empty() => StopReason::ToolUse,
        None => StopReason::EndTurn,
    };
    emit!(StreamEvent::Finished {
        stop,
        usage: Usage {
            input: prompt,
            output: out_tokens,
            ..Default::default()
        },
        timings: Some(Timings {
            prompt_n: prompt as u32,
            prompt_ms: 10.0,
            predicted_n: out_tokens as u32,
            predicted_ms: 10.0,
            cache_n: 0,
            ttft_ms: Some(10.0),
        }),
        notes: Vec::new(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn scripts_parse_models_replies_and_shorthands() {
        let s = MockScript::parse(
            r#"
# a comment
{"model": "local/granite-4.2-3b", "window": 32768, "server": {"port": 41231}}
"Hello"
{"thinking": ["a", "b"], "text": "**Hi**", "delay_ms": 5}
{"tool": {"name": "read", "input": {"path": "a.rs"}}, "stop": "tool_use"}
{"echo": true, "repeat": true}
"#,
        )
        .unwrap();
        assert_eq!(s.models.len(), 1);
        assert_eq!(s.models[0].server.as_ref().unwrap().port, 41231);
        assert_eq!(s.replies.len(), 4);
        assert_eq!(s.replies[0], MockReply::text("Hello"));
        assert_eq!(s.replies[1].thinking, ["a", "b"]);
        assert_eq!(s.replies[2].tools[0].input, json!({"path": "a.rs"}));
        assert!(s.replies[3].echo && s.replies[3].repeat);
        let e = MockScript::parse("{\"txt\": 1}").unwrap_err();
        assert!(format!("{e:#}").contains("line 1"), "{e:#}");
    }

    #[test]
    fn a_whole_document_is_a_script_too() {
        // The form the app's integration tests write.
        let s =
            MockScript::parse(r#"{"replies":[{"text":"Hello from the mock model."}]}"#).unwrap();
        assert_eq!(s.replies, [MockReply::text("Hello from the mock model.")]);
        let s = MockScript::parse(
            "{\n  \"models\": [{\"model\": \"local/m\", \"window\": 8192}],\n  \"replies\": [\"hi\", {\"echo\": true}]\n}\n",
        )
        .unwrap();
        assert_eq!(s.models[0].window, Some(8192));
        assert_eq!(s.replies.len(), 2);
        assert!(s.replies[1].echo);
        assert!(MockScript::parse(r#"{"replies": {"text": "x"}}"#).is_err());
        // One reply on one line is still a line.
        assert_eq!(
            MockScript::parse(r#"{"text": "x"}"#).unwrap().replies,
            [MockReply::text("x")]
        );
    }

    #[test]
    fn pieces_split_at_character_boundaries() {
        let p = split(&["héllo".to_string(), "ab".to_string()], Some(2));
        assert_eq!(p, ["hé", "ll", "o", "ab"]);
        assert_eq!(split(&["abc".to_string()], None), ["abc"]);
    }

    #[tokio::test]
    async fn replies_stream_in_order_and_repeat() {
        use futures_util::StreamExt;
        let p = Scripted {
            replies: Mutex::new(
                vec![
                    MockReply::text("one").with_thinking("hm"),
                    MockReply {
                        echo: true,
                        repeat: true,
                        ..Default::default()
                    },
                ]
                .into(),
            ),
            calls: AtomicU64::new(0),
            listed: Vec::new(),
        };
        let req = ChatRequest::simple("m", vec![low_types::Message::user_text("ping")]);
        let s = p
            .stream(req.clone(), CancellationToken::new())
            .await
            .unwrap();
        let (msg, stop, _, _) = low_providers::collect(s).await.unwrap();
        assert_eq!((msg.text(), msg.thinking()), ("one".into(), "hm".into()));
        assert_eq!(stop, StopReason::EndTurn);
        for _ in 0..2 {
            let s = p
                .stream(req.clone(), CancellationToken::new())
                .await
                .unwrap();
            let (msg, _, _, _) = low_providers::collect(s).await.unwrap();
            assert_eq!(msg.text(), "ping");
        }

        // Cancelled while it waits: the stream ends with `Cancelled`.
        let slow = MockReply {
            wait_ms: 10_000,
            ..MockReply::text("x")
        };
        let p = Scripted {
            replies: Mutex::new(vec![slow].into()),
            calls: AtomicU64::new(0),
            listed: Vec::new(),
        };
        let cancel = CancellationToken::new();
        let mut s = p.stream(req, cancel.clone()).await.unwrap();
        cancel.cancel();
        let mut last = None;
        while let Some(e) = s.next().await {
            last = Some(e);
        }
        assert!(
            matches!(last, Some(Err(ProviderError::Cancelled))),
            "{last:?}"
        );
    }

    #[tokio::test]
    async fn a_reply_for_a_prompt_answers_only_the_request_that_has_it() {
        let s = MockScript::parse(
            r#"
{"text": "child one", "for": "Find the lexer"}
"parent"
{"text": "child two", "for": "Read the docs"}
"parent again"
"#,
        )
        .unwrap();
        assert_eq!(s.replies[0].for_.as_deref(), Some("Find the lexer"));
        assert_eq!(s.replies[1].for_, None);
        let p = Scripted {
            replies: Mutex::new(s.replies.into()),
            calls: AtomicU64::new(0),
            listed: Vec::new(),
        };
        let ask = |text: &str| {
            let mut messages = vec![low_types::Message::user_text(text)];
            // A later user message does not choose.
            messages.push(low_types::Message::user_text("Find the lexer"));
            ChatRequest::simple("m", messages)
        };
        let mut got = Vec::new();
        for first in [
            "Read the docs, then say what they say",
            "hello",
            "Find the lexer in src",
            "hello",
        ] {
            let s = p
                .stream(ask(first), CancellationToken::new())
                .await
                .unwrap();
            let (msg, _, _, _) = low_providers::collect(s).await.unwrap();
            got.push(msg.text());
        }
        assert_eq!(got, ["child two", "parent", "child one", "parent again"]);
        // Only replies with a `for` are left: a request that has none fails.
        let p = Scripted {
            replies: Mutex::new(vec![MockReply::text("x").for_prompt("needle")].into()),
            calls: AtomicU64::new(0),
            listed: Vec::new(),
        };
        let e = p.stream(ask("hello"), CancellationToken::new()).await;
        assert!(e.is_err());
    }

    #[test]
    fn a_listed_vision_model_takes_images_and_pdfs_and_an_unlisted_one_text() {
        let mut seeing = ModelInfo::simple("eyes", 32_768);
        seeing.caps.vision = true;
        seeing.caps.pdf = true;
        let p = Scripted {
            replies: Mutex::new(VecDeque::new()),
            calls: AtomicU64::new(0),
            listed: vec![seeing],
        };
        let l = p.input_limits("mock/eyes", None);
        assert!(l.vision && l.pdf);
        let l = p.input_limits("mock/plain", None);
        assert!(!l.vision && !l.pdf);
        // The session's own capabilities win over the listing.
        let l = p.input_limits("mock/eyes", Some(&low_types::Capabilities::default()));
        assert!(!l.vision && !l.pdf);
    }
}
