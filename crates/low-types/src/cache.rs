//! What a request asks of the provider's prompt cache and of its reasoning display, and
//! what the engine learns of the cache afterwards (plan-frontier 3.2 layer 1, 3.4).
//!
//! The request side ([`ThinkingDisplay`], [`CachePlan`]) is set once per context epoch:
//! a change of either can make the provider read the whole prompt again, so a change made
//! in the middle of an epoch applies from the next one. The measuring side ([`CacheMiss`])
//! is what [`crate::UsageRecord::cache_miss`] says of a request that read less from the
//! cache than the one before it.

use serde::{Deserialize, Serialize};

/// What the model's reasoning blocks bring back (`[ui] reasoning`; `ChatRequest.
/// thinking_display`).
///
/// Anthropic (`thinking.display`): `Notes` asks for `"updates"` under the beta header
/// `thinking-display-updates-2026-08-18`, where a non-empty thinking block is a short
/// progress note the model wrote between tool calls; a model that refuses it is asked
/// again with `"summarized"`, remembered for the run. `Summaries` asks for
/// `"summarized"`, `Off` for `"omitted"` (the signature still carries the reasoning, so it
/// is echoed back as before). Providers without such a setting ignore it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingDisplay {
    /// Progress notes between tool calls, shown as narration (decision D8).
    #[default]
    Notes,
    /// Summaries of the reasoning, shown as reasoning rows.
    Summaries,
    /// Nothing readable.
    Off,
}

impl ThinkingDisplay {
    pub const ALL: [ThinkingDisplay; 3] = [Self::Notes, Self::Summaries, Self::Off];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Notes => "notes",
            Self::Summaries => "summaries",
            Self::Off => "off",
        }
    }
}

/// How long a provider keeps a cache entry (`[cache] stable_ttl`, `tail_ttl`).
///
/// Anthropic: `Short` is `cache_control: {"type": "ephemeral"}` (5 minutes), `Long` adds
/// `"ttl": "1h"`; a long entry must come before a short one in the prompt. OpenAI
/// (explicit breakpoints, GPT-5.6 and later): `Short` is its default 30 minutes, `Long`
/// `"12h"`. Others: ignored. Written `"5m"` and `"1h"`.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
pub enum CacheTtl {
    /// The provider's default lifetime.
    #[default]
    #[serde(rename = "5m", alias = "short")]
    Short,
    /// The provider's longer lifetime, at a higher price for the write.
    #[serde(rename = "1h", alias = "long")]
    Long,
}

impl CacheTtl {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Short => "5m",
            Self::Long => "1h",
        }
    }
}

/// Where a request's cache entries live and how long (plan 3.4.1). The stable prefix is
/// the tools and system part A and B (breakpoints BP1 and BP2); the tail is the epoch's
/// messages (BP3, Anthropic's top-level automatic `cache_control`). The default is
/// decision D9: one hour on the stable prefix, five minutes on the tail.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct CachePlan {
    pub stable_ttl: CacheTtl,
    pub tail_ttl: CacheTtl,
}

impl Default for CachePlan {
    fn default() -> Self {
        Self {
            stable_ttl: CacheTtl::Long,
            tail_ttl: CacheTtl::Short,
        }
    }
}

/// Why a request read less than 80 % of what it was expected to from the provider's cache
/// ([`crate::UsageRecord::cache_miss`], plan 3.4.5). The expectation is the previous
/// request's prompt in the same epoch and model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CacheMiss {
    /// Longer than the entry's lifetime since the previous request.
    Expired,
    /// The effort changed at the top of the request (a model without per-message effort).
    Effort,
    /// Another model.
    Model,
    /// The tools changed.
    Tools,
    /// The system prompt changed.
    System,
    /// A new context epoch (a compaction, a reload).
    Epoch,
    /// A rewind cut the conversation.
    Rewind,
    /// An attached file was removed from LOW or is missing, so the conversation reads
    /// differently from where it was (plan-attachments 4.4).
    Files,
    /// None of these: a silent invalidator, the alarm `low doctor` lists. A reason from a
    /// newer LOW reads as this one.
    #[serde(other)]
    Unknown,
}

impl CacheMiss {
    pub const ALL: [CacheMiss; 9] = [
        Self::Expired,
        Self::Effort,
        Self::Model,
        Self::Tools,
        Self::System,
        Self::Epoch,
        Self::Rewind,
        Self::Files,
        Self::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Expired => "expired",
            Self::Effort => "effort",
            Self::Model => "model",
            Self::Tools => "tools",
            Self::System => "system",
            Self::Epoch => "epoch",
            Self::Rewind => "rewind",
            Self::Files => "files",
            Self::Unknown => "unknown",
        }
    }

    /// The words of the notice and the doctor's list: "effort changed".
    pub fn words(self) -> &'static str {
        match self {
            Self::Expired => "the cache expired",
            Self::Effort => "effort changed",
            Self::Model => "model changed",
            Self::Tools => "tools changed",
            Self::System => "system prompt changed",
            Self::Epoch => "new context",
            Self::Rewind => "rewound",
            Self::Files => "a file was removed",
            Self::Unknown => "unknown cause",
        }
    }
}

/// A request read less than this share of [`crate::UsageRecord::cache_expect`] from the
/// cache: a miss.
pub const CACHE_MISS_BELOW: f64 = 0.8;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_written_as_the_settings_say_them() {
        let json = serde_json::to_string(&CachePlan::default()).unwrap();
        assert_eq!(json, r#"{"stable_ttl":"1h","tail_ttl":"5m"}"#);
        let plan: CachePlan =
            serde_json::from_str(r#"{"stable_ttl":"short","tail_ttl":"long"}"#).unwrap();
        assert_eq!(
            (plan.stable_ttl, plan.tail_ttl),
            (CacheTtl::Short, CacheTtl::Long)
        );
        for d in ThinkingDisplay::ALL {
            let json = serde_json::to_string(&d).unwrap();
            assert_eq!(json, format!("\"{}\"", d.as_str()));
        }
        assert_eq!(ThinkingDisplay::default(), ThinkingDisplay::Notes);
    }

    #[test]
    fn a_miss_from_a_newer_low_reads_as_unknown() {
        for m in CacheMiss::ALL {
            let json = serde_json::to_string(&m).unwrap();
            assert_eq!(json, format!("\"{}\"", m.as_str()));
            assert_eq!(serde_json::from_str::<CacheMiss>(&json).unwrap(), m);
        }
        let m: CacheMiss = serde_json::from_str("\"display\"").unwrap();
        assert_eq!(m, CacheMiss::Unknown);
    }
}
