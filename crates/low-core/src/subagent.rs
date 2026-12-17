//! Sub-agents: the `task` tool runs a child engine on a self-contained, read-only job and
//! returns its report (docs/agents.md). The parent relays the child's approvals.
//!
//! The engine runs them (`Engine::run_tasks`): each child is an engine of its own, spawned
//! with [`ChildOf`] in its extras, with its own context, step, time and token budgets.
//!
//! Several `task` calls in one answer run as a batch (the plan for parallel sub-agents,
//! 2.3 to 2.5): [`parallel_for`] says how many at once, a [`Scheduler`] starts them in call
//! order, a [`Throttle`] shared by the batch backs off when the provider limits requests,
//! and a [`TurnBudget`] holds the turn's sub-agents to their shared limits. This module is
//! pure logic, tested without an engine.
//!
//! A sub-agent's transcript (the plan for seamless history, 5.1) is watched by attaching
//! to its own engine while it runs ([`Children`], `EngineHandle::attach_agent`) and read
//! from its own log once it ended ([`saved`]); [`watch`] picks one.

use crate::config::{AgentsConfig, Config};
use crate::engine::{EngineHandle, WeakEngineHandle};
use crate::permissions::Rule;
use low_types::{
    AgentLimit, AgentNode, AgentStepState, AgentTrace, Event, ModelRef, ProviderKind, Snapshot,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// The most sub-agents at once (`[agents] parallel`, `[providers.<id>] parallel`).
pub const PARALLEL_MAX: u32 = 24;
/// The most `task` calls one answer starts; the rest are refused. As many as may run at
/// once, so one step can fill every slot.
pub const BATCH_MAX: usize = PARALLEL_MAX as usize;
/// A live sub-agent's steps kept in a snapshot.
pub const STEPS_KEPT: usize = 50;

/// What makes an engine a sub-agent (`Extras::child`).
#[derive(Clone, Debug)]
pub struct ChildOf {
    /// Where its log goes, instead of the project's sessions folder: the parent session's
    /// `agents/` folder.
    pub root: PathBuf,
    /// The built-in tools it gets (`[agents] tools`).
    pub tools: Vec<String>,
    /// The parent's session rules, granted to the child too.
    pub granted: Vec<Rule>,
    /// The task's description, which its relayed approvals carry.
    pub label: String,
    /// The session that ran `task`: the child's usage records name it.
    pub parent: low_types::SessionId,
    /// The parent's `task` call: the sub-agent's node in the tree.
    pub call: String,
    /// Cancelled to stop this sub-agent alone (`Op::StopAgent`, a turn limit). Its turns'
    /// tokens are children of it, so its stream, its tool and its retry wait end at once.
    pub stop: CancellationToken,
    /// Shared by the batch: when a request may start, and how many run at once.
    pub throttle: Arc<Throttle>,
    /// Held by a sub-agent's command that may write, so one runs at a time among the
    /// session's sub-agents.
    pub bash_turn: Arc<tokio::sync::Mutex<()>>,
    /// The parent's shell: the child's commands and environment note use it, so parent
    /// and child never disagree. `None`: the child resolves its own (tests).
    pub shell: Option<Arc<crate::shell::ShellSpec>>,
    /// The parent's command checkpoints: what a child's command changes is rewound with
    /// the parent's session. `None`: the child keeps its own (tests).
    pub checkpoint: Option<Arc<crate::checkpoint::Checkpoints>>,
}

impl ChildOf {
    /// A child of `parent` for the call `call`, with a fresh stop token, a throttle of one
    /// and a command turn of its own: what a batch of one has.
    pub fn new(
        root: PathBuf,
        tools: Vec<String>,
        granted: Vec<Rule>,
        label: String,
        parent: low_types::SessionId,
        call: String,
    ) -> Self {
        ChildOf {
            root,
            tools,
            granted,
            label,
            parent,
            call,
            stop: CancellationToken::new(),
            throttle: Arc::new(Throttle::new(1)),
            bash_turn: Arc::new(tokio::sync::Mutex::new(())),
            shell: None,
            checkpoint: None,
        }
    }
}

/// How many sub-agents run at once for a session on `model` (of `kind`): on LOW's own
/// llama-server (`local/<id>`), one for each slot its server has beside the
/// conversation's ([`crate::local::server_slots`], which the computer decides), at least
/// 1; else `[providers.<id>] parallel` when set; 1 for another local server (Ollama, a
/// llama-server LOW did not start) and for an OpenAI-compatible server on a private
/// address; `[agents] parallel` otherwise (the ChatGPT plan too: its rate limits halve the
/// number while a batch runs, as any provider's do).
pub fn parallel_for(cfg: &Config, model: &ModelRef, kind: ProviderKind) -> u32 {
    if kind == ProviderKind::LlamaServer && model.provider == "local" {
        let slots = crate::local::server_slots(&model.model);
        return slots.saturating_sub(1).clamp(1, PARALLEL_MAX);
    }
    let pc = cfg.providers.get(&model.provider);
    if let Some(n) = pc.and_then(|p| p.parallel) {
        return n.clamp(1, PARALLEL_MAX);
    }
    if kind.is_local() {
        return 1;
    }
    if kind == ProviderKind::OpenAiCompat
        && pc
            .and_then(|p| p.base_url.as_deref())
            .is_some_and(private_host)
    {
        return 1;
    }
    cfg.agents.parallel()
}

/// Whether a sub-agent on `model` (of `kind`) reads its prompt into the conversation's own
/// cache: on a local server, unless it is LOW's own with a slot for each sub-agent
/// ([`crate::local::server_slots`]).
pub fn shares_cache(model: &ModelRef, kind: ProviderKind) -> bool {
    kind.is_local()
        && !(kind == ProviderKind::LlamaServer
            && model.provider == "local"
            && crate::local::server_slots(&model.model) > 1)
}

/// Whether `url`'s host is this computer or a private network: loopback (`localhost`,
/// 127/8, `::1`), 10/8, 172.16/12, 192.168/16, link-local, IPv6 unique-local, or a
/// `.local` name. A URL without a scheme is read as `http://`.
pub fn private_host(url: &str) -> bool {
    let parsed = reqwest::Url::parse(url)
        .ok()
        .filter(|u| u.host_str().is_some())
        .or_else(|| reqwest::Url::parse(&format!("http://{url}")).ok());
    let Some(host) = parsed.as_ref().and_then(|u| u.host_str()) else {
        return false;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => private_v4(ip),
        Ok(std::net::IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback()
                || ip.is_unspecified()
                || first & 0xfe00 == 0xfc00
                || first & 0xffc0 == 0xfe80
                || ip.to_ipv4_mapped().is_some_and(private_v4)
        }
        Err(_) => {
            let name = host.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local")
        }
    }
}

fn private_v4(ip: std::net::Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
}

/// How long without a refusal gives one slot back.
const RECOVER_EVERY: Duration = Duration::from_secs(60);

/// When a batch's requests may start and how many of its sub-agents run at once. One
/// refusal for rate holds every request back until its wait is over and halves the limit
/// (never below 1); a quiet minute gives one back, up to the limit it started with.
#[derive(Debug)]
pub struct Throttle {
    state: Mutex<ThrottleState>,
}

#[derive(Debug)]
struct ThrottleState {
    /// The limit the batch started with.
    limit: u32,
    /// How many may run now.
    allowed: u32,
    /// No request starts before this.
    not_before: Option<Instant>,
    /// The last refusal, moved on by a minute for each slot given back; `None` once the
    /// limit is whole again.
    last_refusal: Option<Instant>,
}

impl ThrottleState {
    /// Give back one slot for each quiet minute since the last refusal.
    fn recover(&mut self, now: Instant) {
        let Some(mut since) = self.last_refusal else {
            return;
        };
        while self.allowed < self.limit && now >= since + RECOVER_EVERY {
            self.allowed += 1;
            since += RECOVER_EVERY;
        }
        self.last_refusal = (self.allowed < self.limit).then_some(since);
    }
}

impl Throttle {
    pub fn new(limit: u32) -> Self {
        let limit = limit.max(1);
        Throttle {
            state: Mutex::new(ThrottleState {
                limit,
                allowed: limit,
                not_before: None,
                last_refusal: None,
            }),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, ThrottleState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many may run at once now.
    pub fn allowed(&self, now: Instant) -> u32 {
        let mut s = self.state();
        s.recover(now);
        s.allowed
    }

    /// A request was refused for rate and may go again after `wait`: no request of the
    /// batch starts before then. The limit halves (never below 1) unless the refusal came
    /// while an earlier one still held the batch back, which is the same burst. True when
    /// this halved the limit.
    pub fn limited(&self, now: Instant, wait: Duration) -> bool {
        let mut s = self.state();
        s.recover(now);
        let held = s.not_before.is_some_and(|t| t > now);
        let until = now + wait;
        s.not_before = Some(s.not_before.map_or(until, |t| t.max(until)));
        // Every refusal starts the quiet minute again.
        s.last_refusal = Some(now);
        if held || s.allowed <= 1 {
            return false;
        }
        s.allowed = (s.allowed / 2).max(1);
        true
    }

    /// The time before which no request of the batch starts, when it is later than `now`.
    pub fn not_before(&self, now: Instant) -> Option<Instant> {
        self.state().not_before.filter(|t| *t > now)
    }

    /// When the next slot comes back, while fewer than the limit the batch started with may
    /// run: a minute after the last refusal (moved on by the slots given back since).
    pub fn recovers_at(&self, now: Instant) -> Option<Instant> {
        let mut s = self.state();
        s.recover(now);
        s.last_refusal.map(|t| t + RECOVER_EVERY)
    }
}

/// How one step of a sub-agent ended, from its summary: `denied` and `interrupted` say so;
/// any other failure is `failed`.
pub fn step_state(ok: bool, detail: Option<&str>) -> AgentStepState {
    match (ok, detail) {
        (true, _) => AgentStepState::Done,
        (false, Some("denied")) => AgentStepState::Denied,
        (false, Some("interrupted")) => AgentStepState::Stopped,
        (false, _) => AgentStepState::Failed,
    }
}

/// `wait` plus up to 25 %, from a hash of the sub-agent's id and the attempt, so a batch
/// does not come back in one instant and a test can predict it.
pub fn jitter(id: &str, attempt: u32, wait: Duration) -> Duration {
    // FNV-1a: stable across runs and Rust versions, unlike the std hasher.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.bytes().chain(attempt.to_le_bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let part = u128::from(h % 2501); // 0 to 2500 ten-thousandths: up to 25 %
    let extra = wait.as_nanos() * part / 10_000;
    wait + Duration::from_nanos(u64::try_from(extra).unwrap_or(u64::MAX))
}

/// Where each call of a batch is: queued, running or ended.
#[derive(Clone, Debug)]
pub struct Scheduler {
    calls: Vec<Slot>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    Queued,
    Running,
    Ended,
}

impl Scheduler {
    pub fn new(calls: usize) -> Self {
        Scheduler {
            calls: vec![Slot::Queued; calls],
        }
    }

    /// The queued calls that may start now, in call order, while fewer than `allowed`
    /// run.
    pub fn startable(&self, allowed: u32) -> Vec<usize> {
        let free = (allowed as usize).saturating_sub(self.running());
        self.calls
            .iter()
            .enumerate()
            .filter(|(_, s)| **s == Slot::Queued)
            .map(|(i, _)| i)
            .take(free)
            .collect()
    }

    pub fn started(&mut self, i: usize) {
        if let Some(s) = self.calls.get_mut(i) {
            *s = Slot::Running;
        }
    }

    /// It ended, or will never start.
    pub fn ended(&mut self, i: usize) {
        if let Some(s) = self.calls.get_mut(i) {
            *s = Slot::Ended;
        }
    }

    pub fn running(&self) -> usize {
        self.calls.iter().filter(|s| **s == Slot::Running).count()
    }

    pub fn finished(&self) -> bool {
        self.calls.iter().all(|s| *s == Slot::Ended)
    }
}

/// What a turn's sub-agents have spent together, against `[agents] turn_max_tokens`,
/// `turn_timeout_secs` and `turn_max_cost_usd` (each 0 for no limit).
#[derive(Clone, Debug, PartialEq)]
pub struct TurnBudget {
    /// Input tokens of all the turn's sub-agents.
    pub tokens: u64,
    /// Their cost, of the requests that had a price.
    pub cost_usd: f64,
    /// Time during which at least one ran and was not waiting for the user.
    pub ran: Duration,
    max_tokens: u64,
    max_time: Duration,
    max_cost_usd: f64,
}

impl TurnBudget {
    pub fn of(cfg: &AgentsConfig) -> Self {
        TurnBudget {
            tokens: 0,
            cost_usd: 0.0,
            ran: Duration::ZERO,
            max_tokens: cfg.turn_max_tokens,
            max_time: Duration::from_secs(cfg.turn_timeout_secs),
            max_cost_usd: cfg.turn_max_cost_usd,
        }
    }

    /// One request of a sub-agent: its prompt tokens and, when it had a price, its cost.
    pub fn add(&mut self, prompt_tokens: u64, cost_usd: Option<f64>) {
        self.tokens += prompt_tokens;
        self.cost_usd += cost_usd.unwrap_or(0.0);
    }

    /// More time ran.
    pub fn ran(&mut self, more: Duration) {
        self.ran += more;
    }

    /// The time left before the turn's time limit; `None` with no limit.
    pub fn left(&self) -> Option<Duration> {
        (!self.max_time.is_zero()).then(|| self.max_time.saturating_sub(self.ran))
    }

    /// The limit reached, if one is: tokens, then time, then cost.
    pub fn spent(&self) -> Option<Limit> {
        if self.max_tokens > 0 && self.tokens >= self.max_tokens {
            return Some(Limit::TurnTokens(self.max_tokens));
        }
        if !self.max_time.is_zero() && self.ran >= self.max_time {
            return Some(Limit::TurnTime(self.max_time.as_secs()));
        }
        if self.max_cost_usd > 0.0 && self.cost_usd >= self.max_cost_usd {
            return Some(Limit::TurnCost(self.max_cost_usd));
        }
        None
    }
}

/// A finished sub-agent's steps, from its own log: the answers' tool calls, titled as the
/// engine titled them (else with [`low_types::tool_title`]), with their `Record::Tool`
/// summaries, in order. A step's start is the end of the request that asked for it, plus
/// the steps before it in that answer. A call with no summary (the sub-agent was stopped
/// while it ran) is `stopped`. Lines this version cannot read are skipped; a log that is
/// gone is the IO error.
pub fn read_trace(log: &Path) -> std::io::Result<AgentTrace> {
    use crate::session::Record;
    use low_types::{AgentStep, Role};
    use std::io::BufRead;

    let file = std::fs::File::open(log)?;
    let mut steps: Vec<AgentStep> = Vec::new();
    // The answer each step came from, to place its start after its siblings'.
    let mut answer_of: Vec<usize> = Vec::new();
    let mut answers = 0usize;
    let mut asked_at: u64 = 0;
    for line in std::io::BufReader::new(file).lines() {
        let line = line?;
        let Ok(record) = serde_json::from_str::<Record>(&line) else {
            continue;
        };
        match record {
            Record::Usage { r } => asked_at = u64::try_from(r.at_ms).unwrap_or(0),
            Record::Item { item } if item.message.role == Role::Assistant => {
                let mut any = false;
                for (id, name, input) in item.message.tool_uses() {
                    any = true;
                    steps.push(AgentStep {
                        id: id.to_string(),
                        title: low_types::tool_title(name, input),
                        label: None,
                        state: AgentStepState::Stopped,
                        detail: None,
                        at_ms: asked_at,
                        elapsed_ms: None,
                    });
                    answer_of.push(answers);
                }
                answers += usize::from(any);
            }
            Record::Tool {
                call,
                summary,
                label,
                ..
            } => {
                let Some(step) = steps.iter_mut().rev().find(|s| s.id == call) else {
                    continue;
                };
                step.state = step_state(summary.ok, summary.detail.as_deref());
                if !summary.title.is_empty() {
                    step.title = summary.title;
                }
                step.detail = summary.detail;
                step.label = label;
                step.elapsed_ms = Some(summary.elapsed_ms);
            }
            _ => {}
        }
    }
    // The calls of one answer run one after another: each starts when the one before ends.
    for i in 1..steps.len() {
        if answer_of[i] == answer_of[i - 1] {
            steps[i].at_ms = steps[i - 1].at_ms + steps[i - 1].elapsed_ms.unwrap_or(0);
        }
    }
    Ok(AgentTrace { steps, earlier: 0 })
}

// ---------------------------------------------------------------------------------------
// Watching one sub-agent (the plan for seamless history, 5.1)

/// The live children of one session's engine, by the parent's `task` call: what
/// [`EngineHandle::attach_agent`] reaches. The engine's handle and the engine share it
/// (`Extras::children`); the host's front before a session keeps the same one across a
/// hibernation. A batch puts each child in when it starts and takes the batch's out once
/// they closed, and a lookup drops a handle whose engine has stopped. It holds weak
/// handles, so it never keeps a child alive: the batch that started it does.
#[derive(Default)]
pub struct Children {
    live: Mutex<HashMap<String, WeakEngineHandle>>,
}

impl Children {
    /// The child of `call` started ([`crate::engine`]'s batch).
    pub(crate) fn insert(&self, call: &str, child: &EngineHandle) {
        self.lock().insert(call.to_string(), child.downgrade());
    }

    /// The batch of these calls ended.
    pub(crate) fn remove<'a>(&self, calls: impl IntoIterator<Item = &'a str>) {
        let mut live = self.lock();
        for call in calls {
            live.remove(call);
        }
    }

    /// The child of `call`, while its engine runs.
    pub(crate) fn get(&self, call: &str) -> Option<EngineHandle> {
        let mut live = self.lock();
        let found = live.get(call)?.upgrade();
        if found.is_none() {
            live.remove(call);
        }
        found
    }

    /// How many children it holds (a stopped one counts until it is looked up or its batch
    /// ends).
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    /// It holds no child.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, WeakEngineHandle>> {
        self.live.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a sub-agent's transcript is made from ([`watch`]).
#[derive(Debug)]
pub enum Watch {
    /// It runs: its state now (the text streaming included) and its events from then on,
    /// one more subscriber of the child, as the parent is.
    Live(Box<Snapshot>, mpsc::UnboundedReceiver<Event>),
    /// It ended: its conversation, read from its own log ([`saved`]).
    Saved(Box<Snapshot>),
    /// Queued, or never started: it has no log yet.
    NotStarted,
    /// Its log is gone (or no longer reads as one).
    Missing,
}

/// A sub-agent's transcript: [`Watch::Live`] when the engine's child for `node.call`
/// answers; else [`Watch::Saved`] from `node.log`, read on a blocking thread;
/// [`Watch::Missing`] when that log is gone; [`Watch::NotStarted`] when the node has no log.
pub async fn watch(engine: &EngineHandle, node: &AgentNode) -> Watch {
    if let Some((snapshot, events)) = engine.attach_agent(&node.call).await {
        return Watch::Live(Box::new(snapshot), events);
    }
    let Some(log) = node.log.as_ref().map(PathBuf::from) else {
        return Watch::NotStarted;
    };
    match tokio::task::spawn_blocking(move || saved(&log)).await {
        Ok(Ok(snapshot)) => Watch::Saved(Box::new(snapshot)),
        Ok(Err(e)) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::debug!("a sub-agent's log does not read: {e}");
            }
            Watch::Missing
        }
        Err(e) => {
            tracing::debug!("a sub-agent's log was not read: {e}");
            Watch::Missing
        }
    }
}

/// A finished sub-agent's conversation from its own log (`session::load`), as a snapshot
/// that is not busy: its session info, items, model and stats; everything else empty. A
/// log without its header is [`std::io::ErrorKind::InvalidData`].
pub fn saved(log: &Path) -> std::io::Result<Snapshot> {
    let loaded = crate::session::load(log)?;
    let session = loaded.info.ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{}: not a session log", log.display()),
        )
    })?;
    let model = loaded
        .model
        .parse()
        .unwrap_or_else(|_| ModelRef::new("", loaded.model.as_str()));
    Ok(Snapshot {
        processes: Vec::new(),
        session,
        items: loaded.items,
        live: None,
        pending: Vec::new(),
        meter: Default::default(),
        todos: Vec::new(),
        changes: Vec::new(),
        pins: Vec::new(),
        queued: Vec::new(),
        mode: Default::default(),
        model,
        reasoning: None,
        reasoning_control: None,
        stats: loaded.stats,
        server: None,
        busy: false,
        problem: None,
        place: None,
        auto_allowed: None,
        modes: Vec::new(),
        billing: None,
        price: None,
        profile: None,
        vision: None,
        inputs: None,
        agents: Vec::new(),
        agents_off: None,
    })
}

