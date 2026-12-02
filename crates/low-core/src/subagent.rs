//! Sub-agents: the `task` tool runs a child engine on a self-contained, read-only job and
//! returns its report (docs/agents.md). The parent relays the child's approvals.
//!
//! The engine runs it (`Engine::run_task`): the child is an engine of its own, spawned with
//! [`ChildOf`] in its extras, with its own context, step, time and token budgets.
//!
//! Several `task` calls in one answer run as a batch (the plan for parallel sub-agents,
//! 2.3 to 2.5): [`parallel_for`] says how many at once, a [`Scheduler`] starts them in call
//! order, a [`Throttle`] shared by the batch backs off when the provider limits requests,
//! and a [`TurnBudget`] holds the turn's sub-agents to their shared limits. This module is
//! pure logic, tested without an engine.

use crate::config::{AgentsConfig, Config};
use crate::permissions::Rule;
use low_types::{AgentLimit, AgentTrace, ModelRef, ProviderKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

/// The most sub-agents at once (`[agents] parallel`, `[providers.<id>] parallel`).
pub const PARALLEL_MAX: u32 = 8;
/// The most at once on the ChatGPT plan, until a live test says otherwise.
pub const PLAN_PARALLEL: u32 = 4;
/// The most `task` calls one answer starts; the rest are refused.
pub const BATCH_MAX: usize = 16;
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
        }
    }
}

/// How many sub-agents run at once for a session on `model` (of `kind`): 1 for a local
/// model or a server on a private address, `[providers.<id>] parallel` when set,
/// `[agents] parallel` (at most [`PLAN_PARALLEL`] on the ChatGPT plan) otherwise.
///
/// Seam: 1 until PA-CORE, so a batch runs as today.
pub fn parallel_for(cfg: &Config, model: &ModelRef, kind: ProviderKind) -> u32 {
    let _ = (cfg, model, kind);
    1
}

/// Whether `url`'s host is this computer or a private network (loopback, 10/8,
/// 172.16/12, 192.168/16, `.local`).
///
/// Seam: false until PA-CORE.
pub fn private_host(url: &str) -> bool {
    let _ = url;
    false
}

/// When a batch's requests may start and how many of its sub-agents run at once. One
/// refusal for rate holds every request back until its wait is over and halves the limit
/// (never below 1); a quiet minute gives one back, up to the limit it started with.
#[derive(Debug)]
pub struct Throttle {
    state: Mutex<ThrottleState>,
}

// `limit` and `last_refusal` are read once PA-CORE makes the throttle back off.
#[allow(dead_code)]
#[derive(Debug)]
struct ThrottleState {
    limit: u32,
    allowed: u32,
    not_before: Option<Instant>,
    last_refusal: Option<Instant>,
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

    /// How many may run at once now.
    ///
    /// Seam: the limit it was made with, until PA-CORE.
    pub fn allowed(&self, now: Instant) -> u32 {
        let _ = now;
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.allowed
    }

    /// A request was refused for rate and may go again after `wait`. True when this
    /// halved the limit.
    ///
    /// Seam: records nothing until PA-CORE.
    pub fn limited(&self, now: Instant, wait: Duration) -> bool {
        let _ = (now, wait, &self.state);
        false
    }

    /// The time before which no request of the batch starts, when it is later than `now`.
    ///
    /// Seam: none until PA-CORE.
    pub fn not_before(&self, now: Instant) -> Option<Instant> {
        let s = self.state.lock().unwrap_or_else(|e| e.into_inner());
        s.not_before.filter(|t| *t > now)
    }
}

/// `wait` plus up to 25 %, from a hash of the sub-agent's id and the attempt, so a batch
/// does not come back in one instant and a test can predict it.
///
/// Seam: `wait` itself until PA-CORE.
pub fn jitter(id: &str, attempt: u32, wait: Duration) -> Duration {
    let _ = (id, attempt);
    wait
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
/// `turn_timeout_secs` and `turn_max_cost_usd`.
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
    ///
    /// Seam: `None` until PA-CORE.
    pub fn left(&self) -> Option<Duration> {
        let _ = self.max_time;
        None
    }

    /// The limit reached, if one is.
    ///
    /// Seam: none until PA-CORE, so nothing stops a turn's sub-agents but their own limits.
    pub fn spent(&self) -> Option<Limit> {
        let _ = (self.max_tokens, self.max_cost_usd);
        None
    }
}

/// A finished sub-agent's steps and report, from its own log: the answers' tool calls,
/// titled with [`low_types::tool_title`], with their `Record::Tool` summaries, in order.
///
/// Seam: the log must exist; its steps are read from PA-CORE on.
pub fn read_trace(log: &Path) -> std::io::Result<AgentTrace> {
    std::fs::metadata(log)?;
    Ok(AgentTrace::default())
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
    ///
    /// Seam: PA-CORE owns the final sentences (2.3, 2.5, 2.7 of the plan).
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
            Limit::ByUser => "the user stopped it".into(),
            Limit::UsageLimit => "the plan's usage limit was reached".into(),
            Limit::Steps(n) => format!("step limit of {n}"),
            Limit::Time(s) => format!("time limit of {s} s"),
            Limit::Tokens(n) => format!("token limit of {n}"),
        };
        format!("This sub-agent was not started: {why}.")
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

    /// The seam's stubs keep today's behaviour: one at a time, no throttle, no turn limit.
    #[test]
    fn the_seam_runs_one_at_a_time_and_the_scheduler_starts_in_call_order() {
        let cfg = Config::default();
        let model = ModelRef::new("anthropic", "claude");
        assert_eq!(parallel_for(&cfg, &model, ProviderKind::Anthropic), 1);
        let now = Instant::now();
        let t = Throttle::new(1);
        assert_eq!(t.allowed(now), 1);
        assert_eq!(t.not_before(now), None);
        let mut b = TurnBudget::of(&cfg.agents);
        b.add(5_000_000, Some(100.0));
        assert_eq!(b.spent(), None);

        let mut s = Scheduler::new(3);
        assert_eq!(s.startable(2), [0, 1]);
        s.started(0);
        s.started(1);
        assert_eq!(s.startable(2), Vec::<usize>::new());
        s.ended(1);
        assert_eq!((s.running(), s.startable(2)), (1, vec![2]));
        s.started(2);
        s.ended(0);
        s.ended(2);
        assert!(s.finished());
    }

    #[test]
    fn limits_say_which_and_go_on_the_wire() {
        assert_eq!(Limit::Steps(25).marker(), "[stopped: step limit of 25]");
        assert_eq!(
            Limit::ByUser.marker(),
            "[stopped by the user: do not start it again unless asked]"
        );
        assert_eq!(
            Limit::TurnTokens(1_000_000).marker(),
            "[stopped: this turn's sub-agents reached their token limit of 1000000]"
        );
        assert_eq!(
            Limit::TooMany(16).not_started(),
            "This sub-agent was not started: one step starts at most 16."
        );
        assert_eq!(Limit::Interrupted.wire(), AgentLimit::Turn);
        assert_eq!(Limit::TooMany(16).wire(), AgentLimit::TooMany(16));
        let dir = std::env::temp_dir().join("low-subagent-no-such-log.jsonl");
        assert!(read_trace(&dir).is_err());
    }
}
