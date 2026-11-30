use crate::{ContentBlock, Timings, Usage};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BlockKind {
    Text,
    Thinking,
    ToolUse { id: String, name: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
    ContextOverflow,
    PauseTurn,
    Interrupted,
    Other {
        detail: String,
    },
}

impl StopReason {
    pub fn label(&self) -> &str {
        match self {
            StopReason::EndTurn => "end_turn",
            StopReason::ToolUse => "tool_use",
            StopReason::MaxTokens => "max_tokens",
            StopReason::Refusal { .. } => "refusal",
            StopReason::ContextOverflow => "context_overflow",
            StopReason::PauseTurn => "pause_turn",
            StopReason::Interrupted => "interrupted",
            StopReason::Other { detail } => detail,
        }
    }
}

/// Something the provider wants the user to know (fallback model used, field dropped, ...).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderNote {
    pub text: String,
}

/// Normalised streaming events. Every adapter emits this sequence:
/// `Started`, any number of `ReadProgress`, then per block
/// `BlockStart` -> deltas -> `BlockStop` (with the assembled block), then `Finished`.
/// `HostedTool` may come between them, for a web call the provider runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum StreamEvent {
    Started {
        model: String,
        /// Whether this answer's thinking blocks with words are progress notes: the adapter
        /// really asked for them (Anthropic's `thinking.display: "updates"`, not after the
        /// model refused it). Left out when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        notes: bool,
    },
    /// What the provider has counted of the prompt so far (Anthropic's `message_start`), so
    /// an interrupted request still records it; `Finished.usage` replaces it.
    PromptUsage {
        usage: Usage,
    },
    ReadProgress {
        processed: u32,
        total: u32,
        cached: u32,
        ms: f64,
    },
    BlockStart {
        index: u32,
        kind: BlockKind,
    },
    TextDelta {
        index: u32,
        text: String,
    },
    ThinkingDelta {
        index: u32,
        text: String,
    },
    ToolInputDelta {
        index: u32,
        json: String,
    },
    BlockStop {
        index: u32,
        block: ContentBlock,
    },
    /// A web call the provider runs itself (Anthropic's `web_search` server tool, OpenAI's
    /// `web_search_call`), as it runs: for display only, never sent back. The call's block
    /// still comes at its `BlockStop`, unchanged. Several may come for one call, as the
    /// provider says more (its query as it is typed, then its results).
    HostedTool(crate::HostedCall),
    /// The pages the answer cited (Anthropic's `citations` on text, OpenAI's
    /// `url_citation` annotations), once per URL, sent just before `Finished` when there
    /// are any. For display only ([`crate::Shown::sources`]); nothing is sent back.
    Sources {
        sources: Vec<crate::WebSource>,
    },
    Finished {
        stop: StopReason,
        usage: Usage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timings: Option<Timings>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<ProviderNote>,
    },
}