/// The notice when one step asked for more sub-agents than start from one step:
/// "Only 24 sub-agents start from one step; 4 were not started."
pub fn too_many_notice(left_out: usize) -> String {
    let were = if left_out == 1 { "was" } else { "were" };
    format!("Only {BATCH_MAX} sub-agents start from one step; {left_out} {were} not started.")
}

/// The notice the first time a batch's limit halves: "The provider is limiting requests.
/// Sub-agents now run 2 at a time and wait before they retry."
pub fn throttled_notice(allowed: u32) -> String {
    format!(
        "The provider is limiting requests. Sub-agents now run {allowed} at a time and wait \
         before they retry."
    )
}

/// `1M`, `1.5M`, `300K`, `950`: a token limit in a notice.
fn short_count(n: u64) -> String {
    let (unit, div) = match n {
        1_000_000.. => ("M", 1_000_000),
        1_000.. => ("K", 1_000),
        _ => return n.to_string(),
    };
    let tenths = n * 10 / div;
    if tenths.is_multiple_of(10) {
        format!("{}{unit}", tenths / 10)
    } else {
        format!("{}.{}{unit}", tenths / 10, tenths % 10)
    }
}

/// `30 min`, `90 s`: a time limit in a notice.
fn short_time(secs: u64) -> String {
    if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{secs} s")
    }
}

