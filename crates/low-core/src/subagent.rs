//! Sub-agents: the `task` tool runs a child engine on a self-contained, read-only job and
//! returns its report (docs/agents.md). The parent relays the child's approvals.
//!
//! This is the seam: `task` is never offered yet.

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
}

/// Whether the `task` tool is offered to a model of `kind`: `[agents] enabled`, the engine
/// is not a child itself, and the model is not local unless `[agents] local`.
pub fn offered(_cfg: &Config, _kind: ProviderKind, _child: bool) -> bool {
    false
}
