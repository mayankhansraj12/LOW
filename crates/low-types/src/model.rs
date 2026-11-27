use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// `provider/model`, e.g. `local/bonsai-2.5-27b` or `anthropic/claude-opus-5-5`.
/// The provider id ends at the first `/`; model ids may contain further slashes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelRef {
    pub provider: String,
    pub model: String,
}

impl ModelRef {
    pub fn new(provider: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            provider: provider.into(),
            model: model.into(),
        }
    }
}

impl fmt::Display for ModelRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.provider, self.model)
    }
}

impl FromStr for ModelRef {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.split_once('/') {
            Some((p, m)) if !p.is_empty() && !m.is_empty() => Ok(ModelRef::new(p, m)),
            _ => Err(format!("expected provider/model, got `{s}`")),
        }
    }
}

/// How hard the model should think. Providers map this to their own controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReasoningLevel {
    Off,
    Low,
    Medium,
    High,
    #[serde(rename = "xhigh")]
    XHigh,
    Max,
}

impl ReasoningLevel {
    pub const ALL: [ReasoningLevel; 6] = [
        ReasoningLevel::Off,
        ReasoningLevel::Low,
        ReasoningLevel::Medium,
        ReasoningLevel::High,
        ReasoningLevel::XHigh,
        ReasoningLevel::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ReasoningLevel::Off => "off",
            ReasoningLevel::Low => "low",
            ReasoningLevel::Medium => "medium",
            ReasoningLevel::High => "high",
            ReasoningLevel::XHigh => "xhigh",
            ReasoningLevel::Max => "max",
        }
    }
}

impl fmt::Display for ReasoningLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ReasoningLevel {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "none" => Ok(ReasoningLevel::Off),
            "low" => Ok(ReasoningLevel::Low),
            "medium" | "med" => Ok(ReasoningLevel::Medium),
            "high" => Ok(ReasoningLevel::High),
            "xhigh" | "x-high" => Ok(ReasoningLevel::XHigh),
            "max" => Ok(ReasoningLevel::Max),
            other => Err(format!(
                "unknown reasoning level `{other}` (use off, low, medium, high, xhigh or max)"
            )),
        }
    }
}

/// How a model exposes reasoning control.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReasoningKind {
    #[default]
    None,
    /// Provider-side effort parameter with these levels.
    Effort { levels: Vec<ReasoningLevel> },
    /// Chat-template kwargs (llama.cpp `chat_template_kwargs`).
    TemplateKwargs { levels: Vec<ReasoningLevel> },
    /// Always reasons; level cannot be turned off.
    AlwaysOn { levels: Vec<ReasoningLevel> },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReasoningConfig {
    /// `None` means "provider default".
    pub level: Option<ReasoningLevel>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sampling {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_k: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_p: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presence_penalty: Option<f32>,
}

/// USD per million tokens.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pricing {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_read: f64,
    #[serde(default)]
    pub cache_write: f64,
}

impl Pricing {
    /// Cost of one request in USD.
    pub fn cost(&self, u: &crate::Usage) -> f64 {
        (u.input as f64 * self.input
            + u.cache_read as f64 * self.cache_read
            + u.cache_write as f64 * self.cache_write
            + u.output as f64 * self.output)
            / 1_000_000.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    #[serde(default = "yes")]
    pub tools: bool,
    #[serde(default)]
    pub parallel_tools: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub reasoning: ReasoningKind,
    /// Accepts temperature / top_p / top_k.
    #[serde(default = "yes")]
    pub sampling: bool,
    /// Accepts `role: "system"` messages mid-conversation.
    #[serde(default)]
    pub mid_system_messages: bool,
    /// Rejects edited history (thinking-block binding).
    #[serde(default)]
    pub strict_history: bool,
}

fn yes() -> bool {
    true
}

impl Default for Capabilities {
    fn default() -> Self {
        Self {
            tools: true,
            parallel_tools: false,
            vision: false,
            reasoning: ReasoningKind::None,
            sampling: true,
            mid_system_messages: false,
            strict_history: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    pub name: String,
    pub context_window: u32,
    pub max_output: u32,
    #[serde(default)]
    pub caps: Capabilities,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pricing: Option<Pricing>,
}

impl ModelInfo {
    pub fn simple(id: impl Into<String>, context_window: u32) -> Self {
        let id = id.into();
        Self {
            name: id.clone(),
            id,
            context_window,
            max_output: (context_window / 4).clamp(1024, 32_768),
            caps: Capabilities::default(),
            pricing: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_ref_splits_at_first_slash() {
        let r: ModelRef = "openrouter/meta-llama/llama-4".parse().unwrap();
        assert_eq!(r.provider, "openrouter");
        assert_eq!(r.model, "meta-llama/llama-4");
        assert!("nope".parse::<ModelRef>().is_err());
    }

    #[test]
    fn reasoning_level_parses_and_serialises() {
        assert_eq!(
            "xhigh".parse::<ReasoningLevel>().unwrap(),
            ReasoningLevel::XHigh
        );
        assert_eq!(
            serde_json::to_string(&ReasoningLevel::XHigh).unwrap(),
            "\"xhigh\""
        );
    }
}