/// Whether the `task` tool is offered to a model of `kind`: `[agents] enabled`, the engine
/// is not a child itself, and the model is not local unless `[agents] local`.
pub fn offered(cfg: &Config, kind: ProviderKind, child: bool) -> bool {
    cfg.agents.enabled && !child && (!kind.is_local() || cfg.agents.local)
}

/// The limit that stopped a sub-agent, or kept it from starting, as its result names it:
/// `[stopped: <limit>]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Limit {
    /// `[agents] max_steps` model steps.
    Steps(u32),
    /// `[agents] timeout_secs` of wall clock.
    Time(u64),
    /// `[agents] max_tokens` prompt tokens over its run.
    Tokens(u64),
    /// The user interrupted the parent's turn.
    Interrupted,
    /// `[agents] turn_max_tokens`: the turn's sub-agents together.
    TurnTokens(u64),
    /// `[agents] turn_timeout_secs`.
    TurnTime(u64),
    /// `[agents] turn_max_cost_usd`.
    TurnCost(f64),
    /// The user stopped this sub-agent (`Op::StopAgent`).
    ByUser,
    /// The plan's usage limit was reached in the batch.
    UsageLimit,
    /// More than this many `task` calls in one step ([`BATCH_MAX`]).
    TooMany(usize),
}

