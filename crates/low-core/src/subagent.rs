//! Sub-agents: the `task` tool runs a child engine on a self-contained, read-only job and
//! returns its report (docs/agents.md). The parent relays the child's approvals.
//!
//! The engine runs it (`Engine::run_task`): the child is an engine of its own, spawned with
//! [`ChildOf`] in its extras, with its own context, step, time and token budgets.

use crate::config::Config;
use crate::permissions::Rule;
use low_types::ProviderKind;
use std::path::PathBuf;

/// What makes an engine a sub-agent (`Extras::child`).
#[derive(Clone, Debug, PartialEq, Eq)]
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
}

/// Whether the `task` tool is offered to a model of `kind`: `[agents] enabled`, the engine
/// is not a child itself, and the model is not local unless `[agents] local`.
pub fn offered(cfg: &Config, kind: ProviderKind, child: bool) -> bool {
    cfg.agents.enabled && !child && (!kind.is_local() || cfg.agents.local)
}

/// The limit that stopped a sub-agent, as its result names it: `[stopped: <limit>]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// `[agents] max_steps` model steps.
    Steps(u32),
    /// `[agents] timeout_secs` of wall clock.
    Time(u64),
    /// `[agents] max_tokens` prompt tokens over its run.
    Tokens(u64),
    /// The user interrupted the parent's turn.
    Interrupted,
}

impl Limit {
    /// The marker appended to what the sub-agent wrote.
    pub fn marker(&self) -> String {
        match self {
            Limit::Steps(n) => format!("[stopped: step limit of {n}]"),
            Limit::Time(s) => format!("[stopped: time limit of {s} s]"),
            Limit::Tokens(n) => format!("[stopped: token limit of {n}]"),
            Limit::Interrupted => "[stopped: interrupted by the user]".into(),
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
}
