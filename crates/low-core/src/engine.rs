//! The engine: one actor task that owns a session and runs the agent loop.
//!
//! Frontends (TUI, GUI, headless) send [`Op`]s and receive [`Event`]s; on attach they get a
//! [`Snapshot`]. All state lives here, so switching frontends never loses anything.

use crate::config::{Config, Paths, SamplingProfiles, ThinkingProfile};
use crate::context::{ContextEngine, ContextPolicy, Preflight};
use crate::hooks::{HookCall, Hooks, Pre};
use crate::permissions::{AutoBasis, Permissions, Rule, Verdict};
use crate::subagent::ChildOf;
use crate::tools::{self, Profile, Tool, ToolCx, ToolError, ToolSource, ToolState};
use futures_util::StreamExt;
use low_providers::{CancellationToken, ChatRequest, Provider, ProviderError, ServerTool};
use low_types::{
    ApprovalRequest, AskRequest, Attachment, BlockKind, Capabilities, Command, Compaction,
    ContentBlock, Decision, EpochReason, Event, ImageData, Level, LiveTurn, Message, ModelRef, Op,
    Pending, PermissionMode, PreviewKind, ProviderKind, QueueId, QueuedMessage, ReadProgressInfo,
    ReasoningConfig, ReasoningControl, ReasoningKind, ReasoningLevel, RequestId, ResultPart, Role,
    Sampling, ServerEvent, ServerStatus, SessionId, SessionInfo, SessionProblem, SessionStats,
    Shown, Snapshot, StopReason, StreamEvent, Timings, Todo, ToolCall, ToolSpec, ToolSummary,
    TurnStats, Usage, UsageKind,
};
use low_types::{CacheMiss, Control};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

mod commands;
mod review;

pub struct EngineConfig {
    pub provider: Arc<dyn Provider>,
    /// Model id sent to the provider.
    pub model: String,
    pub model_ref: ModelRef,
    pub kind: ProviderKind,
    /// Context window the server/model provides.
    pub window: u32,
    /// Output tokens per request; 0 for the route's ([`crate::wiring::default_output`]).
    pub max_output: u32,
    pub thinking: Option<ThinkingProfile>,
    pub sampling: SamplingProfiles,
    pub reasoning: Option<ReasoningLevel>,
    pub mode: PermissionMode,
    /// Auto mode may be chosen: `auto_basis.allowed()`.
    pub auto_allowed: bool,
    /// What auto mode rests on: the verified OS sandbox, or `--dangerously-auto`.
    pub auto_basis: AutoBasis,
    /// Allow everything was confirmed in this project (`crate::acks`), or the run has
    /// `--dangerously-allow-all`: `Op::SetMode` to `allow-all` is taken only then. A flag
    /// the host shares with every engine of the project, so a confirmation given (or
    /// forgotten) while the session is open applies at once; sub-agents share it too.
    pub allow_all_acked: crate::acks::Acked,
    /// The project is trusted: its `.low/settings.toml` rules are in `config`.
    pub trusted: bool,
    pub cwd: PathBuf,
    pub config: Config,
    pub paths: Paths,
    /// No human present: anything that would ask is denied with an explanation.
    pub headless: bool,
    /// Model requests one message may make; 0 reads `[agent] max_steps` at each message.
    pub max_steps: u32,
    pub read_tps: Option<f32>,
    pub strict_history: bool,
    pub system_extra: Option<String>,
    pub server: Option<ServerStatus>,
    /// Continue a saved session.
    pub resume: Option<crate::session::LoadedSession>,
    /// A fixed price for every request, for tests and embedders; `None` (production):
    /// the price book's, by the served model.
    pub pricing: Option<low_types::Rate>,
    /// Folders the OS sandbox lets commands write besides the project, session and temp
    /// folders: config.toml's `add_dirs` only. A project's own `add_dirs` widen the edit
    /// tools' path guard (in `config`) but never the sandbox.
    pub sandbox_roots: Vec<PathBuf>,
    /// The session's profile (the built-in `low` by default), fixed for the epoch: its
    /// identity line, tools and default mode (KIT makes them count).
    pub profile: crate::profiles::ProfileSpec,
    /// The skills the session offers, sorted by name: the system prompt's index and the
    /// `skill` tool's (KIT).
    pub skills: Vec<crate::skills::Skill>,
}

/// Where an engine gets its model ready, and what it needs to move to another (seam S0;
/// the host implements it as `HostModels`, in [`crate::host_models`]). Without one, the engine
/// uses the provider it was given as it is, as the terminal `low` does.
#[async_trait::async_trait]
pub trait ModelSource: Send + Sync {
    /// Make `model` ready to answer: start its local server, or join the load already
    /// under way, reporting each [`ServerEvent`] to `progress`. Cheap when it is ready.
    /// `Ok(None)`: there is nothing to do (a cloud model). A cancelled `cancel` gives up
    /// waiting without stopping a load other sessions share.
    async fn ready(
        &self,
        model: &ModelRef,
        progress: &(dyn Fn(ServerEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<Option<ModelFacts>, String>;

    /// What a session needs to move from `from` to `to` (`Op::SetModel`). Never starts a
    /// server: a local `to` loads on the session's next turn.
    async fn switch(&self, from: &ModelRef, to: &ModelRef) -> Result<ModelSwap, String>;

    /// Before a pre-warm ([`Op::Prewarm`]): take `model` for this session when its server
    /// is ready now, no other session has it or waits for it, and the server's cache does
    /// not hold this session's prompt already. `false`: nothing is sent. Never starts a
    /// server and never waits. The default (no host) is `false`.
    fn hold_for_prewarm(&self, _model: &ModelRef) -> bool {
        false
    }

    /// The pre-warm is over: give back what [`ModelSource::hold_for_prewarm`] took.
    fn prewarmed(&self, _model: &ModelRef) {}

    /// What keeps `model` from loading, for the session's banner, after
    /// [`ModelSource::ready`] failed with `error`: llama.cpp missing, not enough memory
    /// (with the remedies), or a load that failed (with the server log's last lines).
    /// `None`: nothing to show beyond the error (a stop, a cloud model). The default (no
    /// host) is `None`.
    fn problem(&self, _model: &ModelRef, _error: &str) -> Option<SessionProblem> {
        None
    }

    /// Whether `model`'s server was stopped on purpose (Stop) since it last loaded, so an
    /// answer it cut off is no crash. The default (no host) is `false`.
    fn stopped_on_purpose(&self, _model: &ModelRef) -> bool {
        false
    }
}

/// What [`ModelSource::ready`] learnt of a ready model, applied before a request is built.
#[derive(Clone, Debug)]
pub struct ModelFacts {
    /// The context window the server provides (its `n_ctx`), or the one a cloud model's
    /// provider names (a ChatGPT plan model that opened on a provisional window).
    pub window: u32,
    pub read_tps: Option<f32>,
    /// A local model's server; `None` for a cloud model.
    pub server: Option<ServerStatus>,
    pub thinking: Option<ThinkingProfile>,
}

/// Everything about a session's model that changes with [`Op::SetModel`]: the
/// [`EngineConfig`] fields of the same names.
#[derive(Clone)]
pub struct ModelSwap {
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub model_ref: ModelRef,
    pub kind: ProviderKind,
    pub window: u32,
    pub thinking: Option<ThinkingProfile>,
    pub sampling: SamplingProfiles,
    pub read_tps: Option<f32>,
    pub strict_history: bool,
    pub server: Option<ServerStatus>,
    pub pricing: Option<low_types::Rate>,
}

/// What a host gives an engine beyond its [`EngineConfig`] (seam S0). The default is
/// none of it, which is [`spawn`].
#[derive(Default)]
pub struct Extras {
    /// Readies the model before each model step, and answers `Op::SetModel`.
    pub models: Option<Arc<dyn ModelSource>>,
    /// The local models hub's events, so an open session sees its server load and stop.
    pub local_events: Option<tokio::sync::broadcast::Receiver<crate::local_hub::LocalEvent>>,
    /// Why a saved session is resumed (seam S2, read by GATE): after a restart the model
    /// is reminded that files may have changed; after hibernation it is not.
    pub resume_kind: ResumeKind,
    /// Tools from outside LOW (MCP servers), read again at each epoch's start.
    pub tools: Option<Arc<dyn ToolSource>>,
    /// The session's hooks: run before and after tool calls and when a turn ends.
    pub hooks: Option<Arc<dyn Hooks>>,
    /// This engine is a sub-agent of another session's (`task`).
    pub child: Option<ChildOf>,
    /// Where each finished request's [`low_types::UsageRecord`] goes besides the session
    /// log; `None`: the ledger in `EngineConfig.paths` (`[usage] record` decides).
    pub usage: Option<Arc<dyn crate::usage::UsageSink>>,
    /// The host's attached-files store ([`crate::host::Host::files`]); `None`: the engine
    /// opens one under `EngineConfig.paths`.
    pub files: Option<Arc<crate::attach::Store>>,
    /// The registry of this session's live sub-agents that its handle reaches
    /// ([`EngineHandle::attach_agent`]); `None`: [`spawn_with`] makes one. The host passes
    /// the session's own, so its front keeps reaching them across a hibernation.
    pub children: Option<Arc<crate::subagent::Children>>,
    /// Told to every window that shows the session until its next message or change of
    /// model: why it opened on another model ([`crate::host_models::stand_in`]).
    pub opening_note: Option<String>,
}

/// Why the engine of a saved session starts ([`Extras::resume_kind`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResumeKind {
    /// Opened again by the user, or after LOW restarted.
    #[default]
    Restart,
    /// Its engine was shut down while nobody looked at it, and it is looked at again.
    Hibernation,
}

pub(crate) type AttachReply = oneshot::Sender<(Snapshot, mpsc::UnboundedReceiver<Event>)>;

#[derive(Clone)]
pub struct EngineHandle {
    ops: mpsc::UnboundedSender<Op>,
    attach: mpsc::UnboundedSender<AttachReply>,
    /// The session's live sub-agents, shared with its engine (`Extras::children`).
    children: Arc<crate::subagent::Children>,
}

impl EngineHandle {
    pub fn send(&self, op: Op) {
        let _ = self.ops.send(op);
    }

    /// Current state plus a stream of everything that happens from now on.
    pub async fn attach(&self) -> Option<(Snapshot, mpsc::UnboundedReceiver<Event>)> {
        let (tx, rx) = oneshot::channel();
        self.attach.send(tx).ok()?;
        rx.await.ok()
    }

    /// The live sub-agent of this session's `task` call `call`: its own [`attach`], a
    /// snapshot of the child (the text streaming now included) and its events from then
    /// on. `None` when no child of that call runs: queued, never started, ended, or no such
    /// call. The engine itself is not asked, so a hibernating session is not woken.
    ///
    /// [`attach`]: Self::attach
    pub async fn attach_agent(
        &self,
        call: &str,
    ) -> Option<(Snapshot, mpsc::UnboundedReceiver<Event>)> {
        self.children.get(call)?.attach().await
    }

    /// A handle that does not keep the engine running ([`crate::subagent::Children`]).
    pub(crate) fn downgrade(&self) -> WeakEngineHandle {
        WeakEngineHandle {
            ops: self.ops.downgrade(),
            attach: self.attach.downgrade(),
            children: Arc::downgrade(&self.children),
        }
    }

    /// Its engine has stopped.
    pub(crate) fn stopped(&self) -> bool {
        self.ops.is_closed()
    }

    /// A handle whose ops and attaches go to these channels, and whose sub-agents are
    /// `children`: the host puts one in front of an engine it may stop and start again
    /// (hibernation).
    pub(crate) fn from_channels(
        ops: mpsc::UnboundedSender<Op>,
        attach: mpsc::UnboundedSender<AttachReply>,
        children: Arc<crate::subagent::Children>,
    ) -> EngineHandle {
        EngineHandle {
            ops,
            attach,
            children,
        }
    }

    /// The registry of this session's live sub-agents, for the host's front.
    pub(crate) fn children(&self) -> Arc<crate::subagent::Children> {
        self.children.clone()
    }

    /// Wait until the engine has stopped (and so released its session's lock).
    pub async fn closed(&self) {
        self.ops.closed().await;
    }
}

/// An [`EngineHandle`] that does not keep its engine running: what the registry of a
/// session's sub-agents holds ([`crate::subagent::Children`]), so that only the batch that
/// started a child keeps it.
pub(crate) struct WeakEngineHandle {
    ops: mpsc::WeakUnboundedSender<Op>,
    attach: mpsc::WeakUnboundedSender<AttachReply>,
    children: std::sync::Weak<crate::subagent::Children>,
}

impl WeakEngineHandle {
    /// The handle, while someone else still holds it and its engine runs.
    pub(crate) fn upgrade(&self) -> Option<EngineHandle> {
        let handle = EngineHandle {
            ops: self.ops.upgrade()?,
            attach: self.attach.upgrade()?,
            children: self.children.upgrade()?,
        };
        (!handle.stopped()).then_some(handle)
    }
}

pub fn new_session_id() -> SessionId {
    let now = jiff::ZonedDateTime::now();
    let suffix: String = (0..6)
        .map(|_| fastrand::alphanumeric().to_ascii_lowercase())
        .collect();
    SessionId(format!("{}-{suffix}", now.strftime("%Y%m%d-%H%M")))
}

/// Directory key for a project, e.g. `-Users-me-code-app`.
pub fn project_key(cwd: &std::path::Path) -> String {
    cwd.display()
        .to_string()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// llama.cpp `chat_template_kwargs` for a reasoning level.
pub fn template_kwargs(
    thinking: Option<&ThinkingProfile>,
    level: Option<ReasoningLevel>,
) -> Option<serde_json::Map<String, Value>> {
    if let Some(p) = thinking {
        return p.kwargs(level).map(|m| m.into_iter().collect());
    }
    let mut m = serde_json::Map::new();
    match level? {
        ReasoningLevel::Off => m.insert("enable_thinking".into(), json!(false)),
        l => m.insert("reasoning_effort".into(), json!(l.as_str())),
    };
    Some(m)
}

/// What an effort picker may offer for a session's model: from its thinking profile for a
/// local model, and from what LOW sends to each cloud provider. `None` when that is not
/// known (a local model without a profile, a model LOW does not list).
pub fn reasoning_control(cfg: &EngineConfig) -> Option<ReasoningControl> {
    use crate::config::{ProviderType, ThinkingStyle};
    use ReasoningLevel::*;
    let without_off = |levels: Vec<ReasoningLevel>| levels.into_iter().filter(|l| *l != Off);
    match cfg.kind {
        ProviderKind::LlamaServer => {
            let p = cfg.thinking.as_ref()?;
            Some(match p.style {
                // `off` works only through the profile's own kwargs for it.
                ThinkingStyle::TemplateKwargs => ReasoningControl::levels(
                    without_off(p.levels.clone()).chain(p.off.is_some().then_some(Off)),
                ),
                ThinkingStyle::AlwaysOn | ThinkingStyle::None => ReasoningControl::fixed(),
            })
        }
        ProviderKind::Anthropic => {
            let info = low_providers::anthropic::models()
                .into_iter()
                .find(|m| m.id == cfg.model)?;
            Some(match info.caps.reasoning {
                ReasoningKind::Effort { levels } | ReasoningKind::TemplateKwargs { levels } => {
                    ReasoningControl::levels(levels)
                }
                ReasoningKind::AlwaysOn { levels } => ReasoningControl::levels(without_off(levels)),
                ReasoningKind::None => ReasoningControl::fixed(),
            })
        }
        ProviderKind::OpenAiCompat => {
            let openrouter = match cfg.config.providers.get(&cfg.model_ref.provider) {
                Some(p) => p.kind == ProviderType::Openrouter,
                None => cfg.model_ref.provider == "openrouter",
            };
            let venice = match cfg.config.providers.get(&cfg.model_ref.provider) {
                Some(p) => p.kind == ProviderType::Venice,
                None => cfg.model_ref.provider == "venice",
            };
            // OpenRouter takes an effort of low, medium or high (higher levels send high)
            // and can turn reasoning off. A Venice model takes the efforts Venice's model
            // list names for it (none when the list says its effort cannot be set, or did
            // not answer). Other servers get no portable control.
            Some(if openrouter {
                ReasoningControl::levels([Off, Low, Medium, High])
            } else if venice {
                ReasoningControl::levels(cfg.provider.efforts(&cfg.model).unwrap_or_default())
            } else {
                ReasoningControl::fixed()
            })
        }
        // Chat Completions takes no effort together with tools, and LOW always sends tools;
        // Ollama has no portable control.
        ProviderKind::OpenAi | ProviderKind::Ollama => Some(ReasoningControl::fixed()),
        // A ChatGPT plan model takes the efforts its entry in the plan's model list names;
        // one the list does not name takes low, medium and high (higher levels send high).
        ProviderKind::OpenAiResponses => Some(
            match crate::auth::chatgpt::efforts(&cfg.paths, &cfg.model_ref.provider, &cfg.model) {
                Some(efforts) => ReasoningControl::levels(efforts.levels()),
                None => ReasoningControl::levels([Low, Medium, High]),
            },
        ),
        ProviderKind::Mock => None,
    }
}

/// The output tokens `cfg`'s requests ask for: `--max-tokens`, else the route's
/// ([`crate::wiring::default_output`], read again after a change of model).
fn max_output(cfg: &EngineConfig) -> u32 {
    match cfg.max_output {
        0 => crate::wiring::default_output(cfg.kind, &cfg.model),
        n => n,
    }
}

/// The context policy for `cfg`'s model, reading at `read_tps` when that is known (else
/// the configured speed, else a guess by kind).
fn policy_for(cfg: &EngineConfig, read_tps: Option<f32>) -> ContextPolicy {
    let local = cfg.kind.is_local();
    let read_tps = read_tps
        .or(cfg.read_tps)
        .unwrap_or(if local { 100.0 } else { 20_000.0 });
    ContextPolicy::new(
        local,
        cfg.window,
        max_output(cfg),
        read_tps,
        &cfg.config.context,
        cfg.strict_history,
    )
}

/// The reasoning level a model with `control` takes for the level `level` the session had:
/// the same when it accepts it, else the highest it accepts below it (or its lowest), and
/// the model's own default when it cannot be set or turned off. Unknown control: kept.
fn clamp_reasoning(
    level: Option<ReasoningLevel>,
    control: Option<&ReasoningControl>,
) -> Option<ReasoningLevel> {
    use ReasoningLevel::Off;
    let (Some(level), Some(control)) = (level, control) else {
        return level;
    };
    if !control.adjustable {
        return None;
    }
    if control.levels.contains(&level) {
        return Some(level);
    }
    if level == Off {
        return None;
    }
    let on = || control.levels.iter().copied().filter(|l| *l != Off);
    on().filter(|l| *l <= level).max().or_else(|| on().min())
}

/// "18K tokens", "850 tokens".
fn tokens_words(n: u32) -> String {
    if n >= 1000 {
        format!("{}K tokens", (n + 500) / 1000)
    } else {
        format!("{n} tokens")
    }
}

/// "2.5 min", "40 s".
fn duration_words(secs: f32) -> String {
    if secs >= 59.5 {
        let min = secs / 60.0;
        if min >= 9.95 {
            format!("{min:.0} min")
        } else {
            format!("{min:.1} min").replace(".0 ", " ")
        }
    } else {
        format!("{:.0} s", secs.max(1.0))
    }
}

/// The next event of the local models hub, when the engine has its events; never, when it
/// has not (or the hub is gone). Cancel-safe, so it can sit in every `select!`.
async fn next_local(
    rx: &mut Option<tokio::sync::broadcast::Receiver<crate::local_hub::LocalEvent>>,
) -> crate::local_hub::LocalEvent {
    use tokio::sync::broadcast::error::RecvError;
    loop {
        let Some(r) = rx.as_mut() else {
            return std::future::pending().await;
        };
        match r.recv().await {
            Ok(e) => return e,
            // Missed events: the next ones still say where the server is.
            Err(RecvError::Lagged(_)) => {}
            Err(RecvError::Closed) => *rx = None,
        }
    }
}

/// The next domain the allowlist proxy asks about; pending while there is no proxy.
async fn next_ask(
    rx: &mut Option<mpsc::UnboundedReceiver<crate::netproxy::DomainAsk>>,
) -> crate::netproxy::DomainAsk {
    loop {
        let Some(r) = rx.as_mut() else {
            return std::future::pending().await;
        };
        match r.recv().await {
            Some(ask) => return ask,
            None => *rx = None,
        }
    }
}

const COMPACT_INSTRUCTION: &str = "The conversation history is about to be cleared to free context. \
Write a summary that lets you continue the work without it. Use exactly these sections:\n\
## Goal\n## User instructions (verbatim)\n## State: done / in progress / next\n## Decisions and reasons\n\
## Files changed (path: what)\n## Facts from files read (path:lines: fact)\n## Commands that mattered and their outcome\n\
## Open problems\nBe specific and brief. Keep the handles of the evidence you cite (`#6.3`) and \
of the attached files you rely on (`#6.f1`, a page as `#6.f1:p3`), so they can be recalled. Do not \
call any tools.";

enum TurnEnd {
    Interrupted { partial: String },
    Overflow(String),
    Error(String),
    Shutdown,
}

struct Streamed {
    message: Message,
    stop: StopReason,
    usage: Usage,
    timings: Option<Timings>,
    /// How long each reasoning block took, in order ([`Shown::reasoning_ms`]).
    reasoning_ms: Vec<u64>,
    /// The model that answered (`StreamEvent::Started`), as the provider named it.
    served: Option<String>,
    /// Whether the provider asked for progress notes (`StreamEvent::Started.notes`): its
    /// thinking blocks with words are notes ([`Shown::notes`]).
    notes: bool,
    /// Attempts that failed to start before this one did.
    retries: u32,
    /// From the first attempt to the end of the answer.
    wall_ms: u64,
    /// From the start of the attempt that answered to its first block.
    ttft_ms: Option<u64>,
    /// The pages the answer cited (`StreamEvent::Sources`), for [`Shown::sources`].
    sources: Vec<low_types::WebSource>,
}

struct Engine {
    cfg: EngineConfig,
    ctx: ContextEngine,
    tools: Vec<Arc<dyn Tool>>,
    /// The [`ToolSource::stamp`] `tools` were read at.
    tools_stamp: u64,
    /// The stamp the source's tools were last compared with the epoch's at.
    tools_checked: u64,
    /// The new tool list of each server the user was told changed, since `tools` were
    /// read: each change is told once.
    tools_noticed: BTreeMap<String, Vec<ToolSpec>>,
    perms: Permissions,
    /// How shell commands run: as v0.1, in the OS sandbox, or not at all.
    sandbox: crate::sandbox::Session,
    /// The shell commands run in, resolved again as each epoch starts: the prompt's
    /// environment note and `bash` read the same one.
    shell: Arc<crate::shell::ShellSpec>,
    /// The session's background commands (lane B2).
    procs: Arc<crate::procs::ProcTable>,
    /// The scans around commands that let a rewind undo what they changed (lane F5).
    checkpoint: Arc<crate::checkpoint::Checkpoints>,
    /// The sandbox's allowlist proxy (lane K2).
    proxy: Arc<crate::netproxy::Proxy>,
    /// The domains it asks about while a foreground command runs ([`Self::domain_ask`]).
    proxy_asks: Option<mpsc::UnboundedReceiver<crate::netproxy::DomainAsk>>,
    /// The domains asked about on the approval card and not answered yet.
    domain_cards: Vec<(RequestId, crate::netproxy::DomainAsk)>,
    tool_state: Arc<Mutex<ToolState>>,
    subscribers: Vec<mpsc::UnboundedSender<Event>>,
    ops: mpsc::UnboundedReceiver<Op>,
    attach_rx: mpsc::UnboundedReceiver<AttachReply>,
    /// Ops that wait for the running turn to end, in the order they came; the user
    /// messages among them are listed for frontends by their id.
    queued: VecDeque<(QueueId, Op)>,
    next_queued: u64,
    /// A usage limit stopped the last turn: what is queued waits until the user sends
    /// another message, so it does not run into the same limit at once.
    held: bool,
    next_request: u64,
    stats: SessionStats,
    todos: Vec<Todo>,
    /// The user's edit of the list while a turn runs (`Op::EditTodos`): it is applied at
    /// the next step boundary (with the tool results), or when the turn ends.
    edited_todos: Option<Vec<Todo>>,
    live: Option<LiveTurn>,
    pending: Vec<Pending>,
    busy: bool,
    /// The compaction that runs now: what the model streams is its summary, not an answer.
    compacting: Option<Compaction>,
    shutdown: bool,
    info: SessionInfo,
    session_dir: PathBuf,
    reasoning: Option<ReasoningLevel>,
    denials: u32,
    /// What Allow everything let through in this turn without asking.
    by_mode: ByMode,
    /// Notes re-injected verbatim into every new epoch.
    pins: Vec<String>,
    log: Option<crate::session::SessionLog>,
    /// A new session's log and the records it will start with, while the session is a
    /// draft (nothing said yet); `None` once it is written, and for a resumed session.
    draft: Option<(PathBuf, Vec<crate::session::Record>)>,
    /// Marks this process as the session's only writer; released when the engine stops.
    _lock: Option<crate::session::lock::SessionLock>,
    /// Another process has this session open, so nothing here is saved.
    lock_notice: Option<String>,
    /// Why the chat is not in its default mode, Allow everything: told to the first
    /// window that attaches.
    mode_notice: Option<String>,
    logged_changes: usize,
    /// (user item, number of file changes before it) for rewind.
    checkpoints: Vec<(low_types::ItemId, usize)>,
    title_logged: bool,
    /// `!` commands run so far, for their call ids.
    shell_runs: u32,
    /// What the host gave beyond the config: where the model is readied and switched, and
    /// the local models hub's events.
    extras: Extras,
    /// The epoch whose system prompt and tools were last pre-warmed.
    prewarmed: Option<u32>,
    /// What keeps the session from going on as it is (its banner), as last told
    /// ([`Event::Problem`]).
    problem: Option<SessionProblem>,
    /// The prices requests are costed at.
    book: Arc<crate::pricing::PriceBook>,
    /// Who pays for the session's model; set again on `Op::SetModel`.
    billing: low_types::Billing,
    /// The model's price before the served model is known; set again on `Op::SetModel`.
    rate: Option<low_types::Rate>,
    /// Where finished requests are recorded besides the session log.
    usage: Arc<dyn crate::usage::UsageSink>,
    /// The number of the session's last recorded request.
    usage_seq: u32,
    /// The request `stream_once` last gave up on after it had started: what the provider
    /// had counted by then, for its caller to record as `partial`.
    cut: Option<Streamed>,
    /// An effort change that makes the model read everything again was explained.
    effort_warned: bool,
    /// What the request `stream_once` sends now holds, for its record's cache verdict.
    sent: Option<Sent>,
    /// The session's last recorded request: what the next one expects to read back.
    cache_prev: Option<Sent>,
    /// A rewind cut the conversation since the last request.
    rewound: bool,
    /// The cache misses told this session: once per reason.
    misses_told: std::collections::BTreeSet<CacheMiss>,
    /// Text the user steered with ([`Op::Steer`]) while a turn runs, in order: it rides
    /// on the step's results, or becomes the next message.
    steer: Vec<String>,
    /// What the session's model can do, when known ([`known_caps`], [`Engine::learn_caps`]).
    caps: Option<Capabilities>,
    /// The model's provider was asked for its capabilities (once per model).
    caps_asked: bool,
    /// The last request was refused for its size ([`ProviderError::BodyTooLarge`]): the
    /// compaction that follows sends a slimmer conversation ([`slim_for_summary`]).
    too_large: bool,
    /// What the prompt-cache key is made from, when not the session's id: a fork keeps its
    /// parent's ([`crate::session::LoadedSession::cache_seed`]), so it reads its cache.
    cache_seed: Option<String>,
    /// The attached files' store ([`Extras::files`], else one under `cfg.paths`).
    files: Arc<crate::attach::Store>,
    /// The files told as gone from the store (one notice each).
    gone_told: std::collections::HashSet<low_types::BlobId>,
    /// A file went from the store since the last request: a cache miss is `files`.
    files_gone: bool,
    /// Allow rules the session was given besides its files' (`--allow`): kept when the
    /// configuration is read again ([`Op::Reconfigure`]).
    given_allow: Vec<String>,
    /// A configuration read again whose epoch-fixed part ([`EpochFixed`]) waits for the
    /// next context epoch ([`Engine::adopt_config`]).
    next_config: Option<Box<Config>>,
    /// Why the configuration did not read when it was last read again, as told (once).
    config_told: Option<String>,
    /// The running turn's sub-agents, each node with its steps ([`Snapshot::agents`]).
    turn_agents: Vec<low_types::AgentSnapshot>,
    /// What the running turn's sub-agents spent together (`[agents] turn_*`).
    turn_budget: crate::subagent::TurnBudget,
    /// The turn limit its sub-agents reached: later `task` calls of the turn are refused.
    turn_limit: Option<crate::subagent::Limit>,
    /// Held by a sub-agent's command that may write, so one runs at a time among the
    /// session's sub-agents ([`ChildOf::bash_turn`]).
    bash_turn: Arc<tokio::sync::Mutex<()>>,
}

/// What of the configuration a context epoch keeps fixed, because it is in every
/// request's prefix (plan-tui-settings 2.8, 5.5): a change of it read mid-epoch
/// ([`Op::Reconfigure`]) waits for the next epoch, where the engine rebuilds its prefix
/// anyway (a compaction, `/clear`, a change of model or of memory).
#[derive(Clone, Debug, PartialEq)]
struct EpochFixed {
    /// `[ui] reasoning`: what reasoning blocks bring back.
    display: low_types::ThinkingDisplay,
    /// `[cache]`: how long the provider keeps the prefix and the tail.
    cache: low_types::CachePlan,
    /// `[tools] web_search`, and each provider's own `web_search`.
    web_search: bool,
    searches: Vec<(String, Option<bool>)>,
    /// `[memory]`: the memory files in block B.
    memory: crate::config::MemoryConfig,
    /// `[skills] disabled`: the skills index in block B and the `skill` tool.
    skills_disabled: Vec<String>,
    /// `[agents] enabled` and `local`: whether the `task` tool is in the tool list.
    agents: (bool, bool),
    /// `[shell] windows` and `path`: the shell the environment note names.
    shell: (low_types::ShellChoice, Option<PathBuf>),
}

impl EpochFixed {
    fn of(c: &Config) -> Self {
        Self {
            display: c.ui.reasoning,
            cache: c.cache,
            web_search: c.tools.web_search,
            searches: c
                .providers
                .iter()
                .map(|(id, p)| (id.clone(), p.web_search))
                .collect(),
            memory: c.memory.clone(),
            skills_disabled: c.skills.disabled.clone(),
            agents: (c.agents.enabled, c.agents.local),
            shell: (c.shell.windows, c.shell.path.clone()),
        }
    }
}

/// config.toml and, in a trusted `cwd`, the project's layers, as a session reads them
/// (`wiring::session_config`, without the project's MCP servers and hooks, which only a
/// new session takes, and without reading the project list).
fn read_config(paths: &Paths, cwd: &std::path::Path, trusted: bool) -> Result<Config, String> {
    let user = crate::config::load_user(paths).map_err(|e| e.to_string())?;
    crate::config::project::layered_with(&user, cwd, trusted, false).map_err(|e| e.to_string())
}

/// What a request held that decides how much of it the provider should read from its
/// cache (plan-frontier 3.4.5).
#[derive(Clone, Debug)]
struct Sent {
    epoch: u32,
    model: String,
    effort: ReasoningConfig,
    system: crate::prompt::System,
    tools: Arc<[ToolSpec]>,
    /// When it was sent; for the request a later one compares with, when it ended.
    at: Instant,
    /// Its prompt, as the provider counted it (`Usage::prompt_total`).
    prompt: u64,
}

/// How much `now` should have read from the cache after `prev`, the request before it, and
/// why it read less (`read` against [`low_types::CACHE_MISS_BELOW`] of that). Nothing is
/// expected across epochs and models, which start a cache of their own on purpose.
fn cache_verdict(
    prev: Option<&Sent>,
    now: &Sent,
    read: u64,
    rewound: bool,
    gone: bool,
    ttl: Duration,
) -> (u64, Option<CacheMiss>) {
    let Some(prev) = prev.filter(|p| p.epoch == now.epoch && p.model == now.model) else {
        return (0, None);
    };
    let expect = prev.prompt;
    if expect == 0 || read as f64 >= low_types::CACHE_MISS_BELOW * expect as f64 {
        return (expect, None);
    }
    let why = if *prev.tools != *now.tools {
        CacheMiss::Tools
    } else if prev.system != now.system {
        CacheMiss::System
    } else if rewound {
        CacheMiss::Rewind
    } else if gone {
        CacheMiss::Files
    } else if prev.effort != now.effort {
        CacheMiss::Effort
    } else if now.at.saturating_duration_since(prev.at) > ttl {
        CacheMiss::Expired
    } else {
        CacheMiss::Unknown
    };
    (expect, Some(why))
}

/// How long the provider keeps the tail of the prompt (`[cache] tail_ttl`).
fn ttl_of(t: low_types::CacheTtl) -> Duration {
    match t {
        low_types::CacheTtl::Short => Duration::from_secs(5 * 60),
        low_types::CacheTtl::Long => Duration::from_secs(60 * 60),
    }
}

/// The notice of a cache miss: `tokens` re-read (`48K`), `price` (`, $0.19`) or empty.
fn miss_words(why: CacheMiss, tokens: &str, price: &str) -> String {
    match why {
        CacheMiss::Unknown => format!(
            "The provider did not reuse the cached prompt this time (re-read {tokens} tokens{price})."
        ),
        _ => format!(
            "Cache missed ({}): re-read {tokens} tok{price}",
            why.words()
        ),
    }
}

/// Tokens in a notice's words: `950`, `48K`, `1.2M`.
fn tok(n: u64) -> String {
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => format!("{}K", (n + 500) / 1_000),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

/// Whether `model` on `kind` takes an effort change as a control message
/// ([`Control::Effort`]) instead of a change at the top of the request, which makes the
/// provider read the whole conversation again: per-message effort on Claude, a
/// `configuration_update` item on the Responses route for GPT-6 and later (that list is
/// not published; GPT-6 and later is what OpenAI's guide says).
pub fn takes_effort_control(kind: ProviderKind, model: &str) -> bool {
    match kind {
        ProviderKind::Anthropic => low_providers::anthropic::per_message_effort(model),
        // The Responses kind is the ChatGPT plan route, which LOW runs without
        // `configuration_update` items (`OpenAiResponses::plan_route`): a change replaces
        // the top-level effort, and the user is told it re-reads the conversation.
        ProviderKind::OpenAiResponses => false,
        _ => false,
    }
}

/// `/stats`: the session's totals, and who pays for them in the words of ui-spec 7.9.
/// Cache writes and reasoning show only when there were some; a local model's last line
/// is "Local": it costs no money.
fn stats_report(s: &SessionStats, billing: low_types::Billing) -> String {
    use low_types::Billing;
    let u = &s.usage;
    let mut prompt = format!("{} cached", u.cache_read);
    if u.cache_write > 0 {
        prompt.push_str(&format!(", {} cache-written", u.cache_write));
    }
    let mut output = u.output.to_string();
    if let Some(r) = u.reasoning.filter(|&r| r > 0) {
        output.push_str(&format!(" ({r} reasoning)"));
    }
    let mut body = format!(
        "turns {} · requests {} · prompt tokens {} ({prompt}) · output tokens {output}\nreading {:.1}s · writing {:.1}s · tools {:.1}s",
        s.turns,
        s.requests,
        u.prompt_total(),
        s.read_ms / 1000.0,
        s.gen_ms / 1000.0,
        s.tool_ms as f64 / 1000.0
    );
    if let Some(r) = s.last_read_tps {
        body.push_str(&format!("\nlast reading speed {r:.0} tok/s"));
    }
    if let Some(g) = s.last_gen_tps {
        body.push_str(&format!(" · writing speed {g:.1} tok/s"));
    }
    let unpriced = match s.unpriced {
        1 => "1 request has no price".to_string(),
        n => format!("{n} requests have no price"),
    };
    let pays = match billing {
        Billing::Local => Some("Local".to_string()),
        Billing::Plan => Some("Included in your ChatGPT plan".to_string()),
        Billing::Metered if s.requests == 0 => None,
        Billing::Metered if s.unpriced == 0 => Some(format!("cost {}", money(s.cost_usd))),
        Billing::Metered if s.unpriced >= s.requests => Some("no price".to_string()),
        Billing::Metered => Some(format!("cost {} · {unpriced}", money(s.cost_usd))),
    };
    if let Some(p) = pays {
        body.push('\n');
        body.push_str(&p);
    }
    body
}

/// The content indices of `m`'s progress notes: its reasoning blocks with words in them
/// (under `display: "updates"` a block of reasoning comes back empty).
fn note_indices(m: &Message) -> Vec<u32> {
    m.content
        .iter()
        .enumerate()
        .filter(
            |(_, b)| matches!(b, ContentBlock::Thinking { text, .. } if !text.trim().is_empty()),
        )
        .map(|(i, _)| i as u32)
        .collect()
}

/// Money in the words of ui-spec 7.9: `$0.042` below one dollar, `$1.37` from one.
fn money(usd: f64) -> String {
    if usd < 0.9995 {
        format!("${usd:.3}")
    } else {
        format!("${usd:.2}")
    }
}

/// The built-ins a sub-agent never gets, whatever `[agents] tools` says: it cannot edit,
/// ask, plan or start sub-agents of its own.
const CHILD_NEVER: [&str; 8] = [
    "ask",
    "bash_kill",
    "bash_output",
    "edit",
    "exit_plan",
    "task",
    "todo",
    "write",
];

/// How long an interrupted sub-agent has to end its turn before it is shut down.
const CHILD_GRACE: Duration = Duration::from_secs(5);

/// What the engine says when the model has called tools for a while without a word
/// (plan-frontier 3.2, layer 4).
pub const NARRATE_NUDGE: &str = "The user hasn't heard from you in a while: say in a few words what you're doing, then continue.";

/// Tool steps in a row with nothing said before the nudge, and nudges a turn at most.
const NARRATE_AFTER: u32 = 5;
const NARRATE_MAX: u32 = 2;

/// What an image in a tool result is counted as, before the provider says (`read` of an
/// image, `recall` of an attached one).
const IMAGE_TOKENS: u32 = 1_500;

/// What the engine says when a message has used its model steps (`[agent] max_steps`): one
/// more request, whose answer ends the turn and whose tool calls do not run.
pub const STEP_LIMIT_NUDGE: &str = "You have reached the step limit for this message. Do not call tools. Say what is done, what is not, and what you would do next.";

/// The result of a call made in the answer to [`STEP_LIMIT_NUDGE`].
const STEP_LIMIT_NOT_RUN: &str = "Not run: the step limit for this message was reached.";

/// The notice when a turn ends at its step limit.
pub fn step_limit_notice(max_steps: u32) -> String {
    format!(
        "stopped after {max_steps} steps, the limit for one message; the last answer says what is done and what is not"
    )
}

/// What the engine says, once a turn, when the model ends its turn with items of its todo
/// list still open; the open items are listed before it ([`open_todos_reminder`]).
pub const TODO_NUDGE: &str = "If the work is not finished, continue it now. If these items no longer apply, update the list with `todo`, then give your answer.";

/// The reminder for the items of `todos` that are not done (pending or in progress), or
/// `None` when every item is done or there is no list.
fn open_todos_reminder(todos: &[low_types::Todo]) -> Option<String> {
    let open: Vec<&low_types::Todo> = todos
        .iter()
        .filter(|t| t.status != low_types::TodoStatus::Done)
        .collect();
    if open.is_empty() {
        return None;
    }
    let items: Vec<String> = open
        .iter()
        .map(|t| {
            let mark = match t.status {
                low_types::TodoStatus::InProgress => "[~]",
                _ => "[ ]",
            };
            format!("{mark} {}", t.text)
        })
        .collect();
    Some(format!(
        "You ended your turn, but your todo list still has open items:\n{}\n{TODO_NUDGE}",
        items.join("\n")
    ))
}

/// The system prompt of a session (`child`: a sub-agent's).
fn system_prompt(
    cfg: &EngineConfig,
    profile: Profile,
    env: &crate::prompt::PromptEnv,
    memory: &str,
    child: bool,
) -> crate::prompt::System {
    if child {
        crate::prompt::build_child(profile, env, memory)
    } else {
        let skills_index =
            crate::skills::index(&crate::skills::for_profile(&cfg.skills, &cfg.profile));
        crate::prompt::build(
            profile,
            &cfg.profile,
            env,
            memory,
            cfg.system_extra.as_deref(),
            &skills_index,
        )
    }
}

/// Block B's sentence of where the model runs ([`crate::prompt::identity`]).
fn identity_of(cfg: &EngineConfig) -> String {
    let via = if cfg.kind == ProviderKind::OpenAiResponses {
        "through the ChatGPT plan"
    } else if cfg.kind.is_local() {
        "on this computer"
    } else {
        ""
    };
    crate::prompt::identity(&cfg.model_ref.model, &cfg.model_ref.provider, via)
}

pub fn spawn(cfg: EngineConfig) -> EngineHandle {
    spawn_with(cfg, Extras::default())
}

/// [`spawn`], with what a host gives beyond the config. The handle and the engine share
/// `extras.children`, or a new registry when it is `None`: the engine puts each sub-agent
/// it starts in it, and [`EngineHandle::attach_agent`] finds it there.
pub fn spawn_with(cfg: EngineConfig, mut extras: Extras) -> EngineHandle {
    let (ops_tx, ops_rx) = mpsc::unbounded_channel();
    let (att_tx, att_rx) = mpsc::unbounded_channel();
    let children = extras.children.get_or_insert_with(Default::default).clone();
    let engine = Engine::new(cfg, extras, ops_rx, att_rx);
    tokio::spawn(engine.run());
    EngineHandle {
        ops: ops_tx,
        attach: att_tx,
        children,
    }
}

impl Engine {
    fn new(
        cfg: EngineConfig,
        extras: Extras,
        ops: mpsc::UnboundedReceiver<Op>,
        attach_rx: mpsc::UnboundedReceiver<AttachReply>,
    ) -> Self {
        let local = cfg.kind.is_local();
        let profile = if local { Profile::Lean } else { Profile::Full };
        let policy = policy_for(&cfg, None);
        // A sub-agent's log goes in its parent session's folder, out of the sidebar's way.
        let project_dir = match &extras.child {
            Some(child) => child.root.clone(),
            None => cfg.paths.sessions_dir().join(project_key(&cfg.cwd)),
        };
        let mut id = match cfg.resume.as_ref().and_then(|r| r.info.as_ref()) {
            Some(info) => info.id.clone(),
            None => new_session_id(),
        };
        // A batch's children start in the same minute: one never takes another's id.
        if extras.child.is_some() {
            let taken = |id: &SessionId| {
                let log = project_dir.join(format!("{}.jsonl", id.0));
                log.exists() || crate::session::lock::lock_path(&log).exists()
            };
            while taken(&id) {
                id = new_session_id();
            }
        }
        let session_dir = project_dir.join(&id.0);
        let mem_budget = if local {
            cfg.config.memory.budget_local
        } else {
            cfg.config.memory.budget_cloud
        };
        let memory = crate::memory::load_with(
            &cfg.paths.global_memory(),
            &cfg.cwd,
            &cfg.config.memory,
            mem_budget,
            cfg.trusted,
            &cfg.profile.memory,
        );
        // A sub-agent runs in its parent's shell.
        let shell = match extras.child.as_ref().and_then(|c| c.shell.clone()) {
            Some(parent) => parent,
            None => Arc::new(crate::shell::ShellSpec::resolve(&cfg.config.shell)),
        };
        let env = crate::prompt::PromptEnv::detect(&cfg.cwd)
            .with_shell(&shell)
            .with_identity(identity_of(&cfg));
        let system = system_prompt(
            &cfg,
            profile,
            &env,
            &crate::memory::render(&memory, &cfg.cwd),
            extras.child.is_some(),
        );
        let (tools, tools_stamp) = Self::load_tools(&cfg, &extras, profile);
        let specs = tools::specs(&tools, profile);
        let reasoning = cfg.reasoning;
        let extra = Self::extra_for(&cfg, reasoning);
        let mut ctx = ContextEngine::new(policy, system, specs, extra, session_dir.join("spill"));
        ctx.set_request_settings(cfg.config.ui.reasoning, cfg.config.cache);
        let mut perms =
            Permissions::new(&cfg.config.permissions, cfg.mode, &cfg.cwd, cfg.auto_basis);
        perms.dialect = shell.dialect();
        perms.add_readable(&session_dir);
        if let Some(child) = &extras.child {
            for rule in &child.granted {
                perms.grant_session(rule.clone());
            }
        }
        let sandbox = crate::sandbox::for_session(
            &cfg.config,
            &cfg.paths,
            &cfg.cwd,
            &session_dir,
            &cfg.sandbox_roots,
        );
        perms.sandboxed = matches!(sandbox, crate::sandbox::Session::Wrapped(_));
        perms.always_ask_to_leave = cfg.config.sandbox.always_ask_to_leave;
        let default_mode = cfg
            .profile
            .info
            .default_mode
            .unwrap_or(cfg.config.permissions.default_mode);
        let mode_notice = (extras.child.is_none()
            && default_mode == PermissionMode::AllowAll
            && cfg.mode != PermissionMode::AllowAll
            && !cfg.allow_all_acked.get())
        .then(|| crate::permissions::ALLOW_ALL_DEFAULT_UNCONFIRMED.to_string());
        let proxy = sandbox.proxy();
        // A sub-agent's commands are checkpointed with its parent's session.
        let checkpoint = match extras.child.as_ref().and_then(|c| c.checkpoint.clone()) {
            Some(parent) => parent,
            None => Arc::new(crate::checkpoint::Checkpoints::new(
                &cfg.cwd,
                &session_dir,
                &cfg.config.rewind,
            )),
        };
        let now = jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M")
            .to_string();
        let info = match cfg.resume.as_ref().and_then(|r| r.info.clone()) {
            Some(mut i) => {
                i.title = cfg.resume.as_ref().map(|r| r.title());
                // It works where it is opened: a project that moved has a new folder.
                i.cwd = cfg.cwd.display().to_string();
                i
            }
            None => SessionInfo {
                id: id.clone(),
                cwd: cfg.cwd.display().to_string(),
                title: None,
                created: now.clone(),
            },
        };
        let log_path = project_dir.join(format!("{}.jsonl", id.0));
        let owner = if cfg.headless {
            "headless"
        } else {
            "interactive"
        };
        let (lock, lock_notice) = match crate::session::lock::SessionLock::acquire(&log_path, owner)
        {
            Ok(l) => (Some(l), None),
            Err(e @ crate::session::lock::LockError::Held { .. }) => (
                None,
                Some(format!("{e}; nothing in this window will be saved to it")),
            ),
            Err(e) => {
                tracing::warn!("cannot lock the session log: {e}");
                (None, None)
            }
        };
        // Ids go on from the session's last open; what outlived a crash is stopped. Not
        // when another LOW holds the session: its commands are its own.
        let procs = Arc::new(match lock_notice {
            None => crate::procs::ProcTable::open(cfg.config.shell.background_max, &session_dir),
            Some(_) => crate::procs::ProcTable::new(cfg.config.shell.background_max),
        });
        // A resumed session appends to its log. A new one is a draft: its records wait
        // here until the user's first message, turn or command, and a session left
        // before that leaves nothing on disk ([`Record::starts_conversation`]).
        let model = cfg.model_ref.to_string();
        let (log, draft) = if lock_notice.is_some() {
            (None, None)
        } else if cfg.resume.is_some() {
            match crate::session::SessionLog::open(&log_path) {
                Ok(mut l) => {
                    l.write(&crate::session::Record::Resume {
                        at: now.clone(),
                        model,
                        shell: Some(shell.name().to_string()),
                    });
                    (Some(l), None)
                }
                Err(e) => {
                    tracing::warn!("sessions will not be saved: {e}");
                    (None, None)
                }
            }
        } else {
            let header = crate::session::Record::Session {
                v: 1,
                id: id.clone(),
                cwd: cfg.cwd.display().to_string(),
                created: now.clone(),
                model,
                low: env!("CARGO_PKG_VERSION").to_string(),
                // Left out for the built-in, so its log is as before.
                profile: (cfg.profile.id() != crate::profiles::DEFAULT)
                    .then(|| cfg.profile.id().to_string()),
                forked_from: None,
                shell: Some(shell.name().to_string()),
            };
            (None, Some((log_path.clone(), vec![header])))
        };
        let (book, problems) = crate::pricing::PriceBook::load(&cfg.config, &cfg.paths);
        for p in problems {
            tracing::warn!("{p}");
        }
        let (billing, rate) = crate::pricing::session_price(
            &book,
            &cfg.config,
            &cfg.model_ref,
            cfg.kind,
            cfg.pricing.as_ref(),
        );
        let usage = extras
            .usage
            .clone()
            .unwrap_or_else(|| crate::usage::ledger_sink(&cfg.paths, &cfg.config));
        let caps = known_caps(&cfg);
        let files = extras
            .files
            .clone()
            .unwrap_or_else(|| crate::attach::Store::open(&cfg.paths, &cfg.config.attachments));
        // The rules the files give, so those given besides (`--allow`) outlive a reload. A
        // sub-agent is never reconfigured.
        let given_allow = match extras.child {
            Some(_) => Vec::new(),
            None => {
                let files = read_config(&cfg.paths, &cfg.cwd, cfg.trusted)
                    .map(|c| c.permissions.allow)
                    .unwrap_or_default();
                let allow = &cfg.config.permissions.allow;
                allow
                    .iter()
                    .filter(|r| !files.contains(r))
                    .cloned()
                    .collect()
            }
        };
        let mut engine = Self {
            cfg,
            ctx,
            tools,
            tools_stamp,
            tools_checked: tools_stamp,
            tools_noticed: BTreeMap::new(),
            perms,
            sandbox,
            shell,
            procs,
            checkpoint,
            proxy: proxy.clone(),
            proxy_asks: proxy.take_asks(),
            domain_cards: Vec::new(),
            tool_state: Arc::new(Mutex::new(ToolState::default())),
            subscribers: Vec::new(),
            ops,
            attach_rx,
            queued: VecDeque::new(),
            next_queued: 1,
            held: false,
            next_request: 1,
            stats: SessionStats::default(),
            todos: Vec::new(),
            edited_todos: None,
            live: None,
            pending: Vec::new(),
            busy: false,
            compacting: None,
            shutdown: false,
            info,
            session_dir,
            reasoning,
            denials: 0,
            by_mode: ByMode::default(),
            pins: Vec::new(),
            log,
            draft,
            _lock: lock,
            lock_notice,
            mode_notice,
            logged_changes: 0,
            checkpoints: Vec::new(),
            title_logged: false,
            shell_runs: 0,
            extras,
            prewarmed: None,
            problem: None,
            book,
            billing,
            rate,
            usage,
            usage_seq: 0,
            cut: None,
            effort_warned: false,
            sent: None,
            cache_prev: None,
            rewound: false,
            misses_told: Default::default(),
            steer: Vec::new(),
            caps,
            caps_asked: false,
            too_large: false,
            cache_seed: None,
            files,
            gone_told: Default::default(),
            files_gone: false,
            given_allow,
            next_config: None,
            config_told: None,
            turn_agents: Vec::new(),
            turn_budget: crate::subagent::TurnBudget::of(&Default::default()),
            turn_limit: None,
            bash_turn: Arc::new(tokio::sync::Mutex::new(())),
        };
        engine.sync_inputs();
        // What commands change goes to this session's list (lane F5); a sub-agent's, with
        // its parent's scanner, to its parent's.
        if engine.extras.child.is_none() {
            engine.checkpoint.attach(engine.tool_state.clone());
        }
        // Before the saved conversation is restored: a resumed epoch offers what it did.
        let server_tools = engine.server_tools();
        engine.ctx.set_server_tools(server_tools);
        engine.restore_saved();
        engine.problem = engine
            .folder_problem()
            .or_else(|| engine.context_full().then_some(SessionProblem::ContextFull));
        engine
    }

    /// The tools of an engine for `profile`: the built-ins (a sub-agent's only those it is
    /// given), `task` when sub-agents are offered, sorted by name; then the source's,
    /// sorted by server and name, so a server that lists its tools in another order does
    /// not change the cached prefix. With the stamp the source's were read at.
    fn load_tools(
        cfg: &EngineConfig,
        extras: &Extras,
        profile: Profile,
    ) -> (Vec<Arc<dyn Tool>>, u64) {
        let mut tools = tools::registry_for(&cfg.profile);
        if let Some(child) = &extras.child {
            // Read-only in v0.2, and nobody to ask: whatever `[agents] tools` names.
            tools.retain(|t| {
                child.tools.iter().any(|n| n == t.name()) && !CHILD_NEVER.contains(&t.name())
            });
        }
        if crate::subagent::offered(&cfg.config, cfg.kind, extras.child.is_some())
            && cfg.profile.offers("task")
        {
            tools.push(Arc::new(tools::Task));
        }
        // The skills the system prompt lists, loaded by name (a sub-agent has no index).
        let skills = crate::skills::for_profile(&cfg.skills, &cfg.profile);
        if !skills.is_empty() && extras.child.is_none() {
            tools.push(Arc::new(tools::SkillTool::new(skills)));
        }
        tools.sort_by(|a, b| a.name().cmp(b.name()));
        let mut stamp = 0;
        if let Some(source) = extras.tools.as_ref().filter(|_| extras.child.is_none()) {
            let mut set = source.tools(profile);
            stamp = set.stamp;
            set.tools
                .sort_by(|a, b| (a.server(), a.name()).cmp(&(b.server(), b.name())));
            tools.extend(set.tools);
        }
        (tools, stamp)
    }

    /// The tool profile of the session's model.
    fn profile(&self) -> Profile {
        if self.cfg.kind.is_local() {
            Profile::Lean
        } else {
            Profile::Full
        }
    }

    /// Read the tools again (an epoch starts, the profile changed, or a listing ended), and
    /// give the epoch their specs when they changed.
    fn reload_tools(&mut self) {
        let profile = self.profile();
        let (tools, stamp) = Self::load_tools(&self.cfg, &self.extras, profile);
        let specs = tools::specs(&tools, profile);
        self.tools = tools;
        self.tools_stamp = stamp;
        self.tools_checked = stamp;
        self.tools_noticed.clear();
        if *self.ctx.epoch().tools != *specs {
            let system = self.ctx.epoch().system.clone();
            let extra = self.ctx.epoch().extra.clone();
            self.ctx.replace_system(system, specs, extra);
        }
    }

    /// The source's tools changed since the epoch read them. Before anything is sent the
    /// new list is taken at once; after, the epoch keeps its list (its cached prefix holds)
    /// and each server whose tools changed says so once per change.
    fn note_tool_changes(&mut self) {
        let Some(source) = self.extras.tools.clone() else {
            return;
        };
        let stamp = source.stamp();
        if self.extras.child.is_some() || stamp == self.tools_checked {
            return;
        }
        if self.ctx.epoch_items().is_empty() {
            self.reload_tools();
            return;
        }
        self.tools_checked = stamp;
        let profile = self.profile();
        let by_server = |tools: &[Arc<dyn Tool>]| {
            let mut m: BTreeMap<String, Vec<ToolSpec>> = BTreeMap::new();
            for t in tools {
                if let Some(server) = t.server() {
                    m.entry(server.to_string())
                        .or_default()
                        .push(t.spec(profile));
                }
            }
            m
        };
        let before = by_server(&self.tools);
        let now = by_server(&source.tools(profile).tools);
        let servers: std::collections::BTreeSet<&String> =
            before.keys().chain(now.keys()).collect();
        let mut changed = Vec::new();
        for server in servers {
            let new = now.get(server).cloned().unwrap_or_default();
            if before.get(server).map_or(&[][..], Vec::as_slice) == new.as_slice() {
                // Back to the epoch's list.
                self.tools_noticed.remove(server);
                continue;
            }
            if self.tools_noticed.get(server) == Some(&new) {
                continue;
            }
            changed.push(server.clone());
            self.tools_noticed.insert(server.clone(), new);
        }
        for server in changed {
            self.notice(
                Level::Info,
                format!(
                    "server `{server}` changed its tools; this session uses the new list after \
                     /compact or /clear"
                ),
            );
        }
    }

    /// Wait for `fut` while answering what arrives meanwhile, as a running tool call does:
    /// an interrupt or a shutdown cancels `cancel`, attaches are answered, other ops wait
    /// ([`Self::defer`]).
    async fn pump<T>(
        &mut self,
        fut: impl std::future::Future<Output = T>,
        cancel: &CancellationToken,
    ) -> T {
        tokio::pin!(fut);
        loop {
            tokio::select! {
                r = &mut fut => return r,
                op = self.ops.recv(), if !self.shutdown => match op {
                    Some(Op::Interrupt) => cancel.cancel(),
                    Some(Op::Shutdown) | None => { cancel.cancel(); self.shutdown = true; }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
            }
        }
    }

    fn restore_saved(&mut self) {
        let Some(saved) = self.cfg.resume.take() else {
            return;
        };
        let n = saved.items.len();
        self.cache_seed = saved.cache_seed;
        self.ctx
            .restore(saved.items, saved.epoch_first, saved.epoch_id);
        self.pins = saved.pins;
        self.todos = saved.todos;
        self.checkpoints = saved.checkpoints;
        self.stats = saved.stats;
        self.usage_seq = saved.usage_seq;
        // "Allow for this session" outlives a hibernation or a restart.
        for rule in saved.allowed.iter().filter_map(|r| Rule::parse(r)) {
            self.perms.grant_session(rule);
        }
        for domain in &saved.allowed_domains {
            self.proxy.allow_session(domain);
        }
        {
            let mut st = self.tool_state.lock().unwrap();
            st.changes = saved.changes;
            self.logged_changes = st.changes.len();
            st.todos = self.todos.clone();
        }
        self.title_logged = true;
        // After hibernation nothing happened meanwhile that the model should hear of, and
        // the prompt stays as the server's cache has it.
        if n > 0 && self.extras.resume_kind == ResumeKind::Restart {
            self.ctx.queue_reminder(
                "This session was resumed after a restart; files may have changed since.",
            );
        }
        // Its commands ran in another shell before: told once, with the next message.
        if n > 0
            && let Some(r) = saved
                .shell
                .as_deref()
                .and_then(|before| self.shell.change_reminder(before))
        {
            self.ctx.queue_reminder(r);
        }
    }

    fn log(&mut self, r: crate::session::Record) {
        if let Some((path, held)) = self.draft.as_mut() {
            let starts = r.starts_conversation();
            held.push(r);
            if !starts {
                return;
            }
            // The first message: the draft becomes a session on disk, its records in order.
            let path = path.clone();
            let held = self.draft.take().map(|d| d.1).unwrap_or_default();
            match crate::session::SessionLog::open(&path) {
                Ok(mut l) => {
                    for r in &held {
                        l.write(r);
                    }
                    self.log = Some(l);
                }
                Err(e) => tracing::warn!("sessions will not be saved: {e}"),
            }
            return;
        }
        if let Some(l) = self.log.as_mut() {
            l.write(&r);
        }
    }

    /// Record file changes made since the last call, and tell frontends about tool changes.
    fn log_changes(&mut self) {
        // A bound of the command checkpoints turned tracking off (lane F5).
        for text in self.checkpoint.take_notices() {
            self.notice(Level::Warn, text);
        }
        let (new, all) = {
            let st = self.tool_state.lock().unwrap();
            let new = &st.changes[self.logged_changes.min(st.changes.len())..];
            if new.is_empty() {
                return;
            }
            (new.to_vec(), st.changes.clone())
        };
        self.logged_changes += new.len();
        let store = self.snapshot_dir();
        for c in new {
            self.log(crate::session::Record::Change {
                path: c.path.clone(),
                pre: c.pre.clone(),
                call_id: c.call_id.clone(),
                revert: c.revert,
                mode: c.mode,
                link: c.link.clone(),
                unkept: c.unkept,
            });
            if c.revert {
                continue;
            }
            if let Some(s) = crate::changes::summary(&all, &c.path, &store, &self.cfg.cwd) {
                self.emit(Event::FileChanged {
                    path: s.path,
                    call: c.call_id,
                    created: s.created,
                    added: s.added,
                    removed: s.removed,
                    hunks: s.hunks,
                    deleted: s.deleted,
                    binary: s.binary,
                });
            }
        }
    }

    /// Where file contents are saved before the session changes them.
    fn snapshot_dir(&self) -> PathBuf {
        self.session_dir.join("snapshots")
    }

    /// Files the session changed and has not reverted, with line counts against disk now.
    fn change_summaries(&self) -> Vec<low_types::FileChangeSummary> {
        let changes = self.tool_state.lock().unwrap().changes.clone();
        let commands = self.checkpoint.commands();
        crate::changes::summaries_with(&changes, &self.snapshot_dir(), &self.cfg.cwd, &|id| {
            commands.contains(id)
        })
    }

    /// The file changed under the model, so it has to read it again before editing it (a
    /// size and mtime check alone can miss a restore within the same second).
    fn forget_reads(&self, path: &std::path::Path) {
        let mut st = self.tool_state.lock().unwrap();
        st.read_files.remove(path);
        st.reads.retain(|k, _| k.0 != path);
    }

    fn extra_for(
        cfg: &EngineConfig,
        level: Option<ReasoningLevel>,
    ) -> serde_json::Map<String, Value> {
        let mut m = serde_json::Map::new();
        if cfg.kind == ProviderKind::LlamaServer
            && let Some(kw) = template_kwargs(cfg.thinking.as_ref(), level)
        {
            m.insert("chat_template_kwargs".into(), Value::Object(kw));
        }
        m
    }

    fn sampling(&self) -> Option<Sampling> {
        if self.reasoning == Some(ReasoningLevel::Off) {
            self.cfg.sampling.plain.clone()
        } else {
            self.cfg.sampling.thinking.clone()
        }
    }

    fn emit(&mut self, e: Event) {
        use crate::session::Record;
        match &e {
            Event::ItemCommitted(item) => self.log(Record::Item { item: item.clone() }),
            Event::EpochStarted { epoch, reason } => {
                let first = self.ctx.epoch().first;
                if let Some(summary) = self.ctx.items().get(first).cloned() {
                    self.log(Record::Item {
                        item: summary.clone(),
                    });
                    self.log(Record::Epoch {
                        id: *epoch,
                        reason: *reason,
                        first: summary.id,
                    });
                } else {
                    let next = self.ctx.next_item_id();
                    self.log(Record::Epoch {
                        id: *epoch,
                        reason: *reason,
                        first: next,
                    });
                }
            }
            Event::TurnFinished { stats, .. } => self.log(Record::Turn {
                stats: stats.clone(),
            }),
            Event::Todos { todos } => self.log(Record::Todos {
                todos: todos.clone(),
            }),
            _ => {}
        }
        // Whether the context is full is looked at again once an epoch starts or a turn
        // ends (`true`: it ended because the context overflowed).
        let context = match &e {
            Event::EpochStarted { .. } => Some(false),
            Event::TurnFinished { reason, .. } => Some(*reason == StopReason::ContextOverflow),
            _ => None,
        };
        self.subscribers.retain(|s| s.send(e.clone()).is_ok());
        if let Some(overflowed) = context {
            self.check_context(overflowed);
        }
    }

    /// Tell frontends the session's problem changed, when it did.
    fn set_problem(&mut self, problem: Option<SessionProblem>) {
        if self.problem != problem {
            self.problem = problem.clone();
            self.emit(Event::Problem(problem));
        }
    }

    /// Clear the session's problem when it is one `which` picks.
    fn clear_problem(&mut self, which: impl Fn(&SessionProblem) -> bool) {
        if self.problem.as_ref().is_some_and(which) {
            self.set_problem(None);
        }
    }

    /// The project folder is not there (moved, deleted, a disk not mounted).
    fn folder_problem(&self) -> Option<SessionProblem> {
        (!self.cfg.cwd.is_dir()).then(|| SessionProblem::FolderMissing {
            path: Paths::pretty(&self.cfg.cwd),
        })
    }

    /// Look at the folder again: say it is missing, or that it is back.
    fn check_folder(&mut self) {
        match self.folder_problem() {
            Some(p) => self.set_problem(Some(p)),
            None => self.clear_problem(|p| matches!(p, SessionProblem::FolderMissing { .. })),
        }
    }

    /// The context is over the compaction threshold and nothing compacts it by itself.
    fn context_full(&self) -> bool {
        !self.cfg.config.context.auto_compact
            && matches!(self.ctx.preflight(), Preflight::MustCompact { .. })
    }

    /// Say the context is full (it `overflowed`, or it is over the compaction threshold with
    /// automatic compaction off), or that it is not any more. A missing folder stays the
    /// problem.
    fn check_context(&mut self, overflowed: bool) {
        if overflowed || self.context_full() {
            if !matches!(self.problem, Some(SessionProblem::FolderMissing { .. })) {
                self.set_problem(Some(SessionProblem::ContextFull));
            }
        } else {
            self.clear_problem(|p| *p == SessionProblem::ContextFull);
        }
    }

    /// The model is ready again (it loaded, or was switched): what kept it from loading or
    /// answering is over.
    fn model_is_back(&mut self) {
        self.clear_problem(|p| {
            matches!(
                p,
                SessionProblem::LoadFailed { .. }
                    | SessionProblem::NoMemory { .. }
                    | SessionProblem::ModelStopped { .. }
                    | SessionProblem::LlamaMissing
            )
        });
    }

    /// A cloud provider answered: no connection or key problem any more.
    fn provider_is_back(&mut self) {
        self.clear_problem(|p| {
            matches!(
                p,
                SessionProblem::Offline { .. } | SessionProblem::KeyRejected { .. }
            )
        });
    }

    /// A request failed with `e`: no connection to a cloud provider, or a key it rejected,
    /// is the session's problem.
    fn provider_failed(&mut self, e: &ProviderError) {
        if self.cfg.kind.is_local() {
            return;
        }
        let provider = self.cfg.model_ref.provider.clone();
        let problem = match e {
            ProviderError::Connect { url, .. } => SessionProblem::Offline {
                provider,
                host: host_of(url),
            },
            ProviderError::Auth(m) => SessionProblem::KeyRejected {
                provider,
                // Anthropic's are told apart; OpenAI's 401 and 403 are not.
                status: match self.cfg.kind {
                    ProviderKind::Anthropic if m.starts_with("permission denied") => Some(403),
                    ProviderKind::Anthropic => Some(401),
                    _ => None,
                },
            },
            _ => return,
        };
        self.set_problem(Some(problem));
    }

    /// The model's server went away while it answered: a crash, unless it was stopped on
    /// purpose. It reads the conversation again when it starts.
    fn model_stopped(&mut self) {
        let Some(model) = self.local_model().map(str::to_string) else {
            return;
        };
        let on_purpose = self
            .extras
            .models
            .as_ref()
            .is_none_or(|s| s.stopped_on_purpose(&self.cfg.model_ref));
        if on_purpose {
            return;
        }
        let meter = self.ctx.meter();
        self.set_problem(Some(SessionProblem::ModelStopped {
            model,
            exit_code: None,
            reread_tokens: meter.used,
            reread_secs: (meter.full_reread_secs.is_finite() && meter.full_reread_secs > 0.0)
                .then(|| meter.full_reread_secs.round() as u32),
        }));
    }

    fn notice(&mut self, level: Level, text: impl Into<String>) {
        self.emit(Event::Notice {
            level,
            text: text.into(),
        });
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            agents: self
                .turn_agents
                .iter()
                .map(|a| low_types::AgentSnapshot {
                    node: a.node.clone(),
                    steps: a.steps[a.steps.len().saturating_sub(crate::subagent::STEPS_KEPT)..]
                        .to_vec(),
                })
                .collect(),
            inputs: Some(self.inputs()),
            // `None` is the built-in, so its snapshot is as before.
            profile: (self.cfg.profile.id() != crate::profiles::DEFAULT)
                .then(|| self.cfg.profile.id().to_string()),
            vision: self.caps.as_ref().map(|c| c.vision),
            session: self.info.clone(),
            items: self.ctx.items().to_vec(),
            live: self.live.clone(),
            pending: self.pending.clone(),
            meter: self.ctx.meter(),
            todos: self.todos.clone(),
            changes: self.change_summaries(),
            pins: self.pin_list(),
            queued: self.queued_messages(),
            mode: self.perms.mode,
            model: self.cfg.model_ref.clone(),
            reasoning: self.reasoning,
            reasoning_control: reasoning_control(&self.cfg),
            stats: self.stats.clone(),
            server: self.cfg.server.clone(),
            busy: self.busy,
            problem: self.problem.clone(),
            place: self.place(),
            auto_allowed: Some(self.cfg.auto_allowed),
            modes: PermissionMode::offered(self.cfg.auto_allowed),
            billing: Some(self.billing),
            price: self.rate.clone(),
            agents_off: self.agents_off(),
            processes: self.procs.nodes(),
        }
    }

    /// Why the session's model is not offered sub-agents, for the Agents tab's empty
    /// state: `[agents] enabled` is off, or the model is local and `[agents] local` is off.
    fn agents_off(&self) -> Option<low_types::AgentsOff> {
        let agents = &self.cfg.config.agents;
        if self.extras.child.is_some() {
            None
        } else if !agents.enabled {
            Some(low_types::AgentsOff::Off)
        } else if self.cfg.kind.is_local() && !agents.local {
            Some(low_types::AgentsOff::Model)
        } else {
            None
        }
    }

    /// Where the session's model runs, for its icon.
    fn place(&self) -> Option<low_types::ModelPlace> {
        crate::wiring::place(&self.cfg.config, &self.cfg.model_ref, self.cfg.kind)
    }

    fn handle_attach(&mut self, tx: AttachReply) {
        self.check_folder();
        let (etx, erx) = mpsc::unbounded_channel();
        if let Some(text) = &self.lock_notice {
            // Every window that shows this session should know it is not being saved.
            let _ = etx.send(Event::Notice {
                level: Level::Warn,
                text: text.clone(),
            });
        }
        if let Some(text) = &self.extras.opening_note {
            let _ = etx.send(Event::Notice {
                level: Level::Warn,
                text: text.clone(),
            });
        }
        // The first window is told why the default Allow everything did not apply.
        if let Some(text) = self.mode_notice.take() {
            let _ = etx.send(Event::Notice {
                level: Level::Info,
                text,
            });
        }
        if tx.send((self.snapshot(), erx)).is_ok() {
            // Background commands tell their changes from their own tasks.
            self.procs.subscribe(etx.clone());
            self.subscribers.push(etx);
        }
    }

    async fn run(mut self) {
        while !self.shutdown {
            // An edit that came while a turn ran and found no step boundary before its end.
            if let Some(todos) = self.edited_todos.take() {
                self.edit_todos(todos);
            }
            let next = if self.held {
                None
            } else {
                self.queued.pop_front()
            };
            let op = match next {
                Some((_, op)) => {
                    if let Op::UserMessage { .. } = op {
                        // Taken: it leaves the list as its turn starts.
                        let messages = self.queued_messages();
                        self.emit(Event::Queued { messages });
                    }
                    op
                }
                None => tokio::select! {
                    op = self.ops.recv() => match op {
                        Some(op) => op,
                        None => break,
                    },
                    Some(tx) = self.attach_rx.recv() => {
                        self.handle_attach(tx);
                        continue;
                    }
                    ev = next_local(&mut self.extras.local_events) => {
                        self.local_event(ev);
                        continue;
                    }
                },
            };
            if self.held && matches!(op, Op::UserMessage { .. } | Op::Steer { .. }) {
                // The user is back: what waited goes first, in order (a steer goes now).
                self.held = false;
                if !self.queued.is_empty() && matches!(op, Op::UserMessage { .. }) {
                    self.defer(op);
                    continue;
                }
            }
            if matches!(op, Op::UserMessage { .. } | Op::SetModel { .. }) {
                self.extras.opening_note = None;
            }
            self.handle_op(op).await;
            self.steer_next();
        }
        // Background commands end with their session (the table tells their nodes).
        let stopped = self.procs.stop_all(low_types::ProcessStop::Closed).len();
        if stopped > 0 {
            self.notice(
                Level::Info,
                match stopped {
                    1 => low_view::words::STOPPED_BG_ONE.to_string(),
                    n => low_view::words::fill(
                        low_view::words::STOPPED_BG_MANY,
                        &[("n", &n.to_string())],
                    ),
                },
            );
        }
        // The log and the lock go before the ops channel closes with `self`: whoever waits
        // on [`EngineHandle::closed`] (a parent ending its batch, a resume) never sees this
        // session's lock still there.
        self.log = None;
        self._lock = None;
        self.ops.close();
    }

    /// `Op::Steer` while a turn runs: the text (or the waiting message `queued` names,
    /// taken from the queue) rides on the step's results ([`Self::run_turn`]), or becomes
    /// the next message when the turn ends first ([`Self::steer_next`]).
    fn steer_later(&mut self, text: String, queued: Option<QueueId>) {
        let text = match queued {
            Some(id) => match self.queued_images(id) {
                // Images go with a message of their own, never on a step's results.
                Some(true) => {
                    self.notice(
                        Level::Info,
                        "A message with images or files is sent when the turn ends.",
                    );
                    return;
                }
                Some(false) => match self.take_queued(id) {
                    Some((text, ..)) => text,
                    None => return,
                },
                None => {
                    self.not_waiting();
                    return;
                }
            },
            None => text,
        };
        if !text.trim().is_empty() {
            self.steer.push(text);
        }
    }

    /// Whether the waiting message `id` has images or files; `None` when it no longer
    /// waits.
    fn queued_images(&self, id: QueueId) -> Option<bool> {
        self.queued.iter().find_map(|(q, op)| match op {
            Op::UserMessage { images, files, .. } if *q == id => {
                Some(!images.is_empty() || !files.is_empty())
            }
            _ => None,
        })
    }

    /// Take the waiting message `id` out of the queue, telling frontends
    /// ([`Event::Queued`]). `None` when it no longer waits.
    fn take_queued(
        &mut self,
        id: QueueId,
    ) -> Option<(String, Vec<ImageData>, Vec<low_types::FileSend>)> {
        let i = self
            .queued
            .iter()
            .position(|(q, op)| *q == id && matches!(op, Op::UserMessage { .. }))?;
        let (_, op) = self.queued.remove(i)?;
        let messages = self.queued_messages();
        self.emit(Event::Queued { messages });
        match op {
            Op::UserMessage {
                text,
                images,
                files,
            } => Some((text, images, files)),
            _ => None,
        }
    }

    fn not_waiting(&mut self) {
        self.notice(
            Level::Warn,
            "that message is no longer waiting: it was sent already",
        );
    }

    /// The text steered with that no step took (it came while the model wrote its last
    /// answer, or no turn ran): the next message, before what was queued.
    fn steer_next(&mut self) {
        if self.steer.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.steer).join("\n\n");
        self.queued
            .push_front((QueueId(self.next_queued), Op::user(text)));
        self.next_queued += 1;
        let messages = self.queued_messages();
        self.emit(Event::Queued { messages });
    }

    /// Ops that arrive while a turn runs: mode changes, renames, taking back a queued
    /// message and questions about files are answered now, the rest wait.
    fn defer(&mut self, op: Op) {
        match op {
            Op::SetMode { mode } => self.apply_mode(mode),
            Op::SetTitle { title } => self.set_title(title),
            Op::FileDiff { path } => self.file_diff(&path),
            Op::RewindPreview { to } => self.rewind_preview(to),
            Op::Unqueue { id } => self.unqueue(id),
            // Rules and limits apply from the turn's next step.
            Op::Reconfigure => self.reconfigure(),
            // The newest list wins; it goes in at the next step boundary.
            Op::EditTodos { todos } => self.edited_todos = Some(todos),
            // A pre-warm while a turn runs is pointless: the turn reads the prefix itself.
            Op::Approval { request, decision } => self.domain_answer(request, decision),
            Op::Interrupt | Op::AskAnswer { .. } | Op::Prewarm => {}
            // A stop for a sub-agent that is not in a batch running now does nothing.
            Op::StopAgent { .. } => {}
            Op::StopProcess { id } => self.stop_process(&id),
            // The running `bash` call goes on in the background.
            Op::BackgroundCall { call } => self.background_call(&call),
            Op::Steer { text, queued } => self.steer_later(text, queued),
            other => {
                let message = matches!(other, Op::UserMessage { .. });
                self.queued.push_back((QueueId(self.next_queued), other));
                self.next_queued += 1;
                if message {
                    let messages = self.queued_messages();
                    self.emit(Event::Queued { messages });
                }
            }
        }
    }

    /// The user messages among the ops that wait, oldest first.
    fn queued_messages(&self) -> Vec<QueuedMessage> {
        self.queued
            .iter()
            .filter_map(|(id, op)| match op {
                Op::UserMessage { text, .. } => Some(QueuedMessage {
                    id: *id,
                    text: text.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    /// `Op::Unqueue`: drop a message that still waits; one already taken stays sent.
    fn unqueue(&mut self, id: QueueId) {
        let waiting = self
            .queued
            .iter()
            .position(|(q, op)| *q == id && matches!(op, Op::UserMessage { .. }));
        match waiting {
            Some(i) => {
                self.queued.remove(i);
                let messages = self.queued_messages();
                self.emit(Event::Queued { messages });
            }
            None => self.not_waiting(),
        }
    }

    fn apply_mode(&mut self, mode: PermissionMode) {
        if mode == PermissionMode::Auto && !self.cfg.auto_allowed {
            self.notice(Level::Warn, crate::permissions::AUTO_NEEDS);
            return;
        }
        if mode == PermissionMode::AllowAll && !self.cfg.allow_all_acked.get() {
            self.notice(Level::Warn, crate::permissions::ALLOW_ALL_NEEDS);
            return;
        }
        if self.perms.mode == mode {
            return;
        }
        self.perms.mode = mode;
        self.ctx
            .queue_reminder(format!("The permission mode is now `{mode}`."));
        self.emit(Event::ModeChanged { mode });
    }

    /// `Op::Reconfigure`: read config.toml and the trusted project's files again, after
    /// Settings changed them (plan-tui-settings 5.5). The rules, the extra folders, the
    /// context limits, the narration reminder, the sub-agents' limits and the usage
    /// history apply at once ([`Engine::apply_now`]); what is in the requests' prefix
    /// waits for the next context epoch ([`EpochFixed`]); the rest (the default model,
    /// effort and mode, `[sandbox]`, `[attachments]`, `[anthropic]`, the providers' other
    /// settings, MCP servers and hooks) only a new session takes. A file that does not
    /// read changes nothing, and is told once.
    fn reconfigure(&mut self) {
        if self.extras.child.is_some() {
            return;
        }
        let mut new = match read_config(&self.cfg.paths, &self.cfg.cwd, self.cfg.trusted) {
            Ok(c) => c,
            Err(e) => {
                if self.config_told.as_deref() != Some(e.as_str()) {
                    self.notice(
                        Level::Warn,
                        format!("The new settings do not apply to this session: {e}"),
                    );
                    self.config_told = Some(e);
                }
                return;
            }
        };
        self.config_told = None;
        for rule in &self.given_allow {
            if !new.permissions.allow.contains(rule) {
                new.permissions.allow.push(rule.clone());
            }
        }
        self.apply_now(&new);
        self.next_config =
            (EpochFixed::of(&new) != EpochFixed::of(&self.cfg.config)).then(|| Box::new(new));
        // Nothing of this epoch was sent: there is no prefix to keep.
        if self.ctx.epoch_items().is_empty() {
            self.adopt_config();
        }
    }

    /// The part of `new` an open session takes at once: none of it is in a request's
    /// prefix. A session's own grants ("allow for this session") and its mode stay.
    fn apply_now(&mut self, new: &Config) {
        let was = &self.cfg.config;
        let p = &new.permissions;
        let rules = (&p.allow, &p.ask, &p.deny, &p.add_dirs);
        let was_rules = {
            let w = &was.permissions;
            (&w.allow, &w.ask, &w.deny, &w.add_dirs)
        };
        if rules != was_rules {
            let mut perms = Permissions::new(p, self.perms.mode, &self.cfg.cwd, self.perms.auto);
            perms.add_readable(&self.session_dir);
            for rule in self.perms.session_rules() {
                perms.grant_session(rule.clone());
            }
            perms.sandboxed = self.perms.sandboxed;
            perms.always_ask_to_leave = self.perms.always_ask_to_leave;
            perms.dialect = self.perms.dialect;
            self.perms = perms;
            let c = &mut self.cfg.config.permissions;
            c.allow = p.allow.clone();
            c.ask = p.ask.clone();
            c.deny = p.deny.clone();
            c.add_dirs = p.add_dirs.clone();
            // A rule on `web_search` decides the server tools of the next epoch.
            let server_tools = self.server_tools();
            self.ctx.set_server_tools(server_tools);
        }
        if new.context != self.cfg.config.context {
            let was_full = self.context_full();
            self.cfg.config.context = new.context.clone();
            // The speed the session reads at (perhaps measured) stays.
            let tps = self.ctx.policy.read_tps;
            self.ctx.set_policy(policy_for(&self.cfg, Some(tps)));
            if self.context_full() {
                self.check_context(false);
            } else if was_full {
                self.clear_problem(|p| *p == SessionProblem::ContextFull);
            }
            let meter = self.ctx.meter();
            self.emit(Event::Context(meter));
        }
        self.cfg.config.agent = new.agent.clone();
        // `[shell]`'s limits apply at once; the shell itself waits for the epoch.
        let shell = &mut self.cfg.config.shell;
        shell.timeout_secs = new.shell.timeout_secs;
        shell.max_timeout_secs = new.shell.max_timeout_secs;
        shell.background_max = new.shell.background_max;
        // `enabled` and `local` decide the tool list: they wait for the epoch.
        let (enabled, local) = (self.cfg.config.agents.enabled, self.cfg.config.agents.local);
        self.cfg.config.agents = crate::config::AgentsConfig {
            enabled,
            local,
            ..new.agents.clone()
        };
        if new.usage != self.cfg.config.usage {
            self.cfg.config.usage = new.usage.clone();
            if self.extras.usage.is_none() {
                self.usage = crate::usage::ledger_sink(&self.cfg.paths, &self.cfg.config);
            }
        }
    }

    /// Take the configuration that waits for a new epoch ([`EpochFixed`]): called just
    /// before an epoch starts (or while nothing of this one was sent), so the next
    /// requests' prefix has it from their first. The display, the cache lifetimes and the
    /// server tools go in as the context's next settings; memory and skills rebuild the
    /// system prompt; skills and sub-agents the tool list.
    fn adopt_config(&mut self) {
        if let Some(new) = &self.next_config {
            let shell = &mut self.cfg.config.shell;
            shell.windows = new.shell.windows;
            shell.path = new.shell.path.clone();
        }
        if self.resolve_shell() {
            let system = self.rebuild_system();
            let tools = self.ctx.epoch().tools.to_vec();
            let extra = self.ctx.epoch().extra.clone();
            self.ctx.replace_system(system, tools, extra);
        }
        let Some(new) = self.next_config.take() else {
            return;
        };
        let was = EpochFixed::of(&self.cfg.config);
        let now = EpochFixed::of(&new);
        let c = &mut self.cfg.config;
        c.ui.reasoning = now.display;
        c.cache = now.cache;
        c.tools.web_search = now.web_search;
        for (id, provider) in &new.providers {
            match c.providers.get_mut(id) {
                Some(p) => p.web_search = provider.web_search,
                // A provider the session never read: its table as it is now.
                None => {
                    c.providers.insert(id.clone(), provider.clone());
                }
            }
        }
        c.memory = now.memory.clone();
        c.skills.disabled = now.skills_disabled.clone();
        (c.agents.enabled, c.agents.local) = now.agents;
        self.ctx
            .set_request_settings(self.cfg.config.ui.reasoning, self.cfg.config.cache);
        let server_tools = self.server_tools();
        self.ctx.set_server_tools(server_tools);
        let skills = was.skills_disabled != now.skills_disabled;
        if skills {
            self.cfg.skills = crate::skills::enabled(
                crate::skills::discover(&self.cfg.paths, &self.cfg.cwd, self.cfg.trusted),
                &now.skills_disabled,
            );
        }
        if skills || was.memory != now.memory {
            let system = self.rebuild_system();
            let tools = self.ctx.epoch().tools.to_vec();
            let extra = self.ctx.epoch().extra.clone();
            self.ctx.replace_system(system, tools, extra);
        }
        if skills || was.agents != now.agents {
            self.reload_tools();
        }
    }

    /// The user named the session; the first message no longer does.
    fn set_title(&mut self, title: String) {
        self.info.title = Some(title.clone());
        self.title_logged = true;
        self.log(crate::session::Record::Title { title });
    }

    async fn handle_op(&mut self, op: Op) {
        match op {
            Op::UserMessage {
                text,
                images,
                files,
            } => self.user_message(text, images, files).await,
            // Idle, a steer is a plain message; one that names a waiting message sends it.
            Op::Steer {
                text,
                queued: Some(id),
            } => match self.take_queued(id) {
                Some((text, images, files)) => self.user_message(text, images, files).await,
                None if !text.trim().is_empty() => {
                    self.run_turn(text, Vec::new(), Vec::new()).await
                }
                None => self.not_waiting(),
            },
            Op::Steer { text, queued: None } => {
                if !text.trim().is_empty() {
                    self.run_turn(text, Vec::new(), Vec::new()).await;
                }
            }
            Op::SetMode { mode } => self.apply_mode(mode),
            Op::SetReasoning { level } => {
                if level == self.reasoning {
                    return;
                }
                self.reasoning = level;
                if self.cfg.kind == ProviderKind::LlamaServer {
                    // Template kwargs change the rendered prompt: a new epoch, priced.
                    let secs = self.ctx.meter().full_reread_secs;
                    let extra = Self::extra_for(&self.cfg, level);
                    let system = self.ctx.epoch().system.clone();
                    let tools = self.ctx.epoch().tools.to_vec();
                    self.ctx.replace_system(system, tools, extra);
                    if self.ctx.epoch_items().is_empty() {
                        // Nothing sent yet: no cost.
                    } else {
                        let summary = self.carry_over_text();
                        self.adopt_config();
                        let e = self
                            .ctx
                            .start_epoch(EpochReason::ReasoningChange, Some(summary));
                        self.reload_tools();
                        self.emit(Event::EpochStarted {
                            epoch: e,
                            reason: EpochReason::ReasoningChange,
                        });
                        self.notice(
                            Level::Info,
                            format!(
                                "Reasoning changed: the conversation will be re-read (~{secs:.0}s)."
                            ),
                        );
                    }
                } else if self.ctx.epoch().effort.is_some()
                    && !self.ctx.epoch_items().is_empty()
                    && !self.effort_rides(level)
                    && !self.effort_warned
                {
                    // Sent at another effort, and the change goes at the top of the request.
                    self.effort_warned = true;
                    let used = u64::from(self.ctx.meter().used);
                    let price = self
                        .reread_price(used)
                        .map(|p| format!(", about {}", money(p)))
                        .unwrap_or_default();
                    self.notice(
                        Level::Warn,
                        format!(
                            "Effort changed: this model reads the whole conversation again on the \
                             next request ({} tokens at full price{price}).",
                            tok(used)
                        ),
                    );
                }
                self.emit(Event::ReasoningChanged { level });
            }
            Op::SetModel { model } => self.set_model(model).await,
            Op::SetTitle { title } => self.set_title(title),
            Op::Command { command } => self.command(command).await,
            Op::Rewind {
                to,
                conversation,
                files,
            } => self.rewind(to, conversation, files),
            Op::RevertFile { path } => self.revert_file(&path),
            Op::RevertHunks { path, rev, hunks } => self.revert_hunks(&path, &rev, &hunks),
            Op::EditTodos { todos } => self.edit_todos(todos),
            Op::FileDiff { path } => self.file_diff(&path),
            Op::RewindPreview { to } => self.rewind_preview(to),
            Op::Unqueue { id } => self.unqueue(id),
            Op::Prewarm => self.prewarm().await,
            Op::Reconfigure => self.reconfigure(),
            Op::Suspend => self.emit(Event::Suspended),
            Op::Shutdown => self.shutdown = true,
            Op::StopProcess { id } => self.stop_process(&id),
            // A domain's card answered after its command ended.
            Op::Approval { request, decision } => self.domain_answer(request, decision),
            // No sub-agent is live outside a turn, and no call runs.
            Op::Interrupt
            | Op::AskAnswer { .. }
            | Op::StopAgent { .. }
            | Op::BackgroundCall { .. } => {}
        }
    }

    /// A sandboxed command's new domain (the allowlist): the user is asked on the approval
    /// card, "Let sandboxed commands reach registry.npmjs.org?" under `bash npm install`,
    /// with Allow once, For this session (logged as
    /// [`crate::session::Record::AllowDomain`]) and Deny. Headless and in a sub-agent no
    /// one is asked: refused. The proxy holds the connection for 30 s at most.
    fn domain_ask(&mut self, ask: crate::netproxy::DomainAsk) {
        self.domain_cards_done(false);
        if self.cfg.headless || self.extras.child.is_some() {
            let _ = ask.reply.send(crate::netproxy::DomainAnswer::Deny);
            return;
        }
        let id = self.request_id();
        let title = if ask.title.is_empty() {
            "bash".to_string()
        } else {
            ask.title.clone()
        };
        let req = ApprovalRequest {
            id,
            call: ToolCall {
                id: ask.call.clone(),
                name: "bash".into(),
                input: json!({}),
            },
            kind: low_types::ToolKind::Network,
            title,
            label: Some(format!("Let sandboxed commands reach {}", ask.domain)),
            preview: None,
            preview_kind: PreviewKind::Text,
            risk: Vec::new(),
            suggested_rule: None,
            scopes: vec![
                low_types::ApprovalScope::Once,
                low_types::ApprovalScope::Rule,
            ],
            rules: Vec::new(),
            why: None,
            agent: None,
        };
        self.pending.push(Pending::Approval(req.clone()));
        self.emit(Event::ApprovalRequested(req));
        self.domain_cards.push((id, ask));
    }

    /// The user's answer to a domain's card; any other approval is not waited for here.
    fn domain_answer(&mut self, request: RequestId, decision: Decision) {
        let Some(i) = self.domain_cards.iter().position(|(id, _)| *id == request) else {
            return;
        };
        let (id, ask) = self.domain_cards.remove(i);
        self.pending
            .retain(|p| !matches!(p, Pending::Approval(a) if a.id == id));
        let answer = match decision {
            Decision::AllowOnce => crate::netproxy::DomainAnswer::Once,
            Decision::Deny { .. } => crate::netproxy::DomainAnswer::Deny,
            _ => crate::netproxy::DomainAnswer::Session,
        };
        self.decided(id, &ask.call, Some(&decision));
        if answer == crate::netproxy::DomainAnswer::Session {
            // Also when the connection stopped waiting: the user chose it.
            self.proxy.allow_session(&ask.domain);
            self.log(crate::session::Record::AllowDomain {
                domain: ask.domain.clone(),
            });
            self.notice(
                Level::Info,
                format!(
                    "Allowed {} for this session. To always allow it: Settings › Permissions › Sandbox.",
                    ask.domain
                ),
            );
        }
        let _ = ask.reply.send(answer);
    }

    /// Withdraw the domains' cards nobody waits for any more (the proxy stopped holding the
    /// connection), or all of them (`all`: the command ended).
    pub(super) fn domain_cards_done(&mut self, all: bool) {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.domain_cards)
            .into_iter()
            .partition(|(_, ask)| all || ask.reply.is_closed());
        self.domain_cards = kept;
        for (id, ask) in gone {
            self.pending
                .retain(|p| !matches!(p, Pending::Approval(a) if a.id == id));
            self.emit(Event::ApprovalDecided {
                request: id,
                call: ask.call,
                allowed: false,
            });
        }
    }

    /// `Op::StopProcess`: stop a background command and all it started; the table tells
    /// its node.
    fn stop_process(&mut self, id: &str) {
        self.procs.stop(id, low_types::ProcessStop::User);
    }

    /// Resolve the session's shell again (as an epoch starts, with `[shell]` as it is
    /// now): the environment note and `bash` take a new one together. Whether it changed.
    fn resolve_shell(&mut self) -> bool {
        // A sub-agent keeps its parent's.
        if self.extras.child.is_some() {
            return false;
        }
        let shell = crate::shell::ShellSpec::resolve(&self.cfg.config.shell);
        if *self.shell == shell {
            return false;
        }
        self.shell = Arc::new(shell);
        self.perms.dialect = self.shell.dialect();
        // The new epoch's environment note names it; the log says so too, so a resume
        // does not tell the model again.
        let at = jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M")
            .to_string();
        self.log(crate::session::Record::Resume {
            at,
            model: self.cfg.model_ref.to_string(),
            shell: Some(self.shell.name().to_string()),
        });
        true
    }

    /// The pinned notes with their numbers.
    fn pin_list(&self) -> Vec<low_types::Pin> {
        (1..)
            .zip(&self.pins)
            .map(|(id, text)| low_types::Pin {
                id,
                text: text.clone(),
            })
            .collect()
    }

    fn pins_block(&self) -> String {
        if self.pins.is_empty() {
            return String::new();
        }
        let mut s = String::from("Pinned notes from the user (keep them in mind):\n");
        for (i, p) in self.pins.iter().enumerate() {
            s.push_str(&format!("{}. {p}\n", i + 1));
        }
        s
    }

    /// Rebuild the system prompt from the memory files on disk.
    fn rebuild_system(&self) -> crate::prompt::System {
        let local = self.cfg.kind.is_local();
        let profile = if local { Profile::Lean } else { Profile::Full };
        let budget = if local {
            self.cfg.config.memory.budget_local
        } else {
            self.cfg.config.memory.budget_cloud
        };
        let memory = crate::memory::load_with(
            &self.cfg.paths.global_memory(),
            &self.cfg.cwd,
            &self.cfg.config.memory,
            budget,
            self.cfg.trusted,
            &self.cfg.profile.memory,
        );
        let env = crate::prompt::PromptEnv::detect(&self.cfg.cwd)
            .with_shell(&self.shell)
            .with_identity(identity_of(&self.cfg));
        system_prompt(
            &self.cfg,
            profile,
            &env,
            &crate::memory::render(&memory, &self.cfg.cwd),
            self.extras.child.is_some(),
        )
    }

    /// Attach `@path` / `@path:a-b` mentions as numbered file excerpts. A mention of an
    /// image, a PDF or an Office file attaches the file itself (plan-attachments P18),
    /// after the same `read` permission check, numbered after the message's `given` files.
    async fn expand_mentions(
        &mut self,
        text: &str,
        given: &[(low_types::FileBlock, u32)],
    ) -> Mentioned {
        let mut attached: Vec<(low_types::FileBlock, u32)> = Vec::new();
        let mut room = self.room();
        for (_, t) in given {
            room.free_tokens = room.free_tokens.saturating_sub(*t);
        }
        let mut files = String::new();
        let mut attachments = Vec::new();
        let mut notices = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for word in text.split_whitespace() {
            let Some(raw) = word.strip_prefix('@') else {
                continue;
            };
            let raw = raw.trim_end_matches([',', '.', ';', ':', '!', '?', ')', '"', '\'']);
            if raw.is_empty() || !seen.insert(raw.to_string()) {
                continue;
            }
            let (path, range) = match raw.rsplit_once(':') {
                Some((p, r))
                    if r.contains('-') && r.chars().all(|c| c.is_ascii_digit() || c == '-') =>
                {
                    (p, Some(r))
                }
                _ => (raw, None),
            };
            let full = tools::resolve(&self.cfg.cwd, path);
            if !full.is_file() {
                continue;
            }
            let read = tools::Read;
            let mut input = json!({ "path": path });
            if let Some(r) = range
                && let Some((a, b)) = r.split_once('-')
                && let (Ok(a), Ok(b)) = (a.parse::<u64>(), b.parse::<u64>())
                && b >= a
            {
                input = json!({ "path": path, "offset": a, "limit": b - a + 1 });
            }
            if let Verdict::Deny { reason } = self.perms.check(&read, &input) {
                notices.push((Level::Warn, format!("not attaching @{raw}: {reason}")));
                continue;
            }
            if range.is_none() && self.attachable(&full) {
                let after = (given.len() + attached.len()) as u32;
                if after as usize >= low_types::FILES_PER_MESSAGE {
                    notices.push((
                        Level::Warn,
                        format!(
                            "not attaching @{raw}: a message takes at most {} files",
                            low_types::FILES_PER_MESSAGE
                        ),
                    ));
                    continue;
                }
                let opts = crate::attach::StageOpts {
                    source: Some("mention".into()),
                    ..Default::default()
                };
                let store = self.files.clone();
                let cancel = CancellationToken::new();
                let staged = self.pump(store.stage(&full, opts, &|_| {}), &cancel).await;
                let staged = match staged {
                    Ok(f) => f,
                    Err(why) => {
                        notices.push((Level::Warn, format!("not attaching @{raw}: {why}")));
                        continue;
                    }
                };
                let send = low_types::FileSend::auto(staged.blob);
                match self.plan_files(&[send], after, &mut room) {
                    Ok(mut f) => {
                        let name = f[0].0.name.clone();
                        attached.append(&mut f);
                        notices.push((Level::Info, low_view::attach::attached(&name)));
                    }
                    Err(why) => notices.push((Level::Warn, format!("not attaching @{raw}: {why}"))),
                }
                continue;
            }
            let cx = ToolCx {
                cwd: self.cfg.cwd.clone(),
                roots: self.perms.roots().to_vec(),
                spill_dir: self.session_dir.join("spill"),
                snapshot_dir: self.session_dir.join("snapshots"),
                state: self.tool_state.clone(),
                cancel: CancellationToken::new(),
                read_lines: self.ctx.policy.read_lines(),
                list_limit: self.ctx.policy.list_limit(),
                call_id: format!("mention:{raw}"),
                live: None,
                sandbox: None,
                shell: self.shell.clone(),
                procs: None,
                checkpoint: None,
            };
            match read.run(input, &cx).await {
                Ok(out) => {
                    files.push_str(&format!(
                        "\n\n<file path=\"{path}\">\n{}\n</file>",
                        out.text.trim_end()
                    ));
                    attachments.push(attachment(path, out.lines));
                    notices.push((
                        Level::Info,
                        format!("attached @{raw} ({})", out.detail.unwrap_or_default()),
                    ));
                }
                Err(e) => notices.push((Level::Warn, format!("cannot attach @{raw}: {e}"))),
            }
        }
        let shown = if attachments.is_empty() && attached.is_empty() {
            Shown::default()
        } else {
            Shown {
                text: Some(text.to_string()),
                attachments,
                ..Default::default()
            }
        };
        Mentioned {
            text: format!("{text}{files}"),
            shown,
            notices,
            files: attached,
        }
    }

    /// Whether a mentioned file is one a mention attaches whole: an image, a PDF or an
    /// Office file, by its content.
    fn attachable(&self, path: &std::path::Path) -> bool {
        let mut head = vec![0u8; low_attach::SNIFF_BYTES];
        let Ok(n) = std::fs::File::open(path).and_then(|mut f| {
            use std::io::Read;
            f.read(&mut head)
        }) else {
            return false;
        };
        head.truncate(n);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        matches!(
            self.files.readers().sniff(&head, &name).map(|s| s.kind),
            Ok(low_types::FileKind::Image
                | low_types::FileKind::Pdf
                | low_types::FileKind::Sheet
                | low_types::FileKind::Doc
                | low_types::FileKind::Slides)
        )
    }

    fn carry_over_text(&self) -> String {
        // Used when an epoch changes without a model summary: keep the recent exchange verbatim.
        let mut s = self.pins_block();
        s.push_str("(Context restarted. Recent conversation, verbatim:)\n");
        for it in self
            .ctx
            .epoch_items()
            .iter()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            let who = if it.message.role == Role::Assistant {
                "assistant"
            } else {
                "user"
            };
            let text = it.message.text();
            if !text.trim().is_empty() {
                let clipped: String = text.chars().take(2000).collect();
                s.push_str(&format!("[{who}] {clipped}\n"));
            }
        }
        s
    }

    async fn command(&mut self, command: Command) {
        match command {
            Command::Compact => {
                let cancel = CancellationToken::new();
                if let Err(e) = self.compact(&cancel, None).await {
                    self.notice(Level::Error, format!("compaction failed: {e}"));
                }
            }
            Command::Clear => {
                let pins = self.pins_block();
                self.adopt_config();
                let e = self
                    .ctx
                    .start_epoch(EpochReason::Clear, (!pins.is_empty()).then_some(pins));
                self.reload_tools();
                self.tool_state.lock().unwrap().reads.clear();
                self.emit(Event::EpochStarted {
                    epoch: e,
                    reason: EpochReason::Clear,
                });
                let meter = self.ctx.meter();
                self.emit(Event::Context(meter));
            }
            Command::ContextReport => {
                let body = self.context_report();
                self.emit(Event::Report {
                    title: "Context".into(),
                    body,
                });
            }
            Command::Usage { range } => {
                let (paths, config) = (self.cfg.paths.clone(), self.cfg.config.clone());
                let session = self.info.id.clone();
                let range = Some(range.trim().to_string()).filter(|r| !r.is_empty());
                let report = tokio::task::spawn_blocking(move || {
                    crate::usage::report(&paths, &config, range.as_deref(), Some(&session))
                });
                let cancel = CancellationToken::new();
                let body = self
                    .pump(report, &cancel)
                    .await
                    .unwrap_or_else(|e| format!("The usage report failed: {e}"));
                self.emit(Event::Report {
                    title: "Usage".into(),
                    body,
                });
            }
            Command::Stats => {
                let body = stats_report(&self.stats, self.billing);
                self.emit(Event::Report {
                    title: "Stats".into(),
                    body,
                });
            }
            Command::Pin { text } => {
                self.pins.push(text.clone());
                self.log(crate::session::Record::Pins {
                    pins: self.pins.clone(),
                });
                self.ctx.queue_reminder(format!("The user pinned this note (keep it in mind for the rest of the session):\n{text}"));
                let pins = self.pin_list();
                self.emit(Event::Pins { pins });
                let n = self.pins.len();
                self.notice(
                    Level::Info,
                    format!(
                        "pin {n} saved; it goes with your next message and survives compaction"
                    ),
                );
            }
            Command::Unpin { id } => {
                let i = id as usize;
                if i >= 1 && i <= self.pins.len() {
                    let removed = self.pins.remove(i - 1);
                    self.log(crate::session::Record::Pins {
                        pins: self.pins.clone(),
                    });
                    self.ctx.queue_reminder(format!(
                        "The user removed this pinned note; ignore it from now on: {removed}"
                    ));
                    let pins = self.pin_list();
                    self.emit(Event::Pins { pins });
                    self.notice(Level::Info, format!("removed pin {id}"));
                } else {
                    self.notice(
                        Level::Warn,
                        format!("there is no pin {id} ({} pinned)", self.pins.len()),
                    );
                }
            }
            Command::MemoryReload => {
                // The context restarts when anything was sent: settings that waited for
                // it come with it.
                if !self.ctx.epoch_items().is_empty() {
                    self.adopt_config();
                }
                let system = self.rebuild_system();
                if system == self.ctx.epoch().system {
                    self.notice(Level::Info, "memory files are unchanged");
                    return;
                }
                let secs = self.ctx.meter().full_reread_secs;
                let tools = self.ctx.epoch().tools.to_vec();
                let extra = self.ctx.epoch().extra.clone();
                let carry = (!self.ctx.epoch_items().is_empty()).then(|| self.carry_over_text());
                self.ctx.replace_system(system, tools, extra);
                if carry.is_some() {
                    let e = self.ctx.start_epoch(EpochReason::MemoryReload, carry);
                    self.reload_tools();
                    self.emit(Event::EpochStarted {
                        epoch: e,
                        reason: EpochReason::MemoryReload,
                    });
                }
                self.notice(
                    Level::Info,
                    format!("memory reloaded (the context restarts; ~{secs:.0}s to re-read)"),
                );
            }
            Command::Remember { text } => {
                let path = self.cfg.cwd.join("LOW.md");
                let existing = std::fs::read_to_string(&path).unwrap_or_default();
                let mut body = existing.clone();
                if !body.is_empty() && !body.ends_with('\n') {
                    body.push('\n');
                }
                body.push_str(&format!("- {text}\n"));
                match std::fs::write(&path, body) {
                    Ok(()) => {
                        self.ctx.queue_reminder(format!(
                            "The user added this to the project's LOW.md; follow it: {text}"
                        ));
                        self.notice(
                            Level::Info,
                            format!("added to {}", tools::display(&path, &self.cfg.cwd)),
                        );
                    }
                    Err(e) => self.notice(Level::Error, format!("cannot write LOW.md: {e}")),
                }
            }
            Command::RunShell {
                command,
                add_to_context,
            } => self.run_shell(command, add_to_context).await,
        }
    }

    fn context_report(&self) -> String {
        let m = self.ctx.meter();
        let pct = |n: u32| {
            if m.window == 0 {
                0.0
            } else {
                n as f32 * 100.0 / m.window as f32
            }
        };
        let mut s = format!(
            "{} of {} tokens used ({:.0}%) · {} reserved for output · epoch {}\n",
            m.used,
            m.window,
            m.percent(),
            m.reserved_output,
            m.epoch
        );
        let by = &m.by;
        for (name, n) in [
            ("system prompt", by.system),
            ("tool definitions", by.tools),
            ("memory / summary", by.memory),
            ("pins", by.pins),
            ("your messages", by.user),
            ("assistant replies", by.assistant),
            ("assistant reasoning", by.thinking),
            ("tool results", by.tool_results),
        ] {
            if n > 0 {
                s.push_str(&format!("  {name:<20} {n:>7}  {:>5.1}%\n", pct(n)));
            }
        }
        if self.ctx.policy.local {
            s.push_str(&format!(
                "cached on the server: {} tokens · reading speed {:.0} tok/s · re-reading everything would take ~{:.0}s\n",
                m.cached_prefix, m.read_tps, m.full_reread_secs
            ));
        }
        s.push_str(&format!(
            "warn at {} · auto-compact at {} · per-result cap {} tokens\n",
            m.warn_at,
            m.compact_at,
            self.ctx.result_cap()
        ));
        let mut biggest: Vec<_> = self
            .ctx
            .epoch_items()
            .iter()
            .map(|i| (i.tokens.n, i))
            .collect();
        biggest.sort_by_key(|b| std::cmp::Reverse(b.0));
        if !self.pins.is_empty() {
            s.push_str("pins:\n");
            for (i, p) in self.pins.iter().enumerate() {
                let short: String = p.chars().take(70).collect();
                s.push_str(&format!("  {}. {short}\n", i + 1));
            }
        }
        s.push_str("largest items:\n");
        for (n, it) in biggest.into_iter().take(8) {
            let preview: String = match it.message.content.first() {
                Some(ContentBlock::ToolResult { content, .. }) => {
                    low_types::result_text(content).chars().take(60).collect()
                }
                _ => it.message.text().chars().take(60).collect(),
            };
            s.push_str(&format!(
                "  {} {:?} {n} tok: {}\n",
                it.id,
                it.origin,
                preview.replace('\n', " ")
            ));
        }
        s
    }

    /// `Op::EditTodos`: the user's list replaces the model's; new items are numbered, and
    /// the model hears of it with its next request.
    fn edit_todos(&mut self, mut todos: Vec<Todo>) {
        crate::tools::todo_number(&mut todos, &self.todos);
        if todos == self.todos {
            return;
        }
        self.tool_state.lock().unwrap().todos = todos.clone();
        self.todos = todos.clone();
        let list = crate::tools::todo_render(&todos);
        self.ctx.queue_reminder(if list.is_empty() {
            "The user cleared the todo list.".to_string()
        } else {
            format!("The user edited the todo list:\n{list}")
        });
        self.emit(Event::Todos { todos });
    }

    /// Sum the conversation up and start a new epoch from the summary. Frontends hear of it
    /// as [`Event::CompactionStarted`] and [`Event::CompactionFinished`] around it; outside
    /// a turn the session is busy meanwhile (messages wait, an interrupt stops it).
    /// `turn`: the running turn's stats, which the summary request joins, and its number;
    /// `None` outside a turn, where the request joins the session's totals alone.
    async fn compact(
        &mut self,
        cancel: &CancellationToken,
        turn: Option<(&mut TurnStats, u32)>,
    ) -> Result<(), String> {
        if self.ctx.epoch_items().is_empty() {
            return Ok(());
        }
        let before = self.ctx.meter();
        let compaction = Compaction {
            tokens: before.used,
            in_turn: self.busy,
        };
        self.busy = true;
        self.compacting = Some(compaction);
        self.live = Some(LiveTurn {
            turn: self.ctx.turn,
            compaction: Some(compaction),
            ..Default::default()
        });
        self.emit(Event::CompactionStarted(compaction));
        let done = self.summarise(before, cancel, turn).await;
        self.compacting = None;
        self.live = None;
        self.busy = compaction.in_turn;
        // Outside a turn nothing else tells frontends the totals grew.
        let stats = (!compaction.in_turn).then(|| self.stats.clone());
        self.emit(Event::CompactionFinished {
            ok: done.is_ok(),
            stats,
        });
        done
    }

    /// The compaction itself: the summary request, then the new epoch. The request is
    /// recorded and counted (in `stats` when a turn runs) as soon as it answers, even when
    /// its summary turns out empty.
    async fn summarise(
        &mut self,
        before: low_types::ContextMeter,
        cancel: &CancellationToken,
        turn: Option<(&mut TurnStats, u32)>,
    ) -> Result<(), String> {
        self.notice(
            Level::Info,
            format!(
                "Compacting {} tokens (summary first, then ~{:.0}s to re-read the result).",
                before.used,
                (2_500.0 / before.read_tps.max(1.0))
            ),
        );
        match self.ensure_model(cancel).await {
            Ok(()) => {}
            Err(TurnEnd::Interrupted { .. }) => return Err("interrupted".into()),
            Err(TurnEnd::Overflow(m)) | Err(TurnEnd::Error(m)) => return Err(m),
            Err(TurnEnd::Shutdown) => return Err("shutting down".into()),
        }
        let effort = self.request_effort();
        let mut req = self
            .ctx
            .build_request(&self.cfg.model, 4096, self.sampling(), effort);
        // A conversation refused for its size is summed up without its long tool outputs
        // and images, in this request only (the transcript keeps them).
        let mut msgs = if std::mem::take(&mut self.too_large) {
            slim_for_summary(self.ctx.epoch_items())
        } else {
            req.messages.to_vec()
        };
        msgs.push(Message::user_text(COMPACT_INSTRUCTION));
        req.messages = Arc::from(msgs);
        let (stats, number) = turn.unzip();
        let streamed = match self.stream_once(req, cancel).await {
            Ok(s) => s,
            Err(end) => {
                self.count_cut(UsageKind::Compaction, number, stats);
                return Err(match end {
                    TurnEnd::Interrupted { .. } => "interrupted".into(),
                    TurnEnd::Overflow(m) | TurnEnd::Error(m) => m,
                    TurnEnd::Shutdown => "shutting down".into(),
                });
            }
        };
        let r = self.record_request(UsageKind::Compaction, number, &streamed, false);
        self.count(stats, &r, streamed.timings.as_ref());
        let summary = streamed.message.text();
        if summary.trim().len() < 40 {
            return Err("the model returned an empty summary".into());
        }
        let covers = self.ctx.epoch_items().first().map(|i| i.id.0).unwrap_or(0);
        let last = self.ctx.items().last().map(|i| i.id.0).unwrap_or(0);
        let todos = crate::tools::todo_render(&self.todos);
        let manifest = self.files_manifest(self.ctx.items());
        // The files this epoch sent, which the next one no longer does.
        let unsent = self
            .ctx
            .epoch_items()
            .iter()
            .flat_map(|i| &i.message.content)
            .filter(|b| matches!(b, ContentBlock::File(_)))
            .count() as u32;
        let text = format!(
            "{}<summary epoch=\"{}\" covers=\"items {covers}-{last}\">\n{}\n</summary>\n{}{manifest}\nThe earlier conversation was compacted into the summary above; continue from it.",
            self.pins_block(),
            self.ctx.epoch().id,
            summary.trim(),
            if todos.is_empty() {
                String::new()
            } else {
                format!("\nCurrent todo list:\n{todos}\n")
            }
        );
        self.adopt_config();
        let e = self.ctx.start_epoch(EpochReason::Compaction, Some(text));
        self.reload_tools();
        self.tool_state.lock().unwrap().reads.clear();
        self.emit(Event::EpochStarted {
            epoch: e,
            reason: EpochReason::Compaction,
        });
        let after = self.ctx.meter();
        let mut words = format!("Compacted {} → {} tokens.", before.used, after.used);
        if unsent > 0 {
            words.push(' ');
            words.push_str(&low_view::attach::compacted(unsent));
        }
        self.notice(Level::Info, words);
        self.emit(Event::Context(after));
        Ok(())
    }

    /// A sub-agent waits here before each request while its batch is held back for rate
    /// ([`crate::subagent::Throttle::not_before`]), saying so; a stop ends the wait.
    async fn throttle_gate(
        &mut self,
        attempt: u32,
        cancel: &CancellationToken,
    ) -> Result<(), TurnEnd> {
        let Some(throttle) = self.extras.child.as_ref().map(|c| c.throttle.clone()) else {
            return Ok(());
        };
        let Some(until) = throttle.not_before(tokio::time::Instant::now()) else {
            return Ok(());
        };
        let secs = (until - tokio::time::Instant::now()).as_secs_f64().ceil() as u32;
        self.emit(Event::Held(low_types::Hold::Retry {
            secs,
            attempt,
            of: 3,
        }));
        let wait = tokio::time::sleep_until(until);
        tokio::pin!(wait);
        loop {
            tokio::select! {
                _ = &mut wait => return Ok(()),
                _ = cancel.cancelled() => return Err(TurnEnd::Interrupted { partial: String::new() }),
                op = self.ops.recv() => match op {
                    Some(Op::Interrupt) => cancel.cancel(),
                    Some(Op::Shutdown) | None => {
                        cancel.cancel();
                        self.shutdown = true;
                        return Err(TurnEnd::Shutdown);
                    }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
            }
        }
    }

    async fn stream_once(
        &mut self,
        mut req: ChatRequest,
        cancel: &CancellationToken,
    ) -> Result<Streamed, TurnEnd> {
        let seed = self.cache_seed.as_deref().unwrap_or(&self.info.id.0);
        req.cache_key = Some(low_providers::cache_key(seed));
        self.cut = None;
        // Images in tool results (`read`, `recall`) were read on a model that takes them;
        // one that does not (after a change of model) gets a line in their place.
        if !self.inputs().vision {
            strip_result_images(&mut req, &self.cfg.model_ref.model);
        }
        // The request as the transcript has it, for a second expansion when the route
        // refuses a file part and then says it takes less.
        let unexpanded = req.clone();
        let mut expanded_for = self.expand_files(&mut req, cancel).await?;
        let [base, rest] = req.system_parts.clone();
        self.sent = Some(Sent {
            epoch: self.ctx.epoch().id,
            model: req.model.clone(),
            effort: req.reasoning.clone(),
            system: crate::prompt::System { base, rest },
            tools: req.tools.clone(),
            at: Instant::now(),
            prompt: 0,
        });
        let mut attempt = 0u32;
        let first_attempt = Instant::now();
        let mut this_attempt: Instant;
        let mut stream = loop {
            // A sub-agent's request waits while its batch is held back for rate (2.4).
            self.throttle_gate(attempt, cancel).await?;
            this_attempt = Instant::now();
            // Kept across the ops that come meanwhile: a request that is starting (a local
            // server loading, say) is never started again because one came.
            let provider = self.cfg.provider.clone();
            let starting = provider.stream(req.clone(), cancel.clone());
            tokio::pin!(starting);
            let started = loop {
                tokio::select! {
                    r = &mut starting => break r,
                    op = self.ops.recv() => {
                        match op {
                            Some(Op::Interrupt) => cancel.cancel(),
                            Some(Op::Shutdown) | None => { cancel.cancel(); self.shutdown = true; return Err(TurnEnd::Shutdown); }
                            Some(other) => self.defer(other),
                        }
                        if cancel.is_cancelled() {
                            return Err(TurnEnd::Interrupted { partial: String::new() });
                        }
                    }
                    Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                    ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
                }
            };
            match started {
                Ok(s) => {
                    self.provider_is_back();
                    break s;
                }
                Err(ProviderError::Cancelled) => {
                    return Err(TurnEnd::Interrupted {
                        partial: String::new(),
                    });
                }
                Err(ProviderError::ContextOverflow(m)) => return Err(TurnEnd::Overflow(m)),
                Err(e @ ProviderError::BodyTooLarge { .. }) => {
                    self.too_large = true;
                    return Err(TurnEnd::Overflow(e.to_string()));
                }
                Err(e) if e.retryable() && attempt < 3 => {
                    attempt += 1;
                    let secs = e.retry_after_secs().unwrap_or(1 << attempt).min(30);
                    let mut wait = Duration::from_secs(secs);
                    if let Some(child) = &self.extras.child {
                        // One refusal for rate holds the whole batch back, and halves it.
                        if matches!(
                            e,
                            ProviderError::Http {
                                status: 429 | 529,
                                ..
                            }
                        ) {
                            child.throttle.limited(tokio::time::Instant::now(), wait);
                        }
                        wait = crate::subagent::jitter(&self.info.id.0, attempt, wait);
                        self.emit(Event::Held(low_types::Hold::Retry {
                            secs: wait.as_secs_f64().ceil() as u32,
                            attempt,
                            of: 3,
                        }));
                    }
                    self.notice(
                        Level::Warn,
                        format!(
                            "{e}; retrying in {}s ({attempt}/3)",
                            wait.as_secs_f64().ceil()
                        ),
                    );
                    tokio::select! {
                        _ = tokio::time::sleep(wait) => {}
                        _ = cancel.cancelled() => return Err(TurnEnd::Interrupted { partial: String::new() }),
                    }
                }
                Err(e) => {
                    // A route that refused a file part (the plan route's `input_file`) takes
                    // less from now on: the turn goes again once, in the forms it takes.
                    if let Some(used) = expanded_for.take() {
                        let now = self.inputs();
                        if now != used {
                            self.sync_inputs();
                            let model = self.cfg.model_ref.model.clone();
                            let words = if used.pdf && !now.pdf {
                                format!(
                                    "{model} did not take a PDF on this route; LOW sends PDFs \
                                     as text from now on."
                                )
                            } else {
                                format!(
                                    "{model} did not take an attached file as it was; LOW sends \
                                     it in a form it takes."
                                )
                            };
                            self.notice(Level::Info, words);
                            req = unexpanded.clone();
                            self.expand_files(&mut req, cancel).await?;
                            continue;
                        }
                    }
                    self.provider_failed(&e);
                    return Err(TurnEnd::Error(e.to_string()));
                }
            }
        };
        // The request counts in the totals of whoever records it (`absorb`,
        // `absorb_request`), never here: that counted every turn's requests twice.
        let mut served: Option<String> = None;
        // What the provider has counted so far: a request cut off from here on is still
        // recorded, with this (`self.cut`).
        let mut counted = Usage::default();
        let mut ttft_ms: Option<u64> = None;
        let mut blocks: BTreeMap<u32, ContentBlock> = BTreeMap::new();
        // A compaction's summary is not an answer: its text stays here, and only its progress
        // (reading, block starts) goes out.
        let compaction = self.compacting;
        let mut live = LiveTurn {
            turn: self.ctx.turn,
            compaction,
            ..Default::default()
        };
        // Each reasoning block is timed from its start to the start of the next block (or
        // the end of the answer).
        let mut thinking_since: Option<Instant> = None;
        let mut reasoning_ms = Vec::new();
        let thought = |since: &mut Option<Instant>, ms: &mut Vec<u64>| {
            if let Some(t) = since.take() {
                ms.push(t.elapsed().as_millis() as u64);
            }
        };
        // Where progress notes may come (the provider says so as the answer starts), a
        // reasoning block's start waits for its first words: a block with words is a note,
        // one without is reasoning, told as such when the next block starts or it stops.
        let mut notes_on = false;
        let mut held: Option<u32> = None;
        // The request as far as it got, when it is cut off before its end.
        macro_rules! cut {
            () => {
                Streamed {
                    message: Message::new(Role::Assistant, Vec::new()),
                    stop: StopReason::Interrupted,
                    usage: std::mem::take(&mut counted),
                    timings: None,
                    reasoning_ms: std::mem::take(&mut reasoning_ms),
                    served: served.take(),
                    notes: notes_on,
                    retries: attempt,
                    wall_ms: first_attempt.elapsed().as_millis() as u64,
                    ttft_ms,
                    sources: Vec::new(),
                }
            };
        }
        let mut sources: Vec<low_types::WebSource> = Vec::new();
        loop {
            tokio::select! {
                ev = stream.next() => match ev {
                    Some(Ok(ev)) => match ev {
                        StreamEvent::Started { model, notes: n } => {
                            served = Some(model);
                            notes_on = n && compaction.is_none();
                        }
                        StreamEvent::PromptUsage { usage } => counted = usage,
                        StreamEvent::ReadProgress { processed, total, cached, ms } => {
                            let tok_per_s = if ms > 0.0 { processed.saturating_sub(cached) as f32 / (ms as f32 / 1000.0) } else { 0.0 };
                            let info = ReadProgressInfo { processed, total, cached, tok_per_s };
                            live.reading = Some(info.clone());
                            self.live = Some(live.clone());
                            self.emit(Event::ReadProgress(info));
                        }
                        StreamEvent::BlockStart { index, kind } => {
                            ttft_ms.get_or_insert(this_attempt.elapsed().as_millis() as u64);
                            live.reading = None;
                            thought(&mut thinking_since, &mut reasoning_ms);
                            if let Some(h) = held.take() {
                                self.emit(Event::BlockStart { index: h, kind: BlockKind::Thinking, note: false });
                            }
                            if kind == BlockKind::Thinking {
                                thinking_since = Some(Instant::now());
                                if notes_on {
                                    held = Some(index);
                                    continue;
                                }
                            }
                            self.emit(Event::BlockStart { index, kind, note: false });
                        }
                        StreamEvent::TextDelta { .. }
                        | StreamEvent::ThinkingDelta { .. }
                        | StreamEvent::ToolInputDelta { .. } if compaction.is_some() => {}
                        StreamEvent::TextDelta { index, text } => {
                            live.text.push_str(&text);
                            self.live = Some(live.clone());
                            self.emit(Event::TextDelta { index, text });
                        }
                        StreamEvent::ThinkingDelta { index, text } => {
                            if held == Some(index) {
                                if text.trim().is_empty() {
                                    continue;
                                }
                                held = None;
                                self.emit(Event::BlockStart { index, kind: BlockKind::Thinking, note: true });
                            }
                            live.thinking.push_str(&text);
                            self.emit(Event::ThinkingDelta { index, text });
                        }
                        StreamEvent::ToolInputDelta { index, json } => {
                            live.tool_input.push_str(&json);
                            self.emit(Event::ToolInputDelta { index, json });
                        }
                        StreamEvent::BlockStop { index, block } => {
                            if held == Some(index) {
                                held = None;
                                self.emit(Event::BlockStart { index, kind: BlockKind::Thinking, note: false });
                            }
                            blocks.insert(index, block);
                        }
                        // A web call the provider runs: shown live, for display only (the
                        // answer's own block is what is kept and sent back).
                        StreamEvent::HostedTool(_) if compaction.is_some() => {}
                        StreamEvent::HostedTool(call) => {
                            live.reading = None;
                            match live.hosted.iter_mut().find(|c| c.search.id == call.search.id) {
                                Some(c) => *c = call.clone(),
                                None => live.hosted.push(call.clone()),
                            }
                            self.live = Some(live.clone());
                            self.emit(Event::HostedTool(call));
                        }
                        StreamEvent::Sources { sources: cited } => {
                            for s in cited {
                                low_types::search::add_source(&mut sources, s);
                            }
                        }
                        StreamEvent::Finished { stop, usage, timings, notes } => {
                            thought(&mut thinking_since, &mut reasoning_ms);
                            if let Some(h) = held.take() {
                                self.emit(Event::BlockStart { index: h, kind: BlockKind::Thinking, note: false });
                            }
                            for n in notes {
                                self.notice(Level::Info, n.text);
                            }
                            self.live = None;
                            let message = Message::new(Role::Assistant, blocks.into_values().collect());
                            let wall_ms = first_attempt.elapsed().as_millis() as u64;
                            // The searches the provider ran, counted from the answer itself.
                            let mut usage = usage;
                            usage.web_searches = low_types::search::web_searches(&message.content).len() as u32;
                            return Ok(Streamed {
                                message, stop, usage, timings, reasoning_ms,
                                served, notes: notes_on, retries: attempt, wall_ms, ttft_ms,
                                sources,
                            });
                        }
                    },
                    Some(Err(e)) => {
                        self.live = None;
                        self.cut = Some(cut!());
                        return Err(match e {
                            ProviderError::Cancelled => TurnEnd::Interrupted { partial: std::mem::take(&mut live.text) },
                            ProviderError::ContextOverflow(m) => TurnEnd::Overflow(m),
                            e @ ProviderError::BodyTooLarge { .. } => {
                                self.too_large = true;
                                TurnEnd::Overflow(e.to_string())
                            }
                            e => {
                                self.provider_failed(&e);
                                TurnEnd::Error(e.to_string())
                            }
                        });
                    }
                    None => {
                        self.live = None;
                        self.cut = Some(cut!());
                        return Err(TurnEnd::Error("the stream ended unexpectedly".into()));
                    }
                },
                op = self.ops.recv() => match op {
                    Some(Op::Interrupt) => cancel.cancel(),
                    Some(Op::Shutdown) | None => {
                        cancel.cancel();
                        self.shutdown = true;
                        self.cut = Some(cut!());
                        return Err(TurnEnd::Shutdown);
                    }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
            }
        }
    }

    /// Turn the request's attached files into what the model reads (plan-attachments 5.2):
    /// a message of the epoch takes its item's turn for the files' handles. Files the store
    /// no longer has are told once, and the next cache miss is theirs.
    /// Returns the limits it expanded for; `None` when the request has no files.
    async fn expand_files(
        &mut self,
        req: &mut ChatRequest,
        cancel: &CancellationToken,
    ) -> Result<Option<low_types::InputLimits>, TurnEnd> {
        let has_files = |m: &Message| m.content.iter().any(|b| matches!(b, ContentBlock::File(_)));
        if !req.messages.iter().any(has_files) {
            return Ok(None);
        }
        let epoch = self.ctx.epoch_items();
        let turns: Vec<u32> = (0..req.messages.len())
            .map(|i| epoch.get(i).map_or(self.ctx.turn, |it| it.turn))
            .collect();
        let limits = self.inputs();
        let used = limits.clone();
        let pdf = self.cfg.config.attachments.pdf;
        let model = self.cfg.model_ref.model.clone();
        let store = self.files.clone();
        let messages = req.messages.clone();
        let expanded = self
            .pump(
                async move {
                    crate::attach::expand_messages(&messages, &turns, &limits, pdf, &model, &store)
                        .await
                },
                cancel,
            )
            .await;
        if self.shutdown {
            return Err(TurnEnd::Shutdown);
        }
        if cancel.is_cancelled() {
            return Err(TurnEnd::Interrupted {
                partial: String::new(),
            });
        }
        req.messages = Arc::from(expanded.messages);
        for gone in expanded.gone {
            if !self.gone_told.insert(gone.blob) {
                continue;
            }
            self.files_gone = true;
            if gone.why == low_types::LeftOut::Missing {
                self.notice(Level::Warn, low_view::attach::missing_notice(&gone.name));
            }
        }
        Ok(Some(used))
    }

    /// Price one finished request by the model that answered it, write it to the session
    /// log and the usage sink, and return the record (its cost, and whether it lacked a
    /// price). `turn`: the number of the turn it belongs to, `None` outside one. A
    /// sub-agent's requests are `sub_agent` records naming the parent session. A request
    /// that reported no usage at all is `partial`.
    fn record_request(
        &mut self,
        kind: UsageKind,
        turn: Option<u32>,
        s: &Streamed,
        partial: bool,
    ) -> low_types::UsageRecord {
        use low_types::Billing;
        let parent = self.extras.child.as_ref().map(|c| c.parent.clone());
        // A pre-warm is no step of the parent's, and joins no one's totals.
        let kind = if parent.is_some() && kind != UsageKind::Prewarm {
            UsageKind::SubAgent
        } else {
            kind
        };
        let served = s.served.as_deref().filter(|m| *m != self.cfg.model);
        let rate = match (self.billing, &self.cfg.pricing, served) {
            (Billing::Metered, Some(fixed), _) => Some(fixed.clone()),
            (Billing::Metered, None, Some(m)) => {
                crate::pricing::rate_for(&self.book, &self.cfg.config, &self.cfg.model_ref, Some(m))
            }
            (Billing::Metered, None, None) => self.rate.clone(),
            _ => None,
        };
        let cost_usd = rate.as_ref().and_then(|r| r.cost(&s.usage));
        let api_equiv_usd = match self.billing {
            Billing::Plan => self
                .book
                .api_equiv(&self.cfg.model, served)
                .and_then(|r| r.cost(&s.usage)),
            _ => None,
        };
        let price = match (&rate, cost_usd) {
            (Some(r), Some(_)) => {
                let source = self.book.source_of(&r.id);
                let m = &self.cfg.model_ref;
                self.usage
                    .price(&m.provider, &m.model, r, source.as_deref());
                Some(r.id.clone())
            }
            _ => None,
        };
        let (cache_expect, cache_miss) = self.cache_check(s);
        self.usage_seq += 1;
        let at_ms = crate::usage::now_ms();
        let r = low_types::UsageRecord {
            agent: self.extras.child.as_ref().map(|c| c.label.clone()),
            at_ms,
            day: crate::usage::day_of(at_ms),
            session: Some(self.info.id.clone()),
            seq: self.usage_seq,
            turn,
            parent,
            project: self.cfg.cwd.display().to_string(),
            provider: self.cfg.model_ref.provider.clone(),
            model: self.cfg.model_ref.model.clone(),
            served: served.map(str::to_string),
            kind,
            billing: self.billing,
            usage: s.usage.clone(),
            cost_usd,
            api_equiv_usd,
            price,
            wall_ms: s.wall_ms,
            ttft_ms: s.ttft_ms,
            retries: s.retries,
            requests: 1,
            approx: false,
            partial: partial || s.usage.is_empty(),
            cache_expect,
            cache_miss,
        };
        self.log(crate::session::Record::Usage { r: r.clone() });
        self.usage.record(&r);
        if let Some(why) = cache_miss {
            self.tell_miss(why, cache_expect.saturating_sub(s.usage.cache_read));
        }
        r
    }

    /// The cache expectation of the request `s` answered, and why it fell short, if it did;
    /// then it is what the next request expects. Only for providers with a prompt cache of
    /// their own (a local server's KV cache is shared with whoever else it serves).
    fn cache_check(&mut self, s: &Streamed) -> (u64, Option<CacheMiss>) {
        use low_providers::CacheKind;
        let Some(mut now) = self.sent.take() else {
            return (0, None);
        };
        let kind = self.cfg.provider.cache_profile().kind;
        if !matches!(kind, CacheKind::Explicit | CacheKind::AutoPrefix) || s.usage.is_empty() {
            return (0, None);
        }
        let ttl = ttl_of(self.ctx.epoch().cache.tail_ttl);
        let verdict = cache_verdict(
            self.cache_prev.as_ref(),
            &now,
            s.usage.cache_read,
            self.rewound,
            self.files_gone,
            ttl,
        );
        self.rewound = false;
        self.files_gone = false;
        now.prompt = s.usage.prompt_total();
        now.at = Instant::now();
        self.cache_prev = Some(now);
        verdict
    }

    /// One quiet notice per reason and session: "Cache missed (effort changed): re-read
    /// 48K tok, $0.19". A miss nothing LOW did explains is said in plain words, and not at
    /// all on the ChatGPT plan route, whose server-side routing misses now and then and LOW
    /// cannot change that (the record still names it).
    fn tell_miss(&mut self, why: CacheMiss, missed: u64) {
        if self.extras.child.is_some() {
            return;
        }
        if why == CacheMiss::Unknown && self.cfg.provider.kind() == ProviderKind::OpenAiResponses {
            return;
        }
        if !self.misses_told.insert(why) {
            return;
        }
        let price = self
            .reread_price(missed)
            .map(|p| format!(", {}", money(p)))
            .unwrap_or_default();
        self.notice(Level::Info, miss_words(why, &tok(missed), &price));
    }

    /// What reading `tokens` of prompt at the full input price costs on a metered model,
    /// when it comes to a tenth of a cent or more.
    fn reread_price(&self, tokens: u64) -> Option<f64> {
        if self.billing != low_types::Billing::Metered {
            return None;
        }
        let usage = Usage {
            input: tokens,
            ..Default::default()
        };
        self.cfg
            .pricing
            .as_ref()
            .or(self.rate.as_ref())
            .and_then(|r| r.cost(&usage))
            .filter(|p| *p >= 0.0005)
    }

    /// Whether an effort change to `level` can ride as a control message in this epoch:
    /// a model that takes one, a level (not off, not the provider's default) and an epoch
    /// whose effort is not off (turning thinking on or off is a change at the top).
    fn effort_rides(&self, level: Option<ReasoningLevel>) -> bool {
        if level.is_none_or(|l| l == ReasoningLevel::Off) {
            return false;
        }
        let top_on = self
            .ctx
            .epoch()
            .effort
            .as_ref()
            .is_none_or(|e| e.level != Some(ReasoningLevel::Off));
        top_on && takes_effort_control(self.cfg.kind, &self.cfg.model)
    }

    /// The top-level effort of the next request: the epoch's, frozen by its first request.
    /// A change that cannot ride as a control message changes it in place, and the
    /// provider reads the conversation again (recorded as a miss with reason `effort`).
    fn request_effort(&mut self) -> ReasoningConfig {
        let want = ReasoningConfig {
            level: self.reasoning,
        };
        let frozen = self.ctx.freeze_effort(want.clone());
        if frozen == want || self.effort_rides(self.reasoning) {
            frozen
        } else {
            self.ctx.set_top_effort(want.clone());
            want
        }
    }

    /// The control message that brings the epoch to the session's effort, when the model
    /// works at another one and the change can ride ([`Self::effort_rides`]). Placed right
    /// before a user message, it applies to the answer to it and every later one.
    fn effort_control(&self) -> Option<Control> {
        let frozen = self.ctx.epoch().effort.as_ref()?;
        let level = self.reasoning?;
        if !self.effort_rides(Some(level)) {
            return None;
        }
        let working = self.ctx.control_effort().or(frozen.level);
        (working != Some(level)).then_some(Control::Effort { level })
    }

    /// Count a recorded request in the totals it joins: the running turn's `stats`, told to
    /// frontends (and a sub-agent's parent) as [`Event::Usage`]; outside a turn, the
    /// session's. Every request of a turn is told, its compactions' included, so a parent's
    /// turn sums exactly its sub-agent's records.
    fn count(
        &mut self,
        stats: Option<&mut TurnStats>,
        r: &low_types::UsageRecord,
        timings: Option<&Timings>,
    ) {
        let Some(t) = stats else {
            self.stats.absorb_request(r);
            return;
        };
        t.usage.add(&r.usage);
        t.requests += r.requests;
        if let Some(c) = r.cost_usd {
            *t.cost_usd.get_or_insert(0.0) += c;
        }
        t.unpriced += u32::from(r.unpriced());
        if let Some(tm) = timings {
            t.read_ms += tm.prompt_ms;
            t.gen_ms += tm.predicted_ms;
        }
        self.emit(Event::Usage {
            usage: r.usage.clone(),
            timings: timings.cloned(),
            cost_usd: r.cost_usd,
            unpriced: r.unpriced(),
        });
    }

    /// Record and count the request `stream_once` gave up on after it started, if it did:
    /// `partial`, with what the provider had counted. A request that never started is not
    /// billed and writes nothing.
    fn count_cut(&mut self, kind: UsageKind, turn: Option<u32>, stats: Option<&mut TurnStats>) {
        if let Some(s) = self.cut.take() {
            let r = self.record_request(kind, turn, &s, true);
            self.count(stats, &r, None);
        }
    }

    /// One model step: ready the model, then send it the conversation. Returns the answer
    /// and how many items the request held.
    async fn model_step(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(Streamed, usize), TurnEnd> {
        self.ensure_model(cancel).await?;
        let effort = self.request_effort();
        let req = self.ctx.build_request(
            &self.cfg.model,
            max_output(&self.cfg),
            self.sampling(),
            effort,
        );
        let included = self.ctx.epoch_items().len();
        self.stream_once(req, cancel).await.map(|s| (s, included))
    }

    /// `Op::Prewarm`: read the system prompt and the tools into the local server's cache
    /// while the user types, once per epoch, and only while no other session uses the
    /// model ([`ModelSource::hold_for_prewarm`]); it never starts a server. Nothing is
    /// shown: the request is recorded as a `prewarm` and joins no totals. Ops that arrive
    /// meanwhile wait for it, except an interrupt or a shutdown, which stop it.
    async fn prewarm(&mut self) {
        if !self.cfg.kind.is_local() {
            return;
        }
        // The first turn lists tools that were never listed, which changes the prefix.
        if self
            .extras
            .tools
            .as_ref()
            .is_some_and(|t| t.wants_listing())
        {
            return;
        }
        let epoch = self.ctx.epoch().id;
        if self.prewarmed == Some(epoch) {
            return;
        }
        let Some(source) = self.extras.models.clone() else {
            return;
        };
        let model = self.cfg.model_ref.clone();
        if !source.hold_for_prewarm(&model) {
            return;
        }
        self.prewarmed = Some(epoch);
        let mut req = self.ctx.build_request(
            &self.cfg.model,
            1,
            self.sampling(),
            ReasoningConfig {
                level: self.reasoning,
            },
        );
        // The prefix every request of the epoch starts with; a template needs a user
        // message after it.
        req.messages = Arc::from(vec![Message::user_text("")]);
        let cancel = CancellationToken::new();
        let provider = self.cfg.provider.clone();
        let c = cancel.clone();
        // Only what the request was and what it read are kept: the model that answered and
        // its usage. `None`: it never started.
        let run = async move {
            let begun = Instant::now();
            let mut s = provider.stream(req, c).await.ok()?;
            let mut done = Streamed {
                sources: Vec::new(),
                message: Message::new(Role::Assistant, Vec::new()),
                stop: StopReason::Interrupted,
                usage: Usage::default(),
                timings: None,
                reasoning_ms: Vec::new(),
                served: None,
                notes: false,
                retries: 0,
                wall_ms: 0,
                ttft_ms: None,
            };
            let mut finished = false;
            while let Some(ev) = s.next().await {
                match ev {
                    Ok(StreamEvent::Started { model, .. }) => done.served = Some(model),
                    Ok(StreamEvent::PromptUsage { usage }) => done.usage = usage,
                    Ok(StreamEvent::BlockStart { .. }) => {
                        done.ttft_ms
                            .get_or_insert(begun.elapsed().as_millis() as u64);
                    }
                    Ok(StreamEvent::Finished {
                        stop,
                        usage,
                        timings,
                        ..
                    }) => {
                        (done.stop, done.usage, done.timings) = (stop, usage, timings);
                        finished = true;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            done.wall_ms = begun.elapsed().as_millis() as u64;
            Some((done, finished))
        };
        tokio::pin!(run);
        let ran = loop {
            tokio::select! {
                r = &mut run => break r,
                op = self.ops.recv() => match op {
                    Some(Op::Interrupt) => cancel.cancel(),
                    Some(Op::Shutdown) | None => {
                        cancel.cancel();
                        self.shutdown = true;
                    }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
            }
        };
        if let Some((s, finished)) = ran {
            self.record_request(UsageKind::Prewarm, None, &s, !finished);
        }
        source.prewarmed(&model);
    }

    /// Make the session's model ready to answer before a request is built ([`ModelSource`]):
    /// a local model's server loads now, its progress going out as [`Event::Server`], and
    /// what it reports (its real window) is applied. Without a source there is nothing to
    /// do. An interrupt stops waiting, not the load, which other sessions may share.
    async fn ensure_model(&mut self, cancel: &CancellationToken) -> Result<(), TurnEnd> {
        let Some(source) = self.extras.models.clone() else {
            return Ok(());
        };
        let model = self.cfg.model_ref.clone();
        let (tx, mut progress_rx) = mpsc::unbounded_channel::<ServerEvent>();
        let progress = move |e: ServerEvent| {
            let _ = tx.send(e);
        };
        let ready = source.ready(&model, &progress, cancel);
        tokio::pin!(ready);
        let result = loop {
            tokio::select! {
                // Progress first: what was reported comes out before the outcome.
                biased;
                Some(e) = progress_rx.recv() => self.server_event(e),
                r = &mut ready => break r,
                op = self.ops.recv() => {
                    match op {
                        Some(Op::Interrupt) => cancel.cancel(),
                        Some(Op::Shutdown) | None => { cancel.cancel(); self.shutdown = true; return Err(TurnEnd::Shutdown); }
                        Some(other) => self.defer(other),
                    }
                    if cancel.is_cancelled() {
                        return Err(TurnEnd::Interrupted { partial: String::new() });
                    }
                }
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                // The hub tells this load through `progress` as well: its own copies wait.
                _ = next_local(&mut self.extras.local_events) => {}
            }
        };
        while let Ok(e) = progress_rx.try_recv() {
            self.server_event(e);
        }
        // What the hub said of this load before it ended is said already.
        if let Some(rx) = self.extras.local_events.as_mut() {
            while rx.try_recv().is_ok() {}
        }
        match result {
            Ok(Some(facts)) => {
                self.apply_facts(facts);
                self.model_is_back();
                Ok(())
            }
            Ok(None) => Ok(()),
            Err(_) if cancel.is_cancelled() => Err(TurnEnd::Interrupted {
                partial: String::new(),
            }),
            Err(e) => {
                if self.cfg.server.is_some() || self.cfg.kind.is_local() {
                    self.server_event(ServerEvent::Exited { code: None });
                }
                if let Some(p) = source.problem(&model, &e) {
                    self.set_problem(Some(p));
                }
                Err(TurnEnd::Error(e))
            }
        }
    }

    /// Apply what a ready model reported: its server, its real window and reading speed
    /// (the context budgets follow), and its thinking profile.
    fn apply_facts(&mut self, facts: ModelFacts) {
        if let Some(server) = facts.server
            && self.cfg.server.as_ref() != Some(&server)
        {
            let ServerStatus { port, ctx, .. } = server;
            self.cfg.server = Some(server);
            self.emit(Event::Server(ServerEvent::Ready { ctx, port }));
        }
        if let Some(thinking) = facts.thinking
            && self.cfg.thinking.as_ref() != Some(&thinking)
        {
            self.cfg.thinking = Some(thinking);
            let level = clamp_reasoning(self.reasoning, reasoning_control(&self.cfg).as_ref());
            if level != self.reasoning {
                self.reasoning = level;
                self.emit(Event::ReasoningChanged { level });
            }
            let extra = Self::extra_for(&self.cfg, self.reasoning);
            if extra != self.ctx.epoch().extra {
                // Only when the server has just loaded (its cache is empty), so nothing that
                // was read before is read again for it.
                let system = self.ctx.epoch().system.clone();
                let tools = self.ctx.epoch().tools.to_vec();
                self.ctx.replace_system(system, tools, extra);
            }
        }
        let read_tps = facts.read_tps.or(self.cfg.read_tps);
        if facts.window != self.cfg.window || read_tps != self.cfg.read_tps {
            self.cfg.window = facts.window;
            self.cfg.read_tps = read_tps;
            // Unless the model reports its speed, the one this session uses (perhaps
            // measured) stays.
            let tps = facts.read_tps.unwrap_or(self.ctx.policy.read_tps);
            self.ctx.set_policy(policy_for(&self.cfg, Some(tps)));
            let meter = self.ctx.meter();
            self.emit(Event::Context(meter));
        }
    }

    /// The session's local model, when it has one: its id, as the hub names it.
    fn local_model(&self) -> Option<&str> {
        (self.cfg.model_ref.provider == "local").then_some(self.cfg.model_ref.model.as_str())
    }

    /// An event of the local models hub: those of this session's model change its server
    /// and go out (a server another session loaded, or one that was stopped).
    fn local_event(&mut self, ev: crate::local_hub::LocalEvent) {
        if self.local_model() == Some(ev.model.as_str()) {
            self.server_event(ev.event);
        }
    }

    /// Keep the session's server as `e` says, and tell frontends.
    fn server_event(&mut self, e: ServerEvent) {
        let model = self.cfg.model_ref.model.clone();
        match &e {
            ServerEvent::Loading { .. } => {
                let s = self.cfg.server.get_or_insert(ServerStatus {
                    model,
                    port: 0,
                    ctx: 0,
                    ready: false,
                });
                s.ready = false;
            }
            ServerEvent::Ready { ctx, port } => {
                self.cfg.server = Some(ServerStatus {
                    model,
                    port: *port,
                    ctx: *ctx,
                    ready: true,
                });
                // Restarted from the model manager or another session.
                self.model_is_back();
            }
            ServerEvent::Exited { .. } => self.cfg.server = None,
            // A stage is passed on as it is: the frontends draw the load sequence from it.
            ServerEvent::Projection { .. }
            | ServerEvent::Log { .. }
            | ServerEvent::Stage { .. } => {}
        }
        self.emit(Event::Server(e));
    }

    /// `Op::SetModel`: move the session to `to` in place. The conversation is kept when the
    /// new model can read it as it is, else a new epoch starts from what can be carried
    /// over; either way the notice says what it costs. A local model loads on the next turn.
    async fn set_model(&mut self, to: ModelRef) {
        if to == self.cfg.model_ref {
            return;
        }
        let Some(source) = self.extras.models.clone() else {
            self.notice(
                Level::Warn,
                format!(
                    "switching to {to} inside a session is not supported yet; start a new session with --model"
                ),
            );
            return;
        };
        let from = self.cfg.model_ref.clone();
        let before = self.inputs();
        let swap = match source.switch(&from, &to).await {
            Ok(s) => s,
            Err(e) => {
                self.notice(Level::Error, format!("cannot switch to {to}: {e}"));
                return;
            }
        };
        // Another model reads no cache of this one's: settings that waited for a new
        // prefix come now (those the context holds for an epoch, with the next one).
        self.adopt_config();
        let (from_kind, from_strict) = (self.cfg.kind, self.cfg.strict_history);
        let was_local = from_kind.is_local();
        let cfg = &mut self.cfg;
        cfg.provider = swap.provider;
        cfg.model = swap.model;
        cfg.model_ref = swap.model_ref;
        cfg.kind = swap.kind;
        cfg.window = swap.window;
        cfg.thinking = swap.thinking;
        cfg.sampling = swap.sampling;
        cfg.read_tps = swap.read_tps;
        cfg.strict_history = swap.strict_history;
        cfg.server = swap.server;
        cfg.pricing = swap.pricing;
        (self.billing, self.rate) = crate::pricing::session_price(
            &self.book,
            &self.cfg.config,
            &self.cfg.model_ref,
            self.cfg.kind,
            self.cfg.pricing.as_ref(),
        );
        let local = self.cfg.kind.is_local();

        let level = clamp_reasoning(self.reasoning, reasoning_control(&self.cfg).as_ref());
        let reasoning_changed = level != self.reasoning;
        self.reasoning = level;

        // A local model gets the lean prompt and tools, a cloud one the full ones; block B
        // names the model either way. Another model reads no cache of the old one's, so
        // the new prompt costs nothing more.
        let system = self.rebuild_system();
        let tools = self.ctx.epoch().tools.to_vec();
        let extra = Self::extra_for(&self.cfg, self.reasoning);
        self.ctx.set_policy(policy_for(&self.cfg, None));
        self.ctx.forget_usage();
        self.ctx.replace_system(system, tools, extra);
        if local != was_local {
            self.reload_tools();
        }
        // What the new model can do; its server tools come with the next epoch (now, when
        // nothing was sent).
        self.caps = known_caps(&self.cfg);
        self.caps_asked = false;
        self.sync_inputs();
        let server_tools = self.server_tools();
        self.ctx.set_server_tools(server_tools);

        let keep = self.ctx.epoch_items().is_empty()
            || (from_kind == self.cfg.kind
                && !from_strict
                && !self.cfg.strict_history
                && self.ctx.meter().used < self.ctx.policy.compact_at);
        let carried = if keep {
            None
        } else {
            let budget = (self.ctx.policy.window / 4).min(8192);
            let mut carry = self.model_carry_over(&from, budget);
            carry.text.push_str(&self.files_manifest(self.ctx.items()));
            let epoch = self
                .ctx
                .start_epoch(EpochReason::ModelChange, Some(carry.text));
            self.reload_tools();
            self.tool_state.lock().unwrap().reads.clear();
            Some((epoch, carry.messages))
        };

        let model = self.cfg.model_ref.clone();
        // What kept the old model from answering is not the new one's.
        self.model_is_back();
        self.provider_is_back();
        self.emit(Event::ModelChanged {
            agents_off: self.agents_off(),
            inputs: Some(self.inputs()),
            model: model.clone(),
            reasoning_control: reasoning_control(&self.cfg),
            place: self.place(),
            billing: Some(self.billing),
            price: self.rate.clone(),
            vision: self.caps.as_ref().map(|c| c.vision),
        });
        if reasoning_changed {
            self.emit(Event::ReasoningChanged { level });
        }
        if let Some((epoch, _)) = carried {
            self.emit(Event::EpochStarted {
                epoch,
                reason: EpochReason::ModelChange,
            });
        }
        let meter = self.ctx.meter();
        self.emit(Event::Context(meter.clone()));
        let at = jiff::ZonedDateTime::now()
            .strftime("%Y-%m-%d %H:%M")
            .to_string();
        self.log(crate::session::Record::Resume {
            shell: Some(self.shell.name().to_string()),
            at,
            model: model.to_string(),
        });
        let mut text = self.switch_notice(carried.map(|c| c.1), &meter);
        if carried.is_none() {
            text.push_str(&self.files_change_words(&before));
        }
        self.notice(Level::Info, text);
    }

    /// What a model change does to the epoch's files, as words to add to the switch's
    /// notice (plan-attachments 6.3): images the new model leaves out, PDFs now sent as
    /// text. Empty when nothing changes.
    fn files_change_words(&self, before: &low_types::InputLimits) -> String {
        let after = self.inputs();
        let pdf = self.cfg.config.attachments.pdf;
        let model = self.cfg.model_ref.model.clone();
        let (mut images, mut as_text) = (0u32, Vec::new());
        for it in self.ctx.epoch_items() {
            for b in &it.message.content {
                let ContentBlock::File(f) = b else { continue };
                let (was, now) = (
                    crate::attach::decide(f, before, pdf, &model),
                    crate::attach::decide(f, &after, pdf, &model),
                );
                match (&was, &now) {
                    (low_types::Sent::LeftOut(_), _) => {}
                    (_, low_types::Sent::LeftOut(_)) if f.kind == low_types::FileKind::Image => {
                        images += 1
                    }
                    (low_types::Sent::Native { .. }, low_types::Sent::Text { .. }) => {
                        as_text.push(f.name.clone())
                    }
                    _ => {}
                }
            }
        }
        if images == 0 && as_text.is_empty() {
            return String::new();
        }
        let names: Vec<&str> = as_text.iter().map(String::as_str).collect();
        let words = low_view::attach::model_change(&model, images, &names);
        let head = format!("Switched to {model}.");
        words.strip_prefix(&head).unwrap_or(&words).to_string()
    }

    /// The list of every file attached before now, for a new epoch that does not send
    /// them (plan-attachments 5.7): LOW writes it, not trusting a summary to.
    fn files_manifest(&self, items: &[low_types::TranscriptItem]) -> String {
        let mut lines = Vec::new();
        for it in items.iter().filter(|i| i.origin == low_types::Origin::User) {
            for b in &it.message.content {
                if let ContentBlock::File(f) = b {
                    let sent = low_types::Sent::Native {
                        width: f.facts.width,
                        height: f.facts.height,
                    };
                    lines.push(low_attach::label(it.turn, f, &sent));
                }
            }
        }
        if lines.is_empty() {
            return String::new();
        }
        format!(
            "\nFiles attached earlier are not sent again. Read one with recall:\n{}\n",
            lines.join("\n")
        )
    }

    /// What a switch costs, in the words of its notice: re-reading the conversation for a
    /// local model (and loading it), sending it again for a cloud one, and what was carried
    /// over when it could not be kept.
    fn switch_notice(&self, carried: Option<usize>, meter: &low_types::ContextMeter) -> String {
        let name = &self.cfg.model_ref.model;
        let tokens = tokens_words(meter.used);
        let about = duration_words(meter.full_reread_secs);
        let ready = self.cfg.server.as_ref().is_some_and(|s| s.ready);
        let mut s = format!("Switched to {name}.");
        if let Some(n) = carried {
            let mut what = Vec::new();
            if !self.pins.is_empty() {
                what.push("your pins".to_string());
            }
            if !self.todos.is_empty() {
                what.push("the to-dos".to_string());
            }
            match n {
                0 => {}
                1 => what.push("the last message".to_string()),
                n => what.push(format!("the last {n} messages")),
            }
            let what = match what.len() {
                0 => "a note of the switch".to_string(),
                1 => what.remove(0),
                _ => {
                    let last = what.pop().unwrap_or_default();
                    format!("{} and {last}", what.join(", "))
                }
            };
            s.push_str(&format!(
                " It cannot read this conversation as it was, so it starts over with {what} ({tokens})."
            ));
            if self.cfg.kind.is_local() && !ready {
                s.push_str(&format!(
                    " It loads on your next message, about {about} to read them."
                ));
            }
        } else if self.ctx.epoch_items().is_empty() {
            if self.cfg.kind.is_local() && !ready {
                s.push_str(" It loads on your next message.");
            }
        } else if self.cfg.kind.is_local() {
            let first = if ready {
                "It re-reads"
            } else {
                "It loads on your next message and re-reads"
            };
            s.push_str(&format!(" {first} {tokens}, about {about}."));
        } else {
            s = format!("Switched to {name}; the conversation is sent again in full ({tokens}).");
        }
        s
    }

    /// The first message of the epoch a model switch starts when the new model cannot read
    /// the conversation as it is: the pins, the most recent messages verbatim (newest kept
    /// first, up to `budget` tokens in all) and the to-do list.
    fn model_carry_over(&self, from: &ModelRef, budget: u32) -> CarryOver {
        let mut head = self.pins_block();
        head.push_str(&format!(
            "(The session moved to this model from {from}. The most recent conversation, verbatim:)\n"
        ));
        let todos = crate::tools::todo_render(&self.todos);
        let tail = if todos.is_empty() {
            String::new()
        } else {
            format!("\nCurrent todo list:\n{todos}\n")
        };
        let mut left = budget.saturating_sub(self.ctx.tokens_of(&head) + self.ctx.tokens_of(&tail));
        let mut lines = Vec::new();
        for it in self.ctx.epoch_items().iter().rev() {
            let Some(line) = carry_line(it) else {
                continue;
            };
            let n = self.ctx.tokens_of(&line);
            if n <= left {
                left -= n;
                lines.push(line);
                continue;
            }
            // The newest one that does not fit whole keeps its end, and nothing older goes.
            let bytes = (left as f32 * self.ctx.bytes_per_token()) as usize;
            if bytes >= 200 {
                let keep: Vec<char> = line.chars().rev().take(bytes).collect();
                let end: String = keep.into_iter().rev().collect();
                lines.push(format!("[…] {end}"));
            }
            break;
        }
        let messages = lines.len();
        lines.reverse();
        let mut text = head;
        for l in lines {
            text.push_str(&l);
            text.push('\n');
        }
        text.push_str(&tail);
        CarryOver { text, messages }
    }

    /// `Op::UserMessage`: a turn, after its images are checked against the model and its
    /// files are planned for it, with authority (plan-attachments 8.2): a model known to
    /// take no images gets no message with images; one LOW knows nothing of is sent them.
    /// A file that cannot go as it is refuses the whole message, with a notice.
    async fn user_message(
        &mut self,
        text: String,
        images: Vec<ImageData>,
        files: Vec<low_types::FileSend>,
    ) {
        if !images.is_empty() || !files.is_empty() {
            let cancel = CancellationToken::new();
            self.learn_caps(&cancel).await;
            if self.shutdown {
                return;
            }
        }
        if !images.is_empty() && self.caps.as_ref().is_some_and(|c| !c.vision) {
            let name = self.cfg.model_ref.model.clone();
            self.notice(Level::Warn, low_view::attach::no_images_not_sent(&name));
            return;
        }
        let files = match self.plan_files(&files, 0, &mut self.room()) {
            Ok(f) => f,
            Err(why) => {
                self.notice(Level::Warn, why);
                // Nothing was sent: a caller waiting for the turn (`low -p`) hears that
                // it ended, and why.
                self.emit(Event::TurnFinished {
                    reason: StopReason::Other {
                        detail: FILES_REFUSED.into(),
                    },
                    stats: TurnStats::default(),
                });
                return;
            }
        };
        if text.trim().is_empty() && images.is_empty() && files.is_empty() {
            return;
        }
        self.run_turn(text, images, files).await;
    }

    /// What the session's model takes of attached files (plan-attachments 4.2): the
    /// provider's limits for what is known of the model, with the config's `vision` and
    /// `pdf` and `[attachments] image_detail` applied.
    fn inputs(&self) -> low_types::InputLimits {
        let mut caps = self.caps.clone();
        let entry = self
            .cfg
            .config
            .providers
            .get(&self.cfg.model_ref.provider)
            .and_then(|p| p.models.iter().find(|m| m.id == self.cfg.model));
        if let Some(e) = entry
            && (e.vision.is_some() || e.pdf.is_some())
        {
            let c = caps.get_or_insert_with(Capabilities::default);
            if let Some(v) = e.vision {
                c.vision = v;
            }
            if let Some(p) = e.pdf {
                c.pdf = p;
            }
        }
        let mut limits = self
            .cfg
            .provider
            .input_limits(&self.cfg.model, caps.as_ref());
        if self.cfg.config.attachments.image_detail == crate::config::ImageDetail::Standard {
            limits.image_edge = limits.image_edge.min(1_568);
            if let low_types::ImageTokens::Patch {
                px: 28, max_tokens, ..
            } = &mut limits.image_tokens
            {
                *max_tokens = (*max_tokens).min(1_568);
            }
        }
        limits
    }

    /// Tell the context what the model takes, for the meter's files share.
    fn sync_inputs(&mut self) {
        let limits = self.inputs();
        let model = self.cfg.model_ref.model.clone();
        self.ctx
            .set_inputs(limits, self.cfg.config.attachments.pdf, &model);
    }

    /// The room the session has for files now (plan-attachments 4.1).
    fn room(&self) -> low_types::Room {
        let meter = self.ctx.meter();
        let limits = self.inputs();
        low_types::Room {
            model: self.cfg.model_ref.model.clone(),
            free_tokens: meter.free,
            bytes_per_token: self.ctx.bytes_per_token(),
            read_tps: self.cfg.kind.is_local().then_some(self.ctx.policy.read_tps),
            input_usd_per_mtok: (self.billing == low_types::Billing::Metered)
                .then(|| self.rate.as_ref().map(|r| r.input))
                .flatten(),
            files_bytes: meter.files_bytes,
            files_room: limits.files_room,
        }
    }

    /// The blocks of the files a message sends, numbered from `after + 1`, each planned
    /// against what is left of `room` (which they then use up), with what the plan fixed
    /// pinned in the block ([`crate::attach::pin`]); and the tokens each costs. `Err`: the
    /// notice for a file that cannot go as it is.
    fn plan_files(
        &self,
        sends: &[low_types::FileSend],
        after: u32,
        room: &mut low_types::Room,
    ) -> Result<Vec<(low_types::FileBlock, u32)>, String> {
        if sends.len() > low_types::FILES_PER_MESSAGE {
            let over = (sends.len() - low_types::FILES_PER_MESSAGE) as u32;
            return Err(low_view::attach::too_many_not_sent(over));
        }
        let limits = self.inputs();
        let mut out = Vec::with_capacity(sends.len());
        for (i, send) in sends.iter().enumerate() {
            let Some(meta) = self.files.meta(&send.blob) else {
                return Err(low_view::attach::not_in_store(send.name.as_deref()));
            };
            let name = low_view::attach::clean_name(send.name.as_deref().unwrap_or(&meta.name));
            let mut block = low_types::FileBlock {
                blob: send.blob.clone(),
                name,
                media_type: meta.media_type,
                kind: meta.kind,
                bytes: meta.bytes,
                facts: meta.facts,
                n: after + i as u32 + 1,
                form: send.form,
                part: send.part,
                edge: send.edge,
            };
            let plan = self.files.readers().plan(&block, &limits, room);
            if plan.level != Level::Info || plan.sent == low_types::SentAs::None {
                let why = plan
                    .note
                    .clone()
                    .or(plan.short.clone())
                    .unwrap_or_else(|| "it cannot go to this model as it is".into());
                return Err(low_view::attach::not_sent(&block.name, &why));
            }
            crate::attach::pin(&mut block, &plan);
            room.free_tokens = room.free_tokens.saturating_sub(plan.tokens);
            room.files_bytes += plan.bytes;
            out.push((block, plan.tokens));
        }
        Ok(out)
    }

    /// Ask the model's provider what it can do, once per model, unless LOW knows already
    /// ([`known_caps`]). Ops that come meanwhile wait ([`Self::pump`]).
    async fn learn_caps(&mut self, cancel: &CancellationToken) {
        if self.caps.is_some() || self.caps_asked {
            return;
        }
        self.caps_asked = true;
        let provider = self.cfg.provider.clone();
        let listed = self
            .pump(
                tokio::time::timeout(CAPS_PATIENCE, provider.list_models()),
                cancel,
            )
            .await;
        if let Ok(Ok(models)) = listed {
            self.caps = caps_of(models, &self.cfg.model);
        }
        self.sync_inputs();
    }

    /// `read` of an image file at `path`: its facts, and the image as the route takes it
    /// (within its edge and bytes, as an attached image is sent) when the model reads
    /// images. The file goes through the attachment store, which reads its size and makes
    /// the smaller copy once. Without the image, the text says why.
    async fn read_image(
        &mut self,
        path: &std::path::Path,
    ) -> (tools::ToolOutput, Option<ResultPart>) {
        let shown = tools::display(path, &self.cfg.cwd);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let limits = self.inputs();
        let model = self.cfg.model_ref.model.clone();
        if !limits.vision {
            let text = format!(
                "{shown} is an image ({bytes} bytes). {model} does not read images, so it cannot be shown; \
                 describe it from its facts or use a tool that reads them."
            );
            return (
                tools::ToolOutput::ok(text).with_detail("image, not shown"),
                None,
            );
        }
        let store = self.files.clone();
        let cancel = CancellationToken::new();
        let opts = crate::attach::StageOpts {
            source: Some("read".into()),
            ..Default::default()
        };
        let staged = self.pump(store.stage(path, opts, &|_| {}), &cancel).await;
        let fail = |text: String| {
            (
                tools::ToolOutput {
                    text,
                    is_error: true,
                    detail: Some("image, not shown".into()),
                    ..Default::default()
                },
                None,
            )
        };
        let staged = match staged {
            Ok(f) if f.kind == low_types::FileKind::Image => f,
            Ok(_) => return fail(format!("{shown} could not be read as an image.")),
            Err(why) => return fail(format!("{shown} cannot be shown: {why}")),
        };
        let file = low_types::FileBlock {
            blob: staged.blob,
            name: staged.name,
            media_type: staged.media_type,
            kind: staged.kind,
            bytes: staged.bytes,
            facts: staged.facts,
            n: 0,
            form: Default::default(),
            part: None,
            edge: None,
        };
        let got = self
            .pump(crate::attach::image_for(&file, &limits, &store), &cancel)
            .await;
        let Some((media_type, data)) = got else {
            return fail(format!("{shown} could not be read as an image."));
        };
        let size = match (file.facts.width, file.facts.height) {
            (Some(w), Some(h)) => {
                let (sw, sh) =
                    low_attach::fit(w, h, limits.image_edge.max(1), &limits.image_tokens);
                if (sw, sh) == (w, h) {
                    format!(", {w}\u{d7}{h}")
                } else {
                    format!(", {w}\u{d7}{h}, shown at {sw}\u{d7}{sh}")
                }
            }
            _ => String::new(),
        };
        use base64::Engine as _;
        let data = base64::engine::general_purpose::STANDARD.encode(&data);
        let out = tools::ToolOutput::ok(format!("{shown}: image ({bytes} bytes{size})."))
            .with_detail("image");
        (out, Some(ResultPart::Image { media_type, data }))
    }

    /// `recall` of a file handle (plan-attachments 5.6): `#6.f1` reads the file's text
    /// (an image on a vision route comes back as the image, the second value), `#6.f1:p3-5`
    /// pages, slides or sheets, `#6.f1:120-140` lines. It reads the store, so it works after
    /// a compaction and a model change.
    async fn recall_file(
        &mut self,
        h: &low_types::Handle,
    ) -> (tools::ToolOutput, Option<ResultPart>) {
        let fail = |text: String| {
            (
                tools::ToolOutput {
                    text,
                    is_error: true,
                    ..Default::default()
                },
                None,
            )
        };
        let n = h.file.unwrap_or(0);
        let file = self
            .ctx
            .items()
            .iter()
            .filter(|i| i.turn == h.turn && i.origin == low_types::Origin::User)
            .flat_map(|i| &i.message.content)
            .find_map(|b| match b {
                ContentBlock::File(f) if f.n == n => Some(f.clone()),
                _ => None,
            });
        let Some(file) = file else {
            return fail(format!(
                "Nothing in this conversation has the handle {h}. A file's handle is on its \
                 label line, like [#6.f1]."
            ));
        };
        let store = self.files.clone();
        if !store.has(&file.blob) {
            return fail(format!(
                "{} is no longer on this computer, so it cannot be read again.",
                file.name
            ));
        }
        let limits = self.inputs();
        let whole = h.pages.is_none() && h.lines.is_none();
        if file.kind == low_types::FileKind::Image {
            if !whole || !limits.vision {
                let model = &self.cfg.model_ref.model;
                return fail(format!(
                    "{h} is an image, and {model} does not read images, or it has no lines or \
                     pages."
                ));
            }
            let cancel = CancellationToken::new();
            let got = self
                .pump(crate::attach::image_for(&file, &limits, &store), &cancel)
                .await;
            return match got {
                Some((media_type, bytes)) => {
                    use base64::Engine as _;
                    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
                    let out = tools::ToolOutput::ok(format!("[{h}] {}", file.name))
                        .with_detail("image".to_string());
                    (out, Some(ResultPart::Image { media_type, data }))
                }
                None => fail(format!("{} could not be read again.", file.name)),
            };
        }
        let cancel = CancellationToken::new();
        if file.kind != low_types::FileKind::Text {
            let made = self
                .pump(
                    store.form(&file.blob, &crate::attach::FormKey::Text),
                    &cancel,
                )
                .await;
            if made.is_err() {
                return fail(format!("{} has no text LOW can read.", file.name));
            }
        }
        let part = low_types::FilePart {
            pages: h.pages.map(|(a, b)| [a, b]),
            lines: h.lines.map(|(a, b)| [a, b]),
        };
        let got = store.text(&file.blob, (!whole).then_some(&part));
        match got {
            Ok(t) if !t.text.trim().is_empty() || whole => {
                let what = match (h.pages, h.lines) {
                    (Some(_), _) => format!(", parts {} to {} of {}", t.from, t.to, t.of),
                    (_, Some(_)) => format!(", lines {} to {} of {}", t.from, t.to, t.of),
                    _ => String::new(),
                };
                let lines = t.text.lines().count();
                let text = format!("[{h}] {}{what}\n{}", file.name, t.text);
                (
                    tools::ToolOutput::ok(text).with_detail(format!("{lines} lines")),
                    None,
                )
            }
            Ok(t) => fail(format!(
                "{h} names nothing in {}: it has {} {}.",
                file.name,
                t.of,
                if h.pages.is_some() { "parts" } else { "lines" }
            )),
            Err(_) => fail(format!("{} could not be read again.", file.name)),
        }
    }

    /// The provider's own tools the session offers: web search where `[tools]
    /// web_search`, `[providers.<id>] web_search`, the profile, the permission rules and
    /// the model allow it. Never to a local model. Fixed for the epoch (the request's
    /// tools are part of its cached prefix).
    ///
    /// The ChatGPT plan route is off until `[providers.<id>] web_search = true`, and then
    /// rests on that setting instead of the model's capability: its model list says
    /// nothing about hosted tools, and LOW asks for it only when images need it. A model
    /// that refuses the tool has it dropped by the provider, once, and remembered
    /// (`low_providers::responses` and `refusals.toml`).
    fn server_tools(&self) -> Vec<ServerTool> {
        let cfg = &self.cfg;
        let tools = &cfg.profile.info.tools;
        let denied = cfg.config.permissions.deny.iter().any(|r| {
            Rule::parse(r)
                .is_some_and(|r| r.pattern.is_none() && (r.tool == WEB_SEARCH || r.tool == "*"))
        });
        let plan = cfg.kind == ProviderKind::OpenAiResponses;
        let provider = crate::config::ProviderConfig::offers_search(
            cfg.config.providers.get(&cfg.model_ref.provider),
            plan,
        );
        let model = plan || self.caps.as_ref().is_some_and(|c| c.web_search);
        let offered = cfg.config.tools.web_search
            && !cfg.kind.is_local()
            && provider
            && (tools.is_empty() || tools.iter().any(|t| t == WEB_SEARCH))
            && !denied
            && model;
        if offered {
            vec![ServerTool::WebSearch { max_uses: None }]
        } else {
            Vec::new()
        }
    }

    async fn run_turn(
        &mut self,
        text: String,
        images: Vec<ImageData>,
        files: Vec<(low_types::FileBlock, u32)>,
    ) {
        // Nothing can be done in a folder that is not there.
        self.check_folder();
        if let Some(SessionProblem::FolderMissing { path }) = &self.problem {
            let text = format!("The folder {path} was not found; the message was not sent.");
            self.notice(Level::Error, text);
            return;
        }
        self.busy = true;
        self.by_mode = ByMode::default();
        if self.info.title.is_none() {
            let first = text.lines().next().unwrap_or("").trim();
            self.info.title = Some(if first.is_empty() && !files.is_empty() {
                files[0].0.name.chars().take(60).collect()
            } else if first.is_empty() && !images.is_empty() {
                "Image".to_string()
            } else {
                first.chars().take(60).collect()
            });
        }
        let started = Instant::now();
        // A sub-agent's turn ends at once when it alone is stopped (`ChildOf::stop`).
        let cancel = match &self.extras.child {
            Some(child) => child.stop.child_token(),
            None => CancellationToken::new(),
        };
        let mut stats = TurnStats::default();
        self.turn_agents.clear();
        self.turn_budget = crate::subagent::TurnBudget::of(&self.cfg.config.agents);
        self.turn_limit = None;

        // Compact between turns when the context is nearly full. The window may still be a
        // guess (a local model that has not loaded): a compaction needs the model anyway, so
        // it is readied first, and its real window decides.
        let mut not_ready = None;
        if self.cfg.config.context.auto_compact
            && matches!(self.ctx.preflight(), Preflight::MustCompact { .. })
        {
            match self.ensure_model(&cancel).await {
                Ok(()) => {
                    // Before the message: the turn it starts is the next one.
                    let next = self.ctx.turn + 1;
                    if matches!(self.ctx.preflight(), Preflight::MustCompact { .. })
                        && let Err(e) = self.compact(&cancel, Some((&mut stats, next))).await
                    {
                        self.notice(Level::Warn, format!("automatic compaction failed: {e}"));
                    }
                }
                Err(TurnEnd::Shutdown) => return,
                // The message is still taken; its first step ends the turn with this.
                Err(end) => not_ready = Some(end),
            }
        }

        // Tools never listed are listed before the epoch's first request, so its prefix
        // holds them for the rest of the epoch.
        if self.ctx.epoch_items().is_empty()
            && let Some(source) = self.extras.tools.clone()
            && source.wants_listing()
        {
            let notices = self.pump(source.list(&cancel), &cancel).await;
            if self.shutdown {
                return;
            }
            for (level, text) in notices {
                self.notice(level, text);
            }
            self.reload_tools();
        }
        self.note_tool_changes();

        let mentioned = self.expand_mentions(&text, &files).await;
        // An effort change rides just before the message it applies to (OpenAI's
        // `configuration_update` guide; Claude applies it from the next turn with new
        // input, which is this one), so replay finds it in its original position.
        let control = self.effort_control().map(|c| self.ctx.push_control(c));
        let mut shown = mentioned.shown;
        shown.images = images.len() as u32;
        // Files first, in the order they were added, then images, then the text
        // (plan-attachments 5.2).
        let files: Vec<(low_types::FileBlock, u32)> =
            files.into_iter().chain(mentioned.files).collect();
        let files_tokens: u32 = files.iter().map(|(_, t)| *t).sum();
        // How each file goes in this request (as `expand` will decide), for its card.
        if !files.is_empty() {
            let (limits, pdf) = (self.inputs(), self.cfg.config.attachments.pdf);
            let model = &self.cfg.model_ref.model;
            shown.files = files
                .iter()
                .map(|(f, _)| crate::attach::decide(f, &limits, pdf, model))
                .collect();
        }
        let mut blocks: Vec<ContentBlock> = files
            .into_iter()
            .map(|(f, _)| ContentBlock::File(f))
            .collect();
        let with_files = !blocks.is_empty();
        blocks.extend(images.into_iter().map(|i| ContentBlock::Image {
            media_type: i.media_type,
            data: i.data,
        }));
        // What background commands did meanwhile rides with the message.
        self.process_notes();
        let item = if with_files {
            self.ctx
                .push_user_files(mentioned.text, blocks, files_tokens, shown)
        } else {
            self.ctx.push_user_with(mentioned.text, blocks, shown)
        };
        let n_changes = self.tool_state.lock().unwrap().changes.len();
        self.checkpoints.push((item.id, n_changes));
        if self.extras.child.is_none() {
            self.checkpoint.mark(item.id);
        }
        self.log(crate::session::Record::Checkpoint {
            item: item.id,
            changes: n_changes,
        });
        if !self.title_logged
            && let Some(t) = self.info.title.clone()
        {
            self.title_logged = true;
            self.log(crate::session::Record::Title { title: t });
        }
        let turn = self.ctx.turn;
        if let Some(control) = control {
            self.emit(Event::ItemCommitted(control));
        }
        self.emit(Event::ItemCommitted(item));
        // What the mentions attached, or why not, under the message.
        for (level, text) in mentioned.notices {
            self.notice(level, text);
        }
        self.emit(Event::TurnStarted { turn });

        let mut recent: VecDeque<String> = VecDeque::new();
        // The turn's tool calls so far, for each result's handle (`#turn.call`).
        let mut calls_made = 0u32;
        // Tool steps in a row with nothing said, and the nudges given this turn.
        let (mut quiet, mut nudged) = (0u32, 0u32);
        // Whether the turn's open todo items were named to the model once already.
        let mut todos_reminded = false;
        let mut overflow_retried = false;
        let reason;
        let mut step = 0;
        // At the step limit one more request asks for the turn's report
        // ([`STEP_LIMIT_NUDGE`]); this says it was asked for.
        let max_steps = self.max_steps();
        let mut closing = false;
        loop {
            if step >= max_steps && !closing {
                // After an answer (a pause, a reminder): the request rides on its own.
                closing = true;
                let item = self.ctx.push_reminder(STEP_LIMIT_NUDGE);
                self.emit(Event::ItemCommitted(item));
            }
            step += 1;
            let stepped = match not_ready.take() {
                Some(end) => Err(end),
                None => self.model_step(&cancel).await,
            };
            if stepped.is_err() {
                self.count_cut(UsageKind::Turn, Some(turn), Some(&mut stats));
            }
            let (streamed, included) = match stepped {
                Ok(s) => s,
                Err(TurnEnd::Interrupted { partial }) => {
                    let text = if partial.trim().is_empty() {
                        "(interrupted)".to_string()
                    } else {
                        format!("{partial}\n(interrupted)")
                    };
                    let item = self.ctx.push_assistant(Message::assistant_text(text));
                    self.emit(Event::ItemCommitted(item));
                    reason = StopReason::Interrupted;
                    break;
                }
                Err(TurnEnd::Overflow(m)) if !overflow_retried => {
                    overflow_retried = true;
                    self.notice(Level::Warn, format!("context full ({m}); compacting"));
                    if let Err(e) = self.compact(&cancel, Some((&mut stats, turn))).await {
                        self.notice(Level::Error, format!("compaction failed: {e}"));
                        reason = StopReason::ContextOverflow;
                        break;
                    }
                    continue;
                }
                Err(TurnEnd::Overflow(m)) => {
                    self.notice(Level::Error, format!("context window exceeded: {m}"));
                    reason = StopReason::ContextOverflow;
                    break;
                }
                Err(TurnEnd::Error(e)) => {
                    if e == crate::local::STOPPED {
                        self.model_stopped();
                    }
                    self.notice(Level::Error, e.clone());
                    // The ChatGPT plan's usage limit: nothing queued is sent by itself.
                    if e.contains(low_types::CHATGPT_USAGE_URL) {
                        self.held = true;
                        if !self.queued_messages().is_empty() {
                            self.notice(
                                Level::Info,
                                "Your queued messages wait; send a message to continue.",
                            );
                        }
                    }
                    reason = StopReason::Other { detail: e };
                    break;
                }
                Err(TurnEnd::Shutdown) => return,
            };

            self.ctx.observe_usage(&streamed.usage, included);
            // Priced by the model that answered; in a sub-agent, a `sub_agent` record its
            // parent's turn counts through the `Event::Usage` this tells.
            let r = self.record_request(UsageKind::Turn, Some(turn), &streamed, false);
            self.count(Some(&mut stats), &r, streamed.timings.as_ref());
            if let Some(t) = &streamed.timings
                && let Some(tps) = t.read_tps().filter(|_| t.prompt_n >= 256)
            {
                self.ctx.set_read_tps(tps);
            }
            stats.timings = streamed.timings.clone();

            let has_tools = streamed.message.has_tool_uses();
            let empty = streamed.message.content.is_empty();
            let calls: Vec<ToolCall> = streamed
                .message
                .tool_uses()
                .map(|(id, name, input)| ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    input: input.clone(),
                })
                .collect();
            let notes = if streamed.notes {
                note_indices(&streamed.message)
            } else {
                Vec::new()
            };
            let said = !notes.is_empty() || !streamed.message.text().trim().is_empty();
            // An answer that ends in a question waits for the user.
            let asks = streamed.message.text().trim_end().ends_with('?');
            let message = if empty {
                Message::assistant_text("(no response)")
            } else {
                streamed.message
            };
            let shown = Shown {
                reasoning_ms: streamed.reasoning_ms,
                notes,
                sources: streamed.sources,
                ..Default::default()
            };
            let item = self.ctx.push_assistant_shown(message, shown);
            // The answer whose calls run next: their summaries are kept with it.
            let answer = item.id;
            self.emit(Event::ItemCommitted(item));
            let meter = self.ctx.meter();
            self.emit(Event::Context(meter));

            if let StopReason::Refusal { .. } = &streamed.stop {
                self.notice(Level::Warn, "the model declined this request");
                reason = streamed.stop;
                break;
            }
            if closing {
                // The report the step limit asked for ends the turn; calls in it do not run,
                // but each gets its result, so the next message's request is whole.
                if has_tools {
                    let results = calls
                        .iter()
                        .map(|c| {
                            calls_made += 1;
                            with_handle(error_result(&c.id, STEP_LIMIT_NOT_RUN), turn, calls_made)
                        })
                        .collect();
                    let item = self.ctx.push_tool_results(results);
                    self.emit(Event::ItemCommitted(item));
                }
                self.notice(Level::Warn, step_limit_notice(max_steps));
                reason = StopReason::Other {
                    detail: "max_steps".into(),
                };
                break;
            }
            if streamed.stop == StopReason::PauseTurn && !has_tools {
                // The provider paused its own tool loop (a long web search): the same
                // conversation goes again, with no message of the user's, and it resumes
                // from the answer's last block.
                continue;
            }
            if !has_tools {
                if streamed.stop == StopReason::MaxTokens {
                    self.notice(
                        Level::Warn,
                        "the reply hit the output limit and was cut off",
                    );
                }
                // Open todo items: the model is reminded of them once, and goes on.
                if streamed.stop == StopReason::EndTurn
                    && !todos_reminded
                    && step < max_steps
                    && !asks
                    && !cancel.is_cancelled()
                    && self.reminds_todos()
                    && let Some(text) = open_todos_reminder(&self.todos)
                {
                    todos_reminded = true;
                    let item = self.ctx.push_reminder(text);
                    self.emit(Event::ItemCommitted(item));
                    continue;
                }
                reason = streamed.stop;
                break;
            }

            let mut results = Vec::with_capacity(calls.len());
            let mut interrupted = false;
            // Adjacent `task` calls run together as a batch; any other call runs alone, in
            // its place.
            let batches = self.tools.iter().any(|t| t.name() == "task");
            let mut calls = calls.into_iter().peekable();
            while let Some(call) = calls.next() {
                if batches && call.name == "task" {
                    let mut batch = vec![call];
                    while let Some(next) = calls.next_if(|c| c.name == "task") {
                        batch.push(next);
                    }
                    let numbers: Vec<u32> = batch
                        .iter()
                        .map(|_| {
                            calls_made += 1;
                            calls_made
                        })
                        .collect();
                    if interrupted || cancel.is_cancelled() {
                        interrupted = true;
                        for (call, n) in batch.iter().zip(numbers) {
                            results.push(with_handle(
                                error_result(&call.id, "Interrupted by the user before this ran."),
                                turn,
                                n,
                            ));
                        }
                        continue;
                    }
                    let sigs: Vec<String> = batch
                        .iter()
                        .map(|c| format!("{}:{}", c.name, c.input))
                        .collect();
                    let blocks = self.run_tasks(batch, answer, &cancel, &mut stats).await;
                    for (block, n) in blocks.into_iter().zip(numbers) {
                        results.push(with_handle(block, turn, n));
                    }
                    self.log_changes();
                    if cancel.is_cancelled() {
                        interrupted = true;
                    }
                    for sig in sigs {
                        recent.push_back(sig);
                        if recent.len() > 3 {
                            recent.pop_front();
                        }
                    }
                    continue;
                }
                calls_made += 1;
                if interrupted || cancel.is_cancelled() {
                    interrupted = true;
                    results.push(with_handle(
                        error_result(&call.id, "Interrupted by the user before this ran."),
                        turn,
                        calls_made,
                    ));
                    continue;
                }
                let sig = format!("{}:{}", call.name, call.input);
                let block = self.run_tool_call(call, answer, &cancel, &mut stats).await;
                let block = with_handle(block, turn, calls_made);
                self.log_changes();
                if cancel.is_cancelled() {
                    interrupted = true;
                }
                recent.push_back(sig);
                if recent.len() > 3 {
                    recent.pop_front();
                }
                results.push(block);
            }
            let looping = recent.len() == 3 && recent.iter().all(|s| s == &recent[0]);
            if looping {
                self.ctx.queue_reminder(
                    "You have made the same tool call three times in a row. Stop repeating it: change approach or answer with what you know.",
                );
            }
            quiet = if said { 0 } else { quiet + 1 };
            if quiet >= NARRATE_AFTER && nudged < NARRATE_MAX && self.nudges() {
                self.ctx.queue_reminder(NARRATE_NUDGE);
                quiet = 0;
                nudged += 1;
            }
            // The step's boundary: the user's edit of the plan rides with its results, and
            // so does what the user steered with meanwhile (unless the turn stops here: it
            // is then the next message).
            if let Some(todos) = self.edited_todos.take() {
                self.edit_todos(todos);
            }
            // The last step the limit allows: its results ask for the turn's report.
            if step >= max_steps && !interrupted {
                closing = true;
                self.ctx.queue_reminder(STEP_LIMIT_NUDGE);
            }
            let mut shown = Shown::default();
            if !interrupted && !self.steer.is_empty() {
                let text = std::mem::take(&mut self.steer).join("\n\n");
                results.push(ContentBlock::Text { text: text.clone() });
                shown.steer = Some(text);
            }
            let item = self.ctx.push_tool_results_shown(results, shown);
            self.emit(Event::ItemCommitted(item));
            if interrupted {
                reason = StopReason::Interrupted;
                break;
            }
            if self.shutdown {
                return;
            }
        }

        // A sub-agent's turn is a step of its parent's, whose stop hooks run once it ends.
        if let Some(hooks) = self
            .extras
            .hooks
            .clone()
            .filter(|_| self.extras.child.is_none())
        {
            let last = self.last_answer_text();
            let session = self.info.id.clone();
            let stop = CancellationToken::new();
            let warnings = self
                .pump(hooks.on_stop(&session, &reason, turn, &last, &stop), &stop)
                .await;
            for w in warnings {
                self.notice(Level::Warn, w);
            }
            if self.shutdown {
                return;
            }
        }

        // One notice for what Allow everything let through without asking.
        let by_mode = std::mem::take(&mut self.by_mode);
        if let Some(text) = by_mode.notice().filter(|_| self.extras.child.is_none()) {
            self.notice(Level::Info, text);
        }
        stats.wall_ms = started.elapsed().as_millis() as u64;
        stats.cached_pct = stats.usage.cached_pct();
        self.stats.absorb(&stats);
        self.busy = false;
        // Their final nodes are kept with the answers now.
        self.turn_agents.clear();
        let meter = self.ctx.meter();
        self.emit(Event::Context(meter));
        self.emit(Event::TurnFinished { reason, stats });
    }

    /// Whether a long run of silent tool steps gets [`NARRATE_NUDGE`]: `[agent] narrate`,
    /// someone watching (not headless), and not a sub-agent (it reports at the end).
    fn nudges(&self) -> bool {
        self.cfg.config.agent.narrate == crate::config::Narrate::On
            && !self.cfg.headless
            && self.extras.child.is_none()
    }

    /// The most model requests one message makes before the closing one: `--max-steps`,
    /// else `[agent] max_steps` as it is now (a sub-agent's is `[agents] max_steps`).
    fn max_steps(&self) -> u32 {
        match self.cfg.max_steps {
            0 => self.cfg.config.agent.max_steps.max(1),
            n => n,
        }
    }

    /// Whether an answer that leaves todo items open gets [`open_todos_reminder`]: not in
    /// plan mode (the plan is the answer), and not in a sub-agent (it has no list).
    fn reminds_todos(&self) -> bool {
        self.perms.mode != PermissionMode::Plan && self.extras.child.is_none()
    }

    fn request_id(&mut self) -> RequestId {
        let id = RequestId(self.next_request);
        self.next_request += 1;
        id
    }

    async fn wait_decision(
        &mut self,
        id: RequestId,
        cancel: &CancellationToken,
    ) -> Option<Decision> {
        loop {
            tokio::select! {
                op = self.ops.recv() => match op {
                    Some(Op::Approval { request, decision }) if request == id => return Some(decision),
                    Some(Op::Interrupt) => { cancel.cancel(); return None; }
                    Some(Op::Shutdown) | None => { cancel.cancel(); self.shutdown = true; return None; }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
            }
        }
    }

    /// Tell frontends an approval was answered (not when the turn was stopped instead).
    fn decided(&mut self, request: RequestId, call: &str, decision: Option<&Decision>) {
        if let Some(d) = decision {
            self.emit(Event::ApprovalDecided {
                request,
                call: call.to_string(),
                allowed: !matches!(d, Decision::Deny { .. }),
            });
        }
    }

    async fn wait_answer(&mut self, id: RequestId, cancel: &CancellationToken) -> Option<String> {
        loop {
            tokio::select! {
                op = self.ops.recv() => match op {
                    Some(Op::AskAnswer { request, answer }) if request == id => return Some(answer),
                    Some(Op::Interrupt) => { cancel.cancel(); return None; }
                    Some(Op::Shutdown) | None => { cancel.cancel(); self.shutdown = true; return None; }
                    Some(other) => self.defer(other),
                },
                Some(tx) = self.attach_rx.recv() => self.handle_attach(tx),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
            }
        }
    }

    /// Run one call of the answer `answer`, from its permission check to its result.
    async fn run_tool_call(
        &mut self,
        mut call: ToolCall,
        answer: low_types::ItemId,
        cancel: &CancellationToken,
        stats: &mut TurnStats,
    ) -> ContentBlock {
        if let Value::String(raw) = &call.input
            && let Some(fixed) = tools::repair_json(raw)
        {
            call.input = fixed;
        }
        let Some(tool) = self.tools.iter().find(|t| t.name() == call.name).cloned() else {
            let names: Vec<&str> = self.tools.iter().map(|t| t.name()).collect();
            return error_result(
                &call.id,
                &format!(
                    "Unknown tool `{}`. Available tools: {}.",
                    call.name,
                    names.join(", ")
                ),
            );
        };
        if !call.input.is_object() {
            return error_result(&call.id, "Tool arguments must be a JSON object.");
        }
        let title = tool.title(&call.input);
        let label = tool.label(&call.input);
        self.emit(Event::ToolStarted {
            call: call.id.clone(),
            name: call.name.clone(),
            title: title.clone(),
            label: label.clone(),
        });
        // A frontend attaching now sees which call runs (those after it have not started).
        self.live = Some(LiveTurn {
            turn: self.ctx.turn,
            tool: Some(call.id.clone()),
            ..Default::default()
        });
        let started = Instant::now();
        // Set once the call ran where the default mode would have asked (its summary's
        // `allowed_by_mode`).
        let allowed_by_mode = std::sync::atomic::AtomicBool::new(false);

        let finish = |this: &mut Self,
                      ok: bool,
                      text: String,
                      detail: Option<String>,
                      tokens: u32,
                      spilled: Option<String>| {
            let summary = ToolSummary {
                ok,
                title: title.clone(),
                detail,
                tokens,
                elapsed_ms: started.elapsed().as_millis() as u64,
                spilled,
                allowed_by_mode: allowed_by_mode.load(std::sync::atomic::Ordering::Relaxed),
                by_user: false,
            };
            this.live = None;
            this.emit(Event::ToolFinished {
                call: call.id.clone(),
                summary: summary.clone(),
            });
            // Kept with the answer, so a transcript rebuilt later shows it as it was shown.
            this.log(crate::session::Record::Tool {
                agent: None,
                item: answer,
                call: call.id.clone(),
                summary: summary.clone(),
                label: label.clone(),
            });
            this.ctx.note_tool(
                answer,
                low_types::CallSummary {
                    agent: None,
                    call: call.id.clone(),
                    summary,
                    label: label.clone(),
                },
            );
            text
        };

        // Tools that need the user.
        match call.name.as_str() {
            "ask" => {
                let question = call
                    .input
                    .get("question")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let options: Vec<String> = call
                    .input
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                if self.cfg.headless {
                    finish(self, false, String::new(), Some("no user".into()), 0, None);
                    return error_result(
                        &call.id,
                        "No user is available in this session; decide yourself and continue.",
                    );
                }
                let id = self.request_id();
                let req = AskRequest {
                    id,
                    question,
                    options,
                };
                self.pending.push(Pending::Ask(req.clone()));
                self.emit(Event::AskRequested(req));
                let answer = self.wait_answer(id, cancel).await;
                self.pending
                    .retain(|p| !matches!(p, Pending::Ask(a) if a.id == id));
                return match answer {
                    Some(a) => {
                        finish(self, true, String::new(), Some("answered".into()), 0, None);
                        ok_result(&call.id, &format!("The user answered: {a}"))
                    }
                    None => {
                        finish(
                            self,
                            false,
                            String::new(),
                            Some("interrupted".into()),
                            0,
                            None,
                        );
                        error_result(&call.id, "The user interrupted instead of answering.")
                    }
                };
            }
            "exit_plan" => {
                if self.perms.mode != PermissionMode::Plan {
                    finish(self, false, String::new(), None, 0, None);
                    return error_result(
                        &call.id,
                        "Not in plan mode; just continue with the task.",
                    );
                }
                let plan = call
                    .input
                    .get("plan")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if self.cfg.headless {
                    finish(self, false, String::new(), None, 0, None);
                    return error_result(&call.id, "No user is available to approve the plan.");
                }
                let id = self.request_id();
                let req = ApprovalRequest {
                    id,
                    call: call.clone(),
                    kind: low_types::ToolKind::Meta,
                    title: "Plan ready: approve it?".into(),
                    label: None,
                    preview: Some(plan),
                    preview_kind: PreviewKind::Text,
                    risk: Vec::new(),
                    suggested_rule: None,
                    scopes: Vec::new(),
                    rules: Vec::new(),
                    why: None,
                    agent: None,
                };
                self.pending.push(Pending::Approval(req.clone()));
                self.emit(Event::ApprovalRequested(req));
                let d = self.wait_decision(id, cancel).await;
                self.pending
                    .retain(|p| !matches!(p, Pending::Approval(a) if a.id == id));
                self.decided(id, &call.id, d.as_ref());
                return match d {
                    Some(Decision::AllowSession)
                    | Some(Decision::AllowProject)
                    | Some(Decision::AllowTool) => {
                        self.apply_mode(PermissionMode::AcceptEdits);
                        finish(self, true, String::new(), Some("approved".into()), 0, None);
                        ok_result(
                            &call.id,
                            "The user approved the plan. Edits are now allowed; carry it out.",
                        )
                    }
                    Some(Decision::AllowOnce) => {
                        self.apply_mode(PermissionMode::Ask);
                        finish(self, true, String::new(), Some("approved".into()), 0, None);
                        ok_result(
                            &call.id,
                            "The user approved the plan. Carry it out; edits will be confirmed one by one.",
                        )
                    }
                    Some(Decision::Deny { feedback }) => {
                        finish(
                            self,
                            false,
                            String::new(),
                            Some("keep planning".into()),
                            0,
                            None,
                        );
                        error_result(
                            &call.id,
                            &format!(
                                "The user wants you to keep planning.{}",
                                feedback
                                    .map(|f| format!(" Feedback: {f}"))
                                    .unwrap_or_default()
                            ),
                        )
                    }
                    None => {
                        finish(
                            self,
                            false,
                            String::new(),
                            Some("interrupted".into()),
                            0,
                            None,
                        );
                        error_result(&call.id, "Interrupted.")
                    }
                };
            }
            "recall" => {
                let handle = tools::recall_handle(&call.input);
                if let Ok(h) = &handle
                    && h.file.is_some()
                {
                    let (out, image) = self.recall_file(h).await;
                    if let Some(image) = image {
                        // An image on a vision route comes back as the image itself.
                        let tokens = self.ctx.tokens_of(&out.text) + IMAGE_TOKENS;
                        finish(self, true, String::new(), out.detail.clone(), tokens, None);
                        return ContentBlock::ToolResult {
                            tool_use_id: call.id.clone(),
                            content: vec![ResultPart::Text { text: out.text }, image],
                            is_error: false,
                        };
                    }
                    let admitted = self.ctx.admit(&call.name, &call.id, &out);
                    let spilled = admitted.spilled.as_ref().map(|p| p.display().to_string());
                    finish(
                        self,
                        !out.is_error,
                        String::new(),
                        out.detail.clone(),
                        admitted.tokens,
                        spilled,
                    );
                    return admitted.block;
                }
                let out = match handle {
                    Ok(handle) => match crate::refs::recall(self.ctx.items(), &handle) {
                        Some(text) => {
                            let lines = text.lines().count();
                            tools::ToolOutput::ok(text).with_detail(format!("{lines} lines"))
                        }
                        None => tools::ToolOutput {
                            text: format!(
                                "Nothing in this conversation has the handle {handle}. Handles \
                                 are written on each tool result's first line, like [#6.3]."
                            ),
                            is_error: true,
                            ..Default::default()
                        },
                    },
                    Err(e) => tools::ToolOutput {
                        text: e.to_string(),
                        is_error: true,
                        ..Default::default()
                    },
                };
                let admitted = self.ctx.admit(&call.name, &call.id, &out);
                let spilled = admitted.spilled.as_ref().map(|p| p.display().to_string());
                finish(
                    self,
                    !out.is_error,
                    String::new(),
                    out.detail.clone(),
                    admitted.tokens,
                    spilled,
                );
                return admitted.block;
            }
            _ => {}
        }

        // Hooks run before the permission check, so nobody is asked about a call one blocks.
        let hooks = self.extras.hooks.clone();
        let agent = self.extras.child.as_ref().map(|c| c.label.clone());
        let session = self.info.id.clone();
        if let Some(hooks) = &hooks {
            let hc = HookCall {
                session: &session,
                tool: &call.name,
                call: &call.id,
                title: &title,
                input: &call.input,
                subject: tool.as_ref(),
                agent: agent.as_deref(),
                mode: self.perms.mode,
            };
            match self.pump(hooks.pre_tool(&hc, cancel), cancel).await {
                Pre::Continue { warnings } => {
                    for w in warnings {
                        self.notice(Level::Warn, w);
                    }
                }
                Pre::Block { reason } => {
                    finish(self, false, String::new(), Some("blocked".into()), 0, None);
                    return error_result(&call.id, &reason);
                }
            }
            if cancel.is_cancelled() {
                finish(
                    self,
                    false,
                    String::new(),
                    Some("interrupted".into()),
                    0,
                    None,
                );
                return error_result(&call.id, "Interrupted by the user.");
            }
        }

        let cx = self.tool_cx(&call.id, cancel.child_token());
        let by_mode = match self.permit(tool.as_ref(), &call, &title, &cx, cancel).await {
            Permit::Allow { by_mode } => by_mode,
            Permit::Refused(reason) => {
                finish(self, false, String::new(), Some("denied".into()), 0, None);
                return error_result(&call.id, &format!("Permission denied: {reason}"));
            }
            Permit::NoUser { rules, why } => {
                self.denials += 1;
                finish(
                    self,
                    false,
                    String::new(),
                    Some("needs permission".into()),
                    0,
                    None,
                );
                let text = match why {
                    Some(why) => format!(
                        "Permission needed for `{title}`; this headless run can't ask. {why}."
                    ),
                    None => {
                        let hint: String =
                            rules.iter().map(|r| format!(" --allow '{r}'")).collect();
                        let hint = if hint.is_empty() {
                            String::new()
                        } else {
                            format!(" or{hint}")
                        };
                        format!(
                            "Permission needed for `{title}`; this headless run can't ask (rerun with --mode accept-edits{hint})."
                        )
                    }
                };
                return error_result(&call.id, &text);
            }
            Permit::Denied(feedback) => {
                finish(self, false, String::new(), Some("denied".into()), 0, None);
                let fb = feedback
                    .map(|f| format!(" The user said: {f}"))
                    .unwrap_or_default();
                return error_result(&call.id, &format!("The user denied `{title}`.{fb}"));
            }
            Permit::Interrupted => {
                finish(
                    self,
                    false,
                    String::new(),
                    Some("interrupted".into()),
                    0,
                    None,
                );
                return error_result(&call.id, "Interrupted by the user.");
            }
        };

        if let Some(flagged) = &by_mode {
            self.by_mode.note(flagged);
        }
        let mut result = match self.refused_command(tool.as_ref()) {
            Some(reason) => Err(ToolError::Failed(reason)),
            None => self.execute(&tool, &call, cx, cancel).await,
        };
        stats.tool_ms += started.elapsed().as_millis() as u64;
        if let Some(hooks) = &hooks
            && !matches!(result, Err(ToolError::Cancelled))
        {
            let hc = HookCall {
                session: &session,
                tool: &call.name,
                call: &call.id,
                title: &title,
                input: &call.input,
                subject: tool.as_ref(),
                agent: agent.as_deref(),
                mode: self.perms.mode,
            };
            let (ok, output) = match &result {
                Ok(out) => (!out.is_error, out.text.clone()),
                Err(e) => (false, e.to_string()),
            };
            let elapsed = started.elapsed().as_millis() as u64;
            let post = self
                .pump(hooks.post_tool(&hc, ok, &output, elapsed, cancel), cancel)
                .await;
            for w in post.warnings {
                self.notice(Level::Warn, w);
            }
            if let Some(feedback) = post.feedback {
                let more = format!("\n[hook] {feedback}");
                result = match result {
                    Ok(mut out) => {
                        out.text.push_str(&more);
                        Ok(out)
                    }
                    Err(e) => Err(ToolError::Failed(format!("{e}{more}"))),
                };
            }
        }
        match result {
            Ok(mut out) => {
                if let Some(t) = &out.todos {
                    self.todos = t.clone();
                    self.emit(Event::Todos { todos: t.clone() });
                }
                // `read` of an image file: the image itself where the model reads images.
                if let Some(path) = out.image.take() {
                    let image;
                    (out, image) = self.read_image(&path).await;
                    if let Some(image) = image {
                        allowed_by_mode
                            .store(by_mode.is_some(), std::sync::atomic::Ordering::Relaxed);
                        let tokens = self.ctx.tokens_of(&out.text) + IMAGE_TOKENS;
                        finish(self, true, String::new(), out.detail.clone(), tokens, None);
                        return ContentBlock::ToolResult {
                            tool_use_id: call.id.clone(),
                            content: vec![ResultPart::Text { text: out.text }, image],
                            is_error: false,
                        };
                    }
                }
                let admitted = self.ctx.admit(&call.name, &call.id, &out);
                let spilled = admitted.spilled.as_ref().map(|p| p.display().to_string());
                // A call a lower mode would have asked about says so on its row.
                allowed_by_mode.store(by_mode.is_some(), std::sync::atomic::Ordering::Relaxed);
                finish(
                    self,
                    !out.is_error,
                    String::new(),
                    out.detail.clone(),
                    admitted.tokens,
                    spilled,
                );
                admitted.block
            }
            Err(ToolError::Cancelled) => {
                finish(
                    self,
                    false,
                    String::new(),
                    Some("interrupted".into()),
                    0,
                    None,
                );
                error_result(&call.id, "Interrupted by the user.")
            }
            Err(e) => {
                finish(self, false, String::new(), Some("error".into()), 0, None);
                error_result(&call.id, &e.to_string())
            }
        }
    }

    /// The context a tool call runs in.
    fn tool_cx(&self, call_id: &str, cancel: CancellationToken) -> ToolCx {
        ToolCx {
            cwd: self.cfg.cwd.clone(),
            roots: self.perms.roots().to_vec(),
            spill_dir: self.session_dir.join("spill"),
            snapshot_dir: self.session_dir.join("snapshots"),
            state: self.tool_state.clone(),
            cancel,
            read_lines: self.ctx.policy.read_lines(),
            list_limit: self.ctx.policy.list_limit(),
            call_id: call_id.to_string(),
            live: None,
            sandbox: match &self.sandbox {
                crate::sandbox::Session::Wrapped(s) => Some(s.clone()),
                _ => None,
            },
            shell: self.shell.clone(),
            // A sub-agent ends in minutes: it would leave a process with no owner.
            procs: self.extras.child.is_none().then(|| self.procs.clone()),
            checkpoint: Some(self.checkpoint.clone()),
        }
    }

    /// Why a shell command may not run now: the sandbox check failed or has not ended.
    fn refused_command(&self, tool: &dyn Tool) -> Option<String> {
        match &self.sandbox {
            crate::sandbox::Session::Refuse(reason)
                if tool.kind() == low_types::ToolKind::Execute =>
            {
                Some(reason.clone())
            }
            _ => None,
        }
    }

    /// The config of a sub-agent of this session: the model as it is now, the mode in
    /// force, `[agents] max_steps`, and a session of its own.
    fn child_config(&self) -> EngineConfig {
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider: self.cfg.provider.clone(),
            model: self.cfg.model.clone(),
            model_ref: self.cfg.model_ref.clone(),
            kind: self.cfg.kind,
            window: self.cfg.window,
            max_output: self.cfg.max_output,
            thinking: self.cfg.thinking.clone(),
            sampling: self.cfg.sampling.clone(),
            reasoning: self.reasoning,
            mode: self.perms.mode,
            auto_allowed: self.cfg.auto_allowed,
            auto_basis: self.cfg.auto_basis,
            allow_all_acked: self.cfg.allow_all_acked.clone(),
            trusted: self.cfg.trusted,
            cwd: self.cfg.cwd.clone(),
            config: self.cfg.config.clone(),
            paths: self.cfg.paths.clone(),
            headless: self.cfg.headless,
            max_steps: self.cfg.config.agents.max_steps.max(1),
            read_tps: self.cfg.read_tps,
            strict_history: self.cfg.strict_history,
            system_extra: None,
            server: self.cfg.server.clone(),
            resume: None,
            pricing: self.cfg.pricing.clone(),
            sandbox_roots: self.cfg.sandbox_roots.clone(),
        }
    }

    /// A run of adjacent `task` calls (plan-parallel-agents 2.3): each runs a sub-agent on
    /// its prompt, up to [`crate::subagent::parallel_for`] at once, the rest queued in call
    /// order. Each child is an engine of its own; its events come here tagged with its place
    /// in the batch, and every decision (approvals, limits, results) is taken here, in
    /// order. Returns one result per call, in call order, whatever finished first.
    async fn run_tasks(
        &mut self,
        batch: Vec<ToolCall>,
        answer: low_types::ItemId,
        cancel: &CancellationToken,
        stats: &mut TurnStats,
    ) -> Vec<ContentBlock> {
        use crate::subagent::{BATCH_MAX, Limit, Scheduler, Throttle};
        let started = Instant::now();
        let turn = self.ctx.turn;
        let agents = self.cfg.config.agents.clone();
        let offered = self.extras.child.is_none()
            && crate::subagent::offered(&self.cfg.config, self.cfg.kind, false);
        let task = self.tools.iter().find(|t| t.name() == "task").cloned();
        let first_spill = self.ctx.reserve_spills(batch.len());
        // Never more slots than calls: a batch of one never halves.
        let limit =
            crate::subagent::parallel_for(&self.cfg.config, &self.cfg.model_ref, self.cfg.kind)
                .min(batch.len().clamp(1, BATCH_MAX) as u32);
        let mut b = Batch {
            sched: Scheduler::new(batch.len()),
            throttle: Arc::new(Throttle::new(limit)),
            allowed: limit,
            told_throttle: false,
            usage_limited: false,
            subs: Vec::with_capacity(batch.len()),
            closing: Vec::new(),
        };

        // Announce every call, then queue each that may run.
        let mut too_many = 0usize;
        for (i, mut call) in batch.into_iter().enumerate() {
            if let Value::String(raw) = &call.input
                && let Some(fixed) = tools::repair_json(raw)
            {
                call.input = fixed;
            }
            let field = |k: &str| {
                call.input
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string()
            };
            let label = match field("description") {
                d if d.is_empty() => "sub-agent".to_string(),
                d => d.chars().take(60).collect(),
            };
            let prompt = field("prompt");
            let mut sub = Sub::new(call, label, prompt, first_spill + i as u32);
            if !sub.call.input.is_object() {
                sub.block = Some(error_result(
                    &sub.call.id,
                    "Tool arguments must be a JSON object.",
                ));
                b.sched.ended(i);
                b.subs.push(sub);
                continue;
            }
            if let Some(task) = &task {
                self.emit(Event::ToolStarted {
                    call: sub.call.id.clone(),
                    name: sub.call.name.clone(),
                    title: task.title(&sub.call.input),
                    label: task.label(&sub.call.input),
                });
            }
            let failed = |text: &str, detail: &str| tools::ToolOutput {
                text: text.into(),
                is_error: true,
                detail: Some(detail.into()),
                ..Default::default()
            };
            if !offered {
                sub.out = Some(failed(
                    "Sub-agents are not available in this session.",
                    "not available",
                ));
            } else if sub.prompt.is_empty() {
                sub.out = Some(failed(
                    "`prompt` is empty: put everything the sub-agent needs to know in it.",
                    "error",
                ));
            } else {
                let mut node = low_types::AgentNode::queued(sub.call.id.clone(), turn, &sub.label);
                node.max_steps = Some(agents.max_steps.max(1));
                node.max_tokens = Some(agents.max_tokens);
                let not_now = if i >= BATCH_MAX {
                    too_many += 1;
                    Some(Limit::TooMany(BATCH_MAX))
                } else {
                    self.turn_limit
                };
                if let Some(limit) = not_now {
                    sub.stopped = Some(limit);
                    sub.out = Some(failed(&limit.not_started(), "not started"));
                } else {
                    sub.queued = true;
                }
                sub.slot = Some(self.turn_agents.len());
                self.turn_agents.push(low_types::AgentSnapshot {
                    node,
                    steps: Vec::new(),
                });
            }
            b.subs.push(sub);
        }
        let slots: Vec<usize> = b.subs.iter().filter_map(|s| s.slot).collect();
        for slot in slots {
            self.agent_changed(slot);
        }
        if too_many > 0 {
            self.notice(Level::Warn, crate::subagent::too_many_notice(too_many));
        }
        self.batch_live(&b);
        for i in 0..b.subs.len() {
            if b.subs[i].out.is_some() {
                self.finish_sub(&mut b, i, answer);
            }
        }

        let (tx, mut rx) = mpsc::unbounded_channel::<(usize, Option<Event>)>();
        let now = tokio::time::Instant::now;
        // Since when at least one sub-agent runs and waits for nobody: the turn's time.
        let mut active_since: Option<tokio::time::Instant> = None;
        loop {
            if !cancel.is_cancelled() && !self.shutdown && self.turn_limit.is_none() {
                let allowed = b.throttle.allowed(now());
                for i in b.sched.startable(allowed) {
                    self.start_sub(&mut b, i, &tx, answer).await;
                }
            }
            if b.sched.finished() || self.shutdown {
                break;
            }
            let t = now();
            if let Some(since) = active_since.take() {
                self.turn_budget.ran(t - since);
            }
            let active = b.subs.iter().any(|s| s.running() && s.relayed.is_empty());
            if active {
                active_since = Some(t);
            }
            if self.turn_limit.is_none()
                && let Some(limit) = self.turn_budget.spent()
            {
                self.turn_spent(&mut b, limit, answer);
                continue;
            }
            let mut timer: Option<tokio::time::Instant> = None;
            let mut at = |when: tokio::time::Instant| {
                timer = Some(timer.map_or(when, |x| x.min(when)));
            };
            for s in b.subs.iter().filter(|s| s.running()) {
                match (s.grace, s.deadline) {
                    (Some(g), _) => at(g),
                    (None, Some(d)) if s.relayed.is_empty() => at(d),
                    _ => {}
                }
            }
            if active && let Some(left) = self.turn_budget.left() {
                at(t + left);
            }
            if b.subs.iter().any(|s| s.queued)
                && let Some(r) = b.throttle.recovers_at(t)
            {
                at(r);
            }
            tokio::select! {
                Some((i, ev)) = rx.recv() => {
                    self.sub_event(&mut b, i, ev, stats, answer);
                }
                op = self.ops.recv(), if !self.shutdown => match op {
                    Some(Op::Approval { request, decision }) => {
                        self.sub_answered(&mut b, request, decision);
                    }
                    Some(Op::StopAgent { call }) => {
                        if let Some(i) = b.subs.iter().position(|s| s.call.id == call) {
                            self.stop_sub(&mut b, i, Limit::ByUser, answer);
                        }
                    }
                    Some(Op::Interrupt) => {
                        cancel.cancel();
                        for i in 0..b.subs.len() {
                            self.stop_sub(&mut b, i, Limit::Interrupted, answer);
                        }
                    }
                    Some(Op::Shutdown) | None => {
                        cancel.cancel();
                        self.shutdown = true;
                        for s in &mut b.subs {
                            s.stopped.get_or_insert(Limit::Interrupted);
                            s.stop.cancel();
                            if let Some(child) = &s.child {
                                child.send(Op::Shutdown);
                            }
                        }
                    }
                    Some(op @ (Op::SetMode { .. } | Op::Reconfigure)) => {
                        // What the mode or the rules allow now is no longer asked.
                        self.defer(op);
                        self.settle_relayed(&mut b);
                    }
                    Some(other) => self.defer(other),
                },
                Some(reply) = self.attach_rx.recv() => self.handle_attach(reply),
                ev = next_local(&mut self.extras.local_events) => self.local_event(ev),
                _ = sleep_until(timer), if timer.is_some() => self.sub_timers(&mut b, answer),
            }
        }
        // A shutdown ends whatever still runs, as it is.
        for i in 0..b.subs.len() {
            if b.subs[i].block.is_none() {
                self.finish_sub(&mut b, i, answer);
            }
        }
        if let Some(since) = active_since {
            self.turn_budget.ran(now() - since);
        }
        let closing = std::mem::take(&mut b.closing);
        let _ = tokio::time::timeout(
            CHILD_GRACE,
            futures_util::future::join_all(closing.iter().map(|c| c.closed())),
        )
        .await;
        // Its children are no longer watched live: their logs tell the rest.
        if let Some(children) = &self.extras.children {
            children.remove(b.subs.iter().map(|s| s.call.id.as_str()));
        }
        self.live = None;
        stats.tool_ms += started.elapsed().as_millis() as u64;
        let ran = b.subs.iter().any(|s| s.log.is_some());
        if ran
            && crate::subagent::shares_cache(&self.cfg.model_ref, self.cfg.kind)
            && !self.shutdown
        {
            let secs = self.ctx.meter().full_reread_secs;
            let cost = if secs.is_finite() && secs > 0.0 {
                format!(" (about {})", duration_words(secs))
            } else {
                String::new()
            };
            let who = if b.subs.iter().filter(|s| s.log.is_some()).count() == 1 {
                "The sub-agent"
            } else {
                "The sub-agents"
            };
            self.notice(
                Level::Info,
                format!(
                    "{who} used the local model's cache: this conversation is read again on the next step{cost}."
                ),
            );
        }
        b.subs
            .into_iter()
            .map(|s| s.block.expect("every call of the batch ended"))
            .collect()
    }

    /// Start the queued sub-agent `i` of the batch: its engine, its events' forwarding into
    /// `tx`, its prompt, its node.
    async fn start_sub(
        &mut self,
        b: &mut Batch,
        i: usize,
        tx: &mpsc::UnboundedSender<(usize, Option<Event>)>,
        answer: low_types::ItemId,
    ) {
        let agents = self.cfg.config.agents.clone();
        let root = self.session_dir.join("agents");
        b.sched.started(i);
        let s = &mut b.subs[i];
        s.queued = false;
        s.started = Instant::now();
        let extras = Extras {
            // The session's store: an image a sub-agent reads is made smaller there once.
            files: Some(self.files.clone()),
            models: self.extras.models.clone(),
            local_events: None,
            resume_kind: ResumeKind::Restart,
            opening_note: None,
            tools: None,
            hooks: self.extras.hooks.clone(),
            child: Some(ChildOf {
                root: root.clone(),
                tools: agents.tools.clone(),
                granted: self.perms.session_rules().to_vec(),
                label: s.label.clone(),
                parent: self.info.id.clone(),
                call: s.call.id.clone(),
                stop: s.stop.clone(),
                throttle: b.throttle.clone(),
                bash_turn: self.bash_turn.clone(),
                shell: Some(self.shell.clone()),
                checkpoint: Some(self.checkpoint.clone()),
            }),
            // Its records go where this session's go.
            usage: Some(self.usage.clone()),
            // A sub-agent starts none of its own (one level deep).
            children: None,
        };
        let child = spawn_with(self.child_config(), extras);
        let Some((snap, mut events)) = child.attach().await else {
            let s = &mut b.subs[i];
            s.error = Some("it did not start".into());
            s.out = Some(tools::ToolOutput {
                text: "The sub-agent did not start.".into(),
                is_error: true,
                detail: Some("error".into()),
                ..Default::default()
            });
            self.finish_sub(b, i, answer);
            return;
        };
        let tx = tx.clone();
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                if tx.send((i, Some(e))).is_err() {
                    return;
                }
            }
            let _ = tx.send((i, None));
        });
        let log = root.join(format!("{}.jsonl", snap.session.id.0));
        let s = &mut b.subs[i];
        child.send(Op::user(s.prompt.clone()));
        // Watched from now on (`EngineHandle::attach_agent`), until the batch ends.
        if let Some(children) = &self.extras.children {
            children.insert(&s.call.id, &child);
        }
        s.child = Some(child);
        s.log = Some(log.clone());
        s.deadline = (agents.timeout_secs > 0)
            .then(|| tokio::time::Instant::now() + Duration::from_secs(agents.timeout_secs));
        if let Some(slot) = s.slot {
            let n = &mut self.turn_agents[slot].node;
            n.status = low_types::AgentStatus::Running;
            n.phase = Some(low_types::AgentPhase::Model);
            n.started_ms = Some(crate::usage::now_ms().max(0) as u64);
            n.session = Some(snap.session.id.clone());
            n.log = Some(log.display().to_string());
            self.agent_changed(slot);
        }
        self.batch_live(b);
    }

    /// What the sub-agent `i` of the batch said (`None`: its engine is gone).
    fn sub_event(
        &mut self,
        b: &mut Batch,
        i: usize,
        ev: Option<Event>,
        stats: &mut TurnStats,
        answer: low_types::ItemId,
    ) {
        use crate::subagent::Limit;
        use low_types::{AgentPhase, AgentStep, AgentStepState};
        if b.subs[i].block.is_some() {
            return;
        }
        let Some(ev) = ev else {
            b.subs[i].gone = true;
            self.finish_sub(b, i, answer);
            return;
        };
        let agents = &self.cfg.config.agents;
        let (max_tokens, max_steps) = (agents.max_tokens, agents.max_steps);
        let task_call = b.subs[i].call.id.clone();
        let slot = b.subs[i].slot;
        let at_ms = || crate::usage::now_ms().max(0) as u64;
        match ev {
            Event::ApprovalRequested(r) => self.relay(b, i, r),
            Event::ToolStarted {
                call, title, label, ..
            } => {
                self.emit(Event::ToolOutput {
                    call: task_call,
                    chunk: format!("{title}\n"),
                });
                if let Some(slot) = slot {
                    let n = &mut self.turn_agents[slot].node;
                    n.phase = Some(AgentPhase::Tool);
                    n.step = Some(title.clone());
                    n.actions += 1;
                    self.agent_changed(slot);
                    self.agent_step(
                        slot,
                        AgentStep {
                            id: call,
                            title,
                            label,
                            state: AgentStepState::Running,
                            detail: None,
                            at_ms: at_ms(),
                            elapsed_ms: None,
                        },
                    );
                }
            }
            Event::ToolOutput { call, .. } => {
                // A command that waited for the command turn runs now.
                if let Some(slot) = slot
                    && self.turn_agents[slot].node.phase == Some(AgentPhase::Turn)
                    && self.step_of(slot, &call).is_some()
                {
                    self.set_agent_phase(slot, Some(AgentPhase::Tool));
                }
            }
            Event::ToolFinished { call, summary } => {
                if !summary.ok {
                    let detail = summary.detail.as_deref().unwrap_or("error");
                    self.emit(Event::ToolOutput {
                        call: task_call,
                        chunk: format!("  failed: {detail}\n"),
                    });
                }
                if let Some(slot) = slot {
                    if let Some(mut step) = self.step_of(slot, &call) {
                        step.state =
                            crate::subagent::step_state(summary.ok, summary.detail.as_deref());
                        if !summary.title.is_empty() {
                            step.title = summary.title.clone();
                        }
                        step.detail = summary.detail.clone();
                        step.elapsed_ms = Some(summary.elapsed_ms);
                        self.agent_step(slot, step);
                    }
                    self.set_agent_phase(slot, Some(AgentPhase::Model));
                }
            }
            Event::BlockStart { kind, .. } => {
                let phase = match kind {
                    BlockKind::Thinking => AgentPhase::Thinking,
                    BlockKind::Text => AgentPhase::Writing,
                    _ => AgentPhase::Model,
                };
                if let Some(slot) = slot {
                    self.set_agent_phase(slot, Some(phase));
                }
            }
            Event::CompactionStarted(_) => {
                b.subs[i].summing = true;
                if let Some(slot) = slot {
                    self.set_agent_phase(slot, Some(AgentPhase::Compacting));
                }
            }
            Event::CompactionFinished { .. } => {
                b.subs[i].summing = false;
                if let Some(slot) = slot {
                    self.set_agent_phase(slot, Some(AgentPhase::Model));
                }
            }
            Event::Usage {
                usage,
                timings,
                cost_usd,
                unpriced,
            } => {
                let s = &mut b.subs[i];
                let step = !s.summing;
                s.steps += u32::from(step);
                s.prompt_tokens += usage.prompt_total();
                stats.usage.add(&usage);
                stats.requests += 1;
                // The child priced it, by the model that answered it.
                if let Some(c) = cost_usd {
                    *stats.cost_usd.get_or_insert(0.0) += c;
                }
                stats.unpriced += u32::from(unpriced);
                if let Some(t) = &timings {
                    stats.read_ms += t.prompt_ms;
                    stats.gen_ms += t.predicted_ms;
                }
                self.turn_budget.add(usage.prompt_total(), cost_usd);
                if let Some(slot) = slot {
                    let n = &mut self.turn_agents[slot].node;
                    n.steps += u32::from(step);
                    n.tokens_in += usage.prompt_total();
                    n.tokens_out += usage.output;
                    if let Some(c) = cost_usd {
                        *n.cost_usd.get_or_insert(0.0) += c;
                    }
                    n.unpriced |= unpriced;
                    if n.phase == Some(AgentPhase::Retry) {
                        n.phase = Some(AgentPhase::Model);
                        n.retry_at_ms = None;
                    }
                    self.agent_changed(slot);
                }
                let s = &b.subs[i];
                if max_tokens > 0 && s.prompt_tokens >= max_tokens && s.stopped.is_none() {
                    self.stop_sub(b, i, Limit::Tokens(max_tokens), answer);
                }
                if self.turn_limit.is_none()
                    && let Some(limit) = self.turn_budget.spent()
                {
                    self.turn_spent(b, limit, answer);
                }
            }
            Event::Held(low_types::Hold::Retry { secs, .. }) => {
                if let Some(slot) = slot {
                    let n = &mut self.turn_agents[slot].node;
                    n.phase = Some(AgentPhase::Retry);
                    n.retry_at_ms = Some(at_ms() + u64::from(secs) * 1000);
                    self.agent_changed(slot);
                }
                // The first halving of the batch's limit is said once.
                let allowed = b.throttle.allowed(tokio::time::Instant::now());
                if allowed < b.allowed && !b.told_throttle {
                    b.told_throttle = true;
                    self.notice(Level::Warn, crate::subagent::throttled_notice(allowed));
                }
                b.allowed = b.allowed.min(allowed);
            }
            Event::Held(low_types::Hold::Command { .. }) => {
                if let Some(slot) = slot {
                    self.set_agent_phase(slot, Some(AgentPhase::Turn));
                }
            }
            Event::Server(e) => self.server_event(e),
            Event::ItemCommitted(item) if item.message.role == Role::Assistant => {
                b.subs[i].wrote.push(item.message.text());
            }
            Event::TurnFinished { reason, .. } => {
                if let StopReason::Other { detail } = &reason
                    && detail == "max_steps"
                {
                    b.subs[i].stopped.get_or_insert(Limit::Steps(max_steps));
                }
                b.subs[i].ended = Some(reason);
                self.finish_sub(b, i, answer);
            }
            _ => {}
        }
    }

    /// The sub-agent `i` asks the user: the session's rules decide first (2.6), so what
    /// they allow or deny now is answered at once; anything else is asked here, named by
    /// its sub-agent, on its `task` call's row.
    fn relay(&mut self, b: &mut Batch, i: usize, r: ApprovalRequest) {
        let verdict = self
            .tools
            .iter()
            .find(|t| t.name() == r.call.name)
            .cloned()
            .map(|t| self.perms.check(t.as_ref(), &r.call.input));
        let answer = match verdict {
            Some(Verdict::Allow) => Some(Decision::AllowOnce),
            Some(Verdict::Deny { reason }) => Some(Decision::Deny {
                feedback: Some(reason),
            }),
            _ => None,
        };
        let s = &mut b.subs[i];
        if let Some(decision) = answer {
            if let Some(child) = &s.child {
                child.send(Op::Approval {
                    request: r.id,
                    decision,
                });
            }
            return;
        }
        // The same request another sub-agent asks already (the same tool, the same
        // command or target) is shown once: this one waits for that answer.
        let same = b
            .subs
            .iter()
            .flat_map(|s| s.relayed.iter())
            .find(|x| same_request(&x.req.call, &r.call))
            .map(|x| x.id);
        let id = match same {
            Some(id) => id,
            None => self.request_id(),
        };
        let s = &mut b.subs[i];
        let req = ApprovalRequest {
            id,
            call: ToolCall {
                id: s.call.id.clone(),
                name: r.call.name.clone(),
                input: r.call.input.clone(),
            },
            kind: r.kind,
            title: r.title.clone(),
            label: r.label.clone(),
            preview: r.preview.clone(),
            preview_kind: r.preview_kind,
            risk: r.risk.clone(),
            suggested_rule: r.suggested_rule.clone(),
            scopes: r.scopes.clone(),
            rules: r.rules.clone(),
            why: r.why.clone(),
            agent: Some(s.label.clone()),
        };
        if s.relayed.is_empty() {
            s.asking_since = Some(tokio::time::Instant::now());
        }
        s.relayed.push(Relayed {
            id,
            theirs: r.id,
            step: r.call.id.clone(),
            req: req.clone(),
        });
        let slot = s.slot;
        if same.is_none() {
            self.pending.push(Pending::Approval(req.clone()));
            self.emit(Event::ApprovalRequested(req));
        }
        if let Some(slot) = slot {
            let n = &mut self.turn_agents[slot].node;
            n.status = low_types::AgentStatus::Waiting;
            n.pending.push(id);
            self.agent_changed(slot);
            if let Some(mut step) = self.step_of(slot, &r.call.id) {
                step.state = low_types::AgentStepState::Waiting;
                self.agent_step(slot, step);
            }
        }
    }

    /// The user answered a request sub-agents of the batch asked: it is granted here as
    /// the session's own would be, and each sub-agent that waits for it (one, or several
    /// that asked the same) is told to go on once (or not at all). A rule granted answers
    /// the other sub-agents' requests it now allows. Any other answer goes where it would
    /// outside the batch: to a domain's card, if one waits for it.
    fn sub_answered(&mut self, b: &mut Batch, request: RequestId, decision: Decision) {
        let waiting = |b: &Batch| {
            b.subs.iter().enumerate().find_map(|(i, s)| {
                s.relayed
                    .iter()
                    .position(|r| r.id == request)
                    .map(|k| (i, k))
            })
        };
        let Some((i, k)) = waiting(b) else {
            self.domain_answer(request, decision);
            return;
        };
        let req = b.subs[i].relayed[k].req.clone();
        self.decided(request, &req.call.id, Some(&decision));
        let tool_rules = match self.tools.iter().find(|t| t.name() == req.call.name) {
            Some(t) => crate::permissions::tool_scope_rules(t.as_ref(), &req.call.input),
            None => vec![Rule::tool(&req.call.name)],
        };
        let given = self.grant(&decision, &req, tool_rules);
        // The child holds no grant the session does not: it is let through once, and asks
        // again next time, which the session's rules then answer.
        let to_child = match given {
            Decision::Deny { .. } => given,
            _ => Decision::AllowOnce,
        };
        while let Some((i, k)) = waiting(b) {
            self.answer_relayed(b, i, k, to_child.clone());
        }
        if !matches!(decision, Decision::AllowOnce | Decision::Deny { .. }) {
            self.settle_relayed(b);
        }
    }

    /// Answer the sub-agents' requests that wait and that the session's rules or mode now
    /// allow, without asking (2.6): "for this session" reaches the requests already queued.
    fn settle_relayed(&mut self, b: &mut Batch) {
        let mut allowed = Vec::new();
        for (i, s) in b.subs.iter().enumerate() {
            for r in &s.relayed {
                let Some(tool) = self.tools.iter().find(|t| t.name() == r.req.call.name) else {
                    continue;
                };
                if matches!(
                    self.perms.check(tool.as_ref(), &r.req.call.input),
                    Verdict::Allow
                ) {
                    allowed.push((i, r.id));
                }
            }
        }
        let mut told: Vec<RequestId> = Vec::new();
        for (i, id) in allowed {
            let Some(k) = b.subs[i].relayed.iter().position(|r| r.id == id) else {
                continue;
            };
            // Sub-agents that asked the same wait for one request: it is decided once.
            if !told.contains(&id) {
                told.push(id);
                let call = b.subs[i].relayed[k].req.call.id.clone();
                self.decided(id, &call, Some(&Decision::AllowOnce));
            }
            self.answer_relayed(b, i, k, Decision::AllowOnce);
        }
    }

    /// Take the request `k` of the sub-agent `i` off the queue and give its child
    /// `decision`; once nothing of its waits, it runs again and its time limit goes on.
    fn answer_relayed(&mut self, b: &mut Batch, i: usize, k: usize, decision: Decision) {
        let s = &mut b.subs[i];
        let r = s.relayed.remove(k);
        if let Some(child) = &s.child {
            child.send(Op::Approval {
                request: r.theirs,
                decision,
            });
        }
        let mut waited = Duration::ZERO;
        if s.relayed.is_empty()
            && let Some(since) = s.asking_since.take()
        {
            waited = since.elapsed();
            if let Some(d) = s.deadline.as_mut() {
                *d += waited;
            }
        }
        let (slot, live) = (s.slot, s.relayed.is_empty());
        self.pending
            .retain(|p| !matches!(p, Pending::Approval(a) if a.id == r.id));
        if let Some(slot) = slot {
            let n = &mut self.turn_agents[slot].node;
            n.pending.retain(|p| *p != r.id);
            n.waited_ms += waited.as_millis() as u64;
            if live && n.status == low_types::AgentStatus::Waiting {
                n.status = low_types::AgentStatus::Running;
            }
            self.agent_changed(slot);
            if let Some(mut step) = self.step_of(slot, &r.step)
                && step.state == low_types::AgentStepState::Waiting
            {
                step.state = low_types::AgentStepState::Running;
                self.agent_step(slot, step);
            }
        }
    }

    /// Stop the sub-agent `i` for `limit`: one that has not started never will; a running
    /// one is cancelled (its stream, tool and retry wait end at once), its requests leave
    /// the queue, and it has [`CHILD_GRACE`] to end its turn.
    fn stop_sub(
        &mut self,
        b: &mut Batch,
        i: usize,
        limit: crate::subagent::Limit,
        answer: low_types::ItemId,
    ) {
        let s = &mut b.subs[i];
        if s.block.is_some() {
            return;
        }
        if s.queued {
            s.queued = false;
            s.stopped = Some(limit);
            s.out = Some(tools::ToolOutput {
                text: limit.not_started(),
                is_error: true,
                detail: Some(
                    if limit == crate::subagent::Limit::Interrupted {
                        "interrupted"
                    } else {
                        "not started"
                    }
                    .into(),
                ),
                ..Default::default()
            });
            b.sched.ended(i);
            self.finish_sub(b, i, answer);
            return;
        }
        let Some(child) = s.child.clone() else {
            return;
        };
        s.stopped.get_or_insert(limit);
        s.stop.cancel();
        child.send(Op::Interrupt);
        s.grace
            .get_or_insert(tokio::time::Instant::now() + CHILD_GRACE);
        let call = s.call.id.clone();
        let slot = s.slot;
        for r in std::mem::take(&mut s.relayed) {
            // Another sub-agent that asked the same still waits for it.
            if b.subs
                .iter()
                .any(|o| o.relayed.iter().any(|x| x.id == r.id))
            {
                continue;
            }
            self.pending
                .retain(|p| !matches!(p, Pending::Approval(a) if a.id == r.id));
            self.decided(r.id, &call, Some(&Decision::Deny { feedback: None }));
        }
        if let Some(slot) = slot {
            let n = &mut self.turn_agents[slot].node;
            n.pending.clear();
            if n.status == low_types::AgentStatus::Waiting {
                n.status = low_types::AgentStatus::Running;
            }
            self.agent_changed(slot);
        }
    }

    /// A turn limit of the sub-agents was reached (2.5): one notice, the running ones stop,
    /// the queued ones never start, and later `task` calls in the turn are refused.
    fn turn_spent(
        &mut self,
        b: &mut Batch,
        limit: crate::subagent::Limit,
        answer: low_types::ItemId,
    ) {
        self.turn_limit = Some(limit);
        if let Some(text) = limit.notice() {
            self.notice(Level::Warn, text);
        }
        for i in 0..b.subs.len() {
            self.stop_sub(b, i, limit, answer);
        }
    }

    /// The batch's timer: a grace that ran out ends its sub-agent as it is; a time limit
    /// reached stops one; the turn's time limit is looked at by the loop.
    fn sub_timers(&mut self, b: &mut Batch, answer: low_types::ItemId) {
        let now = tokio::time::Instant::now();
        let secs = self.cfg.config.agents.timeout_secs;
        for i in 0..b.subs.len() {
            let s = &b.subs[i];
            if !s.running() {
                continue;
            }
            let late = s.grace.is_some_and(|g| g <= now);
            let timed_out =
                s.grace.is_none() && s.relayed.is_empty() && s.deadline.is_some_and(|d| d <= now);
            if late {
                // It did not end its turn in time.
                self.finish_sub(b, i, answer);
            } else if timed_out {
                self.stop_sub(b, i, crate::subagent::Limit::Time(secs), answer);
            }
        }
    }

    /// The sub-agent `i` ended (or never started): its result is built and admitted, its
    /// row finishes, its final node is told and kept with the answer, its slot frees.
    fn finish_sub(&mut self, b: &mut Batch, i: usize, answer: low_types::ItemId) {
        use crate::subagent::Limit;
        use low_types::AgentStatus;
        if b.subs[i].block.is_some() {
            return;
        }
        b.sched.ended(i);
        let s = &mut b.subs[i];
        s.queued = false;
        if let Some(child) = s.child.take() {
            child.send(Op::Shutdown);
            b.closing.push(child);
        }
        let mut error = s.error.clone();
        let out = match s.out.take() {
            Some(out) => out,
            None => {
                match &s.ended {
                    // Told to stop, it may end with what that cut short.
                    Some(StopReason::Other { .. }) if s.stopped.is_some() => {}
                    Some(StopReason::Other { detail }) => error = Some(detail.clone()),
                    Some(StopReason::ContextOverflow) => error = Some("its context is full".into()),
                    Some(StopReason::Interrupted) => {
                        s.stopped.get_or_insert(Limit::Interrupted);
                    }
                    Some(_) => {}
                    None if s.stopped.is_none() => {
                        error = Some(
                            if s.gone {
                                "it stopped"
                            } else {
                                "it did not finish"
                            }
                            .into(),
                        );
                    }
                    None => {}
                }
                let wrote: Vec<String> = s
                    .wrote
                    .iter()
                    .map(|t| {
                        let t = t.trim();
                        t.strip_suffix("(interrupted)")
                            .unwrap_or(t)
                            .trim()
                            .to_string()
                    })
                    .filter(|t| !t.is_empty() && t != "(no response)")
                    .collect();
                // A report when it finished; else everything it wrote on the way.
                let mut text = if s.stopped.is_some() || error.is_some() {
                    wrote.join("\n\n")
                } else {
                    wrote.last().cloned().unwrap_or_default()
                };
                if text.is_empty() {
                    text = "The sub-agent wrote no report.".into();
                }
                if let Some(limit) = s.stopped {
                    text.push_str("\n\n");
                    text.push_str(&limit.marker());
                }
                if let Some(e) = &error {
                    text.push_str(&format!("\n\n[the sub-agent failed: {e}]"));
                }
                let tokens = tokens_words(u32::try_from(s.prompt_tokens).unwrap_or(u32::MAX));
                let plural = if s.steps == 1 { "" } else { "s" };
                let detail = match s.stopped {
                    Some(Limit::Interrupted) => "interrupted".to_string(),
                    Some(Limit::ByUser) => "stopped".to_string(),
                    _ => format!("{} step{plural} · {tokens}", s.steps),
                };
                tools::ToolOutput {
                    is_error: matches!(s.stopped, Some(Limit::Interrupted | Limit::ByUser))
                        || error.is_some(),
                    text,
                    detail: Some(detail),
                    ..Default::default()
                }
            }
        };
        if let Some(log) = &s.log {
            self.emit(Event::ToolOutput {
                call: s.call.id.clone(),
                chunk: format!("\n{}\n\nsub-agent log: {}\n", out.text, Paths::pretty(log)),
            });
        }
        let s = &mut b.subs[i];
        let call = s.call.clone();
        let (stopped, slot, spill) = (s.stopped, s.slot, s.spill);
        for r in std::mem::take(&mut s.relayed) {
            if !b
                .subs
                .iter()
                .any(|o| o.relayed.iter().any(|x| x.id == r.id))
            {
                self.pending
                    .retain(|p| !matches!(p, Pending::Approval(a) if a.id == r.id));
            }
        }
        // The node as it ends, kept with the call's summary.
        let node = slot.map(|slot| {
            let n = &mut self.turn_agents[slot].node;
            n.status = match (&error, stopped) {
                (Some(_), _) => AgentStatus::Failed,
                (None, Some(_)) => AgentStatus::Stopped,
                (None, None) if out.is_error => AgentStatus::Failed,
                (None, None) => AgentStatus::Done,
            };
            n.limit = stopped.map(|l| l.wire());
            n.error = error
                .as_deref()
                .map(|e| e.lines().next().unwrap_or("").to_string());
            n.phase = None;
            n.retry_at_ms = None;
            n.pending.clear();
            n.ended_ms = Some(crate::usage::now_ms().max(0) as u64);
            let node = n.clone();
            self.agent_changed(slot);
            node
        });
        // Fail what the plan's usage limit stopped: the others would meet it next.
        if error
            .as_deref()
            .is_some_and(|e| e.contains(low_types::CHATGPT_USAGE_URL))
            && !b.usage_limited
        {
            b.usage_limited = true;
            for j in 0..b.subs.len() {
                if j != i {
                    self.stop_sub(b, j, Limit::UsageLimit, answer);
                }
            }
        }
        let admitted = self.ctx.admit_as(&call.name, &call.id, &out, Some(spill));
        let summary = ToolSummary {
            ok: !out.is_error,
            title: self
                .tools
                .iter()
                .find(|t| t.name() == call.name)
                .map(|t| t.title(&call.input))
                .unwrap_or_else(|| low_types::tool_title(&call.name, &call.input)),
            detail: out.detail.clone(),
            tokens: admitted.tokens,
            elapsed_ms: b.subs[i].started.elapsed().as_millis() as u64,
            spilled: admitted.spilled.as_ref().map(|p| p.display().to_string()),
            allowed_by_mode: false,
            by_user: false,
        };
        let label = self
            .tools
            .iter()
            .find(|t| t.name() == call.name)
            .and_then(|t| t.label(&call.input));
        self.emit(Event::ToolFinished {
            call: call.id.clone(),
            summary: summary.clone(),
        });
        self.log(crate::session::Record::Tool {
            agent: node.clone(),
            item: answer,
            call: call.id.clone(),
            summary: summary.clone(),
            label: label.clone(),
        });
        self.ctx.note_tool(
            answer,
            low_types::CallSummary {
                agent: node,
                call: call.id.clone(),
                summary,
                label,
            },
        );
        b.subs[i].block = Some(admitted.block);
        self.batch_live(b);
    }

    /// The batch's calls that have not ended, for a frontend that attaches now.
    fn batch_live(&mut self, b: &Batch) {
        let open: Vec<String> = b
            .subs
            .iter()
            .filter(|s| s.block.is_none())
            .map(|s| s.call.id.clone())
            .collect();
        self.live = open.first().map(|first| LiveTurn {
            turn: self.ctx.turn,
            tool: Some(first.clone()),
            tools: if open.len() > 1 {
                open.clone()
            } else {
                Vec::new()
            },
            ..Default::default()
        });
    }

    /// Tell frontends the sub-agent in `slot` changed: its whole node.
    fn agent_changed(&mut self, slot: usize) {
        let node = self.turn_agents[slot].node.clone();
        self.emit(Event::Agent(node));
    }

    /// The sub-agent in `slot` does something else now; told when it changed.
    fn set_agent_phase(&mut self, slot: usize, phase: Option<low_types::AgentPhase>) {
        let n = &mut self.turn_agents[slot].node;
        if n.phase != phase {
            n.phase = phase;
            if phase != Some(low_types::AgentPhase::Retry) {
                n.retry_at_ms = None;
            }
            self.agent_changed(slot);
        }
    }

    /// The step `id` of the sub-agent in `slot`, as last told.
    fn step_of(&self, slot: usize, id: &str) -> Option<low_types::AgentStep> {
        self.turn_agents[slot]
            .steps
            .iter()
            .find(|s| s.id == id)
            .cloned()
    }

    /// Put a step of the sub-agent in `slot` by its id, and tell frontends.
    fn agent_step(&mut self, slot: usize, step: low_types::AgentStep) {
        let a = &mut self.turn_agents[slot];
        match a.steps.iter_mut().find(|s| s.id == step.id) {
            Some(s) => *s = step.clone(),
            None => a.steps.push(step.clone()),
        }
        let call = a.node.call.clone();
        self.emit(Event::AgentStep { call, step });
    }

    /// The text of the turn's last answer, for the stop hooks.
    fn last_answer_text(&self) -> String {
        self.ctx
            .items()
            .iter()
            .rev()
            .find(|i| i.message.role == Role::Assistant)
            .map(|i| i.message.text())
            .unwrap_or_default()
    }

    /// Check a call against the rules and the mode, and ask the user when they say so. What
    /// an answer grants is what the request offered ([`Self::grant`]).
    async fn permit(
        &mut self,
        tool: &dyn Tool,
        call: &ToolCall,
        title: &str,
        cx: &ToolCx,
        cancel: &CancellationToken,
    ) -> Permit {
        let (mut risk, rules, tool_scope, why) = match self.perms.check(tool, &call.input) {
            Verdict::Allow => {
                return Permit::Allow {
                    by_mode: self.perms.allowed_by_mode(tool, &call.input),
                };
            }
            Verdict::Deny { reason } => return Permit::Refused(reason),
            Verdict::Ask {
                risk,
                rules,
                tool_scope,
                why,
            } => (risk, rules, tool_scope, why),
        };
        if self.cfg.headless {
            return Permit::NoUser { rules, why };
        }
        // A background command's card says how long it goes on (plan-windows-shell 2.3).
        if tool.name() == "bash"
            && call.input.get("background").and_then(Value::as_bool) == Some(true)
        {
            risk.push(low_view::words::BG_APPROVAL_LINE.to_string());
        }
        let id = self.request_id();
        let (preview_kind, preview) = match tool.preview(&call.input, cx) {
            Some((k, p)) => (k, Some(p)),
            // An MCP tool's arguments are what the user is asked about.
            None if tool.kind() == low_types::ToolKind::Mcp => (
                PreviewKind::Text,
                serde_json::to_string_pretty(&call.input)
                    .ok()
                    .filter(|a| a != "{}"),
            ),
            None => (PreviewKind::Text, None),
        };
        let scopes = crate::permissions::scopes_offered(&rules, tool_scope, why.as_deref());
        let req = ApprovalRequest {
            id,
            call: call.clone(),
            kind: tool.kind(),
            title: title.to_string(),
            label: tool.label(&call.input),
            preview,
            preview_kind,
            risk,
            suggested_rule: rules.first().cloned(),
            scopes,
            rules,
            why,
            agent: None,
        };
        self.pending.push(Pending::Approval(req.clone()));
        self.emit(Event::ApprovalRequested(req.clone()));
        let decision = self.wait_decision(id, cancel).await;
        self.pending
            .retain(|p| !matches!(p, Pending::Approval(a) if a.id == id));
        self.decided(id, &call.id, decision.as_ref());
        match decision {
            Some(Decision::Deny { feedback }) => Permit::Denied(feedback),
            Some(d) => {
                let tool_rules = crate::permissions::tool_scope_rules(tool, &call.input);
                self.grant(&d, &req, tool_rules);
                Permit::Allow { by_mode: None }
            }
            None => Permit::Interrupted,
        }
    }

    /// Grant what an allowing answer to `req` grants, and return the answer a sub-agent that
    /// asked is given. "This pattern" grants `req.rules` (every part of a compound command)
    /// for the session; "for this project" also saves them; "every call of the tool"
    /// grants `tool_rules`. A scope the request did not offer (an older client's
    /// `allow_session` on a risk, or on a request with no pattern) allows the call once,
    /// with a notice: it never widens to the whole tool.
    fn grant(&mut self, d: &Decision, req: &ApprovalRequest, tool_rules: Vec<Rule>) -> Decision {
        use low_types::ApprovalScope as S;
        let offered = |s: S| req.scopes.contains(&s);
        let rules: Vec<Rule> = match d {
            Decision::AllowSession | Decision::AllowProject => {
                let scope = if *d == Decision::AllowSession {
                    S::Rule
                } else {
                    S::Project
                };
                // "For this project" on what can be allowed for the session at most
                // (a risk, a read outside, leaving the sandbox): the session.
                if scope == S::Project && !offered(S::Project) && offered(S::Rule) {
                    let file = crate::config::project::settings_file(&self.cfg.cwd);
                    let shown = tools::display(&file, &self.cfg.cwd);
                    self.notice(
                        Level::Info,
                        format!(
                            "`{}` is allowed for this session; it is not saved to {shown}",
                            req.title
                        ),
                    );
                    return self.grant(&Decision::AllowSession, req, tool_rules);
                }
                if !offered(scope) {
                    let file = crate::config::project::settings_file(&self.cfg.cwd);
                    let shown = tools::display(&file, &self.cfg.cwd);
                    let what = if scope == S::Rule {
                        "this request has no pattern to allow for the session".to_string()
                    } else {
                        format!("this request has no rule to save to {shown}")
                    };
                    self.notice(
                        Level::Warn,
                        format!("`{}` was allowed once: {what}", req.title),
                    );
                    return Decision::AllowOnce;
                }
                if *d == Decision::AllowProject {
                    for r in &req.rules {
                        self.allow_for_project(r);
                    }
                }
                req.rules.iter().filter_map(|r| Rule::parse(r)).collect()
            }
            Decision::AllowTool => {
                if !offered(S::Tool) {
                    self.notice(
                        Level::Warn,
                        format!(
                            "`{}` was allowed once: this request cannot allow every {} call",
                            req.title, req.call.name
                        ),
                    );
                    return Decision::AllowOnce;
                }
                tool_rules
            }
            other => return other.clone(),
        };
        for rule in rules {
            // Kept in the log, so the session allows it again after hibernation.
            self.log(crate::session::Record::Allow {
                rule: rule.to_string_form(),
            });
            self.perms.grant_session(rule);
        }
        match d {
            Decision::AllowTool => Decision::AllowTool,
            _ => Decision::AllowSession,
        }
    }

    /// "For this project": save one of the request's rules in the project's
    /// `.low/settings.toml`. The caller allows it for this session either way, because the
    /// project's rules were read when the session started, and only if it is trusted.
    fn allow_for_project(&mut self, rule: &str) {
        let file = crate::config::project::settings_file(&self.cfg.cwd);
        let shown = tools::display(&file, &self.cfg.cwd);
        match crate::config::project::allow(&self.cfg.cwd, rule) {
            Ok(_) if self.cfg.trusted => self.notice(
                Level::Info,
                format!("saved `{rule}` to {shown}: this project allows it from now on"),
            ),
            Ok(_) => self.notice(
                Level::Info,
                format!(
                    "saved `{rule}` to {shown}; it is allowed for this session, and for later ones once you trust this project"
                ),
            ),
            Err(e) => self.notice(
                Level::Warn,
                format!(
                    "could not save `{rule}` to {shown} ({e}); it is allowed for this session only"
                ),
            ),
        }
    }
}

/// A run of adjacent `task` calls while it runs ([`Engine::run_tasks`]).
struct Batch {
    subs: Vec<Sub>,
    sched: crate::subagent::Scheduler,
    /// Shared by the batch's children: when a request may start, how many run at once.
    throttle: Arc<crate::subagent::Throttle>,
    /// How many may run at once, as last seen (the first halving is told once).
    allowed: u32,
    told_throttle: bool,
    /// A sub-agent met the plan's usage limit: the others were stopped.
    usage_limited: bool,
    /// The children that ended, whose engines are let go when the batch ends.
    closing: Vec<EngineHandle>,
}

/// One `task` call of a batch, as its parent keeps it.
struct Sub {
    call: ToolCall,
    label: String,
    prompt: String,
    /// Its node's place in `Engine::turn_agents`; `None` for a call refused outright.
    slot: Option<usize>,
    /// The number of the file its result spills to, reserved in call order.
    spill: u32,
    /// Waiting for a slot.
    queued: bool,
    /// Its result when it is known before it runs (refused, not started).
    out: Option<tools::ToolOutput>,
    /// Its result, once it ended.
    block: Option<ContentBlock>,
    /// Its engine, while it runs.
    child: Option<EngineHandle>,
    /// Cancelled to stop it alone ([`ChildOf::stop`]).
    stop: CancellationToken,
    log: Option<PathBuf>,
    started: Instant,
    /// Its time limit, moved on by the time its requests waited for the user.
    deadline: Option<tokio::time::Instant>,
    asking_since: Option<tokio::time::Instant>,
    relayed: Vec<Relayed>,
    stopped: Option<crate::subagent::Limit>,
    /// Set once it was told to stop: by then it must have ended its turn.
    grace: Option<tokio::time::Instant>,
    wrote: Vec<String>,
    prompt_tokens: u64,
    steps: u32,
    /// It sums its conversation up: the request it makes is no step.
    summing: bool,
    ended: Option<StopReason>,
    /// Its engine stopped without ending its turn.
    gone: bool,
    error: Option<String>,
}

impl Sub {
    fn new(call: ToolCall, label: String, prompt: String, spill: u32) -> Self {
        Sub {
            call,
            label,
            prompt,
            slot: None,
            spill,
            queued: false,
            out: None,
            block: None,
            child: None,
            stop: CancellationToken::new(),
            log: None,
            started: Instant::now(),
            deadline: None,
            asking_since: None,
            relayed: Vec::new(),
            stopped: None,
            grace: None,
            wrote: Vec::new(),
            prompt_tokens: 0,
            steps: 0,
            summing: false,
            ended: None,
            gone: false,
            error: None,
        }
    }

    fn running(&self) -> bool {
        self.child.is_some()
    }
}

/// A sub-agent's request, as its parent asked it.
/// Two sub-agents' calls ask the same: the same tool with the same input, the model's
/// `description` of it aside.
fn same_request(a: &ToolCall, b: &ToolCall) -> bool {
    let bare = |v: &Value| match v {
        Value::Object(m) => {
            let mut m = m.clone();
            m.remove("description");
            Value::Object(m)
        }
        other => other.clone(),
    };
    a.name == b.name && bare(&a.input) == bare(&b.input)
}

struct Relayed {
    /// The parent's request; sub-agents that asked the same share it.
    id: RequestId,
    /// The child's.
    theirs: RequestId,
    /// The child's own call: its step.
    step: String,
    req: ApprovalRequest,
}

/// Sleep until `at`; never, without one.
async fn sleep_until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The host of a URL, as a banner names it: `api.anthropic.com`.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(v6),
        None => host.split(':').next().unwrap_or(host),
    };
    host.to_string()
}

/// What [`Engine::model_carry_over`] carried to a new model.
struct CarryOver {
    text: String,
    /// The messages it holds, whole or cut.
    messages: usize,
}

/// One item of the conversation as a carry-over shows it, or nothing for what the model
/// does not need again (reminders, pins: those go on their own).
fn carry_line(it: &low_types::TranscriptItem) -> Option<String> {
    use low_types::Origin;
    let mut parts: Vec<String> = Vec::new();
    let mut part = |who: &str, text: &str| {
        let text = text.trim();
        if !text.is_empty() {
            parts.push(format!("[{who}] {text}"));
        }
    };
    match it.origin {
        Origin::User | Origin::Mention => {
            // The message itself; the reminders that rode on it are not carried.
            if let Some(ContentBlock::Text { text }) = it.message.content.first() {
                part("user", text);
            }
        }
        Origin::Assistant => {
            part("assistant", &it.message.text());
            for (_, name, input) in it.message.tool_uses() {
                let input: String = input.to_string().chars().take(300).collect();
                part(&format!("assistant called {name}"), &input);
            }
        }
        Origin::ToolResults => {
            for b in &it.message.content {
                if let ContentBlock::ToolResult { content, .. } = b {
                    let out: String = low_types::result_text(content).chars().take(1000).collect();
                    part("tool result", &out);
                }
            }
        }
        Origin::Summary => part("earlier summary", &it.message.text()),
        Origin::Reminder | Origin::Pin | Origin::Control => {}
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// What `@` mentions in a message attach.
struct Mentioned {
    /// The message as the model reads it: the text, then each file attached.
    text: String,
    /// How frontends show it: as typed, with the attachments (empty when there are none).
    shown: Shown,
    /// What was attached, or why not, for notices after the message.
    notices: Vec<(Level, String)>,
    /// Files a mention attached whole, planned, with their tokens.
    files: Vec<(low_types::FileBlock, u32)>,
}

/// An attachment for the lines a mention's read showed (none: an empty or binary file).
fn attachment(path: &str, lines: Option<tools::Lines>) -> Attachment {
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    let (range, lines) = match lines {
        Some(l) if l.first <= 1 && l.last >= l.total => (None, n(l.total)),
        Some(l) => (Some([n(l.first), n(l.last)]), n(l.last + 1 - l.first)),
        None => (None, 0),
    };
    Attachment {
        path: path.to_string(),
        range,
        lines,
    }
}

/// How the permission check of a tool call came out.
enum Permit {
    /// It may run. `by_mode`: Allow everything let it through where the default mode would
    /// have asked, with what the classifier flagged.
    Allow {
        by_mode: Option<Vec<String>>,
    },
    /// A rule or the mode refuses it.
    Refused(String),
    /// It needs an approval and no one is there (headless): the rules that would allow it,
    /// or why it is asked every time.
    NoUser {
        rules: Vec<String>,
        why: Option<String>,
    },
    /// The user said no, perhaps saying why.
    Denied(Option<String>),
    Interrupted,
}

/// What a tool row says, quietly, when Allow everything let it through without asking
/// ([`ToolSummary::allowed_by_mode`]): the apps and the terminal draw these words.
pub const ALLOWED_BY_MODE: &str = "allowed by mode";

/// The calls of a turn that Allow everything let through where the default mode would have
/// asked, and the risks among them, for the notice at the end of the turn.
#[derive(Default)]
struct ByMode {
    actions: u32,
    flagged: u32,
    why: Vec<String>,
}

impl ByMode {
    fn note(&mut self, risks: &[String]) {
        self.actions += 1;
        if !risks.is_empty() {
            self.flagged += 1;
        }
        for r in risks {
            if !self.why.contains(r) {
                self.why.push(r.clone());
            }
        }
    }

    /// "Allow everything: 14 actions ran without asking, 2 of them flagged (runs as
    /// administrator; writes outside the workspace)".
    fn notice(&self) -> Option<String> {
        if self.actions == 0 {
            return None;
        }
        let n = self.actions;
        let mut text = format!(
            "Allow everything: {n} action{} ran without asking",
            if n == 1 { "" } else { "s" }
        );
        if self.flagged > 0 {
            let why = self.why.join("; ");
            if n == 1 {
                text.push_str(&format!(", flagged ({why})"));
            } else {
                text.push_str(&format!(", {} of them flagged ({why})", self.flagged));
            }
        }
        Some(text)
    }
}

fn ok_result(id: &str, text: &str) -> ContentBlock {
    ContentBlock::ToolResult {
        tool_use_id: id.to_string(),
        content: vec![ResultPart::text(text)],
        is_error: false,
    }
}

fn error_result(id: &str, text: &str) -> ContentBlock {
    ContentBlock::ToolResult {
        tool_use_id: id.to_string(),
        content: vec![ResultPart::text(text)],
        is_error: true,
    }
}

/// A result of call `call` of turn `turn` as it enters the transcript: with its handle on
/// its own first line when [`crate::refs::result_prefix`] gives one (never afterwards, so
/// requests stay append-only). Unchanged while handles are off.
fn with_handle(block: ContentBlock, turn: u32, call: u32) -> ContentBlock {
    let Some(prefix) = crate::refs::result_prefix(turn, call) else {
        return block;
    };
    match block {
        ContentBlock::ToolResult {
            tool_use_id,
            mut content,
            is_error,
        } => {
            match content.first_mut() {
                Some(ResultPart::Text { text }) => *text = format!("{prefix}\n{text}"),
                _ => content.insert(0, ResultPart::text(prefix)),
            }
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            }
        }
        other => other,
    }
}

/// The name of the provider's web search, for profiles and permission rules.
const WEB_SEARCH: &str = "web_search";

/// `StopReason::Other`'s detail on the [`Event::TurnFinished`] that ends a message the
/// engine refused because a file could not go as it was (a notice says why). Nothing was
/// sent, and the transcript has no such message.
pub const FILES_REFUSED: &str = "files_refused";

/// How long a provider may take to list its models when the engine needs a model's
/// capabilities ([`Engine::learn_caps`]).
const CAPS_PATIENCE: Duration = Duration::from_secs(10);

/// What LOW knows of `cfg`'s model without asking over the network: an Anthropic model's
/// capabilities from its table, a mock's from its list (which answers at once). Others are
/// asked for when they are needed ([`Engine::learn_caps`]).
fn known_caps(cfg: &EngineConfig) -> Option<Capabilities> {
    use futures_util::FutureExt;
    match cfg.kind {
        ProviderKind::Anthropic => caps_of(low_providers::anthropic::models(), &cfg.model),
        ProviderKind::Mock => {
            let listed = cfg.provider.list_models().now_or_never()?.ok()?;
            caps_of(listed, &cfg.model)
        }
        _ => None,
    }
}

/// The capabilities of `model` among `models`: by its id, or by an id it adds a date to
/// (`claude-opus-5-5-20261001`).
fn caps_of(models: Vec<low_types::ModelInfo>, model: &str) -> Option<Capabilities> {
    let dated = |id: &str| {
        model
            .strip_prefix(id)
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|d| d.len() >= 8 && d.bytes().all(|b| b.is_ascii_digit()))
    };
    let exact = models.iter().position(|m| m.id == model);
    let i = exact.or_else(|| models.iter().position(|m| dated(&m.id)))?;
    models.into_iter().nth(i).map(|m| m.caps)
}

/// A tool output longer than this is cut to its handle and first lines in a summary
/// request sent after a refusal for size ([`slim_for_summary`]).
const SLIM_RESULT_BYTES: usize = 4096;
/// The lines of such an output that stay, and the length each is cut to.
const SLIM_LINES: usize = 12;
const SLIM_LINE_CHARS: usize = 200;

/// The epoch's messages for a summary request that must fit where the conversation did
/// not: tool outputs over [`SLIM_RESULT_BYTES`] become their handle (`[#6.3]`, which
/// `recall` reads back) and first lines, and images a line saying one was there.
/// Everything else is as it was sent.
fn slim_for_summary(items: &[low_types::TranscriptItem]) -> Vec<Message> {
    let mut turn = None;
    let mut calls = 0u32;
    items
        .iter()
        .map(|item| {
            if turn != Some(item.turn) {
                turn = Some(item.turn);
                calls = 0;
            }
            let mut m = item.message.clone();
            for block in &mut m.content {
                match block {
                    ContentBlock::ToolResult { content, .. } => {
                        calls += 1;
                        let handle = low_types::Handle::call(item.turn, calls);
                        slim_result(content, &handle);
                    }
                    ContentBlock::Image { .. } => {
                        *block = ContentBlock::Text {
                            text: SLIM_IMAGE.into(),
                        };
                    }
                    ContentBlock::File(f) => {
                        *block = ContentBlock::Text { text: slim_file(f) };
                    }
                    _ => {}
                }
            }
            m
        })
        .collect()
}

/// `req` for a model that reads no images: each image in a tool result becomes a line that
/// says so. The transcript keeps the images, for a model that reads them.
fn strip_result_images(req: &mut ChatRequest, model: &str) {
    let is_image = |p: &ResultPart| matches!(p, ResultPart::Image { .. });
    let has = req.messages.iter().flat_map(|m| &m.content).any(
        |b| matches!(b, ContentBlock::ToolResult { content, .. } if content.iter().any(is_image)),
    );
    if !has {
        return;
    }
    let line = format!("[An image was here; {model} does not read images.]");
    let messages: Vec<Message> = req
        .messages
        .iter()
        .map(|m| {
            let mut m = m.clone();
            for b in &mut m.content {
                if let ContentBlock::ToolResult { content, .. } = b {
                    for p in content.iter_mut().filter(|p| is_image(p)) {
                        *p = ResultPart::Text { text: line.clone() };
                    }
                }
            }
            m
        })
        .collect();
    req.messages = Arc::from(messages);
}

/// The line a file becomes in a summary request after a refusal for size:
/// `[A file was attached here: report.pdf (PDF, 12 pages). It is left out of this summary
/// request.]`
fn slim_file(f: &low_types::FileBlock) -> String {
    format!(
        "[A file was attached here: {}. It is left out of this summary request.]",
        crate::attach::described(f)
    )
}

const SLIM_IMAGE: &str = "[An image was attached here; it is left out of this summary request.]";

/// [`slim_for_summary`] for one tool result's parts.
fn slim_result(content: &mut Vec<ResultPart>, handle: &low_types::Handle) {
    for p in content.iter_mut() {
        if let ResultPart::Image { .. } = p {
            *p = ResultPart::Text {
                text: SLIM_IMAGE.into(),
            };
        }
    }
    let text: String = content
        .iter()
        .filter_map(|p| match p {
            ResultPart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.len() <= SLIM_RESULT_BYTES {
        return;
    }
    let (_, body) = low_types::Handle::strip(&text);
    let mut out = handle.line();
    for line in body.lines().take(SLIM_LINES) {
        out.push('\n');
        out.extend(line.chars().take(SLIM_LINE_CHARS));
    }
    out.push_str(&format!(
        "\n… [{} bytes left out of this summary request; recall {handle} reads them.]",
        text.len()
    ));
    *content = vec![ResultPart::Text { text: out }];
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_providers::mock::{MockProvider, MockReply};

    fn request_at(epoch: u32, at: Instant, prompt: u64) -> Sent {
        Sent {
            epoch,
            model: "m".into(),
            effort: ReasoningConfig::default(),
            system: crate::prompt::System::new("A", "B"),
            tools: Arc::from(Vec::new()),
            at,
            prompt,
        }
    }

    #[test]
    fn a_cache_verdict_names_what_changed_and_unknown_is_left_over() {
        let t0 = Instant::now();
        let ttl = Duration::from_secs(300);
        let prev = request_at(1, t0, 10_000);
        let now = request_at(1, t0 + Duration::from_secs(5), 0);
        assert_eq!(cache_verdict(None, &now, 0, false, false, ttl), (0, None));
        assert_eq!(
            cache_verdict(Some(&prev), &now, 9_000, false, false, ttl),
            (10_000, None)
        );
        assert_eq!(
            cache_verdict(Some(&prev), &now, 8_000, false, false, ttl),
            (10_000, None)
        );
        let miss =
            |now: &Sent, rewound| cache_verdict(Some(&prev), now, 7_999, rewound, false, ttl).1;
        assert_eq!(miss(&now, false), Some(CacheMiss::Unknown));
        assert_eq!(miss(&now, true), Some(CacheMiss::Rewind));
        assert_eq!(
            cache_verdict(Some(&prev), &now, 7_999, false, true, ttl).1,
            Some(CacheMiss::Files),
            "a file went from the store"
        );
        let mut later = now.clone();
        later.at = t0 + Duration::from_secs(301);
        assert_eq!(miss(&later, false), Some(CacheMiss::Expired));
        let mut effort = now.clone();
        effort.effort.level = Some(ReasoningLevel::Low);
        assert_eq!(miss(&effort, false), Some(CacheMiss::Effort));
        let mut system = now.clone();
        system.system = crate::prompt::System::new("A", "C");
        assert_eq!(miss(&system, false), Some(CacheMiss::System));
        let mut tools = now.clone();
        tools.tools = Arc::from(vec![ToolSpec {
            name: "t".into(),
            description: String::new(),
            input_schema: json!({}),
        }]);
        assert_eq!(miss(&tools, false), Some(CacheMiss::Tools));
        // Another epoch or model starts a cache of its own: nothing is expected.
        let mut other = now.clone();
        other.epoch = 2;
        assert_eq!(
            cache_verdict(Some(&prev), &other, 0, false, false, ttl),
            (0, None)
        );
        other.epoch = 1;
        other.model = "n".into();
        assert_eq!(
            cache_verdict(Some(&prev), &other, 0, false, false, ttl),
            (0, None)
        );
    }

    #[test]
    fn effort_rides_as_a_control_message_only_where_the_model_takes_one() {
        use ProviderKind::*;
        for m in [
            "claude-opus-5-5",
            "claude-opus-5",
            "claude-fable-5-2",
            "claude-haiku-5-5",
        ] {
            assert!(takes_effort_control(Anthropic, m), "{m}");
        }
        assert!(takes_effort_control(Anthropic, "claude-opus-5-20261101"));
        for m in [
            "claude-fable-5",
            "claude-sonnet-5",
            "claude-opus-5-1",
            "claude-haiku-4-5",
        ] {
            assert!(!takes_effort_control(Anthropic, m), "{m}");
        }
        // The plan route never sends `configuration_update` (gpt-6-luna refused it).
        assert!(!takes_effort_control(OpenAiResponses, "gpt-6-luna"));
        assert!(!takes_effort_control(OpenAiResponses, "gpt-7"));
        assert!(!takes_effort_control(OpenAiResponses, "gpt-5.6"));
        assert!(!takes_effort_control(OpenAiCompat, "gpt-6"));
        assert!(!takes_effort_control(Mock, "claude-opus-5-5"));
        assert_eq!(
            (tok(950), tok(48_200), tok(1_250_000)),
            ("950".into(), "48K".into(), "1.2M".into())
        );
    }

    #[test]
    fn stats_end_with_who_pays() {
        use low_types::Billing;
        let mut s = SessionStats {
            turns: 1,
            requests: 2,
            cost_usd: 0.0421,
            ..Default::default()
        };
        let last = |s: &SessionStats, b| stats_report(s, b).lines().last().unwrap().to_string();
        assert_eq!(last(&s, Billing::Local), "Local");
        assert_eq!(last(&s, Billing::Plan), "Included in your ChatGPT plan");
        assert_eq!(last(&s, Billing::Metered), "cost $0.042");
        s.unpriced = 1;
        assert_eq!(
            last(&s, Billing::Metered),
            "cost $0.042 · 1 request has no price"
        );
        s.unpriced = 2;
        assert_eq!(last(&s, Billing::Metered), "no price");
    }

    fn config(
        provider: Arc<dyn Provider>,
        cwd: PathBuf,
        headless: bool,
        mode: PermissionMode,
    ) -> EngineConfig {
        let home = cwd.join(".lowhome");
        EngineConfig {
            profile: Default::default(),
            skills: Vec::new(),
            provider,
            model: "mock-model".into(),
            model_ref: ModelRef::new("mock", "mock-model"),
            kind: ProviderKind::Mock,
            window: 32_768,
            max_output: 1024,
            thinking: None,
            sampling: SamplingProfiles::default(),
            reasoning: None,
            mode,
            auto_allowed: false,
            auto_basis: AutoBasis::None,
            allow_all_acked: Default::default(),
            trusted: false,
            cwd,
            config: Config::default(),
            paths: Paths::from_env(
                |k| {
                    if k == "LOW_HOME" {
                        Some(home.clone())
                    } else {
                        None
                    }
                },
                None,
            ),
            headless,
            max_steps: 10,
            read_tps: Some(1000.0),
            strict_history: false,
            system_extra: None,
            server: None,
            resume: None,
            pricing: None,
            sandbox_roots: Vec::new(),
        }
    }

    async fn run_until_finished(
        rx: &mut mpsc::UnboundedReceiver<Event>,
        handle: &EngineHandle,
        mut approve: impl FnMut(&ApprovalRequest) -> Option<Decision>,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        while let Some(e) = rx.recv().await {
            if let Event::ApprovalRequested(r) = &e
                && let Some(d) = approve(r)
            {
                handle.send(Op::Approval {
                    request: r.id,
                    decision: d,
                });
            }
            let done = matches!(e, Event::TurnFinished { .. });
            seen.push(e);
            if done {
                break;
            }
        }
        seen
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "low-engine-{name}-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[tokio::test]
    async fn tool_loop_reads_a_file_and_answers() {
        let dir = tmp("loop");
        std::fs::write(dir.join("notes.txt"), "the secret is 42\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "read", json!({"path": "notes.txt"})),
            MockReply::text("The secret is 42."),
        ]));
        let handle = spawn(config(mock.clone(), dir.clone(), true, PermissionMode::Ask));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is the secret?"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(events.iter().any(|e| matches!(e, Event::ToolFinished { summary, .. } if summary.ok && summary.title == "read notes.txt")));
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished {
                reason: StopReason::EndTurn,
                ..
            })
        ));
        // The second request carried the tool result and kept the first request as a prefix.
        let reqs = mock.requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        let first = serde_json::to_string(&*reqs[0].messages).unwrap();
        let second = serde_json::to_string(&*reqs[1].messages).unwrap();
        assert!(second.starts_with(first.trim_end_matches(']')));
        assert!(second.contains("the secret is 42"));
    }

    #[tokio::test]
    async fn headless_denies_edits_in_ask_mode_and_approvals_work_interactively() {
        let dir = tmp("perm");
        std::fs::write(dir.join("a.txt"), "old\n").unwrap();
        let replies = || {
            [
                MockReply::tool("r1", "read", json!({"path": "a.txt"})),
                MockReply::tool(
                    "e1",
                    "edit",
                    json!({"path": "a.txt", "old": "old", "new": "new"}),
                ),
                MockReply::text("done"),
            ]
        };
        let mock = Arc::new(MockProvider::new(replies()));
        let handle = spawn(config(mock.clone(), dir.clone(), true, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("change it"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(events.iter().any(|e| matches!(e, Event::ToolFinished { summary, .. } if !summary.ok && summary.detail.as_deref() == Some("needs permission"))));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "old\n");

        let mock = Arc::new(MockProvider::new(replies()));
        let handle = spawn(config(mock, dir.clone(), false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("change it"));
        let events = run_until_finished(&mut rx, &handle, |_| Some(Decision::AllowOnce)).await;
        assert!(events.iter().any(|e| matches!(e, Event::ApprovalRequested(r) if r.preview.as_deref().is_some_and(|p| p.contains("+new")))));
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "new\n");
    }

    #[tokio::test]
    async fn unknown_tools_and_bad_arguments_become_error_results() {
        let dir = tmp("bad");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("x1", "frobnicate", json!({})),
            MockReply::tool("x2", "read", json!({"nope": 1})),
            MockReply::text("ok"),
        ]));
        let handle = spawn(config(mock.clone(), dir, true, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let reqs = mock.requests.lock().unwrap();
        let last = serde_json::to_string(&*reqs[2].messages).unwrap();
        assert!(last.contains("Unknown tool `frobnicate`"));
        assert!(last.contains("invalid arguments"));
    }

    #[tokio::test]
    async fn context_report_and_compaction() {
        let dir = tmp("compact");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("first answer"),
            MockReply::text(
                "## Goal\nTest compaction thoroughly with enough words in this summary.",
            ),
        ]));
        let handle = spawn(config(mock.clone(), dir, true, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        handle.send(Op::Command {
            command: Command::Compact,
        });
        handle.send(Op::Command {
            command: Command::ContextReport,
        });
        let mut saw_epoch = false;
        while let Some(e) = rx.recv().await {
            match e {
                Event::EpochStarted {
                    reason: EpochReason::Compaction,
                    ..
                } => saw_epoch = true,
                Event::Report { body, .. } => {
                    assert!(body.contains("tokens used"));
                    break;
                }
                _ => {}
            }
        }
        assert!(saw_epoch);
    }

    /// What a frontend shows after the attach snapshot and then `events`.
    fn view_of(snap: &Snapshot, events: &[Event]) -> low_view::AppState {
        let mut view = low_view::AppState::new(snap, false);
        for e in events {
            view.apply(e);
        }
        view
    }

    #[tokio::test]
    async fn compaction_shows_its_progress_then_a_divider_and_leaves_the_session_idle() {
        use low_view::state::{CellKind, Phase};
        let dir = tmp("compact-view");
        let summary = "## Goal\nSay hello back, then go on with whatever the user asks next.";
        let mock = Arc::new(MockProvider::new([
            MockReply::text("Hello."),
            MockReply::text(summary).with_thinking("Sum up the greeting."),
            MockReply::text("It is a small parser library."),
            // Too short to be a summary: this compaction fails.
            MockReply::text("ok"),
        ]));
        let handle = spawn(config(mock.clone(), dir, false, PermissionMode::Ask));
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        let mut events = run_until_finished(&mut rx, &handle, |_| None).await;
        handle.send(Op::Command {
            command: Command::Compact,
        });
        let compaction = until(&mut rx, |e| matches!(e, Event::CompactionFinished { .. })).await;
        assert!(
            matches!(
                compaction.first(),
                Some(Event::CompactionStarted(Compaction { in_turn: false, tokens })) if *tokens > 0
            ),
            "{compaction:?}"
        );
        assert!(matches!(
            compaction.last(),
            Some(Event::CompactionFinished { ok: true, .. })
        ));
        // The summary is for the model: only its progress comes out, not its text.
        assert!(
            compaction
                .iter()
                .any(|e| matches!(e, Event::BlockStart { .. }))
        );
        assert!(!compaction.iter().any(|e| matches!(
            e,
            Event::TextDelta { .. } | Event::ThinkingDelta { .. } | Event::ItemCommitted(_)
        )));
        assert!(compaction.iter().any(|e| matches!(
            e,
            Event::EpochStarted {
                reason: EpochReason::Compaction,
                ..
            }
        )));
        // What the model reads from now on starts with the summary (append-only).
        handle.send(Op::user("what is it?"));
        let turn = run_until_finished(&mut rx, &handle, |_| None).await;
        {
            let reqs = mock.requests.lock().unwrap();
            let next = serde_json::to_string(&*reqs[2].messages).unwrap();
            assert!(
                next.contains("Say hello back") && !next.contains("Hello."),
                "{next}"
            );
        }
        events.extend(compaction.iter().cloned());

        // A frontend saw the session busy while it ran, then a divider and a notice, and no
        // cell of the summary; the answer after it got a cell of its own.
        let during = view_of(&snap, &events[..events.len() - 1]);
        assert!(during.busy && during.compaction.is_some());
        assert!(matches!(during.phase, Phase::Writing), "{:?}", during.phase);
        events.extend(turn);
        let after = view_of(&snap, &events);
        assert!(!after.busy && after.compaction.is_none());
        assert_eq!(after.phase, Phase::Idle);
        assert!(after.cells.iter().all(|c| !c.streaming));
        assert!(
            !after
                .cells
                .iter()
                .any(|c| c.text.contains("Say hello back"))
        );
        let shown: Vec<(CellKind, &str)> = after
            .cells
            .iter()
            .map(|c| (c.kind, c.text.as_str()))
            .collect();
        assert_eq!(shown[0], (CellKind::User, "hello"));
        assert_eq!(shown[1], (CellKind::Assistant, "Hello."));
        assert!(
            matches!(shown[2], (CellKind::Notice(Level::Info), t) if t.starts_with("Compacting "))
        );
        assert_eq!(shown[3], (CellKind::Divider, "context compacted · epoch 1"));
        assert!(
            matches!(shown[4], (CellKind::Notice(Level::Info), t) if t.starts_with("Compacted "))
        );
        assert_eq!(shown[5], (CellKind::User, "what is it?"));
        assert_eq!(
            shown[6],
            (CellKind::Assistant, "It is a small parser library.")
        );
        assert_eq!(shown.len(), 7);

        // A failed compaction says why, and leaves the session idle too.
        handle.send(Op::Command {
            command: Command::Compact,
        });
        let failed = until(&mut rx, |e| {
            matches!(
                e,
                Event::Notice {
                    level: Level::Error,
                    ..
                }
            )
        })
        .await;
        assert!(
            failed
                .iter()
                .any(|e| matches!(e, Event::CompactionFinished { ok: false, .. }))
        );
        events.extend(failed);
        let view = view_of(&snap, &events);
        assert!(!view.busy && view.phase == Phase::Idle);
        assert!(view.cells.iter().all(|c| !c.streaming));
        assert!(!handle.attach().await.unwrap().0.busy);
    }

    #[tokio::test]
    async fn an_approved_call_shows_as_running_as_soon_as_it_is_allowed() {
        use low_view::state::Phase;
        let dir = tmp("approved");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool(
                "b1",
                "bash",
                json!({"command": "touch made.txt && sleep 0.2"}),
            ),
            MockReply::tool("b2", "bash", json!({"command": "touch other.txt"})),
            MockReply::text("done"),
        ]));
        let handle = spawn(config(mock, dir.clone(), false, PermissionMode::Ask));
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("make two files"));
        let mut events = until(&mut rx, |e| matches!(e, Event::ApprovalRequested(_))).await;
        let Some(Event::ApprovalRequested(first)) = events.last().cloned() else {
            unreachable!()
        };
        assert_eq!(
            view_of(&snap, &events).phase,
            Phase::Waiting,
            "waiting for the user"
        );
        handle.send(Op::Approval {
            request: first.id,
            decision: Decision::AllowOnce,
        });
        let decided = until(&mut rx, |e| matches!(e, Event::ApprovalDecided { .. })).await;
        assert_eq!(
            decided.last(),
            Some(&Event::ApprovalDecided {
                request: first.id,
                call: "b1".into(),
                allowed: true,
            })
        );
        events.extend(decided);
        // The command runs from here on, before it prints anything or ends.
        let view = view_of(&snap, &events);
        assert_eq!(
            view.phase,
            Phase::Tool("bash touch made.txt && sleep 0.2".into())
        );
        assert!(view.pending.is_empty());
        let rest = until(&mut rx, |e| matches!(e, Event::ApprovalRequested(_))).await;
        assert!(rest.iter().any(
            |e| matches!(e, Event::ToolFinished { call, summary } if call == "b1" && (summary.ok || cfg!(windows)))
        ));
        // The command is sh's: cmd on Windows has no `touch` or `sleep`.
        if cfg!(unix) {
            assert!(dir.join("made.txt").exists());
        }
        events.extend(rest);

        // A denied call never shows as running: it finishes at once.
        let Some(Event::ApprovalRequested(second)) = events.last().cloned() else {
            unreachable!()
        };
        handle.send(Op::Approval {
            request: second.id,
            decision: Decision::Deny { feedback: None },
        });
        let denied = until(&mut rx, |e| matches!(e, Event::ToolFinished { .. })).await;
        assert!(denied.contains(&Event::ApprovalDecided {
            request: second.id,
            call: "b2".into(),
            allowed: false,
        }));
        events.extend(denied);
        let view = view_of(&snap, &events);
        assert_eq!(view.phase, Phase::Reading);
        assert!(view.pending.is_empty());
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(!dir.join("other.txt").exists());
    }

    #[tokio::test]
    async fn a_mention_shows_as_typed_with_its_files_while_the_model_reads_them() {
        use low_view::state::CellKind;
        let dir = tmp("chips");
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/lib.rs"),
            "pub mod parse;\n\npub use parse::number;\n",
        )
        .unwrap();
        let notes: String = (1..=300).map(|i| format!("note {i}\n")).collect();
        std::fs::write(dir.join("notes.md"), &notes).unwrap();
        let mock = Arc::new(MockProvider::new([MockReply::text("Read them.")]));
        let cfg = config(mock.clone(), dir.clone(), false, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let typed = "Explain @src/lib.rs with @notes.md:10-12, not @missing.rs.";
        handle.send(Op::user(typed));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;

        // The model reads what it always read: the message, then each file.
        let expected = format!(
            "{typed}\n\n<file path=\"src/lib.rs\">\n     1\tpub mod parse;\n     2\t\n     3\tpub use parse::number;\n</file>\n\n<file path=\"notes.md\">\n    10\tnote 10\n    11\tnote 11\n    12\tnote 12\n… 288 more lines (showing 10-12 of 300). Continue with offset=13.\n</file>"
        );
        {
            let reqs = mock.requests.lock().unwrap();
            assert_eq!(
                reqs[0].messages.last().unwrap().content,
                [ContentBlock::Text {
                    text: expected.clone()
                }]
            );
        }
        // Frontends get the text as typed, and what was attached.
        let Some(Event::ItemCommitted(item)) = events
            .iter()
            .find(|e| matches!(e, Event::ItemCommitted(i) if i.origin == low_types::Origin::User))
        else {
            panic!("no message in {events:?}")
        };
        assert_eq!(item.message.text(), expected);
        assert_eq!(item.shown.text.as_deref(), Some(typed));
        let chips = vec![
            Attachment {
                path: "src/lib.rs".into(),
                range: None,
                lines: 3,
            },
            Attachment {
                path: "notes.md".into(),
                range: Some([10, 12]),
                lines: 3,
            },
        ];
        assert_eq!(item.shown.attachments, chips);
        // The notices say what was attached, under the message.
        let at = |pick: &dyn Fn(&Event) -> bool| events.iter().position(pick).unwrap();
        let message = at(&|e| matches!(e, Event::ItemCommitted(i) if i.id == item.id));
        let notice = at(
            &|e| matches!(e, Event::Notice { text, .. } if text.starts_with("attached @src/lib.rs")),
        );
        assert!(message < notice);
        let view = view_of(&snap, &events);
        let (bubble, next) = (&view.cells[0], &view.cells[1]);
        assert_eq!((bubble.kind, bubble.text.as_str()), (CellKind::User, typed));
        assert_eq!(bubble.attachments, chips);
        assert_eq!(next.kind, CellKind::Notice(Level::Info));
        assert_eq!(next.text, "attached @src/lib.rs (3 of 3 lines)");
        handle.send(Op::Shutdown);

        // A resumed session shows the message the same way; the model reads the same.
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let loaded = crate::session::load(&log).unwrap();
        let mut cfg = config(
            Arc::new(MockProvider::new([])),
            dir.clone(),
            false,
            PermissionMode::Ask,
        );
        cfg.resume = Some(loaded);
        let (resumed, _rx) = spawn(cfg).attach().await.unwrap();
        assert_eq!(resumed.items[0].message.text(), expected);
        let view = low_view::AppState::new(&resumed, false);
        assert_eq!(view.cells[0].text, typed);
        assert_eq!(view.cells[0].attachments, chips);
    }

    /// The tool cells a frontend shows: (title, summary, streaming).
    fn tool_rows(view: &low_view::AppState) -> Vec<(String, Option<ToolSummary>, bool)> {
        view.cells
            .iter()
            .filter(|c| c.kind == low_view::state::CellKind::Tool)
            .map(|c| (c.title.clone(), c.summary.clone(), c.streaming))
            .collect()
    }

    #[tokio::test]
    async fn resumed_and_reattached_transcripts_show_tool_calls_as_they_were_shown_live() {
        let dir = tmp("replay");
        std::fs::write(dir.join("notes.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        let todos = json!({"todos": [
            {"text": "Read the notes", "status": "in_progress"},
            {"text": "Sum them up", "status": "pending"},
        ]});
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("t1", "todo", todos),
                (
                    "r1",
                    "read",
                    json!({"path": "notes.txt", "offset": 2, "limit": 2}),
                ),
            ]),
            MockReply::tool("b1", "bash", json!({"command": "echo summed"})),
            MockReply::text("Two lines read."),
        ]));
        let cfg = config(mock, dir.clone(), false, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("read the notes"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let live = tool_rows(&view_of(&snap, &events));
        let titles: Vec<&str> = live.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            titles,
            ["todo (2 items)", "read notes.txt:2-3", "bash echo summed"]
        );
        assert!(live.iter().all(|r| r.1.is_some() && !r.2), "{live:?}");
        assert_eq!(
            live[1].1.as_ref().unwrap().detail.as_deref(),
            Some("2 of 4 lines")
        );

        // Attached again, the engine's transcript shows them the same way.
        let (again, _rx2) = handle.attach().await.unwrap();
        assert_eq!(tool_rows(&low_view::AppState::new(&again, false)), live);
        handle.send(Op::Shutdown);

        // So does a session resumed from its log.
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let resume = |log: &std::path::Path| {
            let mut cfg = config(
                Arc::new(MockProvider::new([])),
                dir.clone(),
                false,
                PermissionMode::Ask,
            );
            cfg.resume = Some(crate::session::load(log).unwrap());
            spawn(cfg)
        };
        let (resumed, _rx3) = resume(&log).attach().await.unwrap();
        assert_eq!(tool_rows(&low_view::AppState::new(&resumed, false)), live);

        // A log from before summaries were kept still loads: the same titles, and what the
        // results say (whether each call worked).
        let old = dir.join("old.jsonl");
        let lines: Vec<String> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .filter(|l| !l.starts_with(r#"{"t":"tool""#))
            .map(str::to_string)
            .collect();
        assert!(lines.len() < std::fs::read_to_string(&log).unwrap().lines().count());
        std::fs::write(&old, lines.join("\n") + "\n").unwrap();
        let loaded = crate::session::load(&old).unwrap();
        assert!(loaded.items.iter().all(|i| i.shown.tools.is_empty()));
        let (from_old, _rx4) = resume(&old).attach().await.unwrap();
        let rows = tool_rows(&low_view::AppState::new(&from_old, false));
        for (row, was) in rows.iter().zip(&live) {
            assert_eq!(row.0, was.0);
            let summary = row.1.as_ref().unwrap();
            assert!(summary.ok && summary.title == was.0 && summary.detail.is_none());
        }
        assert_eq!(rows.len(), live.len());
    }

    #[tokio::test]
    async fn attaching_while_a_call_waits_shows_the_calls_as_they_run_live() {
        let dir = tmp("midstep");
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("b1", "bash", json!({"command": "touch one.txt"})),
                ("b2", "bash", json!({"command": "touch two.txt"})),
            ]),
            MockReply::text("Both made."),
        ]));
        let handle = spawn(config(mock, dir.clone(), false, PermissionMode::Ask));
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("make two files"));
        let mut events = until(&mut rx, |e| matches!(e, Event::ApprovalRequested(_))).await;
        // Attached while the first call waits: it streams, waiting; the second has no cell.
        let (during, mut rx2) = handle.attach().await.unwrap();
        let mut attached = low_view::AppState::new(&during, false);
        let shown_live = view_of(&snap, &events);
        assert_eq!(tool_rows(&attached), tool_rows(&shown_live));
        assert_eq!(
            tool_rows(&attached),
            [("bash touch one.txt".to_string(), None, true)]
        );
        assert_eq!(attached.phase, low_view::state::Phase::Waiting);
        assert_eq!(attached.pending.len(), 1);
        // From there on both views follow the same events to the same cells.
        let Some(Event::ApprovalRequested(first)) = events.last().cloned() else {
            unreachable!()
        };
        handle.send(Op::Approval {
            request: first.id,
            decision: Decision::AllowOnce,
        });
        events.extend(run_until_finished(&mut rx, &handle, |_| Some(Decision::AllowOnce)).await);
        while let Some(e) = rx2.recv().await {
            let done = matches!(e, Event::TurnFinished { .. });
            attached.apply(&e);
            if done {
                break;
            }
        }
        let live = tool_rows(&view_of(&snap, &events));
        assert_eq!(tool_rows(&attached), live);
        assert_eq!(live.len(), 2);
        // The commands are sh's: cmd on Windows has no `touch`.
        if cfg!(unix) {
            assert!(dir.join("one.txt").exists() && dir.join("two.txt").exists());
        }
    }

    #[tokio::test]
    async fn mentions_attach_files_and_pins_survive_compaction() {
        let dir = tmp("mentions");
        std::fs::write(
            dir.join("main.rs"),
            "fn main() {\n    println!(\"hi\");\n}\n",
        )
        .unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool(
                "e1",
                "edit",
                json!({"path": "main.rs", "old": "hi", "new": "hello"}),
            ),
            MockReply::text("changed"),
            MockReply::text(
                "## Goal\nKeep the greeting change and the pinned rule in mind afterwards.",
            ),
            MockReply::text("ok"),
        ]));
        let handle = spawn(config(
            mock.clone(),
            dir.clone(),
            true,
            PermissionMode::AcceptEdits,
        ));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::Command {
            command: Command::Pin {
                text: "Never touch Cargo.lock".into(),
            },
        });
        handle.send(Op::user("change the greeting in @main.rs:1-3"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        // The edit worked without a separate read: the mention marked the file as read.
        assert!(
            std::fs::read_to_string(dir.join("main.rs"))
                .unwrap()
                .contains("hello")
        );
        {
            let reqs = mock.requests.lock().unwrap();
            let first = serde_json::to_string(&*reqs[0].messages).unwrap();
            assert!(first.contains("<file path=\\\"main.rs\\\">"), "{first}");
            assert!(first.contains("Never touch Cargo.lock"));
        }
        handle.send(Op::Command {
            command: Command::Compact,
        });
        handle.send(Op::user("continue"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let reqs = mock.requests.lock().unwrap();
        let after = serde_json::to_string(&*reqs.last().unwrap().messages).unwrap();
        assert!(after.contains("Pinned notes from the user"), "{after}");
        assert!(after.contains("Never touch Cargo.lock"));
        assert!(after.contains("<summary epoch="));
    }

    #[tokio::test]
    async fn pins_are_listed_by_number_and_follow_pin_and_unpin() {
        let dir = tmp("pins");
        let cfg = config(
            Arc::new(MockProvider::new([MockReply::text("Hi.")])),
            dir.clone(),
            true,
            PermissionMode::Ask,
        );
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert!(snap.pins.is_empty());
        // Said something, so the session is saved and can be resumed.
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let pin = |id, text: &str| low_types::Pin {
            id,
            text: text.into(),
        };
        let pinned = |e: &Event| matches!(e, Event::Pins { .. });
        let last_pins = |events: Vec<Event>| match events.last() {
            Some(Event::Pins { pins }) => pins.clone(),
            other => panic!("not a pin list: {other:?}"),
        };
        for text in ["Always run cargo fmt", "Keep the public API stable"] {
            handle.send(Op::Command {
                command: Command::Pin { text: text.into() },
            });
        }
        assert_eq!(
            last_pins(until(&mut rx, pinned).await),
            [pin(1, "Always run cargo fmt")]
        );
        let both = [
            pin(1, "Always run cargo fmt"),
            pin(2, "Keep the public API stable"),
        ];
        assert_eq!(last_pins(until(&mut rx, pinned).await), both);
        assert_eq!(handle.attach().await.unwrap().0.pins, both);

        // Unpinning renumbers the rest; a number that is not pinned changes nothing.
        handle.send(Op::Command {
            command: Command::Unpin { id: 1 },
        });
        assert_eq!(
            last_pins(until(&mut rx, pinned).await),
            [pin(1, "Keep the public API stable")]
        );
        handle.send(Op::Command {
            command: Command::Unpin { id: 5 },
        });
        let events = until(&mut rx, |e| warning(e).is_some()).await;
        assert!(!events.iter().any(pinned), "{events:?}");
        assert!(
            warning(events.last().unwrap())
                .unwrap()
                .contains("no pin 5")
        );
        handle.send(Op::Shutdown);

        // A resumed session lists the pins it had.
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let resumed = spawn(EngineConfig {
            resume: Some(crate::session::load(&log).unwrap()),
            ..config(
                Arc::new(MockProvider::new([])),
                dir.clone(),
                true,
                PermissionMode::Ask,
            )
        });
        assert_eq!(
            resumed.attach().await.unwrap().0.pins,
            [pin(1, "Keep the public API stable")]
        );
    }

    #[tokio::test]
    async fn a_queued_message_is_taken_back_exactly_and_never_once_sent() {
        let dir = tmp("unqueue");
        let ask = |id: &str, q: &str| MockReply::tool(id, "ask", json!({ "question": q }));
        let mock = Arc::new(MockProvider::new([
            ask("q1", "first?"),
            MockReply::text("first done"),
            ask("q2", "second?"),
            MockReply::text("alpha done"),
            MockReply::text("charlie done"),
        ]));
        let handle = spawn(config(mock.clone(), dir, false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        let asked = |e: &Event| matches!(e, Event::AskRequested(_));
        let question = |events: &[Event]| match events.last() {
            Some(Event::AskRequested(a)) => a.id,
            other => panic!("no question: {other:?}"),
        };
        let listed = |e: &Event| matches!(e, Event::Queued { .. });
        let list = |events: &[Event]| match events.last() {
            Some(Event::Queued { messages }) => messages.clone(),
            other => panic!("no queue: {other:?}"),
        };
        let texts = |l: &[QueuedMessage]| l.iter().map(|m| m.text.clone()).collect::<Vec<_>>();

        // Sent while the turn waits for an answer: each one queues, with its own id.
        handle.send(Op::user("first"));
        let q1 = question(&until(&mut rx, asked).await);
        for text in ["alpha-message", "bravo-message", "charlie-message"] {
            handle.send(Op::user(text));
        }
        let mut lists = Vec::new();
        for _ in 0..3 {
            lists.push(list(&until(&mut rx, listed).await));
        }
        assert_eq!(texts(&lists[0]), ["alpha-message"]);
        let all = lists[2].clone();
        assert_eq!(
            texts(&all),
            ["alpha-message", "bravo-message", "charlie-message"]
        );
        assert!(all[0].id < all[1].id && all[1].id < all[2].id);
        assert_eq!(handle.attach().await.unwrap().0.queued, all);

        // Taking back the middle one leaves the others as they were; an id that is not
        // waiting changes nothing.
        handle.send(Op::Unqueue { id: all[1].id });
        assert_eq!(
            list(&until(&mut rx, listed).await),
            [all[0].clone(), all[2].clone()]
        );
        handle.send(Op::Unqueue { id: QueueId(99) });
        let events = until(&mut rx, |e| warning(e).is_some()).await;
        assert!(!events.iter().any(listed), "{events:?}");

        // The turn ends and the engine takes the first message: from then on it stays sent.
        handle.send(Op::AskAnswer {
            request: q1,
            answer: "yes".into(),
        });
        let events = until(&mut rx, asked).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Queued { messages } if texts(messages) == ["charlie-message"])),
            "{events:?}"
        );
        let q2 = question(&events);
        handle.send(Op::Unqueue { id: all[0].id });
        let events = until(&mut rx, |e| warning(e).is_some()).await;
        assert!(
            warning(events.last().unwrap())
                .unwrap()
                .contains("sent already")
        );
        assert!(!events.iter().any(listed), "{events:?}");
        assert_eq!(
            texts(&handle.attach().await.unwrap().0.queued),
            ["charlie-message"]
        );

        handle.send(Op::AskAnswer {
            request: q2,
            answer: "yes".into(),
        });
        let events = until(
            &mut rx,
            |e| matches!(e, Event::Queued { messages } if messages.is_empty()),
        )
        .await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::TurnFinished { .. }))
        );
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(handle.attach().await.unwrap().0.queued.is_empty());

        // The model saw the first message, then alpha, then charlie, and never bravo.
        let reqs = mock.requests.lock().unwrap();
        let sent = serde_json::to_string(&*reqs.last().unwrap().messages).unwrap();
        let at = |t: &str| {
            sent.find(t)
                .unwrap_or_else(|| panic!("{t} not sent: {sent}"))
        };
        assert!(at("first") < at("alpha-message") && at("alpha-message") < at("charlie-message"));
        assert!(!sent.contains("bravo-message"), "{sent}");
    }

    /// A provider whose `n`th request (from 1) fails with the ChatGPT plan's usage limit.
    struct LimitAt {
        inner: Arc<MockProvider>,
        n: usize,
        calls: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl Provider for LimitAt {
        fn id(&self) -> &str {
            "chatgpt"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::OpenAiResponses
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            Ok(Vec::new())
        }
        async fn stream(
            &self,
            req: low_providers::ChatRequest,
            cancel: low_providers::CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            let n = self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            if n == self.n {
                return Err(ProviderError::Other(format!(
                    "Usage limit reached. Review your plan or app limit in ChatGPT settings: {}",
                    low_types::CHATGPT_USAGE_URL
                )));
            }
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    #[tokio::test]
    async fn after_a_usage_limit_queued_messages_wait_for_the_user() {
        let dir = tmp("limit");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("q1", "ask", json!({ "question": "go on?" })),
            MockReply::text("later done"),
            MockReply::text("again done"),
        ]));
        let provider = Arc::new(LimitAt {
            inner: mock.clone(),
            n: 2,
            calls: Default::default(),
        });
        let handle = spawn(config(provider.clone(), dir, false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("first"));
        let events = until(&mut rx, |e| matches!(e, Event::AskRequested(_))).await;
        let Some(Event::AskRequested(a)) = events.last() else {
            panic!()
        };
        handle.send(Op::user("later-message"));
        until(
            &mut rx,
            |e| matches!(e, Event::Queued { messages } if !messages.is_empty()),
        )
        .await;
        handle.send(Op::AskAnswer {
            request: a.id,
            answer: "yes".into(),
        });
        let events = until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Notice { text, .. } if text.contains("Usage limit"))),
            "{events:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert_eq!(
            provider.calls.load(std::sync::atomic::Ordering::SeqCst),
            2,
            "nothing sent by itself"
        );
        assert_eq!(
            handle.attach().await.unwrap().0.queued.len(),
            1,
            "the message still waits, and can be taken back"
        );

        // The user writes again: the waiting message goes first, then the new one.
        handle.send(Op::user("again-message"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(provider.calls.load(std::sync::atomic::Ordering::SeqCst), 4);
        let reqs = mock.requests.lock().unwrap();
        let sent = serde_json::to_string(&*reqs.last().unwrap().messages).unwrap();
        assert!(sent.find("later-message").unwrap() < sent.find("again-message").unwrap());
    }

    fn template_profile(levels: Vec<ReasoningLevel>, off: bool) -> ThinkingProfile {
        ThinkingProfile {
            style: crate::config::ThinkingStyle::TemplateKwargs,
            levels,
            level_key: "reasoning_effort".into(),
            default: None,
            off: off.then(|| [("enable_thinking".to_string(), json!(false))].into()),
        }
    }

    #[tokio::test]
    async fn the_snapshot_says_which_reasoning_levels_a_template_or_cloud_model_takes() {
        use ReasoningLevel::*;
        let mock = || Arc::new(MockProvider::new([]));
        let mut local = config(mock(), tmp("effort-local"), true, PermissionMode::Ask);
        local.kind = ProviderKind::LlamaServer;
        local.model_ref = ModelRef::new("local", "bonsai-2.5-27b");
        local.thinking = Some(template_profile(vec![Low, Medium, XHigh], true));
        let (snap, _rx) = spawn(local).attach().await.unwrap();
        assert_eq!(
            snap.reasoning_control,
            Some(ReasoningControl {
                adjustable: true,
                levels: vec![Off, Low, Medium, XHigh],
            })
        );

        let mut cloud = config(mock(), tmp("effort-cloud"), true, PermissionMode::Ask);
        cloud.kind = ProviderKind::Anthropic;
        cloud.model = "claude-opus-5-5".into();
        cloud.model_ref = ModelRef::new("anthropic", "claude-opus-5-5");
        let (snap, _rx) = spawn(cloud).attach().await.unwrap();
        assert_eq!(
            snap.reasoning_control,
            Some(ReasoningControl {
                adjustable: true,
                levels: vec![Low, Medium, High, XHigh, Max],
            })
        );
    }

    #[test]
    fn a_chatgpt_plan_model_offers_the_efforts_its_plan_lists() {
        use ReasoningLevel::*;
        let dir = std::env::temp_dir().join(format!("low-plan-efforts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut c = config(
            Arc::new(MockProvider::new([])),
            PathBuf::from("/nowhere"),
            true,
            PermissionMode::Ask,
        );
        c.paths.cache = dir.clone();
        c.kind = ProviderKind::OpenAiResponses;
        let on = |c: &mut EngineConfig, model: &str| {
            c.model = model.into();
            c.model_ref = ModelRef::new("chatgpt", model);
            reasoning_control(c).unwrap().levels
        };
        // No list kept yet: low, medium and high.
        assert_eq!(on(&mut c, "gpt-6.2-sol"), [Low, Medium, High]);
        std::fs::create_dir_all(&dir).unwrap();
        let list = json!({"chatgpt": {"models": [
            {"slug": "gpt-6.2-sol", "supported_reasoning_levels": [
                {"effort": "none"}, {"effort": "low"}, {"effort": "xhigh"}, {"effort": "max"}]},
            {"slug": "gpt-6.1-sol"},
        ]}});
        std::fs::write(dir.join("chatgpt-models.json"), list.to_string()).unwrap();
        assert_eq!(on(&mut c, "gpt-6.2-sol"), [Off, Low, XHigh, Max]);
        assert_eq!(on(&mut c, "gpt-6.1-sol"), [Low, Medium, High]);
        // Another slot's list is not this one's.
        c.model_ref = ModelRef::new("work", "gpt-6.2-sol");
        c.model = "gpt-6.2-sol".into();
        assert_eq!(reasoning_control(&c).unwrap().levels, [Low, Medium, High]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_venice_model_offers_the_efforts_its_list_names() {
        use ReasoningLevel::*;
        let on = |provider: MockProvider, slot: &str| {
            let mut c = config(
                Arc::new(provider),
                PathBuf::from("/nowhere"),
                true,
                PermissionMode::Ask,
            );
            c.kind = ProviderKind::OpenAiCompat;
            c.model = "kimi-k3".into();
            c.model_ref = ModelRef::new(slot, "kimi-k3");
            reasoning_control(&c)
        };
        let kimi = || MockProvider::new([]).with_efforts([Off, Low, High, Max]);
        assert_eq!(
            on(kimi(), "venice"),
            Some(ReasoningControl::levels([Off, Low, High, Max]))
        );
        // Not listed, or its effort cannot be set: no picker.
        assert_eq!(
            on(MockProvider::new([]), "venice"),
            Some(ReasoningControl::fixed())
        );
        // Another server's list is not read.
        assert_eq!(on(kimi(), "lab"), Some(ReasoningControl::fixed()));
    }

    #[test]
    fn reasoning_controls_follow_the_profile_or_the_provider() {
        use crate::config::{ProviderConfig, ProviderType, ThinkingStyle};
        use ReasoningLevel::*;
        let with = |kind, provider: &str, model: &str, thinking: Option<ThinkingProfile>| {
            let mut c = config(
                Arc::new(MockProvider::new([])),
                PathBuf::from("/nowhere"),
                true,
                PermissionMode::Ask,
            );
            c.kind = kind;
            c.model = model.into();
            c.model_ref = ModelRef::new(provider, model);
            c.thinking = thinking;
            c.config.providers.insert(
                "router".into(),
                ProviderConfig {
                    parallel: None,
                    web_search: None,
                    body_encoding: Default::default(),
                    hide: Vec::new(),
                    kind: ProviderType::Openrouter,
                    base_url: None,
                    api_key_env: None,
                    headers: Default::default(),
                    models: Vec::new(),
                },
            );
            c.config.providers.insert(
                "lab".into(),
                ProviderConfig {
                    parallel: None,
                    web_search: None,
                    body_encoding: Default::default(),
                    hide: Vec::new(),
                    kind: ProviderType::OpenaiCompatible,
                    base_url: None,
                    api_key_env: None,
                    headers: Default::default(),
                    models: Vec::new(),
                },
            );
            reasoning_control(&c)
        };
        let fixed = Some(ReasoningControl::fixed());
        let levels = |l: &[ReasoningLevel]| Some(ReasoningControl::levels(l.iter().copied()));
        let llama = ProviderKind::LlamaServer;
        // Local models: what the template's profile can send.
        assert_eq!(
            with(llama, "local", "m", None),
            None,
            "no profile: not known"
        );
        let always = ThinkingProfile {
            style: ThinkingStyle::AlwaysOn,
            ..template_profile(vec![Low], true)
        };
        assert_eq!(with(llama, "local", "m", Some(always)), fixed);
        let on_off = template_profile(Vec::new(), true);
        assert_eq!(with(llama, "local", "m", Some(on_off)), levels(&[Off]));
        let no_off = template_profile(vec![High, Off, Low], false);
        assert_eq!(
            with(llama, "local", "m", Some(no_off)),
            levels(&[Low, High])
        );
        let nothing = template_profile(Vec::new(), false);
        assert_eq!(with(llama, "local", "m", Some(nothing)), fixed);
        assert_eq!(with(ProviderKind::Ollama, "ollama", "qwen3", None), fixed);
        // Cloud models: what LOW sends to their provider.
        let compat = ProviderKind::OpenAiCompat;
        let routed = levels(&[Off, Low, Medium, High]);
        assert_eq!(with(compat, "openrouter", "vendor/m", None), routed);
        assert_eq!(with(compat, "router", "vendor/m", None), routed);
        assert_eq!(with(compat, "lab", "m", None), fixed);
        assert_eq!(with(compat, "direct", "m", None), fixed);
        assert_eq!(with(ProviderKind::OpenAi, "openai", "m", None), fixed);
        let anthropic = ProviderKind::Anthropic;
        assert_eq!(
            with(anthropic, "anthropic", "claude-haiku-5-5", None),
            levels(&[Low, Medium, High, XHigh, Max])
        );
        assert_eq!(with(anthropic, "anthropic", "claude-unknown-9", None), None);
        assert_eq!(with(ProviderKind::Mock, "mock", "m", None), None);
    }

    #[tokio::test]
    async fn allowing_for_the_project_without_a_rule_saves_nothing() {
        let dir = tmp("no-rule");
        let outside = tmp("no-rule-outside");
        // A glob's special characters in its name: no rule can name it.
        std::fs::write(outside.join("far[1].txt"), "far away\n").unwrap();
        let far = outside.join("far[1].txt").display().to_string();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("r1", "read", json!({ "path": far })),
            MockReply::text("done"),
        ]));
        let handle = spawn(config(mock, dir.clone(), false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("read it"));
        let events = run_until_finished(&mut rx, &handle, |r| {
            assert_eq!(r.suggested_rule, None, "nothing to save");
            Some(Decision::AllowProject)
        })
        .await;
        assert!(
            events
                .iter()
                .any(|e| warning(e).is_some_and(|t| t.contains("no rule to save"))),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ToolFinished { summary, .. } if summary.ok))
        );
        assert!(!dir.join(".low").exists());
    }

    #[tokio::test]
    async fn remember_appends_to_low_md() {
        let dir = tmp("remember");
        let mock = Arc::new(MockProvider::new([MockReply::text("noted")]));
        let handle = spawn(config(mock, dir.clone(), true, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::Command {
            command: Command::Remember {
                text: "run cargo fmt before committing".into(),
            },
        });
        handle.send(Op::user("ok"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(
            std::fs::read_to_string(dir.join("LOW.md")).unwrap(),
            "- run cargo fmt before committing\n"
        );
    }

    // The shell tests below run `sh` commands: unix only, like their helpers.
    #[cfg(unix)]
    fn shell(command: &str, add_to_context: bool) -> Op {
        Op::Command {
            command: Command::RunShell {
                command: command.into(),
                add_to_context,
            },
        }
    }

    #[cfg(unix)]
    fn shell_done(e: &Event) -> bool {
        matches!(e, Event::ToolFinished { call, .. } if call.starts_with("user-shell-"))
    }

    #[cfg(unix)]
    fn shell_summary(events: &[Event]) -> ToolSummary {
        match events.last() {
            Some(Event::ToolFinished { summary, .. }) => summary.clone(),
            other => panic!("not a finished call: {other:?}"),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shell_commands_run_and_reach_the_model_only_when_shared() {
        let dir = tmp("shell");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("hello"),
            MockReply::text("I see it"),
        ]));
        let handle = spawn(config(mock.clone(), dir, false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;

        // Read-only, so `ask` mode runs it without asking. Shown like a tool call.
        handle.send(shell("echo private-marker", false));
        let events = until(&mut rx, shell_done).await;
        assert!(matches!(
            &events[0],
            Event::ToolStarted { name, title, .. } if name == "bash" && title == "bash echo private-marker"
        ));
        assert!(events.iter().any(
            |e| matches!(e, Event::ToolOutput { chunk, .. } if chunk.contains("private-marker"))
        ));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ApprovalRequested(_)))
        );
        let summary = shell_summary(&events);
        assert!(summary.ok && summary.tokens == 0, "{summary:?}");
        assert!(
            summary
                .detail
                .as_deref()
                .is_some_and(|d| d.starts_with("exit 0"))
        );

        handle.send(shell("echo shared-marker; false", true));
        let summary = shell_summary(&until(&mut rx, shell_done).await);
        assert!(summary.tokens > 0, "{summary:?}");
        assert!(
            summary
                .detail
                .as_deref()
                .is_some_and(|d| d.starts_with("exit 1"))
        );

        handle.send(Op::user("what did it say?"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let reqs = mock.requests.lock().unwrap();
        assert_eq!(reqs.len(), 2, "running commands sends nothing");
        let first = serde_json::to_string(&*reqs[0].messages).unwrap();
        let second = serde_json::to_string(&*reqs[1].messages).unwrap();
        assert!(
            second.starts_with(first.trim_end_matches(']')),
            "append-only: {second}"
        );
        let last = reqs[1].messages.last().unwrap();
        assert_eq!(last.role, Role::User);
        let note = serde_json::to_string(last).unwrap();
        assert!(note.contains("what did it say?"), "{note}");
        assert!(note.contains("$ echo shared-marker; false"), "{note}");
        assert!(note.contains("shared-marker\\n\\n[exit code 1]"), "{note}");
        assert!(!second.contains("private-marker"), "{second}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn shell_commands_ask_first_in_ask_mode_and_can_be_stopped() {
        let dir = tmp("shell-ask");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("w1", "write", json!({"path": "w.txt", "content": "x\n"})),
            MockReply::text("done"),
        ]));
        let handle = spawn(config(mock, dir.clone(), false, PermissionMode::Ask));
        let (_s, mut rx) = handle.attach().await.unwrap();
        let approval = |events: &[Event]| match events.last() {
            Some(Event::ApprovalRequested(r)) => r.clone(),
            other => panic!("no approval: {other:?}"),
        };
        let asked = |e: &Event| matches!(e, Event::ApprovalRequested(_));

        handle.send(shell("touch made.txt", false));
        let req = approval(&until(&mut rx, asked).await);
        assert_eq!(req.title, "bash touch made.txt");
        assert_eq!(req.call.name, "bash");
        assert_eq!(req.preview_kind, PreviewKind::Command);
        assert_eq!(req.preview.as_deref(), Some("touch made.txt"));
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::Deny { feedback: None },
        });
        let summary = shell_summary(&until(&mut rx, shell_done).await);
        assert_eq!(
            (summary.ok, summary.detail.as_deref()),
            (false, Some("denied"))
        );
        assert!(!dir.join("made.txt").exists());

        handle.send(shell("touch made.txt", false));
        let req = approval(&until(&mut rx, asked).await);
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::AllowOnce,
        });
        assert!(shell_summary(&until(&mut rx, shell_done).await).ok);
        assert!(dir.join("made.txt").exists());

        // Esc stops a long command (the interrupt reaches it once it runs).
        handle.send(shell("sleep 30", false));
        let req = approval(&until(&mut rx, asked).await);
        let started = Instant::now();
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::AllowOnce,
        });
        handle.send(Op::Interrupt);
        let summary = shell_summary(&until(&mut rx, shell_done).await);
        assert_eq!(summary.detail.as_deref(), Some("interrupted"));
        assert!(started.elapsed() < Duration::from_secs(10));

        // Plan mode runs only read-only commands, for the user too.
        handle.send(Op::SetMode {
            mode: PermissionMode::Plan,
        });
        handle.send(shell("touch planned.txt", false));
        let events = until(&mut rx, shell_done).await;
        assert!(
            events
                .iter()
                .any(|e| warning(e).is_some_and(|t| t.contains("was not run")))
        );
        assert_eq!(shell_summary(&events).detail.as_deref(), Some("denied"));
        assert!(!dir.join("planned.txt").exists());

        // Sent during a turn, it waits for the turn to end.
        handle.send(Op::SetMode {
            mode: PermissionMode::Ask,
        });
        handle.send(Op::user("write w.txt"));
        let req = approval(&until(&mut rx, asked).await);
        handle.send(shell("echo after", false));
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::Deny { feedback: None },
        });
        let events = until(&mut rx, shell_done).await;
        let finished = events
            .iter()
            .position(|e| matches!(e, Event::TurnFinished { .. }))
            .expect("the turn ended first");
        let started = events
            .iter()
            .position(
                |e| matches!(e, Event::ToolStarted { call, .. } if call.starts_with("user-shell-")),
            )
            .unwrap();
        assert!(finished < started);
    }

    #[tokio::test]
    async fn renames_are_logged_at_once_and_outlive_the_first_message() {
        let dir = tmp("title");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("hello"),
            MockReply::tool("w1", "write", json!({"path": "b.txt", "content": "new\n"})),
            MockReply::text("ok"),
        ]));
        let cfg = config(mock, dir.clone(), false, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let title = || crate::session::load(&log).unwrap().title();

        // Named before the first message: that message does not name it.
        handle.send(Op::SetTitle {
            title: "Parser fixes".into(),
        });
        handle.send(Op::user("fix the parser"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(title(), "Parser fixes");

        // Renamed while the turn waits for an approval: written before the turn goes on.
        handle.send(Op::user("write b.txt"));
        let asked = until(&mut rx, |e| matches!(e, Event::ApprovalRequested(_))).await;
        let Some(Event::ApprovalRequested(req)) = asked.last() else {
            unreachable!()
        };
        handle.send(Op::SetTitle {
            title: "Parser and b.txt".into(),
        });
        for _ in 0..200 {
            if title() == "Parser and b.txt" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(title(), "Parser and b.txt");
        handle.send(Op::Approval {
            request: req.id,
            decision: Decision::Deny { feedback: None },
        });
        run_until_finished(&mut rx, &handle, |_| None).await;
        let (snap, _rx) = handle.attach().await.unwrap();
        assert_eq!(snap.session.title.as_deref(), Some("Parser and b.txt"));
        handle.send(Op::Shutdown);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_open_in_another_process_is_not_written_to() {
        let dir = tmp("locked");
        let mock = Arc::new(MockProvider::new([MockReply::text("first")]));
        let cfg = config(mock, dir.clone(), true, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        assert!(
            crate::session::lock::lock_path(&log).exists(),
            "locked while open"
        );
        handle.send(Op::Shutdown);
        // The lock goes when the engine stops.
        for _ in 0..100 {
            if !crate::session::lock::lock_path(&log).exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!crate::session::lock::lock_path(&log).exists(), "released");

        // Pretend another live process (pid 1 always exists) has it open.
        std::fs::write(
            crate::session::lock::lock_path(&log),
            r#"{"pid":1,"owner":"terminal"}"#,
        )
        .unwrap();
        let before = std::fs::read_to_string(&log).unwrap();
        let mock2 = Arc::new(MockProvider::new([MockReply::text("second")]));
        let mut cfg2 = config(mock2, dir.clone(), true, PermissionMode::Ask);
        cfg2.resume = Some(crate::session::load(&log).unwrap());
        let h2 = spawn(cfg2);
        let (_snap, mut rx2) = h2.attach().await.unwrap();
        let first = rx2.recv().await.unwrap();
        assert!(
            matches!(&first, Event::Notice { level: Level::Warn, text } if text.contains("already open")),
            "{first:?}"
        );
        h2.send(Op::user("again"));
        run_until_finished(&mut rx2, &h2, |_| None).await;
        h2.send(Op::Shutdown);
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            before,
            "log untouched"
        );
    }

    #[tokio::test]
    async fn sessions_record_rewind_files_and_resume() {
        let dir = tmp("sessions");
        std::fs::write(dir.join("f.txt"), "v0\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("r1", "read", json!({"path": "f.txt"})),
            MockReply::tool(
                "e1",
                "edit",
                json!({"path": "f.txt", "old": "v0", "new": "v1"}),
            ),
            MockReply::text("first done"),
            MockReply::tool(
                "e2",
                "edit",
                json!({"path": "f.txt", "old": "v1", "new": "v2"}),
            ),
            MockReply::text("second done"),
        ]));
        let cfg = config(mock.clone(), dir.clone(), true, PermissionMode::AcceptEdits);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("make it v1"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        handle.send(Op::user("make it v2"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "v2\n");
        // Rewind the second turn: the file goes back to v1 and the turn disappears.
        let second_user = events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::User => Some(i.id),
                _ => None,
            })
            .unwrap();
        handle.send(Op::Rewind {
            to: second_user,
            conversation: true,
            files: true,
        });
        while let Some(e) = rx.recv().await {
            if matches!(e, Event::Rewound { .. }) {
                break;
            }
        }
        assert_eq!(std::fs::read_to_string(dir.join("f.txt")).unwrap(), "v1\n");
        handle.send(Op::Shutdown);

        // Resume from the log.
        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let loaded = crate::session::load(&log).unwrap();
        assert_eq!(loaded.title(), "make it v1");
        assert_eq!(loaded.changes.len(), 1, "only the first edit remains");
        let n_items = loaded.items.len();
        let mock2 = Arc::new(MockProvider::new([MockReply::text("resumed fine")]));
        let mut cfg2 = config(
            mock2.clone(),
            dir.clone(),
            true,
            PermissionMode::AcceptEdits,
        );
        cfg2.resume = Some(loaded);
        let h2 = spawn(cfg2);
        let (snap2, mut rx2) = h2.attach().await.unwrap();
        assert_eq!(snap2.session.id, snap.session.id);
        assert_eq!(snap2.items.len(), n_items);
        h2.send(Op::user("what did we do?"));
        run_until_finished(&mut rx2, &h2, |_| None).await;
        let reqs = mock2.requests.lock().unwrap();
        let sent = serde_json::to_string(&*reqs[0].messages).unwrap();
        assert!(sent.contains("make it v1") && sent.contains("first done"));
        assert!(!sent.contains("make it v2"));
    }

    /// One model reply that makes several tool calls in a row.
    fn calls(list: &[(&str, &str, Value)]) -> MockReply {
        MockReply {
            blocks: list
                .iter()
                .map(|(id, name, input)| ContentBlock::ToolUse {
                    id: (*id).into(),
                    name: (*name).into(),
                    raw: Some(input.to_string()),
                    input: input.clone(),
                })
                .collect(),
            stop: StopReason::ToolUse,
        }
    }

    /// Events up to and including the first one `stop` accepts.
    async fn until(
        rx: &mut mpsc::UnboundedReceiver<Event>,
        stop: impl Fn(&Event) -> bool,
    ) -> Vec<Event> {
        let mut seen = Vec::new();
        loop {
            let e = tokio::time::timeout(Duration::from_secs(20), rx.recv())
                .await
                .expect("timed out waiting for an engine event")
                .expect("the engine stopped");
            let done = stop(&e);
            seen.push(e);
            if done {
                return seen;
            }
        }
    }

    fn row(
        path: &str,
        created: bool,
        added: u32,
        removed: u32,
        edits: u32,
    ) -> low_types::FileChangeSummary {
        // Every change these tests make is one hunk.
        low_types::FileChangeSummary {
            path: path.into(),
            created,
            added,
            removed,
            edits,
            hunks: Some(1),
            ..Default::default()
        }
    }

    fn user_items(events: &[Event]) -> Vec<low_types::ItemId> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::User => Some(i.id),
                _ => None,
            })
            .collect()
    }

    /// The paths of a kind of event, in order.
    fn paths_of(events: &[Event], pick: fn(&Event) -> Option<&String>) -> Vec<String> {
        events.iter().filter_map(pick).cloned().collect()
    }

    fn reverted(e: &Event) -> Option<&String> {
        match e {
            Event::FileReverted { path } => Some(path),
            _ => None,
        }
    }

    fn warning(e: &Event) -> Option<&String> {
        match e {
            Event::Notice {
                level: Level::Warn,
                text,
            } => Some(text),
            _ => None,
        }
    }

    const A0: &str = "one\ntwo\nthree\n";
    /// A byte-order mark, CRLF line ends and no final newline, which a revert must keep.
    const B0: &str = "\u{feff}alpha\r\nbeta\r\ngamma";

    /// A session after a turn that edited three files (one of them twice) and created one.
    struct Edited {
        dir: PathBuf,
        handle: EngineHandle,
        rx: mpsc::UnboundedReceiver<Event>,
        mock: Arc<MockProvider>,
        /// Events of that turn.
        events: Vec<Event>,
        /// `dir/new.txt` as the engine shows it.
        new_txt: String,
    }

    async fn edited(name: &str) -> Edited {
        let dir = tmp(name);
        std::fs::write(dir.join("a.txt"), A0).unwrap();
        std::fs::write(dir.join("b.txt"), B0).unwrap();
        std::fs::write(dir.join("c.txt"), "keep\nold\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let exec = std::fs::Permissions::from_mode(0o755);
            std::fs::set_permissions(dir.join("b.txt"), exec).unwrap();
        }
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("r1", "read", json!({"path": "a.txt"})),
                ("r2", "read", json!({"path": "b.txt"})),
                ("r3", "read", json!({"path": "c.txt"})),
            ]),
            calls(&[
                (
                    "e1",
                    "edit",
                    json!({"path": "a.txt", "old": "two", "new": "TWO\nTWO-AND-A-HALF"}),
                ),
                (
                    "e2",
                    "edit",
                    json!({"path": "b.txt", "old": "beta", "new": "BETA"}),
                ),
                (
                    "w1",
                    "write",
                    json!({"path": "c.txt", "content": "keep\nnew\nmore\n"}),
                ),
                (
                    "w2",
                    "write",
                    json!({"path": "dir/new.txt", "content": "hello\nworld\n"}),
                ),
            ]),
            MockReply::tool(
                "e3",
                "edit",
                json!({"path": "a.txt", "old": "three", "new": "3"}),
            ),
            MockReply::text("done"),
            MockReply::text("ok"),
        ]));
        let handle = spawn(config(
            mock.clone(),
            dir.clone(),
            true,
            PermissionMode::AcceptEdits,
        ));
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert!(snap.changes.is_empty());
        handle.send(Op::user("change things"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let new_txt = tools::display(&tools::resolve(&dir, "dir/new.txt"), &dir);
        Edited {
            dir,
            handle,
            rx,
            mock,
            events,
            new_txt,
        }
    }

    #[tokio::test]
    async fn file_changes_are_counted_from_before_the_session() {
        let s = edited("changes").await;
        let changed: Vec<(String, String, bool, u32, u32)> = s
            .events
            .iter()
            .filter_map(|e| match e {
                Event::FileChanged {
                    path,
                    call,
                    created,
                    added,
                    removed,
                    ..
                } => Some((path.clone(), call.clone(), *created, *added, *removed)),
                _ => None,
            })
            .collect();
        assert_eq!(
            changed,
            vec![
                ("a.txt".into(), "e1".into(), false, 2, 1),
                ("b.txt".into(), "e2".into(), false, 1, 1),
                ("c.txt".into(), "w1".into(), false, 2, 1),
                (s.new_txt.clone(), "w2".into(), true, 2, 0),
                // Counted from before the session, not from the previous edit.
                ("a.txt".into(), "e3".into(), false, 3, 2),
            ]
        );
        let (snap, _) = s.handle.attach().await.unwrap();
        assert_eq!(
            snap.changes,
            vec![
                row("a.txt", false, 3, 2, 2),
                row("b.txt", false, 1, 1, 1),
                row("c.txt", false, 2, 1, 1),
                row(&s.new_txt, true, 2, 0, 1),
            ]
        );
    }

    #[tokio::test]
    async fn reverts_restore_exact_bytes_and_tell_the_model() {
        let Edited {
            dir,
            handle,
            mut rx,
            mock,
            new_txt,
            ..
        } = edited("revert").await;
        // Revert an edited file and the created one; refuse a file the session never
        // changed and one it already reverted.
        handle.send(Op::RevertFile {
            path: "b.txt".into(),
        });
        handle.send(Op::RevertFile {
            path: "dir/new.txt".into(),
        });
        handle.send(Op::RevertFile {
            path: "never.txt".into(),
        });
        handle.send(Op::RevertFile {
            path: dir.join("b.txt").display().to_string(),
        });
        let events = until(&mut rx, |e| warning(e).is_some_and(|t| t.contains("b.txt"))).await;
        assert_eq!(
            paths_of(&events, reverted),
            vec!["b.txt".into(), new_txt.clone()]
        );
        let warnings = paths_of(&events, warning);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("never.txt"), "{warnings:?}");
        assert!(!dir.join("never.txt").exists());
        assert_eq!(
            std::fs::read(dir.join("b.txt")).unwrap(),
            B0.as_bytes(),
            "byte for byte"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("b.txt")).unwrap().permissions();
            assert_eq!(mode.mode() & 0o777, 0o755, "permissions kept");
        }
        assert!(
            !dir.join("dir").join("new.txt").exists(),
            "created file deleted"
        );
        let (snap, _) = handle.attach().await.unwrap();
        assert_eq!(
            snap.changes,
            vec![row("a.txt", false, 3, 2, 2), row("c.txt", false, 2, 1, 1)]
        );

        // The model hears about both reverts with the next message, and nothing else.
        handle.send(Op::user("next"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let reqs = mock.requests.lock().unwrap();
        let sent = reqs.last().unwrap().messages.last().unwrap().text();
        assert!(
            sent.contains("The user reverted b.txt to its state before your changes"),
            "{sent}"
        );
        assert!(
            sent.contains(&format!(
                "The user reverted {new_txt} to its state before your changes"
            )),
            "{sent}"
        );
        assert!(!sent.contains("never.txt"), "{sent}");
    }

    #[tokio::test]
    async fn diffs_run_from_before_the_session_and_match_similar() {
        let Edited {
            dir,
            handle,
            mut rx,
            new_txt,
            ..
        } = edited("diff").await;
        handle.send(Op::FileDiff {
            path: "a.txt".into(),
        });
        handle.send(Op::FileDiff {
            path: "dir/new.txt".into(),
        });
        let events = until(
            &mut rx,
            |e| matches!(e, Event::Diff { path, .. } if *path == new_txt),
        )
        .await;
        let diffs: Vec<(String, String)> = events
            .iter()
            .filter_map(|e| match e {
                Event::Diff { path, unified, .. } => Some((path.clone(), unified.clone())),
                _ => None,
            })
            .collect();
        let a_now = std::fs::read_to_string(dir.join("a.txt")).unwrap();
        assert_eq!(a_now, "one\nTWO\nTWO-AND-A-HALF\n3\n");
        let expected = similar::TextDiff::from_lines(A0, a_now.as_str())
            .unified_diff()
            .context_radius(3)
            .header("a/a.txt", "b/a.txt")
            .to_string();
        assert_eq!(
            diffs,
            vec![
                ("a.txt".into(), expected),
                (
                    new_txt.clone(),
                    format!("--- /dev/null\n+++ b/{new_txt}\n@@ -0,0 +1,2 @@\n+hello\n+world\n")
                ),
            ]
        );

        // A file the session no longer counts as changed, or never changed, is refused.
        handle.send(Op::RevertFile {
            path: "c.txt".into(),
        });
        handle.send(Op::FileDiff {
            path: "c.txt".into(),
        });
        handle.send(Op::FileDiff {
            path: "never.txt".into(),
        });
        let events = until(&mut rx, |e| {
            warning(e).is_some_and(|t| t.contains("never.txt"))
        })
        .await;
        let warnings = paths_of(&events, warning);
        assert_eq!(warnings.len(), 2, "{warnings:?}");
        assert!(warnings[0].contains("c.txt"), "{warnings:?}");
        assert!(!events.iter().any(|e| matches!(e, Event::Diff { .. })));
    }

    #[tokio::test]
    async fn a_revert_survives_resume_and_a_rewind_can_undo_it() {
        let dir = tmp("revert-resume");
        std::fs::write(dir.join("a.txt"), "a0\n").unwrap();
        std::fs::write(dir.join("b.txt"), "b0\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("r1", "read", json!({"path": "a.txt"})),
                ("r2", "read", json!({"path": "b.txt"})),
                (
                    "e1",
                    "edit",
                    json!({"path": "a.txt", "old": "a0", "new": "a1"}),
                ),
            ]),
            MockReply::text("first done"),
            MockReply::tool(
                "e2",
                "edit",
                json!({"path": "b.txt", "old": "b0", "new": "b1"}),
            ),
            MockReply::text("second done"),
        ]));
        let cfg = config(mock, dir.clone(), true, PermissionMode::AcceptEdits);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("change a"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        handle.send(Op::user("change b"));
        let second = user_items(&run_until_finished(&mut rx, &handle, |_| None).await)[0];
        handle.send(Op::RevertFile {
            path: "a.txt".into(),
        });
        until(&mut rx, |e| reverted(e).is_some()).await;
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a0\n");
        handle.send(Op::Shutdown);

        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let loaded = crate::session::load(&log).unwrap();
        assert_eq!(
            loaded.changes.iter().map(|c| c.revert).collect::<Vec<_>>(),
            vec![false, false, true]
        );
        let mock2 = Arc::new(MockProvider::new([MockReply::text("resumed")]));
        let mut cfg2 = config(mock2, dir.clone(), true, PermissionMode::AcceptEdits);
        cfg2.resume = Some(loaded);
        let h2 = spawn(cfg2);
        let (snap2, mut rx2) = h2.attach().await.unwrap();
        assert_eq!(snap2.changes, vec![row("b.txt", false, 1, 1, 1)]);
        h2.send(Op::RevertFile {
            path: "a.txt".into(),
        });
        let events = until(&mut rx2, |e| warning(e).is_some()).await;
        assert!(
            warning(events.last().unwrap()).unwrap().contains("a.txt"),
            "{events:?}"
        );

        // Rewinding to the start of the second turn goes back to how things were then: the
        // revert came later, so `a` gets the model's edit back and `b` loses its edit.
        h2.send(Op::RewindPreview { to: second });
        let events = until(&mut rx2, |e| matches!(e, Event::RewindPreview { .. })).await;
        let Some(Event::RewindPreview { to, files, .. }) = events.last() else {
            unreachable!()
        };
        assert_eq!(*to, second);
        assert_eq!(
            files,
            &vec![row("b.txt", false, 1, 1, 1), row("a.txt", false, 1, 1, 0)]
        );
        h2.send(Op::Rewind {
            to: second,
            conversation: true,
            files: true,
        });
        let events = until(&mut rx2, |e| matches!(e, Event::Rewound { .. })).await;
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a1\n");
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b0\n");
        let lists: Vec<&Vec<low_types::FileChangeSummary>> = events
            .iter()
            .filter_map(|e| match e {
                Event::Changes { files } => Some(files),
                _ => None,
            })
            .collect();
        assert_eq!(lists, vec![&vec![row("a.txt", false, 1, 1, 1)]]);
    }

    #[tokio::test]
    async fn the_rewind_preview_lists_exactly_the_files_a_rewind_changes() {
        let dir = tmp("preview");
        for (name, body) in [("a.txt", "a0\n"), ("b.txt", "b0\n"), ("c.txt", "c0\n")] {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("r1", "read", json!({"path": "a.txt"})),
                ("r2", "read", json!({"path": "b.txt"})),
                ("r3", "read", json!({"path": "c.txt"})),
                (
                    "e1",
                    "edit",
                    json!({"path": "a.txt", "old": "a0", "new": "a1"}),
                ),
            ]),
            MockReply::text("first done"),
            calls(&[
                (
                    "e2",
                    "edit",
                    json!({"path": "b.txt", "old": "b0", "new": "b1"}),
                ),
                ("w1", "write", json!({"path": "n.txt", "content": "n\n"})),
                (
                    "e3",
                    "edit",
                    json!({"path": "c.txt", "old": "c0", "new": "c1"}),
                ),
            ]),
            MockReply::text("second done"),
        ]));
        let handle = spawn(config(mock, dir.clone(), true, PermissionMode::AcceptEdits));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("first"));
        let first_turn = run_until_finished(&mut rx, &handle, |_| None).await;
        let first = user_items(&first_turn)[0];
        handle.send(Op::user("second"));
        let second = user_items(&run_until_finished(&mut rx, &handle, |_| None).await)[0];
        // `c` is back as it was at the second checkpoint, so rewinding there leaves it alone.
        handle.send(Op::RevertFile {
            path: "c.txt".into(),
        });
        let not_a_checkpoint = first_turn
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::Assistant => Some(i.id),
                _ => None,
            })
            .unwrap();
        for to in [second, first, not_a_checkpoint] {
            handle.send(Op::RewindPreview { to });
        }
        let events = until(
            &mut rx,
            |e| matches!(e, Event::RewindPreview { to, .. } if *to == not_a_checkpoint),
        )
        .await;
        let previews: Vec<(low_types::ItemId, Vec<low_types::FileChangeSummary>)> = events
            .iter()
            .filter_map(|e| match e {
                Event::RewindPreview { to, files, .. } => Some((*to, files.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            previews,
            vec![
                (
                    second,
                    vec![row("b.txt", false, 1, 1, 1), row("n.txt", true, 1, 0, 1)]
                ),
                (
                    first,
                    vec![
                        row("a.txt", false, 1, 1, 1),
                        row("b.txt", false, 1, 1, 1),
                        row("n.txt", true, 1, 0, 1),
                    ]
                ),
                (not_a_checkpoint, Vec::new()),
            ]
        );

        let names = ["a.txt", "b.txt", "c.txt", "n.txt"];
        let state = || -> Vec<Option<Vec<u8>>> {
            names
                .iter()
                .map(|n| std::fs::read(dir.join(n)).ok())
                .collect()
        };
        let before = state();
        handle.send(Op::Rewind {
            to: second,
            conversation: true,
            files: true,
        });
        until(&mut rx, |e| matches!(e, Event::Rewound { .. })).await;
        let after = state();
        let changed: Vec<String> = names
            .iter()
            .zip(before.iter().zip(&after))
            .filter(|(_, (b, a))| b != a)
            .map(|(n, _)| n.to_string())
            .collect();
        let previewed: Vec<String> = previews[0].1.iter().map(|f| f.path.clone()).collect();
        assert_eq!(changed, previewed);
        assert_eq!(after[3], None, "the created file is gone");
    }

    #[tokio::test]
    async fn file_questions_are_answered_mid_turn_but_a_revert_waits_for_the_turn() {
        let dir = tmp("mid-turn");
        std::fs::write(dir.join("a.txt"), "a0\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("r1", "read", json!({"path": "a.txt"})),
                (
                    "e1",
                    "edit",
                    json!({"path": "a.txt", "old": "a0", "new": "a1"}),
                ),
                ("q1", "ask", json!({"question": "carry on?"})),
            ]),
            MockReply::text("finished"),
        ]));
        let handle = spawn(config(
            mock,
            dir.clone(),
            false,
            PermissionMode::AcceptEdits,
        ));
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        let events = until(&mut rx, |e| matches!(e, Event::AskRequested(_))).await;
        let first = user_items(&events)[0];
        let Some(Event::AskRequested(ask)) = events.last() else {
            unreachable!()
        };
        let ask = ask.id;
        handle.send(Op::RevertFile {
            path: "a.txt".into(),
        });
        handle.send(Op::FileDiff {
            path: "a.txt".into(),
        });
        handle.send(Op::RewindPreview { to: first });
        let events = until(&mut rx, |e| matches!(e, Event::RewindPreview { .. })).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Diff { unified, .. } if unified.contains("+a1")))
        );
        assert!(
            paths_of(&events, reverted).is_empty(),
            "not during the turn"
        );
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a1\n");

        handle.send(Op::AskAnswer {
            request: ask,
            answer: "yes".into(),
        });
        let events = until(&mut rx, |e| reverted(e).is_some()).await;
        let finished = events
            .iter()
            .position(|e| matches!(e, Event::TurnFinished { .. }))
            .expect("the turn finished first");
        assert!(finished < events.len() - 1);
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "a0\n");
    }

    #[tokio::test]
    async fn a_files_only_rewind_is_logged_told_to_the_model_and_survives_resume() {
        let dir = tmp("files-rewind");
        for n in ["a", "b", "c", "d"] {
            std::fs::write(dir.join(format!("{n}.txt")), format!("{n}0\n")).unwrap();
        }
        let edit = |id: &str, n: &str| {
            MockReply::tool(
                id,
                "edit",
                json!({"path": format!("{n}.txt"), "old": format!("{n}0"), "new": format!("{n}1")}),
            )
        };
        let mock = Arc::new(MockProvider::new([
            calls(&[
                ("r1", "read", json!({"path": "a.txt"})),
                ("r2", "read", json!({"path": "b.txt"})),
                ("r3", "read", json!({"path": "c.txt"})),
                ("r4", "read", json!({"path": "d.txt"})),
            ]),
            edit("e1", "a"),
            MockReply::text("one"),
            edit("e2", "b"),
            MockReply::text("two"),
            edit("e3", "c"),
            MockReply::text("three"),
            edit("e4", "d"),
            MockReply::text("four"),
        ]));
        let cfg = config(mock.clone(), dir.clone(), true, PermissionMode::AcceptEdits);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let mut turns = Vec::new();
        for text in ["one", "two", "three"] {
            handle.send(Op::user(text));
            turns.push(user_items(&run_until_finished(&mut rx, &handle, |_| None).await)[0]);
        }
        let (second, third) = (turns[1], turns[2]);

        // Put the files back as they were at the second turn, keeping the conversation.
        handle.send(Op::Rewind {
            to: second,
            conversation: false,
            files: true,
        });
        let events = until(&mut rx, |e| matches!(e, Event::Changes { .. })).await;
        assert!(!events.iter().any(|e| matches!(e, Event::Rewound { .. })));
        assert_eq!(
            events.last(),
            Some(&Event::Changes {
                files: vec![row("a.txt", false, 1, 1, 1)]
            })
        );
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b0\n");
        assert_eq!(std::fs::read_to_string(dir.join("c.txt")).unwrap(), "c0\n");

        handle.send(Op::user("four"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        {
            let reqs = mock.requests.lock().unwrap();
            let sent = reqs[reqs.len() - 2].messages.last().unwrap().text();
            assert!(
                sent.contains("The user rewound these files to an earlier state, undoing your later changes to them: b.txt, c.txt."),
                "{sent}"
            );
        }
        // The third turn's files are gone, so rewinding to it now undoes only what came
        // after the rewind.
        handle.send(Op::RewindPreview { to: third });
        let events = until(&mut rx, |e| matches!(e, Event::RewindPreview { .. })).await;
        let expected = Event::RewindPreview {
            to: third,
            files: vec![row("d.txt", false, 1, 1, 1)],
            notes: Vec::new(),
        };
        assert_eq!(events.last(), Some(&expected));
        handle.send(Op::Shutdown);

        let log = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(format!("{}.jsonl", snap.session.id.0));
        let loaded = crate::session::load(&log).unwrap();
        assert_eq!(
            loaded
                .items
                .iter()
                .filter(|i| i.origin == low_types::Origin::User)
                .count(),
            4
        );
        let counts: Vec<usize> = loaded.checkpoints.iter().map(|c| c.1).collect();
        assert_eq!(counts, vec![0, 1, 1, 1]);
        let h2 = spawn(EngineConfig {
            resume: Some(loaded),
            ..config(
                Arc::new(MockProvider::new([])),
                dir.clone(),
                true,
                PermissionMode::AcceptEdits,
            )
        });
        let (snap2, mut rx2) = h2.attach().await.unwrap();
        assert_eq!(
            snap2.changes,
            vec![row("a.txt", false, 1, 1, 1), row("d.txt", false, 1, 1, 1)]
        );
        h2.send(Op::RewindPreview { to: third });
        let events = until(&mut rx2, |e| matches!(e, Event::RewindPreview { .. })).await;
        assert_eq!(events.last(), Some(&expected));
    }

    /// A [`ModelSource`] for tests: its first `ready` reports `progress`, then each answers
    /// `outcome` (or waits for its cancel, when `hold`); `switch` hands out the swaps it holds.
    struct FakeSource {
        progress: Mutex<Vec<ServerEvent>>,
        outcome: Mutex<Result<Option<ModelFacts>, String>>,
        hold: bool,
        readies: Mutex<Vec<(ModelRef, CancellationToken)>>,
        swaps: Vec<ModelSwap>,
        switch_error: Option<String>,
        /// What `problem` says of any failed `ready`.
        problem: Option<SessionProblem>,
        /// What `stopped_on_purpose` says.
        on_purpose: std::sync::atomic::AtomicBool,
    }

    impl FakeSource {
        fn new(outcome: Result<Option<ModelFacts>, String>) -> Self {
            Self {
                progress: Mutex::new(Vec::new()),
                outcome: Mutex::new(outcome),
                hold: false,
                readies: Mutex::new(Vec::new()),
                swaps: Vec::new(),
                switch_error: None,
                problem: None,
                on_purpose: Default::default(),
            }
        }

        fn cloud() -> Self {
            Self::new(Ok(None))
        }

        fn with_swap(mut self, swap: ModelSwap) -> Self {
            self.swaps.push(swap);
            self
        }

        fn readied(&self) -> Vec<ModelRef> {
            self.readies
                .lock()
                .unwrap()
                .iter()
                .map(|r| r.0.clone())
                .collect()
        }
    }

    #[async_trait::async_trait]
    impl ModelSource for FakeSource {
        async fn ready(
            &self,
            model: &ModelRef,
            progress: &(dyn Fn(ServerEvent) + Send + Sync),
            cancel: &CancellationToken,
        ) -> Result<Option<ModelFacts>, String> {
            self.readies
                .lock()
                .unwrap()
                .push((model.clone(), cancel.clone()));
            let events = std::mem::take(&mut *self.progress.lock().unwrap());
            for e in events {
                progress(e);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            if self.hold {
                cancel.cancelled().await;
                return Err("gave up waiting".into());
            }
            self.outcome.lock().unwrap().clone()
        }

        async fn switch(&self, _from: &ModelRef, to: &ModelRef) -> Result<ModelSwap, String> {
            if let Some(e) = &self.switch_error {
                return Err(e.clone());
            }
            self.swaps
                .iter()
                .find(|s| s.model_ref == *to)
                .cloned()
                .ok_or_else(|| format!("{to} is not known"))
        }

        fn problem(&self, _model: &ModelRef, _error: &str) -> Option<SessionProblem> {
            self.problem.clone()
        }

        fn stopped_on_purpose(&self, _model: &ModelRef) -> bool {
            self.on_purpose.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    fn swap_to(provider: Arc<dyn Provider>, to: ModelRef, kind: ProviderKind) -> ModelSwap {
        ModelSwap {
            provider,
            model: to.model.clone(),
            model_ref: to,
            kind,
            window: 32_768,
            thinking: None,
            sampling: SamplingProfiles::default(),
            read_tps: Some(1000.0),
            strict_history: false,
            server: None,
            pricing: None,
        }
    }

    fn with_source(cfg: EngineConfig, source: &Arc<FakeSource>) -> EngineHandle {
        let models: Arc<dyn ModelSource> = source.clone();
        spawn_with(
            cfg,
            Extras {
                models: Some(models),
                local_events: None,
                ..Extras::default()
            },
        )
    }

    /// A [`MockProvider`] that takes `pause` over each block of its replies.
    struct Paced {
        inner: MockProvider,
        pause: Duration,
    }

    #[async_trait::async_trait]
    impl Provider for Paced {
        fn id(&self) -> &str {
            self.inner.id()
        }

        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }

        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.inner.list_models().await
        }

        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            let pause = self.pause;
            let events = self.inner.stream(req, cancel).await?;
            Ok(Box::pin(events.then(move |ev| async move {
                if matches!(ev, Ok(StreamEvent::BlockStop { .. })) {
                    tokio::time::sleep(pause).await;
                }
                ev
            })))
        }

        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    fn sent(mock: &MockProvider, i: usize) -> String {
        serde_json::to_string(&*mock.requests.lock().unwrap()[i].messages).unwrap()
    }

    fn switched(e: &Event) -> bool {
        matches!(e, Event::Notice { level: Level::Info, text } if text.starts_with("Switched to"))
    }

    fn session_log(paths: &Paths, cwd: &std::path::Path, snap: &Snapshot) -> PathBuf {
        paths
            .sessions_dir()
            .join(project_key(cwd))
            .join(format!("{}.jsonl", snap.session.id.0))
    }

    #[tokio::test]
    async fn a_switch_to_a_model_of_the_same_kind_keeps_the_conversation_and_is_resumed_on() {
        let dir = tmp("switch-keep");
        let a = Arc::new(MockProvider::new([MockReply::text("first answer")]));
        let b = Arc::new(MockProvider::new([MockReply::text("second answer")]));
        let other = ModelRef::new("mock", "other-model");
        let source = Arc::new(FakeSource::cloud().with_swap(swap_to(
            b.clone(),
            other.clone(),
            ProviderKind::Mock,
        )));
        let cfg = config(a.clone(), dir.clone(), true, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = with_source(cfg, &source);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        run_until_finished(&mut rx, &handle, |_| None).await;

        handle.send(Op::SetModel {
            model: other.clone(),
        });
        let events = until(&mut rx, switched).await;
        assert!(events.contains(&Event::ModelChanged {
            agents_off: None,
            inputs: Some(b.input_limits(&other.model, None)),
            model: other.clone(),
            reasoning_control: None,
            place: None,
            billing: Some(low_types::Billing::Local),
            price: None,
            vision: None,
        }));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::EpochStarted { .. }))
        );
        assert!(events.iter().any(|e| matches!(e, Event::Context(_))));
        assert_eq!(handle.attach().await.unwrap().0.model, other);

        handle.send(Op::user("and now?"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(a.request_count(), 1);
        assert_eq!(b.request_count(), 1);
        assert_eq!(b.requests.lock().unwrap()[0].model, "other-model");
        let next = sent(&b, 0);
        // The whole conversation, as the first model had it, then the new message.
        assert!(
            next.starts_with(sent(&a, 0).trim_end_matches(']')),
            "{next}"
        );
        assert!(next.contains("first answer") && next.contains("and now?"));

        handle.send(Op::Shutdown);
        let loaded = crate::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        assert_eq!(loaded.model, "mock/other-model");
    }

    #[tokio::test]
    async fn a_switch_to_another_kind_starts_an_epoch_with_what_it_carries_over() {
        let dir = tmp("switch-carry");
        let a = Arc::new(MockProvider::new([MockReply::text("The parser is small.")]));
        let b = Arc::new(MockProvider::new([MockReply::text("Il est petit.")]));
        let plan = ModelRef::new("chatgpt", "gpt-5.1");
        let source = Arc::new(FakeSource::cloud().with_swap(swap_to(
            b.clone(),
            plan.clone(),
            ProviderKind::OpenAiResponses,
        )));
        let handle = with_source(config(a.clone(), dir, true, PermissionMode::Ask), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::Command {
            command: Command::Pin {
                text: "answer in French".into(),
            },
        });
        handle.send(Op::user("explain the parser"));
        run_until_finished(&mut rx, &handle, |_| None).await;

        handle.send(Op::SetModel {
            model: plan.clone(),
        });
        let events = until(&mut rx, switched).await;
        let changed = events
            .iter()
            .position(|e| {
                *e == Event::ModelChanged {
                    agents_off: None,
                    inputs: Some(b.input_limits(&plan.model, None)),
                    model: plan.clone(),
                    // The ChatGPT plan's efforts, for the picker.
                    reasoning_control: Some(ReasoningControl::levels([
                        ReasoningLevel::Low,
                        ReasoningLevel::Medium,
                        ReasoningLevel::High,
                    ])),
                    place: Some(low_types::ModelPlace::Cloud),
                    billing: Some(low_types::Billing::Plan),
                    price: None,
                    vision: None,
                }
            })
            .unwrap();
        let epoch = events
            .iter()
            .position(|e| {
                matches!(
                    e,
                    Event::EpochStarted {
                        reason: EpochReason::ModelChange,
                        ..
                    }
                )
            })
            .unwrap();
        assert!(changed < epoch);
        let Some(Event::Notice { text, .. }) = events.last() else {
            unreachable!()
        };
        assert!(
            text.contains("starts over with your pins and the last 2 messages"),
            "{text}"
        );

        handle.send(Op::user("and in French?"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let reqs = b.requests.lock().unwrap();
        let carried = reqs[0].messages[0].text();
        assert!(carried.contains("answer in French"), "{carried}");
        assert!(carried.contains("[user] explain the parser"), "{carried}");
        assert!(
            carried.contains("[assistant] The parser is small."),
            "{carried}"
        );
        assert!(carried.contains("from mock/mock-model"), "{carried}");
        assert_eq!(reqs[0].messages.len(), 2);
        assert_eq!(reqs[0].messages[1].text(), "and in French?");
    }

    #[tokio::test]
    async fn a_failed_switch_says_why_and_changes_nothing() {
        let dir = tmp("switch-fail");
        let a = Arc::new(MockProvider::new([MockReply::text("still here")]));
        let mut source = FakeSource::cloud();
        source.switch_error = Some("no key for openai".into());
        let source = Arc::new(source);
        let handle = with_source(config(a.clone(), dir, true, PermissionMode::Ask), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::SetModel {
            model: ModelRef::new("openai", "gpt-5"),
        });
        let events = until(&mut rx, |e| matches!(e, Event::Notice { .. })).await;
        assert_eq!(
            events,
            [Event::Notice {
                level: Level::Error,
                text: "cannot switch to openai/gpt-5: no key for openai".into()
            }]
        );
        let snap = handle.attach().await.unwrap().0;
        assert_eq!(snap.model, ModelRef::new("mock", "mock-model"));
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(a.request_count(), 1);
    }

    #[tokio::test]
    async fn a_switch_sent_during_a_turn_applies_after_it() {
        let dir = tmp("switch-later");
        let a = Arc::new(Paced {
            inner: MockProvider::new([MockReply::text("slow answer")]),
            pause: Duration::from_millis(150),
        });
        let b = Arc::new(MockProvider::new([MockReply::text("from b")]));
        let other = ModelRef::new("mock", "other-model");
        let source = Arc::new(FakeSource::cloud().with_swap(swap_to(
            b.clone(),
            other.clone(),
            ProviderKind::Mock,
        )));
        let handle = with_source(config(a.clone(), dir, true, PermissionMode::Ask), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        until(&mut rx, |e| matches!(e, Event::BlockStart { .. })).await;
        handle.send(Op::SetModel {
            model: other.clone(),
        });
        let events = until(&mut rx, switched).await;
        let finished = events
            .iter()
            .position(|e| matches!(e, Event::TurnFinished { .. }))
            .unwrap();
        let changed = events
            .iter()
            .position(|e| {
                *e == Event::ModelChanged {
                    agents_off: None,
                    inputs: Some(b.input_limits(&other.model, None)),
                    model: other.clone(),
                    reasoning_control: None,
                    place: None,
                    billing: Some(low_types::Billing::Local),
                    price: None,
                    vision: None,
                }
            })
            .unwrap();
        assert!(finished < changed, "{events:?}");
        assert_eq!(a.inner.request_count(), 1);
        handle.send(Op::user("again"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(b.request_count(), 1);
        assert_eq!(a.inner.request_count(), 1);
    }

    fn local_config(provider: Arc<dyn Provider>, cwd: PathBuf, model: &str) -> EngineConfig {
        let mut cfg = config(provider, cwd, true, PermissionMode::Ask);
        cfg.model = model.into();
        cfg.model_ref = ModelRef::new("local", model);
        cfg.kind = ProviderKind::LlamaServer;
        cfg.read_tps = Some(100.0);
        cfg
    }

    fn facts(window: u32, port: u16, model: &str) -> ModelFacts {
        ModelFacts {
            window,
            read_tps: None,
            server: Some(ServerStatus {
                model: model.into(),
                port,
                ctx: window,
                ready: true,
            }),
            thinking: None,
        }
    }

    #[tokio::test]
    async fn switching_between_local_models_is_priced_and_the_new_one_loads_on_the_next_turn() {
        let dir = tmp("switch-local");
        let a = Arc::new(MockProvider::new([MockReply::text("qwen answers")]));
        let b = Arc::new(MockProvider::new([MockReply::text("granite answers")]));
        let granite = ModelRef::new("local", "granite-4.2-3b");
        let mut swap = swap_to(b.clone(), granite.clone(), ProviderKind::LlamaServer);
        swap.read_tps = Some(100.0);
        let source = Arc::new(
            FakeSource::new(Ok(Some(facts(32_768, 8081, "granite-4.2-3b")))).with_swap(swap),
        );
        let mut cfg = local_config(a.clone(), dir, "qwen3-4b");
        cfg.server = Some(ServerStatus {
            model: "qwen3-4b".into(),
            port: 8080,
            ctx: 32_768,
            ready: true,
        });
        let handle = with_source(cfg, &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        run_until_finished(&mut rx, &handle, |_| None).await;

        handle.send(Op::SetModel {
            model: granite.clone(),
        });
        let events = until(&mut rx, switched).await;
        let Some(Event::Notice { text, .. }) = events.last() else {
            unreachable!()
        };
        assert!(
            text.starts_with(
                "Switched to granite-4.2-3b. It loads on your next message and re-reads "
            ) && text.contains(" tokens, about ")
                && text.ends_with(" s."),
            "{text}"
        );
        // The old model's server is not this session's any more.
        assert_eq!(handle.attach().await.unwrap().0.server, None);

        handle.send(Op::user("and you?"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(
            source.readied().last(),
            Some(&granite),
            "the new model is readied before its first request"
        );
        assert!(sent(&b, 0).contains("qwen answers"));
        let snap = handle.attach().await.unwrap().0;
        assert_eq!(snap.server.map(|s| s.port), Some(8081));
    }

    #[tokio::test]
    async fn a_turn_readies_the_model_first_and_shows_its_progress_in_order() {
        let dir = tmp("ready-order");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("loaded and answering"),
            MockReply::text("again"),
        ]));
        let source = FakeSource::new(Ok(Some(facts(32_768, 8080, "granite-4.2-3b"))));
        *source.progress.lock().unwrap() = vec![
            ServerEvent::Loading {
                model: "granite-4.2-3b".into(),
            },
            ServerEvent::Projection {
                needed_mib: 3000,
                free_mib: 9000,
            },
            ServerEvent::Ready {
                ctx: 32_768,
                port: 8080,
            },
        ];
        let source = Arc::new(source);
        let mut cfg = local_config(mock.clone(), dir, "granite-4.2-3b");
        cfg.window = 8192;
        let handle = with_source(cfg, &source);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.meter.window, 8192);
        handle.send(Op::user("hello"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let server: Vec<&ServerEvent> = events
            .iter()
            .filter_map(|e| match e {
                Event::Server(s) => Some(s),
                _ => None,
            })
            .collect();
        assert!(
            matches!(
                server[..],
                [
                    ServerEvent::Loading { .. },
                    ServerEvent::Projection { .. },
                    ServerEvent::Ready { port: 8080, .. }
                ]
            ),
            "{server:?}"
        );
        // The real window is known before anything is asked of the model.
        let ready = events
            .iter()
            .position(|e| matches!(e, Event::Server(ServerEvent::Ready { .. })))
            .unwrap();
        let window = events
            .iter()
            .position(|e| matches!(e, Event::Context(m) if m.window == 32_768))
            .unwrap();
        let answer = events
            .iter()
            .position(|e| matches!(e, Event::BlockStart { .. }))
            .unwrap();
        assert!(ready < window && window < answer, "{events:?}");
        let snap = handle.attach().await.unwrap().0;
        assert_eq!(
            snap.server.as_ref().map(|s| (s.port, s.ready)),
            Some((8080, true))
        );
        assert_eq!(snap.meter.window, 32_768);

        // Ready already: the next turn says nothing of the server.
        handle.send(Op::user("again"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(!events.iter().any(|e| matches!(e, Event::Server(_))));
        assert_eq!(source.readied().len(), 2);
    }

    #[tokio::test]
    async fn an_interrupt_while_the_model_loads_ends_the_turn_and_only_stops_waiting() {
        let dir = tmp("ready-cancel");
        let mock = Arc::new(MockProvider::new([]));
        let mut source = FakeSource::new(Ok(None));
        source.hold = true;
        *source.progress.lock().unwrap() = vec![ServerEvent::Loading {
            model: "granite-4.2-3b".into(),
        }];
        let source = Arc::new(source);
        let handle = with_source(local_config(mock.clone(), dir, "granite-4.2-3b"), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        until(&mut rx, |e| {
            matches!(e, Event::Server(ServerEvent::Loading { .. }))
        })
        .await;
        // A frontend can still attach while it loads.
        let (snap, _) = handle.attach().await.unwrap();
        assert!(snap.busy);
        handle.send(Op::Interrupt);
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished {
                reason: StopReason::Interrupted,
                ..
            })
        ));
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::Server(ServerEvent::Exited { .. })))
        );
        assert!(source.readies.lock().unwrap()[0].1.is_cancelled());
        assert_eq!(mock.request_count(), 0);
    }

    #[tokio::test]
    async fn a_model_that_cannot_load_ends_the_turn_with_its_error() {
        let dir = tmp("ready-error");
        let mock = Arc::new(MockProvider::new([]));
        let why = "granite-4.2-3b needs 6.1 GB and 3.2 GB is free";
        let source = Arc::new(FakeSource::new(Err(why.into())));
        let handle = with_source(local_config(mock.clone(), dir, "granite-4.2-3b"), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hello"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let exited = events
            .iter()
            .position(|e| matches!(e, Event::Server(ServerEvent::Exited { code: None })))
            .unwrap();
        let notice = events
            .iter()
            .position(|e| matches!(e, Event::Notice { level: Level::Error, text } if text == why))
            .unwrap();
        assert!(exited < notice);
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished { reason: StopReason::Other { detail }, .. }) if detail == why
        ));
        assert_eq!(mock.request_count(), 0);
        assert_eq!(handle.attach().await.unwrap().0.server, None);
    }

    #[tokio::test]
    async fn the_real_window_decides_whether_a_turn_compacts_first() {
        let dir = tmp("ready-window");
        let big = "the build log says the linker failed ".repeat(400);
        let first = Arc::new(MockProvider::new([MockReply::text("noted")]));
        let cfg = config(first.clone(), dir.clone(), true, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user(big.clone()));
        run_until_finished(&mut rx, &handle, |_| None).await;
        handle.send(Op::Shutdown);
        drop(rx);
        tokio::time::sleep(Duration::from_millis(50)).await;

        // Resumed with a provisional window it would not fit in: the real one is asked
        // for first, and it fits.
        let loaded = crate::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        let second = Arc::new(MockProvider::new([MockReply::text("fits")]));
        let mut cfg = config(second.clone(), dir, true, PermissionMode::Ask);
        cfg.window = 2048;
        cfg.resume = Some(loaded);
        let source = Arc::new(FakeSource::new(Ok(Some(facts(65_536, 8080, "mock-model")))));
        let handle = with_source(cfg, &source);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert!(snap.meter.used > snap.meter.compact_at, "{:?}", snap.meter);
        handle.send(Op::user("what failed?"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::CompactionStarted(_)))
        );
        assert_eq!(second.request_count(), 1);
        let req = sent(&second, 0);
        assert!(req.contains("the linker failed") && req.contains("what failed?"));
        assert_eq!(handle.attach().await.unwrap().0.meter.window, 65_536);
    }

    #[tokio::test]
    async fn hub_events_of_the_sessions_model_reach_it_while_it_is_idle() {
        use crate::local_hub::LocalEvent;
        let dir = tmp("hub-events");
        let (tx, rx_hub) = tokio::sync::broadcast::channel(16);
        let mut cfg = local_config(Arc::new(MockProvider::new([])), dir, "granite-4.2-3b");
        cfg.server = Some(ServerStatus {
            model: "granite-4.2-3b".into(),
            port: 8080,
            ctx: 32_768,
            ready: true,
        });
        let handle = spawn_with(
            cfg,
            Extras {
                models: None,
                local_events: Some(rx_hub),
                ..Extras::default()
            },
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let stop = ServerEvent::Exited { code: None };
        tx.send(LocalEvent {
            model: "qwen3-4b".into(),
            event: stop.clone(),
        })
        .unwrap();
        tx.send(LocalEvent {
            model: "granite-4.2-3b".into(),
            event: stop.clone(),
        })
        .unwrap();
        let events = until(&mut rx, |e| matches!(e, Event::Server(_))).await;
        assert_eq!(events, [Event::Server(stop)]);
        assert_eq!(handle.attach().await.unwrap().0.server, None);

        // Another session loads it again: this one sees it ready.
        for event in [
            ServerEvent::Loading {
                model: "granite-4.2-3b".into(),
            },
            ServerEvent::Ready {
                ctx: 16_384,
                port: 8090,
            },
        ] {
            tx.send(LocalEvent {
                model: "granite-4.2-3b".into(),
                event,
            })
            .unwrap();
        }
        until(&mut rx, |e| {
            matches!(e, Event::Server(ServerEvent::Ready { .. }))
        })
        .await;
        let server = handle.attach().await.unwrap().0.server.unwrap();
        assert_eq!(
            (server.port, server.ctx, server.ready),
            (8090, 16_384, true)
        );
    }

    #[tokio::test]
    async fn reasoning_time_is_kept_with_the_answer_and_replayed_from_the_log() {
        let dir = tmp("reasoning-ms");
        let paced = Arc::new(Paced {
            inner: MockProvider::new([
                MockReply::text("It is 42.").with_thinking("Let me add them up.")
            ]),
            pause: Duration::from_millis(80),
        });
        let cfg = config(paced, dir.clone(), true, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is it?"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let answer = events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::Assistant => {
                    Some(i.clone())
                }
                _ => None,
            })
            .unwrap();
        let ms = answer.shown.reasoning_ms.clone();
        // One block, timed to the start of the text after it (not the text's own pause).
        assert_eq!(ms.len(), 1, "{ms:?}");
        assert!((70..160).contains(&ms[0]), "{ms:?}");
        handle.send(Op::Shutdown);

        let loaded = crate::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        let replayed = loaded.items.iter().find(|i| i.id == answer.id).unwrap();
        assert_eq!(replayed.shown.reasoning_ms, ms);
    }

    /// A provider whose requests fail with the errors it holds, in order (when the
    /// request starts, or in its stream when the flag says so), then answer as `then`.
    struct Failing {
        errors: Mutex<VecDeque<(ProviderError, bool)>>,
        then: MockProvider,
        kind: ProviderKind,
    }

    impl Failing {
        fn new(
            kind: ProviderKind,
            errors: Vec<(ProviderError, bool)>,
            then: Vec<MockReply>,
        ) -> Self {
            Self {
                errors: Mutex::new(errors.into()),
                then: MockProvider::new(then),
                kind,
            }
        }
    }

    #[async_trait::async_trait]
    impl Provider for Failing {
        fn id(&self) -> &str {
            "failing"
        }

        fn kind(&self) -> ProviderKind {
            self.kind
        }

        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            Ok(Vec::new())
        }

        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            let next = self.errors.lock().unwrap().pop_front();
            match next {
                Some((e, true)) => Ok(Box::pin(futures_util::stream::iter([Err(e)]))),
                Some((e, false)) => Err(e),
                None => self.then.stream(req, cancel).await,
            }
        }

        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.then.cache_profile()
        }
    }

    /// Send `text` and return the events up to the end of its turn.
    async fn turn(
        handle: &EngineHandle,
        rx: &mut mpsc::UnboundedReceiver<Event>,
        text: &str,
    ) -> Vec<Event> {
        handle.send(Op::user(text));
        run_until_finished(rx, handle, |_| None).await
    }

    /// The problems `events` told, in order.
    fn problems(events: &[Event]) -> Vec<Option<SessionProblem>> {
        events
            .iter()
            .filter_map(|e| match e {
                Event::Problem(p) => Some(p.clone()),
                _ => None,
            })
            .collect()
    }

    async fn problem_now(handle: &EngineHandle) -> Option<SessionProblem> {
        handle.attach().await.unwrap().0.problem
    }

    #[tokio::test]
    async fn a_missing_folder_is_the_problem_and_takes_no_message_until_it_is_back() {
        let dir = tmp("folder-gone");
        let home = tmp("folder-gone-home");
        let mock = Arc::new(MockProvider::new([MockReply::text("hi")]));
        let mut cfg = config(mock.clone(), dir.clone(), true, PermissionMode::Ask);
        let h = home.clone();
        cfg.paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.problem, None);

        std::fs::remove_dir_all(&dir).unwrap();
        let gone = SessionProblem::FolderMissing {
            path: Paths::pretty(&dir),
        };
        assert_eq!(
            problem_now(&handle).await,
            Some(gone.clone()),
            "looked at on attach"
        );
        handle.send(Op::user("hello"));
        let refused = loop {
            match rx.recv().await.unwrap() {
                Event::Notice {
                    level: Level::Error,
                    text,
                } => break text,
                Event::TurnStarted { .. } => panic!("no turn runs"),
                _ => {}
            }
        };
        assert!(refused.contains("was not found"), "{refused}");
        assert_eq!(mock.request_count(), 0);

        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(problem_now(&handle).await, None, "back");
        let events = turn(&handle, &mut rx, "hello again").await;
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished {
                reason: StopReason::EndTurn,
                ..
            })
        ));
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn the_context_is_full_with_automatic_compaction_off_until_it_is_compacted() {
        let dir = tmp("context-full");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("noted"),
            MockReply::text("## Goal\nRead the long notes; nothing else was asked of the session."),
        ]));
        let mut cfg = config(mock.clone(), dir, true, PermissionMode::Ask);
        cfg.config.context.auto_compact = false;
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.problem, None);
        let long = "notes about the parser ".repeat(6_000);
        let events = turn(&handle, &mut rx, &long).await;
        assert_eq!(problems(&events), [None; 0], "said after the turn ends");
        let full = loop {
            if let Event::Problem(p) = rx.recv().await.unwrap() {
                break p;
            }
        };
        assert_eq!(full, Some(SessionProblem::ContextFull));
        assert_eq!(
            problem_now(&handle).await,
            Some(SessionProblem::ContextFull)
        );
        handle.send(Op::Command {
            command: Command::Compact,
        });
        let cleared = loop {
            if let Event::Problem(p) = rx.recv().await.unwrap() {
                break p;
            }
        };
        assert_eq!(cleared, None, "compacted");
        assert_eq!(problem_now(&handle).await, None);
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn no_connection_and_a_rejected_key_are_the_problem_until_the_provider_answers() {
        let dir = tmp("offline");
        let provider = Arc::new(Failing::new(
            ProviderKind::Anthropic,
            vec![
                (
                    ProviderError::Connect {
                        url: "https://api.anthropic.com/v1/messages".into(),
                        detail: "connection refused".into(),
                    },
                    true,
                ),
                (ProviderError::Auth("invalid x-api-key".into()), false),
            ],
            vec![MockReply::text("fine")],
        ));
        let mut cfg = config(provider, dir, true, PermissionMode::Ask);
        cfg.model_ref = ModelRef::new("anthropic", "claude-test");
        cfg.kind = ProviderKind::Anthropic;
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.place, Some(low_types::ModelPlace::Cloud));

        let events = turn(&handle, &mut rx, "one").await;
        let offline = SessionProblem::Offline {
            provider: "anthropic".into(),
            host: "api.anthropic.com".into(),
        };
        assert_eq!(problems(&events), [Some(offline)]);
        let events = turn(&handle, &mut rx, "two").await;
        let rejected = SessionProblem::KeyRejected {
            provider: "anthropic".into(),
            status: Some(401),
        };
        assert_eq!(problems(&events), [Some(rejected.clone())]);
        assert_eq!(problem_now(&handle).await, Some(rejected));
        let events = turn(&handle, &mut rx, "three").await;
        assert_eq!(problems(&events), [None], "it answered");
        handle.send(Op::Shutdown);
    }

    #[test]
    fn hosts_are_read_from_urls() {
        assert_eq!(
            host_of("https://api.anthropic.com/v1/messages"),
            "api.anthropic.com"
        );
        assert_eq!(host_of("http://user:pw@127.0.0.1:9000/v1"), "127.0.0.1");
        assert_eq!(host_of("http://[::1]:8080/v1"), "::1");
        assert_eq!(host_of("openrouter.ai"), "openrouter.ai");
    }

    #[tokio::test]
    async fn a_model_that_stops_while_it_answers_crashed_unless_it_was_stopped() {
        let dir = tmp("model-stopped");
        let stopped = || ProviderError::Other(crate::local::STOPPED.into());
        let provider = Arc::new(Failing::new(
            ProviderKind::LlamaServer,
            vec![(stopped(), true)],
            vec![MockReply::text("back"), MockReply::text("again")],
        ));
        let source = Arc::new(FakeSource::new(Ok(Some(facts(32_768, 41_231, "granite")))));
        let handle = with_source(local_config(provider.clone(), dir, "granite"), &source);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.place, Some(low_types::ModelPlace::Local));

        let events = turn(&handle, &mut rx, "hello").await;
        let meter = handle.attach().await.unwrap().0.meter;
        let Some(Some(SessionProblem::ModelStopped {
            model,
            exit_code,
            reread_tokens,
            ..
        })) = problems(&events).last().cloned()
        else {
            panic!("{:?}", problems(&events));
        };
        assert_eq!((model.as_str(), exit_code), ("granite", None));
        assert_eq!(reread_tokens, meter.used);

        // It loads again on the next turn: the banner goes.
        let events = turn(&handle, &mut rx, "and now?").await;
        assert_eq!(problems(&events), [None]);

        // Stopped on purpose (Stop): no banner.
        source
            .on_purpose
            .store(true, std::sync::atomic::Ordering::SeqCst);
        provider.errors.lock().unwrap().push_back((stopped(), true));
        let events = turn(&handle, &mut rx, "once more").await;
        assert!(problems(&events).is_empty(), "{:?}", problems(&events));
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn a_model_that_cannot_load_is_the_problem_its_source_names_until_it_loads() {
        let dir = tmp("load-problem");
        let mock = Arc::new(MockProvider::new([MockReply::text("loaded")]));
        let mut source = FakeSource::new(Err("llama-server not found: set it".into()));
        source.problem = Some(SessionProblem::LlamaMissing);
        let source = Arc::new(source);
        let handle = with_source(local_config(mock.clone(), dir, "granite"), &source);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        let events = turn(&handle, &mut rx, "hello").await;
        assert_eq!(problems(&events), [Some(SessionProblem::LlamaMissing)]);
        assert_eq!(
            problem_now(&handle).await,
            Some(SessionProblem::LlamaMissing)
        );

        *source.outcome.lock().unwrap() = Ok(Some(facts(32_768, 41_231, "granite")));
        let events = turn(&handle, &mut rx, "hello again").await;
        assert_eq!(problems(&events), [None]);
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn allowing_for_the_session_is_logged_and_granted_again_on_resume() {
        let dir = tmp("allow-session");
        // A command that writes, and runs in sh and in cmd alike.
        let call =
            |id: &str| MockReply::tool(id, "bash", json!({"command": "echo made> made.txt"}));
        let mock = Arc::new(MockProvider::new([
            call("c1"),
            MockReply::text("ran it"),
            call("c2"),
            MockReply::text("ran it again"),
        ]));
        let cfg = config(mock.clone(), dir.clone(), false, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("run it"));
        let events = run_until_finished(&mut rx, &handle, |_| Some(Decision::AllowSession)).await;
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ApprovalRequested(_)))
        );
        handle.send(Op::Shutdown);
        handle.closed().await;
        let log = session_log(&paths, &dir, &snap);
        for _ in 0..100 {
            if !crate::session::lock::lock_path(&log).exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let loaded = crate::session::load(&log).unwrap();
        assert_eq!(loaded.allowed.len(), 1, "{:?}", loaded.allowed);
        assert!(
            loaded.allowed[0].starts_with("bash(echo"),
            "{:?}",
            loaded.allowed
        );

        let mut cfg = config(mock.clone(), dir.clone(), false, PermissionMode::Ask);
        cfg.resume = Some(loaded);
        let handle = spawn_with(
            cfg,
            Extras {
                resume_kind: ResumeKind::Hibernation,
                ..Extras::default()
            },
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("run it again"));
        let events = run_until_finished(&mut rx, &handle, |_| {
            Some(Decision::Deny { feedback: None })
        })
        .await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ApprovalRequested(_))),
            "allowed for the session already"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ToolFinished { summary, .. } if summary.ok))
        );
        handle.send(Op::Shutdown);
    }

    /// Hooks that block `bash`, give feedback after every other call, and note each stop.
    #[derive(Default)]
    struct FakeHooks {
        block_bash: bool,
        feedback: Option<String>,
        pre: Mutex<Vec<String>>,
        stops: Mutex<Vec<(StopReason, u32, String)>>,
    }

    #[async_trait::async_trait]
    impl Hooks for FakeHooks {
        async fn pre_tool(&self, c: &HookCall<'_>, _: &CancellationToken) -> Pre {
            self.pre.lock().unwrap().push(c.title.to_string());
            if self.block_bash && c.tool == "bash" {
                return Pre::Block {
                    reason: "Blocked by a hook (`check.sh`): no builds today".into(),
                };
            }
            Pre::Continue {
                warnings: Vec::new(),
            }
        }
        async fn post_tool(
            &self,
            _: &HookCall<'_>,
            _: bool,
            _: &str,
            _: u64,
            _: &CancellationToken,
        ) -> crate::hooks::Post {
            crate::hooks::Post {
                feedback: self.feedback.clone(),
                warnings: Vec::new(),
            }
        }
        async fn on_stop(
            &self,
            _: &SessionId,
            reason: &StopReason,
            turn: u32,
            last: &str,
            _: &CancellationToken,
        ) -> Vec<String> {
            self.stops
                .lock()
                .unwrap()
                .push((reason.clone(), turn, last.to_string()));
            vec!["the stop hook `notify` failed".into()]
        }
    }

    fn with_extras(cfg: EngineConfig, extras: Extras) -> EngineHandle {
        spawn_with(cfg, extras)
    }

    #[tokio::test]
    async fn a_pre_hook_blocks_before_anyone_is_asked_and_stop_hooks_run_once() {
        let dir = tmp("hook-block");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "bash", json!({"command": "cargo build"})),
            MockReply::text("I will not build."),
        ]));
        let hooks = Arc::new(FakeHooks {
            block_bash: true,
            ..Default::default()
        });
        let handle = with_extras(
            config(mock.clone(), dir.clone(), false, PermissionMode::Ask),
            Extras {
                hooks: Some(hooks.clone()),
                ..Default::default()
            },
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("build it"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ApprovalRequested(_))),
            "a blocked call is never asked about"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ToolFinished { summary, .. }
            if !summary.ok && summary.detail.as_deref() == Some("blocked")))
        );
        let second = serde_json::to_string(&*mock.requests.lock().unwrap()[1].messages).unwrap();
        assert!(second.contains("no builds today"), "{second}");
        assert_eq!(*hooks.pre.lock().unwrap(), ["bash cargo build"]);
        let stops = hooks.stops.lock().unwrap().clone();
        assert_eq!(stops.len(), 1, "once per turn");
        assert_eq!(stops[0].0, StopReason::EndTurn);
        assert_eq!(stops[0].2, "I will not build.");
        assert!(events.iter().any(|e| matches!(e, Event::Notice { text, .. }
            if text.contains("stop hook `notify` failed"))));
        // The stop hooks run before the turn is said to have finished.
        let notice = events
            .iter()
            .position(|e| matches!(e, Event::Notice { text, .. } if text.contains("stop hook")))
            .unwrap();
        assert!(notice < events.len() - 1);
    }

    #[tokio::test]
    async fn a_post_hooks_feedback_reaches_the_model() {
        let dir = tmp("hook-feedback");
        std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "read", json!({"path": "a.txt"})),
            MockReply::text("Read it."),
        ]));
        let hooks = Arc::new(FakeHooks {
            feedback: Some("lint: 2 warnings".into()),
            ..Default::default()
        });
        let handle = with_extras(
            config(mock.clone(), dir.clone(), true, PermissionMode::Ask),
            Extras {
                hooks: Some(hooks.clone()),
                ..Default::default()
            },
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("read a.txt"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let second = serde_json::to_string(&*mock.requests.lock().unwrap()[1].messages).unwrap();
        assert!(second.contains("alpha"), "{second}");
        assert!(second.contains("[hook] lint: 2 warnings"), "{second}");
    }

    /// A read-only tool from outside LOW.
    struct OutsideTool(String);

    #[async_trait::async_trait]
    impl Tool for OutsideTool {
        fn name(&self) -> &str {
            &self.0
        }
        fn kind(&self) -> low_types::ToolKind {
            low_types::ToolKind::ReadOnly
        }
        fn spec(&self, _: Profile) -> low_types::ToolSpec {
            low_types::ToolSpec {
                name: self.0.clone(),
                description: "An outside tool.".into(),
                input_schema: json!({"type": "object"}),
            }
        }
        async fn run(&self, _: Value, _: &ToolCx) -> Result<tools::ToolOutput, ToolError> {
            Ok(tools::ToolOutput::ok(format!("{} ran", self.0)))
        }
    }

    /// A tool source whose tools are known once listed, and that can be told its list
    /// changed.
    #[derive(Default)]
    struct FakeTools {
        names: Mutex<Vec<String>>,
        listed: std::sync::atomic::AtomicBool,
        lists: std::sync::atomic::AtomicU32,
        stamp: std::sync::atomic::AtomicU64,
    }

    impl FakeTools {
        fn change(&self, names: &[&str]) {
            *self.names.lock().unwrap() = names.iter().map(|s| s.to_string()).collect();
            self.stamp.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl ToolSource for FakeTools {
        fn tools(&self, _: Profile) -> tools::ToolSet {
            use std::sync::atomic::Ordering::SeqCst;
            let tools = if self.listed.load(SeqCst) {
                self.names
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|n| Arc::new(OutsideTool(n.clone())) as Arc<dyn Tool>)
                    .collect()
            } else {
                Vec::new()
            };
            tools::ToolSet {
                tools,
                stamp: self.stamp(),
            }
        }
        fn stamp(&self) -> u64 {
            self.stamp.load(std::sync::atomic::Ordering::SeqCst)
        }
        fn wants_listing(&self) -> bool {
            !self.listed.load(std::sync::atomic::Ordering::SeqCst)
        }
        async fn list(&self, _: &CancellationToken) -> Vec<(Level, String)> {
            use std::sync::atomic::Ordering::SeqCst;
            self.lists.fetch_add(1, SeqCst);
            self.listed.store(true, SeqCst);
            self.stamp.fetch_add(1, SeqCst);
            vec![(Level::Info, "listed the outside tools".into())]
        }
    }

    fn tool_names(req: &ChatRequest) -> Vec<String> {
        req.tools.iter().map(|t| t.name.clone()).collect()
    }

    #[tokio::test]
    async fn outside_tools_are_listed_by_the_first_turn_and_change_only_with_the_epoch() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tmp("tool-source");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "mcp__fake__one", json!({})),
            MockReply::text("Done."),
            MockReply::text("Still one."),
            MockReply::text("Now two."),
        ]));
        let source = Arc::new(FakeTools::default());
        source.change(&["mcp__fake__one"]);
        let handle = with_extras(
            config(mock.clone(), dir.clone(), true, PermissionMode::Ask),
            Extras {
                tools: Some(source.clone()),
                ..Default::default()
            },
        );
        let (_snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(source.lists.load(SeqCst), 0, "opening lists nothing");

        handle.send(Op::user("go"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(source.lists.load(SeqCst), 1);
        assert!(events.iter().any(|e| matches!(e, Event::Notice { text, .. }
            if text == "listed the outside tools")));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::ToolFinished { summary, .. }
            if summary.ok && summary.title == "mcp fake:one"))
        );
        let first = tool_names(&mock.requests.lock().unwrap()[0]);
        assert!(first.contains(&"mcp__fake__one".to_string()), "{first:?}");
        assert!(first.contains(&"read".to_string()));
        assert_eq!(first.last().map(String::as_str), Some("mcp__fake__one"));

        // A changed list waits for the next epoch.
        source.change(&["mcp__fake__one", "mcp__fake__two"]);
        handle.send(Op::user("again"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let third = tool_names(&mock.requests.lock().unwrap()[2]);
        assert!(!third.contains(&"mcp__fake__two".to_string()), "{third:?}");

        handle.send(Op::Command {
            command: Command::Clear,
        });
        handle.send(Op::user("now"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let fourth = tool_names(&mock.requests.lock().unwrap()[3]);
        assert!(fourth.contains(&"mcp__fake__two".to_string()), "{fourth:?}");
        assert_eq!(source.lists.load(SeqCst), 1, "listed once");
    }

    #[tokio::test]
    async fn a_sub_agent_logs_under_its_parents_agents_folder_with_only_its_tools() {
        let dir = tmp("child");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "bash", json!({"command": "make check"})),
            MockReply::text("Report: all good."),
        ]));
        let cfg = config(mock.clone(), dir.clone(), false, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let parent_dir = cfg
            .paths
            .sessions_dir()
            .join(project_key(&cfg.cwd))
            .join("20261128-2210-parent");
        let root = parent_dir.join("agents");
        let handle = with_extras(
            cfg,
            Extras {
                child: Some(ChildOf {
                    root: root.clone(),
                    tools: vec!["bash".into(), "read".into()],
                    granted: vec![Rule::parse("bash(make*)").unwrap()],
                    label: "Check the build".into(),
                    parent: SessionId("parent".into()),
                    call: "call_0".into(),
                    stop: CancellationToken::new(),
                    throttle: Arc::new(crate::subagent::Throttle::new(1)),
                    bash_turn: Arc::new(tokio::sync::Mutex::new(())),
                    shell: None,
                    checkpoint: None,
                }),
                ..Default::default()
            },
        );
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("check it"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, Event::ApprovalRequested(_))),
            "the parent's session rule is the child's"
        );
        assert_eq!(
            tool_names(&mock.requests.lock().unwrap()[0]),
            ["bash", "read"]
        );
        handle.send(Op::Shutdown);
        handle.closed().await;
        let log = root.join(format!("{}.jsonl", snap.session.id.0));
        assert!(log.is_file(), "{}", log.display());
        let listed =
            crate::session::index::SessionIndex::open(&paths).project(parent_dir.parent().unwrap());
        assert!(listed.iter().all(|m| m.id != snap.session.id));
    }

    // -----------------------------------------------------------------------------------
    // Sub-agents (`task`)

    /// Sends a sub-agent's requests (its system prompt says it is one) to `child`, the
    /// session's own to `parent`, so neither script depends on how the two interleave.
    struct Router {
        parent: Arc<dyn Provider>,
        child: Arc<dyn Provider>,
    }

    #[async_trait::async_trait]
    impl Provider for Router {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.parent.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            if req.system.contains("LOW sub-agent") {
                self.child.stream(req, cancel).await
            } else {
                self.parent.stream(req, cancel).await
            }
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.parent.cache_profile()
        }
    }

    /// A model that never answers: each request waits until it is cancelled or dropped.
    #[derive(Default)]
    struct Hang {
        asked: std::sync::atomic::AtomicUsize,
        /// Requests waiting now.
        waiting: Arc<std::sync::atomic::AtomicUsize>,
    }

    struct Waiting(Arc<std::sync::atomic::AtomicUsize>);

    impl Drop for Waiting {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[async_trait::async_trait]
    impl Provider for Hang {
        fn id(&self) -> &str {
            "hang"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            Ok(Vec::new())
        }
        async fn stream(
            &self,
            _req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            use std::sync::atomic::Ordering::SeqCst;
            self.asked.fetch_add(1, SeqCst);
            self.waiting.fetch_add(1, SeqCst);
            let _guard = Waiting(self.waiting.clone());
            cancel.cancelled().await;
            Err(ProviderError::Cancelled)
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            MockProvider::new([]).cache_profile()
        }
    }

    fn task_call(id: &str, description: &str, prompt: &str) -> MockReply {
        MockReply::tool(
            id,
            "task",
            json!({"description": description, "prompt": prompt}),
        )
    }

    fn routed(parent: &Arc<MockProvider>, child: Arc<dyn Provider>) -> Arc<dyn Provider> {
        Arc::new(Router {
            parent: parent.clone(),
            child,
        })
    }

    /// What the `task` call `call` streamed as its output.
    fn task_output(events: &[Event], call: &str) -> String {
        events
            .iter()
            .filter_map(|e| match e {
                Event::ToolOutput { call: c, chunk } if c == call => Some(chunk.as_str()),
                _ => None,
            })
            .collect()
    }

    fn task_summary(events: &[Event], call: &str) -> ToolSummary {
        events
            .iter()
            .find_map(|e| match e {
                Event::ToolFinished { call: c, summary } if c == call => Some(summary.clone()),
                _ => None,
            })
            .expect("the task finished")
    }

    /// The result the model got for `call` in its request `i`.
    fn result_of(mock: &MockProvider, i: usize, call: &str) -> (String, bool) {
        let reqs = mock.requests.lock().unwrap();
        reqs[i]
            .messages
            .iter()
            .flat_map(|m| m.content.iter())
            .find_map(|b| match b {
                ContentBlock::ToolResult {
                    tool_use_id,
                    content,
                    is_error,
                } if tool_use_id == call => {
                    // Without the handle line every result starts with.
                    let text = low_types::result_text(content);
                    Some((low_types::Handle::strip(&text).1.to_string(), *is_error))
                }
                _ => None,
            })
            .expect("the result was sent")
    }

    #[tokio::test]
    async fn a_task_runs_a_sub_agent_on_its_own_prompt_and_tools_and_gives_its_report() {
        let dir = tmp("task");
        std::fs::write(dir.join("notes.txt"), "parse() lives here\n").unwrap();
        let parent = Arc::new(MockProvider::new([
            task_call("t1", "Find the parser", "Where is the input parsed?"),
            MockReply::text("It is in notes.txt."),
        ]));
        let child = Arc::new(MockProvider::new([
            MockReply::tool("c1", "read", json!({"path": "notes.txt"})),
            MockReply::text("Report: notes.txt:1 has parse()."),
        ]));
        let cfg = config(
            routed(&parent, child.clone()),
            dir.clone(),
            false,
            PermissionMode::Ask,
        );
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("secret words of the parent"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;

        // The parent is offered `task`; the child is not, and gets only its own tools.
        assert!(tool_names(&parent.requests.lock().unwrap()[0]).contains(&"task".into()));
        let first = child.requests.lock().unwrap()[0].clone();
        assert_eq!(
            tool_names(&first),
            ["bash", "fetch", "glob", "grep", "read"]
        );
        assert!(first.system.contains("LOW sub-agent"), "{}", first.system);
        assert_eq!(first.messages.len(), 1, "only its prompt");
        let sent = serde_json::to_string(&*first.messages).unwrap();
        assert!(sent.contains("Where is the input parsed?"), "{sent}");
        assert!(!sent.contains("secret words"), "{sent}");

        // Its steps, then its report and its log, are the call's output.
        let out = task_output(&events, "t1");
        assert!(out.starts_with("read notes.txt\n"), "{out}");
        assert!(out.contains("Report: notes.txt:1 has parse()."), "{out}");
        assert!(out.trim_end().ends_with(".jsonl") && out.contains("sub-agent log: "));
        let summary = task_summary(&events, "t1");
        assert!(summary.ok);
        assert_eq!(summary.title, "task Find the parser");
        let detail = summary.detail.unwrap();
        assert!(detail.starts_with("2 steps · "), "{detail}");

        // The model gets the report only.
        let (result, is_error) = result_of(&parent, 1, "t1");
        assert!(!is_error);
        assert_eq!(result, "Report: notes.txt:1 has parse().");

        // The child's usage counts in the parent's turn.
        let Some(Event::TurnFinished { stats, .. }) = events.last() else {
            panic!("no turn end");
        };
        assert_eq!(stats.requests, 4);
        let child_prompt: u64 = child
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.system.len() as u64)
            .sum();
        assert!(stats.usage.input > child_prompt / 4);

        // Its log is under the parent session's folder, and not listed as a session.
        handle.send(Op::Shutdown);
        handle.closed().await;
        let project = paths.sessions_dir().join(project_key(&dir));
        let agents = project.join(&snap.session.id.0).join("agents");
        let logs: Vec<_> = std::fs::read_dir(&agents)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
            .collect();
        assert_eq!(logs.len(), 1, "{}", agents.display());
        assert!(out.contains(&*logs[0].file_name().to_string_lossy()));
        let listed = crate::session::index::SessionIndex::open(&paths).project(&project);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, snap.session.id);
    }

    /// Run one `task` in a session whose `[agents]` are `agents` and whose sub-agent's model
    /// is `child`; the events of the turn and the result the model got.
    async fn run_one_task(
        tag: &str,
        agents: crate::config::AgentsConfig,
        child: Arc<dyn Provider>,
    ) -> (Vec<Event>, String, bool) {
        let dir = tmp(tag);
        std::fs::write(dir.join("a.txt"), "alpha\n").unwrap();
        let parent = Arc::new(MockProvider::new([
            task_call("t1", "Look around", "Read a.txt again and again."),
            MockReply::text("Stopped, then."),
        ]));
        let mut cfg = config(
            routed(&parent, child),
            dir.clone(),
            true,
            PermissionMode::Ask,
        );
        cfg.config.agents = agents;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        let events = tokio::time::timeout(
            Duration::from_secs(20),
            run_until_finished(&mut rx, &handle, |_| None),
        )
        .await
        .expect("the turn ended");
        let (result, is_error) = result_of(&parent, 1, "t1");
        handle.send(Op::Shutdown);
        (events, result, is_error)
    }

    fn reads(n: usize) -> Vec<MockReply> {
        (0..n)
            .map(|i| MockReply::tool(&format!("r{i}"), "read", json!({"path": "a.txt"})))
            .collect()
    }

    #[tokio::test]
    async fn each_limit_of_agents_stops_the_sub_agent_with_its_marker() {
        let base = crate::config::AgentsConfig::default();

        // Steps.
        let child = Arc::new(MockProvider::new(reads(5)));
        let agents = crate::config::AgentsConfig {
            max_steps: 2,
            ..base.clone()
        };
        let (events, result, is_error) = run_one_task("task-steps", agents, child.clone()).await;
        assert!(!is_error, "what it wrote is still worth having");
        assert!(result.ends_with("[stopped: step limit of 2]"), "{result}");
        // Two steps, then the request for its report, whose call does not run.
        assert_eq!(child.request_count(), 3);
        let last = child.requests.lock().unwrap().last().unwrap().clone();
        assert!(
            last.messages
                .last()
                .unwrap()
                .text()
                .contains(STEP_LIMIT_NUDGE),
            "the third request asks for the report"
        );
        assert!(task_summary(&events, "t1").ok);

        // Prompt tokens over the run; a model that takes its time, as real ones do.
        let child = Arc::new(Paced {
            inner: MockProvider::new(reads(5)),
            pause: Duration::from_millis(50),
        });
        let agents = crate::config::AgentsConfig {
            max_tokens: 1,
            ..base.clone()
        };
        let (_, result, _) = run_one_task("task-tokens", agents, child.clone()).await;
        assert!(result.ends_with("[stopped: token limit of 1]"), "{result}");
        assert!(child.inner.request_count() < 5, "stopped early");

        // Wall clock.
        let hang = Arc::new(Hang::default());
        let agents = crate::config::AgentsConfig {
            timeout_secs: 1,
            ..base
        };
        let started = Instant::now();
        let (events, result, _) = run_one_task("task-time", agents, hang.clone()).await;
        assert!(started.elapsed() < Duration::from_secs(8));
        assert!(result.ends_with("[stopped: time limit of 1 s]"), "{result}");
        assert!(
            result.starts_with("The sub-agent wrote no report."),
            "{result}"
        );
        assert_eq!(
            task_summary(&events, "t1").detail.as_deref(),
            Some("0 steps · 0 tokens")
        );
        assert_eq!(
            hang.waiting.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "its request was stopped"
        );
    }

    #[tokio::test]
    async fn a_sub_agents_approval_is_relayed_with_its_label_and_for_the_session_holds_for_the_next()
     {
        let dir = tmp("task-approve");
        let parent = Arc::new(MockProvider::new([
            calls(&[
                (
                    "t1",
                    "task",
                    json!({"description": "Make a file", "prompt": "Touch made.txt."}),
                ),
                (
                    "t2",
                    "task",
                    json!({"description": "Again", "prompt": "Touch made.txt again."}),
                ),
            ]),
            MockReply::text("Both done."),
        ]));
        let child = Arc::new(MockProvider::new([
            MockReply::tool("c1", "bash", json!({"command": "touch made.txt"})),
            MockReply::text("Made it."),
            MockReply::tool("c1", "bash", json!({"command": "touch made.txt"})),
            MockReply::text("Made it again."),
        ]));
        let mut cfg = config(
            routed(&parent, child.clone()),
            dir.clone(),
            false,
            PermissionMode::Ask,
        );
        // One at a time, so the second asks after the first was answered (the batch of
        // two at once is `agents_parallel`'s).
        cfg.config.agents.parallel = 1;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        let mut asked = Vec::new();
        let events = run_until_finished(&mut rx, &handle, |r| {
            asked.push(r.clone());
            Some(Decision::AllowSession)
        })
        .await;
        assert_eq!(
            asked.len(),
            1,
            "the second sub-agent has the rule: {asked:?}"
        );
        let r = &asked[0];
        assert_eq!(r.agent.as_deref(), Some("Make a file"));
        assert_eq!(r.call.id, "t1", "the row of the task waits");
        assert_eq!(r.call.name, "bash");
        assert_eq!(r.title, "bash touch made.txt");
        assert!(events.iter().any(
            |e| matches!(e, Event::ApprovalDecided { request, call, allowed: true }
            if *request == r.id && call == "t1")
        ));
        // The command is sh's: cmd on Windows has no `touch`.
        if cfg!(unix) {
            assert!(dir.join("made.txt").is_file(), "the child went on");
        }
        assert_eq!(result_of(&parent, 1, "t1").0, "Made it.");
        assert_eq!(result_of(&parent, 1, "t2").0, "Made it again.");
        // Granted in the parent's session, and logged for its resume.
        let snap = handle.attach().await.unwrap().0;
        assert!(snap.pending.is_empty());
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn a_sub_agents_risk_answered_for_the_session_holds_for_the_same_command() {
        let dir = tmp("task-risk");
        let parent = Arc::new(MockProvider::new([
            calls(&[
                (
                    "t1",
                    "task",
                    json!({"description": "Look", "prompt": "Read the hosts file."}),
                ),
                (
                    "t2",
                    "task",
                    json!({"description": "Again", "prompt": "Read it again."}),
                ),
            ]),
            MockReply::text("Both done."),
        ]));
        let look = || MockReply::tool("c1", "bash", json!({"command": "cat /etc/hosts"}));
        let child = Arc::new(MockProvider::new([
            look(),
            MockReply::text("Read it."),
            look(),
            MockReply::text("Read it again."),
        ]));
        let mut cfg = config(
            routed(&parent, child.clone()),
            dir.clone(),
            false,
            PermissionMode::Ask,
        );
        // One at a time, so the second asks after the first was answered (the batch of
        // two at once is `agents_parallel`'s).
        cfg.config.agents.parallel = 1;
        let handle = spawn(cfg);
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("go"));
        let mut asked = Vec::new();
        let events = run_until_finished(&mut rx, &handle, |r| {
            asked.push(r.clone());
            Some(Decision::AllowSession)
        })
        .await;
        assert_eq!(asked.len(), 1, "the same line is granted: {asked:?}");
        assert_eq!(
            asked[0].scopes,
            [
                low_types::ApprovalScope::Once,
                low_types::ApprovalScope::Rule
            ]
        );
        assert_eq!(asked[0].rules, ["bash-exact(cat /etc/hosts)"]);
        assert!(
            asked[0]
                .why
                .as_deref()
                .unwrap()
                .starts_with("For this session at most")
        );
        assert!(
            !events
                .iter()
                .any(|e| warning(e).is_some_and(|t| t.contains("was allowed once"))),
            "{events:?}"
        );
        assert_eq!(result_of(&parent, 1, "t2").0, "Read it again.");
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn an_interrupt_stops_the_sub_agent_and_the_turn_and_a_shutdown_leaves_no_child() {
        use std::sync::atomic::Ordering::SeqCst;
        let dir = tmp("task-stop");
        let parent = Arc::new(MockProvider::new([
            task_call("t1", "Wait forever", "Think hard."),
            task_call("t2", "Wait again", "Think harder."),
        ]));
        let hang = Arc::new(Hang::default());
        let cfg = config(
            routed(&parent, hang.clone()),
            dir.clone(),
            false,
            PermissionMode::Ask,
        );
        let paths = cfg.paths.clone();
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        let agents = paths
            .sessions_dir()
            .join(project_key(&dir))
            .join(&snap.session.id.0)
            .join("agents");
        handle.send(Op::user("go"));
        let mut stopped = false;
        let events = tokio::time::timeout(Duration::from_secs(10), async {
            let mut seen = Vec::new();
            while let Some(e) = rx.recv().await {
                if !stopped && hang.waiting.load(SeqCst) == 1 {
                    stopped = true;
                    handle.send(Op::Interrupt);
                }
                let done = matches!(e, Event::TurnFinished { .. });
                seen.push(e);
                if done {
                    break;
                }
                if !stopped {
                    // The child's request starts on its own task: look again soon.
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    if hang.waiting.load(SeqCst) == 1 {
                        stopped = true;
                        handle.send(Op::Interrupt);
                    }
                }
            }
            seen
        })
        .await
        .expect("the interrupt ended the turn");
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished {
                reason: StopReason::Interrupted,
                ..
            })
        ));
        let summary = task_summary(&events, "t1");
        assert!(!summary.ok);
        assert_eq!(summary.detail.as_deref(), Some("interrupted"));
        assert_eq!(hang.waiting.load(SeqCst), 0, "the child's request stopped");
        assert_eq!(parent.request_count(), 1, "the turn stopped too");

        // A shutdown while a sub-agent runs stops it, and its lock goes with it.
        handle.send(Op::user("once more"));
        let until = Instant::now() + Duration::from_secs(10);
        while hang.waiting.load(SeqCst) == 0 {
            assert!(Instant::now() < until, "the second sub-agent never asked");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        handle.send(Op::Shutdown);
        tokio::time::timeout(Duration::from_secs(10), handle.closed())
            .await
            .expect("the parent stopped");
        assert_eq!(hang.waiting.load(SeqCst), 0);
        let locks: Vec<_> = std::fs::read_dir(&agents)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|x| x == "lock"))
            .collect();
        assert!(locks.is_empty(), "no child engine is left: {locks:?}");
        assert_eq!(hang.asked.load(SeqCst), 2);
    }

    #[tokio::test]
    async fn task_is_offered_to_cloud_models_not_to_local_ones_or_with_agents_off() {
        let dir = tmp("task-offered");
        // Off in config.toml.
        let mock = Arc::new(MockProvider::new([MockReply::text("hi")]));
        let mut cfg = config(mock.clone(), dir.clone(), true, PermissionMode::Ask);
        cfg.config.agents.enabled = false;
        let handle = spawn(cfg);
        let (snap, mut rx) = handle.attach().await.unwrap();
        // The Agents tab says why.
        assert_eq!(snap.agents_off, Some(low_types::AgentsOff::Off));
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert!(!tool_names(&mock.requests.lock().unwrap()[0]).contains(&"task".into()));
        handle.send(Op::Shutdown);

        // A local model (the lean profile) gets none, until it is switched to a cloud one.
        let local = Arc::new(MockProvider::new([MockReply::text("lean")]));
        let cloud = Arc::new(MockProvider::new([MockReply::text("full")]));
        let to = ModelRef::new("anthropic", "claude-test");
        let source = Arc::new(FakeSource::cloud().with_swap(swap_to(
            cloud.clone(),
            to.clone(),
            ProviderKind::Anthropic,
        )));
        let handle = with_source(local_config(local.clone(), dir.clone(), "qwen"), &source);
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.agents_off, Some(low_types::AgentsOff::Model));
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        let lean = tool_names(&local.requests.lock().unwrap()[0]);
        assert!(!lean.contains(&"task".into()), "{lean:?}");
        handle.send(Op::SetModel { model: to });
        handle.send(Op::user("hi"));
        let events = run_until_finished(&mut rx, &handle, |_| None).await;
        let full = tool_names(&cloud.requests.lock().unwrap()[0]);
        assert!(full.contains(&"task".into()), "{full:?}");
        // The switch says the new model is offered them.
        assert!(
            events.iter().any(|e| matches!(
                e,
                Event::ModelChanged {
                    agents_off: None,
                    ..
                }
            )),
            "{events:?}"
        );
        handle.send(Op::Shutdown);
    }

    #[tokio::test]
    async fn a_sub_agent_never_gets_tools_that_edit_ask_or_start_sub_agents() {
        let dir = tmp("task-never");
        let mock = Arc::new(MockProvider::new([MockReply::text("ok")]));
        let mut cfg = config(mock.clone(), dir.clone(), true, PermissionMode::Ask);
        cfg.config.agents.tools = ["edit", "write", "ask", "todo", "task", "read"]
            .map(String::from)
            .to_vec();
        let parent = tmp("task-never-parent");
        let handle = with_extras(
            cfg,
            Extras {
                child: Some(ChildOf {
                    root: parent.join("agents"),
                    tools: ["edit", "write", "ask", "todo", "task", "exit_plan", "read"]
                        .map(String::from)
                        .to_vec(),
                    granted: Vec::new(),
                    label: "x".into(),
                    parent: SessionId("parent".into()),
                    call: "call_0".into(),
                    stop: CancellationToken::new(),
                    throttle: Arc::new(crate::subagent::Throttle::new(1)),
                    bash_turn: Arc::new(tokio::sync::Mutex::new(())),
                    shell: None,
                    checkpoint: None,
                }),
                ..Default::default()
            },
        );
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(tool_names(&mock.requests.lock().unwrap()[0]), ["read"]);
        handle.send(Op::Shutdown);
    }

    /// An MCP server's tool, always listed.
    struct McpTool;

    #[async_trait::async_trait]
    impl Tool for McpTool {
        fn name(&self) -> &str {
            "mcp__github__create_issue"
        }
        fn kind(&self) -> low_types::ToolKind {
            low_types::ToolKind::Mcp
        }
        fn spec(&self, _: Profile) -> low_types::ToolSpec {
            low_types::ToolSpec {
                name: self.name().into(),
                description: "Create an issue.".into(),
                input_schema: json!({"type": "object"}),
            }
        }
        async fn run(&self, _: Value, _: &ToolCx) -> Result<tools::ToolOutput, ToolError> {
            Ok(tools::ToolOutput::ok("created #12"))
        }
    }

    struct McpSource;

    #[async_trait::async_trait]
    impl ToolSource for McpSource {
        fn tools(&self, _: Profile) -> tools::ToolSet {
            tools::ToolSet {
                tools: vec![Arc::new(McpTool)],
                stamp: 1,
            }
        }
        fn stamp(&self) -> u64 {
            1
        }
        fn wants_listing(&self) -> bool {
            false
        }
        async fn list(&self, _: &CancellationToken) -> Vec<(Level, String)> {
            Vec::new()
        }
    }

    #[tokio::test]
    async fn an_mcp_call_is_asked_about_with_its_arguments_and_sub_agents_get_no_mcp_tools() {
        let dir = tmp("mcp-ask");
        let mock = Arc::new(MockProvider::new([
            MockReply::tool(
                "m1",
                "mcp__github__create_issue",
                json!({"title": "Parser rejects 007"}),
            ),
            MockReply::text("Filed."),
        ]));
        let handle = with_extras(
            config(mock.clone(), dir.clone(), false, PermissionMode::Ask),
            Extras {
                tools: Some(Arc::new(McpSource)),
                ..Default::default()
            },
        );
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("file it"));
        let mut asked = Vec::new();
        run_until_finished(&mut rx, &handle, |r| {
            asked.push(r.clone());
            Some(Decision::AllowOnce)
        })
        .await;
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].kind, low_types::ToolKind::Mcp);
        assert_eq!(asked[0].title, "mcp github:create_issue");
        let preview = asked[0].preview.clone().unwrap_or_default();
        assert!(
            preview.contains("\"title\": \"Parser rejects 007\""),
            "{preview}"
        );
        handle.send(Op::Shutdown);

        // A sub-agent never gets them, though its engine is handed the source.
        let mock = Arc::new(MockProvider::new([MockReply::text("ok")]));
        let handle = with_extras(
            config(mock.clone(), dir.clone(), true, PermissionMode::Ask),
            Extras {
                tools: Some(Arc::new(McpSource)),
                child: Some(ChildOf {
                    root: tmp("mcp-ask-parent").join("agents"),
                    tools: vec!["read".into()],
                    granted: Vec::new(),
                    label: "x".into(),
                    parent: SessionId("parent".into()),
                    call: "call_0".into(),
                    stop: CancellationToken::new(),
                    throttle: Arc::new(crate::subagent::Throttle::new(1)),
                    bash_turn: Arc::new(tokio::sync::Mutex::new(())),
                    shell: None,
                    checkpoint: None,
                }),
                ..Default::default()
            },
        );
        let (_s, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("hi"));
        run_until_finished(&mut rx, &handle, |_| None).await;
        assert_eq!(tool_names(&mock.requests.lock().unwrap()[0]), ["read"]);
        handle.send(Op::Shutdown);
    }

    fn finished_stats(events: &[Event]) -> TurnStats {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::TurnFinished { stats, .. } => Some(stats.clone()),
                _ => None,
            })
            .expect("a finished turn")
    }

    const SUMMARY: &str = "## Goal\nAnswer questions about the notes; nothing else is in progress.";

    /// Regression: `stream_once` counted every request in the session's totals and
    /// `absorb` counted the turn's again, so a live session showed twice the requests a
    /// resumed one did.
    #[tokio::test]
    async fn requests_are_counted_once_live_and_after_a_resume() {
        let dir = tmp("requests-once");
        std::fs::write(dir.join("notes.txt"), "the secret is 42\n").unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "read", json!({"path": "notes.txt"})),
            MockReply::text("The secret is 42."),
            MockReply::text("Nothing else."),
            MockReply::text(SUMMARY),
        ]));
        let sink = Arc::new(crate::usage::MemorySink::default());
        let cfg = config(mock.clone(), dir.clone(), true, PermissionMode::Ask);
        let paths = cfg.paths.clone();
        let handle = with_extras(
            cfg,
            Extras {
                usage: Some(sink.clone()),
                ..Default::default()
            },
        );
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.billing, Some(low_types::Billing::Local));
        assert_eq!(snap.price, None);
        let first = turn(&handle, &mut rx, "what is the secret?").await;
        assert_eq!(finished_stats(&first).requests, 2);
        let second = turn(&handle, &mut rx, "anything else?").await;
        assert_eq!(finished_stats(&second).requests, 1);
        handle.send(Op::Command {
            command: Command::Compact,
        });
        until(&mut rx, |e| {
            matches!(e, Event::CompactionFinished { ok: true, .. })
        })
        .await;
        assert_eq!(mock.request_count(), 4);

        let (live, _rx) = handle.attach().await.unwrap();
        assert_eq!((live.stats.turns, live.stats.requests), (2, 4));
        handle.send(Op::Shutdown);
        handle.closed().await;

        let loaded = crate::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        assert_eq!((loaded.stats.turns, loaded.stats.requests), (2, 4));
        assert_eq!(loaded.stats.usage, live.stats.usage);
        assert_eq!(loaded.usage_seq, 4);

        // One record per request: the three of the turns, then the `/compact`.
        let records = sink.records();
        let seen: Vec<_> = records.iter().map(|r| (r.kind, r.turn, r.seq)).collect();
        assert_eq!(
            seen,
            [
                (UsageKind::Turn, Some(1), 1),
                (UsageKind::Turn, Some(1), 2),
                (UsageKind::Turn, Some(2), 3),
                (UsageKind::Compaction, None, 4),
            ]
        );
        let r = &records[3];
        assert_eq!(r.session.as_ref(), Some(&snap.session.id));
        assert_eq!(r.billing, low_types::Billing::Local);
        assert_eq!(r.served, None, "the mock answers as the model asked for");
        assert!(r.usage.input > 0 && !r.partial);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Regression: the summary request's usage was dropped, so a turn that compacted
    /// showed less than it read.
    #[tokio::test]
    async fn an_in_turn_compaction_counts_in_its_turn_and_survives_a_resume() {
        let dir = tmp("compact-in-turn");
        let mock = Arc::new(MockProvider::new([
            MockReply::text("noted"),
            MockReply::text(SUMMARY),
            MockReply::text("Ask away."),
            MockReply::text(SUMMARY),
        ]));
        let sink = Arc::new(crate::usage::MemorySink::default());
        let mut cfg = config(mock.clone(), dir.clone(), true, PermissionMode::Ask);
        cfg.pricing = Some(crate::pricing::fixed(1.0, 2.0));
        let paths = cfg.paths.clone();
        let handle = with_extras(
            cfg,
            Extras {
                usage: Some(sink.clone()),
                ..Default::default()
            },
        );
        let (snap, mut rx) = handle.attach().await.unwrap();
        assert_eq!(snap.billing, Some(low_types::Billing::Metered));
        assert!(snap.price.is_some());
        let long = "notes about the parser ".repeat(6_000);
        let first = turn(&handle, &mut rx, &long).await;
        assert_eq!(finished_stats(&first).requests, 1);
        // The context is full: the next turn compacts before it sends the message.
        let second = turn(&handle, &mut rx, "go on").await;
        assert!(second.iter().any(|e| matches!(
            e,
            Event::CompactionStarted(Compaction { in_turn: true, .. })
        )));
        let stats = finished_stats(&second);
        assert_eq!(stats.requests, 2, "the summary and the answer");
        let records = sink.records();
        assert_eq!(records.len(), 3, "{records:?}");
        let summary = &records[1];
        assert_eq!(summary.kind, UsageKind::Compaction);
        assert_eq!(summary.turn, Some(2), "the turn it ran in");
        let answer_input = stats.usage.input - summary.usage.input;
        assert!(summary.usage.input > 0 && answer_input > 0);
        let cost = summary.cost_usd.expect("priced at the fixed rate");
        assert!(stats.cost_usd.unwrap() > cost);
        assert!(summary.price.as_deref().unwrap().starts_with("fixed:"));

        // `/compact` between turns joins the session's totals, and a resume keeps them.
        handle.send(Op::Command {
            command: Command::Compact,
        });
        until(&mut rx, |e| {
            matches!(e, Event::CompactionFinished { ok: true, .. })
        })
        .await;
        let (live, _rx) = handle.attach().await.unwrap();
        assert_eq!((live.stats.turns, live.stats.requests), (2, 4));
        handle.send(Op::Shutdown);
        handle.closed().await;
        let loaded = crate::session::load(&session_log(&paths, &dir, &snap)).unwrap();
        assert_eq!(loaded.stats.requests, 4);
        assert_eq!(loaded.stats.usage, live.stats.usage);
        assert!((loaded.stats.cost_usd - live.stats.cost_usd).abs() < 1e-12);
        assert_eq!(loaded.usage_seq, 4);
        let resumed = spawn(EngineConfig {
            resume: Some(loaded),
            ..config(
                Arc::new(MockProvider::new([])),
                dir.clone(),
                true,
                PermissionMode::Ask,
            )
        });
        assert_eq!(resumed.attach().await.unwrap().0.stats.requests, 4);
        resumed.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_summary_after_a_refusal_for_size_leaves_each_file_out_with_a_line() {
        let file = low_types::FileBlock {
            blob: low_types::BlobId("c".repeat(64)),
            name: "report.pdf".into(),
            media_type: "application/pdf".into(),
            kind: low_types::FileKind::Pdf,
            bytes: 1_000,
            facts: low_types::FileFacts {
                pages: Some(12),
                ..Default::default()
            },
            n: 1,
            form: low_types::FileForm::Auto,
            part: None,
            edge: None,
        };
        let items = vec![low_types::TranscriptItem {
            id: low_types::ItemId(1),
            epoch: 0,
            turn: 1,
            origin: low_types::Origin::User,
            message: Message::new(
                Role::User,
                vec![
                    ContentBlock::File(file),
                    ContentBlock::Text {
                        text: "sum it up".into(),
                    },
                ],
            ),
            tokens: low_types::TokenCount { n: 1, exact: false },
            shown: Shown::default(),
        }];
        let slim = slim_for_summary(&items);
        assert_eq!(
            slim[0].content[0],
            ContentBlock::Text {
                text: "[A file was attached here: report.pdf (PDF, 12 pages). It is left out of \
                       this summary request.]"
                    .into()
            }
        );
    }

    #[test]
    fn a_summary_after_a_refusal_for_size_cuts_long_outputs_to_their_handle() {
        use low_types::{ItemId, Origin, TokenCount, TranscriptItem};
        let item = |id: u64, turn: u32, origin: Origin, message: Message| TranscriptItem {
            id: ItemId(id),
            epoch: 0,
            turn,
            origin,
            message,
            tokens: TokenCount { n: 1, exact: false },
            shown: Shown::default(),
        };
        let long: String = (0..1000).map(|i| format!("line {i}\n")).collect();
        let result = |id: &str, text: &str| ContentBlock::ToolResult {
            tool_use_id: id.into(),
            content: vec![ResultPart::Text { text: text.into() }],
            is_error: false,
        };
        let items = vec![
            item(
                1,
                1,
                Origin::User,
                Message::new(
                    Role::User,
                    vec![
                        ContentBlock::Image {
                            media_type: "image/png".into(),
                            data: "AAAA".into(),
                        },
                        ContentBlock::Text { text: "see".into() },
                    ],
                ),
            ),
            item(
                2,
                1,
                Origin::ToolResults,
                Message::new(Role::User, vec![result("a", "short"), result("b", &long)]),
            ),
            item(
                3,
                2,
                Origin::ToolResults,
                Message::new(Role::User, vec![result("c", &format!("[#2.1]\n{long}"))]),
            ),
        ];
        let slim = slim_for_summary(&items);
        assert_eq!(slim.len(), 3);
        assert_eq!(
            slim[0].content[0],
            ContentBlock::Text {
                text: SLIM_IMAGE.into()
            }
        );
        let text = |m: &Message, i: usize| match &m.content[i] {
            ContentBlock::ToolResult { content, .. } => match &content[0] {
                ResultPart::Text { text } => text.clone(),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        };
        assert_eq!(text(&slim[1], 0), "short", "short outputs stay");
        let cut = text(&slim[1], 1);
        assert!(cut.starts_with("[#1.2]\nline 0\n"), "{cut}");
        assert_eq!(cut.lines().count(), 1 + SLIM_LINES + 1);
        assert!(cut.ends_with("recall #1.2 reads them.]"), "{cut}");
        // A result that has its handle already keeps one, and the count starts again
        // each turn.
        let cut = text(&slim[2], 0);
        assert!(cut.starts_with("[#2.1]\nline 0\n"), "{cut}");
        assert_eq!(cut.matches("[#2.1]").count(), 1);
        // The transcript itself is untouched.
        assert_eq!(text(&items[1].message, 1), long);
    }

    #[tokio::test]
    async fn web_search_is_offered_where_the_config_profile_rules_and_model_allow() {
        let dir = tmp("websearch");
        let engine = |edit: &dyn Fn(&mut EngineConfig)| {
            let mut cfg = config(
                Arc::new(MockProvider::new([])),
                dir.clone(),
                true,
                PermissionMode::Ask,
            );
            cfg.kind = ProviderKind::Anthropic;
            cfg.model = "claude-opus-5-5".into();
            cfg.model_ref = ModelRef::new("anthropic", "claude-opus-5-5");
            edit(&mut cfg);
            let (_ops, ops_rx) = mpsc::unbounded_channel();
            let (_att, att_rx) = mpsc::unbounded_channel();
            Engine::new(cfg, Extras::default(), ops_rx, att_rx)
        };
        let search = vec![ServerTool::WebSearch { max_uses: None }];
        let e = engine(&|_| {});
        assert_eq!(e.server_tools(), search, "a Claude model, by default");
        assert_eq!(*e.ctx.epoch().server_tools, *search, "and the epoch has it");
        let dated = engine(&|c| c.model = "claude-opus-5-5-20261001".into());
        assert_eq!(dated.server_tools(), search, "a dated id is the same model");
        assert!(
            engine(&|c| c.config.tools.web_search = false)
                .server_tools()
                .is_empty()
        );
        assert!(
            engine(&|c| c.config.permissions.deny = vec!["web_search".into()])
                .server_tools()
                .is_empty()
        );
        let mut lean = crate::profiles::ProfileSpec::default();
        lean.info.tools = vec!["read".into()];
        assert!(
            engine(&|c| c.profile = lean.clone())
                .server_tools()
                .is_empty(),
            "a profile without it"
        );
        let mut searcher = crate::profiles::ProfileSpec::default();
        searcher.info.tools = vec!["read".into(), "web_search".into()];
        assert_eq!(
            engine(&|c| c.profile = searcher.clone()).server_tools(),
            search,
            "a profile that names it"
        );
        // Never local, nor on the ChatGPT plan route by default, whatever the model says it
        // takes.
        for kind in [ProviderKind::LlamaServer, ProviderKind::OpenAiResponses] {
            let mut e = engine(&|c| c.kind = kind);
            e.caps = Some(Capabilities {
                web_search: true,
                ..Default::default()
            });
            assert!(e.server_tools().is_empty(), "{kind:?}");
        }
        // The plan route with `[providers.chatgpt] web_search = true`: offered on the
        // setting alone (its models say nothing of hosted tools), the rest still applying.
        let plan = |edit: &dyn Fn(&mut EngineConfig)| {
            engine(&|c| {
                c.kind = ProviderKind::OpenAiResponses;
                c.model = "gpt-6-luna".into();
                c.model_ref = ModelRef::new("chatgpt", "gpt-6-luna");
                c.config.providers.insert(
                    "chatgpt".into(),
                    crate::config::ProviderConfig {
                        parallel: None,
                        kind: crate::config::ProviderType::Chatgpt,
                        base_url: None,
                        api_key_env: None,
                        headers: Default::default(),
                        models: Vec::new(),
                        hide: Vec::new(),
                        body_encoding: Default::default(),
                        web_search: Some(true),
                    },
                );
                edit(c);
            })
        };
        let on = plan(&|_| {});
        assert_eq!(on.server_tools(), search, "opted in");
        assert_eq!(*on.ctx.epoch().server_tools, *search, "for the epoch");
        assert!(
            plan(&|c| c.config.tools.web_search = false)
                .server_tools()
                .is_empty()
        );
        assert!(
            plan(&|c| c.config.permissions.deny = vec!["web_search".into()])
                .server_tools()
                .is_empty()
        );
        assert!(
            plan(&|c| c.profile = lean.clone())
                .server_tools()
                .is_empty(),
            "a profile without it"
        );
        assert!(
            plan(&|c| c.config.providers.get_mut("chatgpt").unwrap().web_search = Some(false))
                .server_tools()
                .is_empty()
        );
        assert!(
            plan(&|c| c.model_ref = ModelRef::new("chatgpt-work", "gpt-6-luna"))
                .server_tools()
                .is_empty(),
            "another slot keeps its own setting"
        );
        // Any other provider can turn it off.
        assert!(
            engine(&|c| {
                c.config.providers.insert(
                    "anthropic".into(),
                    crate::config::ProviderConfig {
                        parallel: None,
                        kind: crate::config::ProviderType::Anthropic,
                        base_url: None,
                        api_key_env: None,
                        headers: Default::default(),
                        models: Vec::new(),
                        hide: Vec::new(),
                        body_encoding: Default::default(),
                        web_search: Some(false),
                    },
                );
            })
            .server_tools()
            .is_empty()
        );
        // A model LOW knows nothing of is offered none.
        assert!(
            engine(&|c| c.model = "claude-unknown".into())
                .server_tools()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_paused_turn_is_sent_again_as_it_is_and_ends_once() {
        let dir = tmp("pause");
        let search = |raw: &str| ContentBlock::Opaque {
            origin: ProviderKind::Anthropic,
            raw: raw.into(),
        };
        let mock = Arc::new(MockProvider::new([
            MockReply {
                blocks: vec![
                    search(
                        r#"{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{"query":"low"}}"#,
                    ),
                    search(
                        r#"{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[]}"#,
                    ),
                ],
                stop: StopReason::PauseTurn,
            },
            MockReply::text("Found it."),
        ]));
        let handle = spawn(config(mock.clone(), dir.clone(), true, PermissionMode::Ask));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("search for low"));
        let events = until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;
        let finished: Vec<&StopReason> = events
            .iter()
            .filter_map(|e| match e {
                Event::TurnFinished { reason, .. } => Some(reason),
                _ => None,
            })
            .collect();
        assert_eq!(finished, [&StopReason::EndTurn]);
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 2);
        let (a, b) = (&reqs[0].messages, &reqs[1].messages);
        assert_eq!(b.len(), a.len() + 1, "only the paused answer is added");
        assert_eq!(a[..], b[..a.len()]);
        assert_eq!(b[a.len()].role, Role::Assistant);
        assert!(
            matches!(&b[a.len()].content[0], ContentBlock::Opaque { raw, .. } if raw.contains("server_tool_use"))
        );
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The mock, telling the pages its answers cite just before each ends, as a provider
    /// that reads citations does.
    struct Citing(Arc<MockProvider>);

    #[async_trait::async_trait]
    impl Provider for Citing {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.0.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            use futures_util::StreamExt;
            let events: Vec<_> = self.0.stream(req, cancel).await?.collect().await;
            let mut out = Vec::new();
            for e in events {
                if matches!(e, Ok(StreamEvent::Finished { .. })) {
                    out.push(Ok(StreamEvent::Sources {
                        sources: vec![
                            low_types::WebSource::new("https://blog.rust-lang.org/a", "Rust"),
                            low_types::WebSource::new("https://lwn.net/b", "LWN"),
                        ],
                    }));
                }
                out.push(e);
            }
            Ok(Box::pin(futures_util::stream::iter(out)))
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.0.cache_profile()
        }
    }

    #[tokio::test]
    async fn an_answer_keeps_its_cited_pages_and_counts_its_searches() {
        let dir = tmp("cited");
        let search = |raw: &str| ContentBlock::Opaque {
            origin: ProviderKind::Anthropic,
            raw: raw.into(),
        };
        let mock = Arc::new(MockProvider::new([MockReply {
            blocks: vec![
                search(
                    r#"{"type":"server_tool_use","id":"srvtoolu_1","name":"web_search","input":{"query":"rust news"}}"#,
                ),
                search(
                    r#"{"type":"web_search_tool_result","tool_use_id":"srvtoolu_1","content":[]}"#,
                ),
                ContentBlock::Text {
                    text: "Rust 2027 is out.".into(),
                },
            ],
            stop: StopReason::EndTurn,
        }]));
        let handle = spawn(config(
            Arc::new(Citing(mock.clone())),
            dir.clone(),
            true,
            PermissionMode::Ask,
        ));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("what is new in rust?"));
        let events = until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;
        let answer = events
            .iter()
            .find_map(|e| match e {
                Event::ItemCommitted(i) if i.origin == low_types::Origin::Assistant => {
                    Some(i.clone())
                }
                _ => None,
            })
            .unwrap();
        let urls: Vec<&str> = answer
            .shown
            .sources
            .iter()
            .map(|s| s.url.as_str())
            .collect();
        assert_eq!(urls, ["https://blog.rust-lang.org/a", "https://lwn.net/b"]);
        // The message itself is the provider's, unchanged.
        assert_eq!(answer.message.content.len(), 3);
        let searches: Vec<u32> = events
            .iter()
            .filter_map(|e| match e {
                Event::Usage { usage, .. } => Some(usage.web_searches),
                _ => None,
            })
            .collect();
        assert_eq!(searches, [1]);
        // Shown live first: running, then done as the answer keeps it, before the answer.
        let live: Vec<(usize, low_types::HostedPhase, &str)> = events
            .iter()
            .enumerate()
            .filter_map(|(at, e)| match e {
                Event::HostedTool(c) => Some((at, c.phase, c.search.query.as_str())),
                _ => None,
            })
            .collect();
        let committed = events
            .iter()
            .position(|e| matches!(e, Event::ItemCommitted(i) if i.origin == low_types::Origin::Assistant))
            .unwrap();
        assert_eq!(
            live.iter().map(|(_, p, q)| (*p, *q)).collect::<Vec<_>>(),
            [
                (low_types::HostedPhase::Running, "rust news"),
                (low_types::HostedPhase::Done, "rust news"),
            ]
        );
        assert!(live.iter().all(|(at, ..)| *at < committed));
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The mock, except that the request numbered `refuse` (from 1) is refused for its size.
    struct TooLarge {
        inner: Arc<MockProvider>,
        refuse: usize,
        calls: Mutex<usize>,
    }

    #[async_trait::async_trait]
    impl Provider for TooLarge {
        fn id(&self) -> &str {
            "mock"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::Mock
        }
        async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: ChatRequest,
            cancel: CancellationToken,
        ) -> Result<low_providers::EventStream, ProviderError> {
            let n = {
                let mut c = self.calls.lock().unwrap();
                *c += 1;
                *c
            };
            if n == self.refuse {
                return Err(ProviderError::BodyTooLarge {
                    bytes: 1_400_000,
                    limit: 1_048_576,
                });
            }
            self.inner.stream(req, cancel).await
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    #[tokio::test]
    async fn a_body_too_large_compacts_with_long_outputs_cut_then_goes_on() {
        let dir = tmp("toolarge");
        let big: String = (0..300)
            .map(|i| format!("row {i} of the big file\n"))
            .collect();
        std::fs::write(dir.join("big.txt"), &big).unwrap();
        let mock = Arc::new(MockProvider::new([
            MockReply::tool("c1", "read", json!({"path": "big.txt"})),
            // The second request is refused; this answers the summary request.
            MockReply::text("The user asked to read big.txt; it holds 300 numbered rows."),
            MockReply::text("It has 300 rows."),
        ]));
        let provider = Arc::new(TooLarge {
            inner: mock.clone(),
            refuse: 2,
            calls: Mutex::new(0),
        });
        let handle = spawn(config(provider, dir.clone(), true, PermissionMode::Ask));
        let (_snap, mut rx) = handle.attach().await.unwrap();
        handle.send(Op::user("read big.txt"));
        let events = until(&mut rx, |e| matches!(e, Event::TurnFinished { .. })).await;
        assert!(
            events.iter().any(|e| matches!(
                e,
                Event::EpochStarted {
                    reason: EpochReason::Compaction,
                    ..
                }
            )),
            "{events:?}"
        );
        assert!(matches!(
            events.last(),
            Some(Event::TurnFinished {
                reason: StopReason::EndTurn,
                ..
            })
        ));
        let reqs = mock.requests.lock().unwrap().clone();
        assert_eq!(reqs.len(), 3, "the read, the summary, the answer");
        let summary = &reqs[1].messages;
        assert!(
            summary
                .last()
                .unwrap()
                .text()
                .contains("about to be cleared")
        );
        let output = summary
            .iter()
            .flat_map(|m| &m.content)
            .find_map(|b| match b {
                ContentBlock::ToolResult { content, .. } => match &content[0] {
                    ResultPart::Text { text } => Some(text.clone()),
                    _ => None,
                },
                _ => None,
            })
            .unwrap();
        assert!(
            output.contains("bytes left out of this summary request"),
            "{output}"
        );
        assert!(output.len() < 4096, "{}", output.len());
        // The answer's request is the new epoch's: the summary, then nothing of the old.
        assert!(reqs[2].messages[0].text().contains("<summary"));
        handle.send(Op::Shutdown);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