impl Limit {
    /// The marker appended to what the sub-agent wrote.
    pub fn marker(&self) -> String {
        match self {
            Limit::Steps(n) => format!("[stopped: step limit of {n}]"),
            Limit::Time(s) => format!("[stopped: time limit of {s} s]"),
            Limit::Tokens(n) => format!("[stopped: token limit of {n}]"),
            Limit::Interrupted => "[stopped: interrupted by the user]".into(),
            Limit::TurnTokens(n) => {
                format!("[stopped: this turn's sub-agents reached their token limit of {n}]")
            }
            Limit::TurnTime(s) => {
                format!("[stopped: this turn's sub-agents reached their time limit of {s} s]")
            }
            Limit::TurnCost(c) => {
                format!("[stopped: this turn's sub-agents reached their cost limit of ${c:.2}]")
            }
            Limit::ByUser => "[stopped by the user: do not start it again unless asked]".into(),
            Limit::UsageLimit => "[stopped: the plan's usage limit was reached]".into(),
            Limit::TooMany(n) => format!("[stopped: one step starts at most {n}]"),
        }
    }

    /// The result of a sub-agent that never started because of this limit.
    pub fn not_started(&self) -> String {
        let why = match self {
            Limit::Interrupted => return "Interrupted by the user before this ran.".into(),
            Limit::TooMany(n) => format!("one step starts at most {n}"),
            Limit::TurnTokens(n) => {
                format!("this turn's sub-agents reached their token limit of {n}")
            }
            Limit::TurnTime(s) => {
                format!("this turn's sub-agents reached their time limit of {s} s")
            }
            Limit::TurnCost(c) => {
                format!("this turn's sub-agents reached their cost limit of ${c:.2}")
            }
            Limit::ByUser => {
                return "This sub-agent was not started: the user stopped it. Do not start \
                        it again unless asked."
                    .into();
            }
            Limit::UsageLimit => "the plan's usage limit was reached".into(),
            Limit::Steps(n) => format!("step limit of {n}"),
            Limit::Time(s) => format!("time limit of {s} s"),
            Limit::Tokens(n) => format!("token limit of {n}"),
        };
        format!("This sub-agent was not started: {why}.")
    }

