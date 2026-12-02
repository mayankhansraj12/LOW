//! Sub-agents of a running turn, as the engine tells frontends about them (the plan for
//! parallel sub-agents, 3.2). A node's identity is the parent's `task` call id: it exists
//! before the sub-agent starts, it is unique in the session, and it is what a relayed
//! approval carries as `call.id`.

use crate::{RequestId, SessionId, ToolCallId};
use serde::{Deserialize, Serialize};

/// Where a sub-agent is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStatus {
    /// Announced, waiting for a slot.
    Queued,
    /// Its engine is attached and its prompt sent.
    Running,
    /// It has at least one relayed request that waits for the user.
    Waiting,
    /// Its turn ended by itself, with a report.
    Done,
    /// Its turn ended with an error, or it never started.
    Failed,
    /// A limit, the user, or the turn's stop ended it ([`AgentNode::limit`] says which).
    Stopped,
}

impl AgentStatus {
    /// Queued, running or waiting: not ended.
    pub fn is_live(self) -> bool {
        matches!(
            self,
            AgentStatus::Queued | AgentStatus::Running | AgentStatus::Waiting
        )
    }
}

/// Why a session's model is not offered sub-agents (the `task` tool), for the Agents
/// tab's empty state. A session whose model is offered them has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentsOff {
    /// A model on this computer, and `[agents] local` is off.
    Model,
    /// `[agents] enabled` is off.
    Off,
}

/// What a running sub-agent does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentPhase {
    /// Waiting for the model's answer.
    Model,
    Thinking,
    Writing,
    /// A tool call runs.
    Tool,
    /// A request was refused for rate; it goes again at [`AgentNode::retry_at_ms`].
    Retry,
    /// Its command waits for another sub-agent's command to end.
    Turn,
    Compacting,
}

/// Why a sub-agent stopped or did not start.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum AgentLimit {
    /// Its own step limit.
    Steps(u32),
    /// Its own time limit, in seconds.
    Time(u64),
    /// Its own input-token limit.
    Tokens(u64),
    /// The turn's sub-agents reached their input-token limit.
    TurnTokens(u64),
    /// The turn's sub-agents reached their time limit, in seconds.
    TurnTime(u64),
    /// The turn's sub-agents reached their cost limit, in dollars.
    TurnCost(f64),
    /// The user stopped it.
    User,
    /// The turn was stopped.
    Turn,
    /// The plan's usage limit was reached.
    UsageLimit,
    /// More than this many `task` calls in one step.
    TooMany(u32),
}

/// One sub-agent of the session: the parent's `task` call and what it has done.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentNode {
    /// The parent's `task` call.
    pub call: ToolCallId,
    /// The call of the sub-agent that started this one; `None` at depth 1 (always, now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ToolCallId>,
    /// The parent's turn.
    pub turn: u32,
    /// The task's description, at most 60 characters.
    pub title: String,
    pub status: AgentStatus,
    /// While running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<AgentPhase>,
    /// Its newest tool call's title: `grep parse src`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// Model steps so far.
    #[serde(default)]
    pub steps: u32,
    /// Tool calls so far.
    #[serde(default)]
    pub actions: u32,
    #[serde(default)]
    pub tokens_in: u64,
    #[serde(default)]
    pub tokens_out: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// A request had no price, so `cost_usd` is less than the whole. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unpriced: bool,
    /// Unix ms; `None` while queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// Spent waiting for the user; left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub waited_ms: u64,
    /// Phase `retry`: when the request goes again, Unix ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<AgentLimit>,
    /// Failed: the error's first line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The sub-agent's own session id, once started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    /// Its log, an absolute path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    /// Its requests that wait for the user; left out when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<RequestId>,
    /// Its own step limit (`[agents] max_steps` when it started), for "Steps 2 of 25";
    /// left out when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_steps: Option<u32>,
    /// Its own input-token limit (`[agents] max_tokens`; 0 for none), for "12.4K of
    /// 300K"; left out when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
}

impl AgentNode {
    /// A node as a batch announces it: queued, nothing done yet.
    pub fn queued(call: impl Into<ToolCallId>, turn: u32, title: impl Into<String>) -> Self {
        AgentNode {
            call: call.into(),
            parent: None,
            turn,
            title: title.into(),
            status: AgentStatus::Queued,
            phase: None,
            step: None,
            steps: 0,
            actions: 0,
            tokens_in: 0,
            tokens_out: 0,
            cost_usd: None,
            unpriced: false,
            started_ms: None,
            ended_ms: None,
            waited_ms: 0,
            retry_at_ms: None,
            limit: None,
            error: None,
            session: None,
            log: None,
            pending: Vec::new(),
            max_steps: None,
            max_tokens: None,
        }
    }
}

