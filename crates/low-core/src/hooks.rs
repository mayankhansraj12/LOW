//! Hooks: commands from `[hooks]` that run before and after tool calls and when a turn
//! ends (docs/hooks.md). A pre-tool hook that exits with 2 blocks the call before its
//! permission check; a post-tool hook that exits with 2 adds its stderr to the result.
//! A hook can never allow a call.
//!
//! This is the seam: no hook runs yet ([`from_config`] gives `None`).

use crate::config::Config;
use crate::tools::Tool;
use async_trait::async_trait;
use low_types::{PermissionMode, SessionId, StopReason};
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// A tool call, as hooks see it.
pub struct HookCall<'a> {
    pub session: &'a SessionId,
    /// The name the model called (`bash`, `mcp__tracker__create_issue`).
    pub tool: &'a str,
    /// The call's id.
    pub call: &'a str,
    pub title: &'a str,
    pub input: &'a Value,
    /// The tool itself, for `match` rules ([`crate::permissions::rule_matches`]).
    pub subject: &'a dyn Tool,
    /// The sub-agent that makes the call, by its task's description.
    pub agent: Option<&'a str>,
    /// The session's permission mode now.
    pub mode: PermissionMode,
}

/// What the pre-tool hooks decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pre {
    /// Run the call (it still needs its permission). Warnings for hooks that failed.
    Continue { warnings: Vec<String> },
    /// Do not run it; `reason` is the call's result for the model.
    Block { reason: String },
}

/// What the post-tool hooks said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Post {
    /// Added to the result the model reads.
    pub feedback: Option<String>,
    pub warnings: Vec<String>,
}

/// A session's hooks.
#[async_trait]
pub trait Hooks: Send + Sync {
    async fn pre_tool(&self, c: &HookCall<'_>, cancel: &CancellationToken) -> Pre;
    async fn post_tool(
        &self,
        c: &HookCall<'_>,
        ok: bool,
        output: &str,
        elapsed_ms: u64,
        cancel: &CancellationToken,
    ) -> Post;
    /// When a turn ends; warnings for hooks that failed.
    async fn on_stop(
        &self,
        session: &SessionId,
        reason: &StopReason,
        turn: u32,
        last: &str,
        cancel: &CancellationToken,
    ) -> Vec<String>;
}

/// The hooks of a session in `cwd` (its config holds the project's when they are
/// approved), or `None` when there are none. The session and its mode come with each call,
/// since a new session's id is chosen by its engine and the mode changes.
pub fn from_config(_cfg: &Config, _cwd: &Path) -> Option<Arc<dyn Hooks>> {
    None
}