    /// The one notice a turn's limit gives when it stops the turn's sub-agents: "Sub-agents
    /// stopped: this turn reached its limit of 1M input tokens for sub-agents. Change it in
    /// Settings › Advanced › Sub-agents." `None` for a sub-agent's own limits and the rest.
    pub fn notice(&self) -> Option<String> {
        let what = match *self {
            Limit::TurnTokens(n) => format!("{} input tokens", short_count(n)),
            Limit::TurnTime(s) => short_time(s),
            Limit::TurnCost(c) => format!("${c:.2}"),
            _ => return None,
        };
        Some(format!(
            "Sub-agents stopped: this turn reached its limit of {what} for sub-agents. Change \
             it in Settings › Advanced › Sub-agents."
        ))
    }

    /// As a node carries it.
    pub fn wire(&self) -> AgentLimit {
        match *self {
            Limit::Steps(n) => AgentLimit::Steps(n),
            Limit::Time(s) => AgentLimit::Time(s),
            Limit::Tokens(n) => AgentLimit::Tokens(n),
            Limit::Interrupted => AgentLimit::Turn,
            Limit::TurnTokens(n) => AgentLimit::TurnTokens(n),
            Limit::TurnTime(s) => AgentLimit::TurnTime(s),
            Limit::TurnCost(c) => AgentLimit::TurnCost(c),
            Limit::ByUser => AgentLimit::User,
            Limit::UsageLimit => AgentLimit::UsageLimit,
            Limit::TooMany(n) => AgentLimit::TooMany(n as u32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offered_to_cloud_models_and_to_local_ones_only_when_asked() {
        let mut cfg = Config::default();
        assert!(offered(&cfg, ProviderKind::Anthropic, false));
        assert!(!offered(&cfg, ProviderKind::LlamaServer, false), "lean");
        assert!(!offered(&cfg, ProviderKind::Anthropic, true), "a child");
        cfg.agents.local = true;
        assert!(offered(&cfg, ProviderKind::LlamaServer, false));
        cfg.agents.enabled = false;
        assert!(!offered(&cfg, ProviderKind::Anthropic, false));
        assert!(!offered(&cfg, ProviderKind::LlamaServer, false));
    }

    fn with_provider(
        id: &str,
        kind: &str,
        base_url: Option<&str>,
        parallel: Option<u32>,
    ) -> Config {
        let mut text = format!("[providers.{id}]\ntype = \"{kind}\"\n");
        if let Some(u) = base_url {
            text.push_str(&format!("base_url = \"{u}\"\n"));
        }
        if let Some(n) = parallel {
            text.push_str(&format!("parallel = {n}\n"));
        }
        let mut cfg = Config::default();
        let pc: std::collections::BTreeMap<String, crate::config::ProviderConfig> =
            toml::from_str::<toml::Table>(&text).unwrap()["providers"]
                .clone()
                .try_into()
                .unwrap();
        cfg.providers.extend(pc);
        cfg
    }

    /// Every row of the plan's table (2.4).
    #[test]
    fn parallel_for_follows_the_model_and_the_provider() {
        let mut cfg = Config::default();
        let claude = ModelRef::new("anthropic", "claude");
        assert_eq!(parallel_for(&cfg, &claude, ProviderKind::Anthropic), 8);
        cfg.agents.parallel = 6;
        assert_eq!(parallel_for(&cfg, &claude, ProviderKind::Anthropic), 6);
        cfg.agents.parallel = 24;
        assert_eq!(parallel_for(&cfg, &claude, ProviderKind::Anthropic), 24);
        cfg.agents.parallel = 40;
        assert_eq!(
            parallel_for(&cfg, &claude, ProviderKind::OpenAi),
            PARALLEL_MAX
        );
        cfg.agents.parallel = 0;
        assert_eq!(parallel_for(&cfg, &claude, ProviderKind::Anthropic), 1);

        // LOW's own local server: a slot each beside the conversation's, whatever is set;
        // one until its server is known.
        let mut cfg = with_provider("local", "llama-server", None, Some(4));
        cfg.agents.parallel = 8;
        let local = ModelRef::new("local", "parallel-for-qwen");
        assert_eq!(parallel_for(&cfg, &local, ProviderKind::LlamaServer), 1);
        crate::local::note_slots("parallel-for-qwen", 4);
        assert_eq!(parallel_for(&cfg, &local, ProviderKind::LlamaServer), 3);
        crate::local::note_slots("parallel-for-qwen", 1);
        assert_eq!(parallel_for(&cfg, &local, ProviderKind::LlamaServer), 1);
        crate::local::forget_slots("parallel-for-qwen");
        // Another local server: one, unless its provider says.
        let ollama = ModelRef::new("ollama", "qwen");
        assert_eq!(parallel_for(&cfg, &ollama, ProviderKind::Ollama), 1);
        let cfg_ollama = with_provider("ollama", "ollama", None, Some(3));
        assert_eq!(parallel_for(&cfg_ollama, &ollama, ProviderKind::Ollama), 3);

        // The ChatGPT plan: `[agents] parallel`, as on any cloud model.
        let plan = ModelRef::new("chatgpt", "gpt-6.2-sol");
        assert_eq!(parallel_for(&cfg, &plan, ProviderKind::OpenAiResponses), 8);
        cfg.agents.parallel = 24;
        assert_eq!(parallel_for(&cfg, &plan, ProviderKind::OpenAiResponses), 24);
        cfg.agents.parallel = 2;
        assert_eq!(parallel_for(&cfg, &plan, ProviderKind::OpenAiResponses), 2);

        // A server on this computer or a private network: one; a public one: the setting.
        for url in [
            "http://127.0.0.1:8080/v1",
            "http://192.168.1.20:8000/v1",
            "http://box.local/v1",
        ] {
            let cfg = with_provider("lan", "openai-compatible", Some(url), None);
            let m = ModelRef::new("lan", "m");
            assert_eq!(
                parallel_for(&cfg, &m, ProviderKind::OpenAiCompat),
                1,
                "{url}"
            );
        }
        let cfg = with_provider(
            "hosted",
            "openai-compatible",
            Some("https://api.example.com/v1"),
            None,
        );
        let hosted = ModelRef::new("hosted", "m");
        assert_eq!(parallel_for(&cfg, &hosted, ProviderKind::OpenAiCompat), 8);

        // `[providers.<id>] parallel` wins over both, clamped to 1 to 24.
        for (set, want) in [(3, 3), (0, 1), (24, 24), (30, PARALLEL_MAX)] {
            let cfg = with_provider(
                "lan",
                "openai-compatible",
                Some("http://10.0.0.5/v1"),
                Some(set),
            );
            let m = ModelRef::new("lan", "m");
            assert_eq!(
                parallel_for(&cfg, &m, ProviderKind::OpenAiCompat),
                want,
                "{set}"
            );
        }
        let cfg = with_provider("chatgpt", "chatgpt", None, Some(6));
        assert_eq!(parallel_for(&cfg, &plan, ProviderKind::OpenAiResponses), 6);
    }

    #[test]
    fn only_a_server_without_slots_of_their_own_shares_the_conversations_cache() {
        let claude = ModelRef::new("anthropic", "claude");
        assert!(!shares_cache(&claude, ProviderKind::Anthropic));
        let ollama = ModelRef::new("ollama", "qwen");
        assert!(shares_cache(&ollama, ProviderKind::Ollama));
        let local = ModelRef::new("local", "shares-cache-qwen");
        assert!(shares_cache(&local, ProviderKind::LlamaServer));
        crate::local::note_slots("shares-cache-qwen", 3);
        assert!(!shares_cache(&local, ProviderKind::LlamaServer));
        crate::local::forget_slots("shares-cache-qwen");
    }

    #[test]
    fn private_hosts_are_this_computer_and_private_networks() {
        for url in [
            "http://localhost:8080/v1",
            "http://LOCALHOST/v1",
            "http://127.0.0.1:11434",
            "http://[::1]:8080/v1",
            "http://0.0.0.0:8000",
            "http://10.1.2.3/v1",
            "http://172.16.0.9/v1",
            "http://172.31.255.1/v1",
            "http://192.168.0.2:1234/v1",
            "http://169.254.10.10/v1",
            "http://[fd12:3456::1]/v1",
            "http://[fe80::1]/v1",
            "http://studio.local:8080/v1",
            "http://studio.local./v1",
            "192.168.1.5:8000/v1",
        ] {
            assert!(private_host(url), "{url}");
        }
        for url in [
            "https://api.openai.com/v1",
            "https://openrouter.ai/api/v1",
            "http://172.32.0.1/v1",
            "http://11.0.0.1/v1",
            "http://8.8.8.8",
            "http://[2001:db8::1]/v1",
            "https://local.example.com/v1",
            "",
            "not a url",
        ] {
            assert!(!private_host(url), "{url}");
        }
    }

    #[test]
    fn the_scheduler_starts_in_call_order_while_fewer_than_allowed_run() {
        let mut s = Scheduler::new(4);
        assert!(!s.finished());
        assert_eq!(s.startable(2), [0, 1]);
        s.started(0);
        s.started(1);
        assert_eq!(s.startable(2), Vec::<usize>::new());
        assert_eq!(
            s.startable(1),
            Vec::<usize>::new(),
            "the limit halved below what runs"
        );
        s.ended(1);
        assert_eq!((s.running(), s.startable(2)), (1, vec![2]));
        // A queued one stopped before it starts never starts.
        s.ended(2);
        assert_eq!(s.startable(2), [3]);
        s.started(3);
        s.ended(0);
        s.ended(3);
        assert!(s.finished());
        assert_eq!(s.running(), 0);
        assert!(Scheduler::new(0).finished());
    }

    #[test]
    fn a_refusal_gates_the_batch_and_halves_its_limit_once_per_burst() {
        let t0 = Instant::now();
        let t = Throttle::new(4);
        assert_eq!((t.allowed(t0), t.not_before(t0)), (4, None));

        assert!(
            t.limited(t0, Duration::from_secs(8)),
            "the first refusal halves"
        );
        assert_eq!(t.allowed(t0), 2);
        assert_eq!(t.not_before(t0), Some(t0 + Duration::from_secs(8)));
        // The rest of the burst, while the gate holds: no more halving; the gate moves only
        // later.
        let t1 = t0 + Duration::from_secs(1);
        assert!(!t.limited(t1, Duration::from_secs(2)));
        assert_eq!(t.allowed(t1), 2);
        assert_eq!(t.not_before(t1), Some(t0 + Duration::from_secs(8)));
        assert!(!t.limited(t1, Duration::from_secs(30)));
        assert_eq!(t.not_before(t1), Some(t1 + Duration::from_secs(30)));
        // Past the gate there is none.
        let t2 = t1 + Duration::from_secs(30);
        assert_eq!(t.not_before(t2), None);
        // A new refusal after the gate halves again, never below one.
        assert!(t.limited(t2, Duration::from_secs(2)));
        assert_eq!(t.allowed(t2), 1);
        let t3 = t2 + Duration::from_secs(3);
        assert!(!t.limited(t3, Duration::from_secs(2)), "one is the floor");
        assert_eq!(t.allowed(t3), 1);
    }

    #[test]
    fn a_quiet_minute_gives_one_back_up_to_the_limit() {
        let t0 = Instant::now();
        let t = Throttle::new(8);
        assert!(t.limited(t0, Duration::from_secs(1)));
        assert!(t.limited(t0 + Duration::from_secs(2), Duration::from_secs(1)));
        let last = t0 + Duration::from_secs(2);
        assert_eq!(t.allowed(last), 2);
        assert_eq!(t.recovers_at(last), Some(last + Duration::from_secs(60)));
        assert_eq!(t.allowed(last + Duration::from_secs(59)), 2);
        assert_eq!(t.allowed(last + Duration::from_secs(60)), 3);
        assert_eq!(
            t.recovers_at(last + Duration::from_secs(60)),
            Some(last + Duration::from_secs(120))
        );
        // A refusal starts the minute again (and halves: the gate is long gone).
        let again = last + Duration::from_secs(90);
        assert!(t.limited(again, Duration::from_secs(1)));
        assert_eq!(t.allowed(again), 1);
        assert_eq!(t.allowed(again + Duration::from_secs(119)), 2);
        assert_eq!(t.allowed(again + Duration::from_secs(120)), 3);
        // Never past the limit it started with.
        assert_eq!(t.allowed(again + Duration::from_secs(3600)), 8);
        assert_eq!(
            t.recovers_at(again + Duration::from_secs(3600)),
            None,
            "whole"
        );
        assert_eq!(t.allowed(again + Duration::from_secs(7200)), 8);
        assert!(t.limited(again + Duration::from_secs(7200), Duration::ZERO));
        assert_eq!(t.allowed(again + Duration::from_secs(7200)), 4);
    }

    #[test]
    fn a_batch_of_one_never_halves() {
        let t0 = Instant::now();
        let t = Throttle::new(1);
        assert!(!t.limited(t0, Duration::from_secs(4)));
        assert_eq!(t.allowed(t0), 1);
        assert_eq!(t.not_before(t0), Some(t0 + Duration::from_secs(4)));
        assert_eq!(Throttle::new(0).allowed(t0), 1);
        assert_eq!(t.recovers_at(t0), None, "nothing to give back");
    }

    #[test]
    fn a_steps_state_comes_from_its_summary() {
        use low_types::AgentStepState as S;
        assert_eq!(step_state(true, Some("3 matches")), S::Done);
        assert_eq!(step_state(false, Some("denied")), S::Denied);
        assert_eq!(step_state(false, Some("interrupted")), S::Stopped);
        assert_eq!(step_state(false, Some("exit 101")), S::Failed);
        assert_eq!(step_state(false, None), S::Failed);
    }

    #[test]
    fn jitter_adds_up_to_a_quarter_the_same_for_the_same_call() {
        let wait = Duration::from_secs(8);
        let mut seen = std::collections::BTreeSet::new();
        for id in ["20261202-1412-k3f9aq", "20261202-1412-m2x7pd", "a", ""] {
            for attempt in 1..=3 {
                let j = jitter(id, attempt, wait);
                assert!(j >= wait && j <= wait + wait / 4, "{id} {attempt}: {j:?}");
                assert_eq!(j, jitter(id, attempt, wait), "predictable");
                seen.insert(j);
            }
        }
        assert!(seen.len() > 6, "spread: {seen:?}");
        assert_eq!(jitter("a", 1, Duration::ZERO), Duration::ZERO);
    }

    #[test]
    fn the_turn_budget_says_which_limit_and_how_much_time_is_left() {
        let mut cfg = AgentsConfig::default();
        let b = TurnBudget::of(&cfg);
        assert_eq!(b.spent(), None);
        assert_eq!(
            b.left(),
            Some(Duration::from_secs(1800)),
            "the default: 30 minutes"
        );

        cfg.turn_max_tokens = 1000;
        cfg.turn_timeout_secs = 60;
        cfg.turn_max_cost_usd = 2.0;
        let mut b = TurnBudget::of(&cfg);
        b.add(600, Some(1.0));
        b.add(300, None);
        b.ran(Duration::from_secs(45));
        assert_eq!((b.tokens, b.cost_usd), (900, 1.0));
        assert_eq!(b.left(), Some(Duration::from_secs(15)));
        assert_eq!(b.spent(), None);
        b.add(100, None);
        assert_eq!(b.spent(), Some(Limit::TurnTokens(1000)));

        let mut b = TurnBudget::of(&cfg);
        b.ran(Duration::from_secs(61));
        assert_eq!(b.left(), Some(Duration::ZERO));
        assert_eq!(b.spent(), Some(Limit::TurnTime(60)));

        let mut b = TurnBudget::of(&cfg);
        b.add(10, Some(1.5));
        b.add(10, Some(0.5));
        assert_eq!(b.spent(), Some(Limit::TurnCost(2.0)));

        // 0 is no limit.
        cfg.turn_max_tokens = 0;
        cfg.turn_timeout_secs = 0;
        cfg.turn_max_cost_usd = 0.0;
        let mut b = TurnBudget::of(&cfg);
        b.add(u64::MAX / 2, Some(1e9));
        b.ran(Duration::from_secs(1 << 30));
        assert_eq!((b.spent(), b.left()), (None, None));
    }

    fn line(r: &crate::session::Record) -> String {
        serde_json::to_string(r).unwrap() + "\n"
    }

    fn answer(id: u64, calls: &[(&str, &str, serde_json::Value)]) -> crate::session::Record {
        let content = calls
            .iter()
            .map(|(id, name, input)| low_types::ContentBlock::ToolUse {
                id: id.to_string(),
                name: name.to_string(),
                input: input.clone(),
                raw: None,
            })
            .collect();
        crate::session::Record::Item {
            item: low_types::TranscriptItem {
                id: low_types::ItemId(id),
                epoch: 0,
                turn: 1,
                origin: low_types::Origin::Assistant,
                message: low_types::Message {
                    role: low_types::Role::Assistant,
                    content,
                    ..low_types::Message::assistant_text("")
                },
                tokens: Default::default(),
                shown: Default::default(),
            },
        }
    }

    fn usage(at_ms: i64) -> crate::session::Record {
        crate::session::Record::Usage {
            r: serde_json::from_value(serde_json::json!({
                "at_ms": at_ms, "day": "2026-12-02", "provider": "mock", "model": "m",
                "kind": "sub_agent", "billing": "metered", "usage": {"input": 0, "cache_read": 0, "cache_write": 0, "output": 0}, "wall_ms": 900,
            }))
            .unwrap(),
        }
    }

    fn tool(
        call: &str,
        ok: bool,
        title: &str,
        detail: Option<&str>,
        ms: u64,
    ) -> crate::session::Record {
        crate::session::Record::Tool {
            item: low_types::ItemId(2),
            call: call.into(),
            summary: low_types::ToolSummary {
                ok,
                title: title.into(),
                detail: detail.map(str::to_string),
                elapsed_ms: ms,
                ..Default::default()
            },
            label: (call == "c1").then(|| "Find the parser".to_string()),
            agent: None,
        }
    }

    #[test]
    fn read_trace_reads_a_sub_agents_steps_from_its_log() {
        use low_types::AgentStepState as S;
        let dir = std::env::temp_dir().join(format!("low-trace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("20261202-1412-k3f9aq.jsonl");
        let mut text = String::new();
        text += &line(&crate::session::Record::Title { title: "x".into() });
        text += &line(&usage(1_000));
        text += &line(&answer(
            2,
            &[
                (
                    "c1",
                    "grep",
                    serde_json::json!({"pattern": "parse", "path": "src"}),
                ),
                (
                    "c2",
                    "bash",
                    serde_json::json!({"command": "rm -rf target"}),
                ),
                ("c3", "read", serde_json::json!({"path": "src/lib.rs"})),
            ],
        ));
        text += &line(&tool("c1", true, "grep parse src", Some("23 matches"), 40));
        text += &line(&tool("c2", false, "bash rm -rf target", Some("denied"), 0));
        text += &line(&tool("c3", false, "read src/lib.rs", Some("not found"), 5));
        text += "{\"t\":\"from_a_newer_low\",\"x\":1}\n";
        text += &line(&usage(9_000));
        text += &line(&answer(
            4,
            &[(
                "c4",
                "bash",
                serde_json::json!({"command": "cargo test lexer"}),
            )],
        ));
        std::fs::write(&log, text).unwrap();

        let trace = read_trace(&log).unwrap();
        assert_eq!(trace.earlier, 0);
        let got: Vec<_> = trace
            .steps
            .iter()
            .map(|s| {
                (
                    s.id.as_str(),
                    s.title.as_str(),
                    s.state,
                    s.detail.as_deref(),
                    s.at_ms,
                    s.elapsed_ms,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    "c1",
                    "grep parse src",
                    S::Done,
                    Some("23 matches"),
                    1_000,
                    Some(40)
                ),
                (
                    "c2",
                    "bash rm -rf target",
                    S::Denied,
                    Some("denied"),
                    1_040,
                    Some(0)
                ),
                (
                    "c3",
                    "read src/lib.rs",
                    S::Failed,
                    Some("not found"),
                    1_040,
                    Some(5)
                ),
                ("c4", "bash cargo test lexer", S::Stopped, None, 9_000, None),
            ]
        );
        assert_eq!(trace.steps[0].label.as_deref(), Some("Find the parser"));
        assert_eq!(trace.steps[1].label, None);

        // A log with nothing but its header has no steps; one that is gone is an error.
        std::fs::write(
            &log,
            line(&crate::session::Record::Title { title: "x".into() }),
        )
        .unwrap();
        assert_eq!(read_trace(&log).unwrap(), AgentTrace::default());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            read_trace(&log).unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
    }

    #[test]
    fn every_limit_has_its_marker_its_sentence_and_its_wire_form() {
        use AgentLimit as W;
        let not = |why: &str| format!("This sub-agent was not started: {why}.");
        let cases = [
            (
                Limit::Steps(25),
                "[stopped: step limit of 25]",
                not("step limit of 25"),
                W::Steps(25),
            ),
            (
                Limit::Time(900),
                "[stopped: time limit of 900 s]",
                not("time limit of 900 s"),
                W::Time(900),
            ),
            (
                Limit::Tokens(300_000),
                "[stopped: token limit of 300000]",
                not("token limit of 300000"),
                W::Tokens(300_000),
            ),
            (
                Limit::Interrupted,
                "[stopped: interrupted by the user]",
                "Interrupted by the user before this ran.".into(),
                W::Turn,
            ),
            (
                Limit::TurnTokens(1_000_000),
                "[stopped: this turn's sub-agents reached their token limit of 1000000]",
                not("this turn's sub-agents reached their token limit of 1000000"),
                W::TurnTokens(1_000_000),
            ),
            (
                Limit::TurnTime(1800),
                "[stopped: this turn's sub-agents reached their time limit of 1800 s]",
                not("this turn's sub-agents reached their time limit of 1800 s"),
                W::TurnTime(1800),
            ),
            (
                Limit::TurnCost(2.0),
                "[stopped: this turn's sub-agents reached their cost limit of $2.00]",
                not("this turn's sub-agents reached their cost limit of $2.00"),
                W::TurnCost(2.0),
            ),
            (
                Limit::ByUser,
                "[stopped by the user: do not start it again unless asked]",
                "This sub-agent was not started: the user stopped it. Do not start it again \
                 unless asked."
                    .into(),
                W::User,
            ),
            (
                Limit::UsageLimit,
                "[stopped: the plan's usage limit was reached]",
                not("the plan's usage limit was reached"),
                W::UsageLimit,
            ),
            (
                Limit::TooMany(16),
                "[stopped: one step starts at most 16]",
                not("one step starts at most 16"),
                W::TooMany(16),
            ),
        ];
        for (limit, marker, not_started, wire) in cases {
            assert_eq!(limit.marker(), marker);
            assert_eq!(limit.not_started(), not_started);
            assert_eq!(limit.wire(), wire);
        }
    }

    #[test]
    fn the_engine_s_notices_say_the_limit_once() {
        assert_eq!(
            Limit::TurnTokens(1_000_000).notice().as_deref(),
            Some(
                "Sub-agents stopped: this turn reached its limit of 1M input tokens for \
                 sub-agents. Change it in Settings › Advanced › Sub-agents."
            )
        );
        let what = |l: Limit| {
            let n = l.notice().unwrap();
            let rest = n.strip_prefix("Sub-agents stopped: this turn reached its limit of ");
            rest.unwrap()
                .split(" for sub-agents.")
                .next()
                .unwrap()
                .to_string()
        };
        assert_eq!(what(Limit::TurnTokens(1_500_000)), "1.5M input tokens");
        assert_eq!(what(Limit::TurnTokens(300_000)), "300K input tokens");
        assert_eq!(what(Limit::TurnTokens(950)), "950 input tokens");
        assert_eq!(what(Limit::TurnTime(1800)), "30 min");
        assert_eq!(what(Limit::TurnTime(90)), "90 s");
        assert_eq!(what(Limit::TurnCost(2.5)), "$2.50");
        for l in [
            Limit::Steps(25),
            Limit::ByUser,
            Limit::Interrupted,
            Limit::TooMany(16),
        ] {
            assert_eq!(l.notice(), None, "{l:?}");
        }
        assert_eq!(
            too_many_notice(4),
            "Only 24 sub-agents start from one step; 4 were not started."
        );
        assert_eq!(
            too_many_notice(1),
            "Only 24 sub-agents start from one step; 1 was not started."
        );
        assert_eq!(
            throttled_notice(2),
            "The provider is limiting requests. Sub-agents now run 2 at a time and wait \
             before they retry."
        );
    }
}