/// How one step of a sub-agent went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentStepState {
    Running,
    Waiting,
    Done,
    Failed,
    Denied,
    Stopped,
}

/// One tool call of a sub-agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStep {
    /// The sub-agent's own call id.
    pub id: String,
    /// `bash cargo test lexer`
    pub title: String,
    /// `Run the lexer tests`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub state: AgentStepState,
    /// `23 matches`, `exit 101`, `not found`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// When it started, Unix ms.
    pub at_ms: u64,
    /// Once it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
}

/// A live sub-agent in a snapshot: its node and its newest steps.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentSnapshot {
    pub node: AgentNode,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<AgentStep>,
}

/// A sub-agent's steps, read from its own log.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTrace {
    pub steps: Vec<AgentStep>,
    /// Steps before the first of `steps` that are not given; 0 when all are.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub earlier: u32,
}

/// How many sub-agents are in each state. Each live sub-agent is in exactly one of
/// `working`, `retrying`, `waiting` and `queued`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AgentCounts {
    /// Running and waiting for nothing.
    pub working: u32,
    /// Waiting for the user.
    pub waiting: u32,
    pub queued: u32,
    /// Running, waiting to retry after a rate limit.
    pub retrying: u32,
    pub done: u32,
    pub failed: u32,
    pub stopped: u32,
}

impl AgentCounts {
    pub fn of<'a>(nodes: impl Iterator<Item = &'a AgentNode>) -> Self {
        let mut c = AgentCounts::default();
        for n in nodes {
            match n.status {
                AgentStatus::Queued => c.queued += 1,
                AgentStatus::Running if n.phase == Some(AgentPhase::Retry) => c.retrying += 1,
                AgentStatus::Running => c.working += 1,
                AgentStatus::Waiting => c.waiting += 1,
                AgentStatus::Done => c.done += 1,
                AgentStatus::Failed => c.failed += 1,
                AgentStatus::Stopped => c.stopped += 1,
            }
        }
        c
    }

    /// Working, retrying, waiting and queued.
    pub fn live(&self) -> u32 {
        self.working + self.retrying + self.waiting + self.queued
    }

    /// Every sub-agent counted, live or ended.
    pub fn total(&self) -> u32 {
        self.live() + self.done + self.failed + self.stopped
    }

    /// "3 sub-agents working", "1 sub-agent working" (working and retrying): the sidebar's
    /// words, made here so the host and the views say the same. `None` when none works.
    pub fn working_words(&self) -> Option<String> {
        match self.working + self.retrying {
            0 => None,
            1 => Some(AGENTS_WORKING_ONE.to_string()),
            n => Some(AGENTS_WORKING_MANY.replace("{n}", &n.to_string())),
        }
    }
}

/// [`AgentCounts::working_words`] for one; `low_view::words` pins its copy to this.
pub const AGENTS_WORKING_ONE: &str = "1 sub-agent working";
/// [`AgentCounts::working_words`] for several, `{n}` filled.
pub const AGENTS_WORKING_MANY: &str = "{n} sub-agents working";

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> AgentNode {
        AgentNode {
            status: AgentStatus::Waiting,
            phase: Some(AgentPhase::Tool),
            step: Some("bash cargo test lexer".into()),
            steps: 2,
            actions: 3,
            tokens_in: 12400,
            tokens_out: 310,
            cost_usd: Some(0.0061),
            started_ms: Some(1796217123000),
            session: Some(SessionId("20261202-1412-k3f9aq".into())),
            log: Some("/Users/me/.local/state/low/sessions/5c1e0a9f3b7d/20261202-1405-p2m8xd/agents/20261202-1412-k3f9aq.jsonl".into()),
            pending: vec![RequestId(7)],
            ..AgentNode::queued("toolu_02", 6, "Check the lexer tests")
        }
    }

    #[test]
    fn a_node_is_written_as_the_plan_shows_and_reads_back() {
        let n = node();
        let s = serde_json::to_string(&n).unwrap();
        assert_eq!(
            s,
            r#"{"call":"toolu_02","turn":6,"title":"Check the lexer tests","status":"waiting","phase":"tool","step":"bash cargo test lexer","steps":2,"actions":3,"tokens_in":12400,"tokens_out":310,"cost_usd":0.0061,"started_ms":1796217123000,"session":"20261202-1412-k3f9aq","log":"/Users/me/.local/state/low/sessions/5c1e0a9f3b7d/20261202-1405-p2m8xd/agents/20261202-1412-k3f9aq.jsonl","pending":[7]}"#
        );
        assert_eq!(serde_json::from_str::<AgentNode>(&s).unwrap(), n);

        // Every field that may be left out, set.
        let full = AgentNode {
            parent: Some("toolu_01".into()),
            unpriced: true,
            ended_ms: Some(1796217160000),
            waited_ms: 4000,
            retry_at_ms: Some(1796217131000),
            limit: Some(AgentLimit::TurnCost(2.0)),
            error: Some("Usage limit reached.".into()),
            max_steps: Some(25),
            max_tokens: Some(300000),
            ..node()
        };
        let s = serde_json::to_string(&full).unwrap();
        assert!(s.contains(r#""parent":"toolu_01""#), "{s}");
        assert!(
            s.contains(r#""limit":{"type":"turn_cost","data":2.0}"#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<AgentNode>(&s).unwrap(), full);
    }

    #[test]
    fn limits_and_steps_round_trip() {
        for l in [
            AgentLimit::Steps(25),
            AgentLimit::Time(900),
            AgentLimit::Tokens(300000),
            AgentLimit::TurnTokens(1000000),
            AgentLimit::TurnTime(1800),
            AgentLimit::TurnCost(2.5),
            AgentLimit::User,
            AgentLimit::Turn,
            AgentLimit::UsageLimit,
            AgentLimit::TooMany(16),
        ] {
            let s = serde_json::to_string(&l).unwrap();
            assert_eq!(serde_json::from_str::<AgentLimit>(&s).unwrap(), l);
        }
        assert_eq!(
            serde_json::to_string(&AgentLimit::User).unwrap(),
            r#"{"type":"user"}"#
        );
        assert_eq!(
            serde_json::to_string(&AgentLimit::Steps(25)).unwrap(),
            r#"{"type":"steps","data":25}"#
        );

        let step = AgentStep {
            id: "toolu_c7".into(),
            title: "bash cargo test lexer".into(),
            label: Some("Run the lexer tests".into()),
            state: AgentStepState::Waiting,
            detail: None,
            at_ms: 1796217131000,
            elapsed_ms: None,
        };
        let s = serde_json::to_string(&step).unwrap();
        assert_eq!(
            s,
            r#"{"id":"toolu_c7","title":"bash cargo test lexer","label":"Run the lexer tests","state":"waiting","at_ms":1796217131000}"#
        );
        assert_eq!(serde_json::from_str::<AgentStep>(&s).unwrap(), step);

        let snap = AgentSnapshot {
            node: node(),
            steps: vec![step.clone()],
        };
        let s = serde_json::to_string(&snap).unwrap();
        assert_eq!(serde_json::from_str::<AgentSnapshot>(&s).unwrap(), snap);
        let trace = AgentTrace {
            steps: vec![step],
            earlier: 9,
        };
        let s = serde_json::to_string(&trace).unwrap();
        assert!(s.ends_with(r#","earlier":9}"#));
        assert_eq!(serde_json::from_str::<AgentTrace>(&s).unwrap(), trace);
        assert_eq!(
            serde_json::to_string(&AgentTrace::default()).unwrap(),
            r#"{"steps":[]}"#
        );
    }

    #[test]
    fn counts_put_each_live_sub_agent_in_one_place_and_say_the_sidebars_words() {
        let mut nodes = vec![node()];
        for (i, status, phase) in [
            (1, AgentStatus::Running, Some(AgentPhase::Tool)),
            (2, AgentStatus::Running, Some(AgentPhase::Retry)),
            (3, AgentStatus::Queued, None),
            (4, AgentStatus::Done, None),
            (5, AgentStatus::Failed, None),
            (6, AgentStatus::Stopped, None),
        ] {
            nodes.push(AgentNode {
                status,
                phase,
                ..AgentNode::queued(format!("toolu_1{i}"), 6, "x")
            });
        }
        let c = AgentCounts::of(nodes.iter());
        assert_eq!(
            c,
            AgentCounts {
                working: 1,
                waiting: 1,
                queued: 1,
                retrying: 1,
                done: 1,
                failed: 1,
                stopped: 1,
            }
        );
        assert_eq!(c.live(), 4);
        assert_eq!(c.total(), 7);
        assert_eq!(c.working_words().as_deref(), Some("2 sub-agents working"));
        let one = AgentCounts {
            working: 1,
            ..Default::default()
        };
        assert_eq!(one.working_words().as_deref(), Some("1 sub-agent working"));
        let waiting = AgentCounts {
            waiting: 2,
            ..Default::default()
        };
        assert_eq!(waiting.working_words(), None);
        assert!(AgentStatus::Queued.is_live() && !AgentStatus::Done.is_live());
    }
}
