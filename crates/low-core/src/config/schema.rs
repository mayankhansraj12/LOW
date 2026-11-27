//! `config.toml` schema. Every section has defaults so an empty file is valid.

use low_types::{PermissionMode, ReasoningLevel, Sampling};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type Kwargs = BTreeMap<String, serde_json::Value>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// `provider/model`, e.g. `local/bonsai-2.5-27b`.
    pub default_model: Option<String>,
    pub ui: UiConfig,
    pub providers: BTreeMap<String, ProviderConfig>,
    pub local: LocalConfig,
    pub context: ContextConfig,
    pub permissions: PermissionsConfig,
    pub memory: MemoryConfig,
    pub anthropic: AnthropicConfig,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Frontend {
    #[default]
    Tui,
    Gui,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub frontend: Frontend,
    pub theme: String,
    pub show_thinking: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            frontend: Frontend::Tui,
            theme: "low-dark".into(),
            show_thinking: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProviderType {
    OpenaiCompatible,
    LlamaServer,
    Ollama,
    Openai,
    Openrouter,
    Anthropic,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderConfig {
    #[serde(rename = "type")]
    pub kind: ProviderType,
    #[serde(default)]
    pub base_url: Option<String>,
    /// Environment variable holding the API key. Keys never go in this file.
    #[serde(default)]
    pub api_key_env: Option<String>,
    /// Extra HTTP headers sent with every request.
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    /// Context windows the server does not report.
    #[serde(default)]
    pub models: Vec<ModelEntry>,
}

/// Per-model facts a server does not report, e.g. `{ id = "my-model", context_window = 32768 }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelEntry {
    pub id: String,
    #[serde(default)]
    pub context_window: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum KeepAlive {
    /// Stop managed servers when the session ends.
    #[default]
    Session,
    /// Leave them running for the next session.
    Always,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalConfig {
    /// Default llama-server binary (per-model `binary` wins).
    pub server_binary: Option<PathBuf>,
    pub keep_alive: KeepAlive,
    pub models: Vec<LocalModel>,
    /// Fixed port for managed servers; default picks a free one.
    pub port: Option<u16>,
    /// GPU memory left free for the OS and other apps.
    pub gpu_headroom_mib: u64,
}

impl Default for LocalConfig {
    fn default() -> Self {
        Self {
            server_binary: None,
            keep_alive: KeepAlive::Session,
            models: Vec::new(),
            port: None,
            gpu_headroom_mib: 1024,
        }
    }
}

/// `ctx = "auto"` or `ctx = 65536`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CtxSetting {
    Fixed(u32),
    Named(String),
}

impl Default for CtxSetting {
    fn default() -> Self {
        CtxSetting::Named("auto".into())
    }
}

impl CtxSetting {
    /// `None` means "let the fit calculator choose".
    pub fn fixed(&self) -> Option<u32> {
        match self {
            CtxSetting::Fixed(n) => Some(*n),
            CtxSetting::Named(s) => s.parse().ok(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalModel {
    pub id: String,
    pub path: PathBuf,
    #[serde(default)]
    pub binary: Option<PathBuf>,
    #[serde(default)]
    pub ctx: CtxSetting,
    /// KV cache type override: `f16`, `q8_0` or `q4_0`.
    #[serde(default)]
    pub kv: Option<String>,
    #[serde(default)]
    pub thinking: Option<ThinkingProfile>,
    #[serde(default)]
    pub sampling: SamplingProfiles,
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// Where the file came from (written by `low local pull`; informational).
    #[serde(default)]
    pub source: Option<String>,
    /// Measured prompt-reading speed (written by `low local bench`).
    #[serde(default)]
    pub read_tps: Option<f32>,
    /// Measured generation speed.
    #[serde(default)]
    pub gen_tps: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThinkingStyle {
    /// llama.cpp `chat_template_kwargs`.
    #[default]
    TemplateKwargs,
    /// The model always reasons; no control.
    AlwaysOn,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThinkingProfile {
    #[serde(default)]
    pub style: ThinkingStyle,
    /// Levels the template understands, e.g. `["low", "medium", "xhigh"]`.
    #[serde(default)]
    pub levels: Vec<ReasoningLevel>,
    /// Key that carries the level, e.g. `reasoning_effort`.
    #[serde(default = "default_level_key")]
    pub level_key: String,
    /// Kwargs used when no level is chosen.
    #[serde(default)]
    pub default: Option<Kwargs>,
    /// Kwargs that turn thinking off, e.g. `{ enable_thinking = false }`.
    #[serde(default)]
    pub off: Option<Kwargs>,
}

fn default_level_key() -> String {
    "reasoning_effort".into()
}

impl ThinkingProfile {
    /// The `chat_template_kwargs` for a level (`None` = model default).
    pub fn kwargs(&self, level: Option<ReasoningLevel>) -> Option<Kwargs> {
        if self.style != ThinkingStyle::TemplateKwargs {
            return None;
        }
        match level {
            None => self.default.clone(),
            Some(ReasoningLevel::Off) => self.off.clone(),
            Some(l) => {
                // Use the nearest supported level at or below the request.
                let chosen = self
                    .levels
                    .iter()
                    .copied()
                    .filter(|x| *x != ReasoningLevel::Off && *x <= l)
                    .max()
                    .or_else(|| {
                        self.levels
                            .iter()
                            .copied()
                            .filter(|x| *x != ReasoningLevel::Off)
                            .min()
                    })?;
                let mut m = Kwargs::new();
                m.insert(
                    self.level_key.clone(),
                    serde_json::Value::String(chosen.as_str().into()),
                );
                Some(m)
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SamplingProfiles {
    #[serde(default)]
    pub thinking: Option<Sampling>,
    #[serde(default)]
    pub plain: Option<Sampling>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ContextConfig {
    /// Cloud windows are capped here even when the model allows more.
    pub cloud_max_tokens: u32,
    /// Local tool results are capped to what can be read in this many seconds.
    pub max_read_secs_per_result: f32,
    pub cloud_result_cap: u32,
    pub warn_pct: u8,
    pub compact_pct_local: u8,
    pub compact_pct_cloud: u8,
    pub auto_compact: bool,
}

impl Default for ContextConfig {
    fn default() -> Self {
        Self {
            cloud_max_tokens: 200_000,
            max_read_secs_per_result: 15.0,
            cloud_result_cap: 10_000,
            warn_pct: 70,
            compact_pct_local: 90,
            compact_pct_cloud: 80,
            auto_compact: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PermissionsConfig {
    pub default_mode: PermissionMode,
    pub allow: Vec<String>,
    pub ask: Vec<String>,
    pub deny: Vec<String>,
    /// Extra directories the agent may write to.
    pub add_dirs: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemoryConfig {
    /// File names checked per directory, first match wins.
    pub files: Vec<String>,
    pub budget_local: u32,
    pub budget_cloud: u32,
}

impl Default for MemoryConfig {
    fn default() -> Self {
        Self {
            files: vec!["LOW.md".into(), "AGENTS.md".into()],
            budget_local: 2_000,
            budget_cloud: 8_000,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnthropicConfig {
    /// Server-side refusal fallbacks: `"default"`, or `"off"`.
    pub fallbacks: String,
}

impl Default for AnthropicConfig {
    fn default() -> Self {
        Self {
            fallbacks: "default".into(),
        }
    }
}

impl Config {
    pub fn local_model(&self, id: &str) -> Option<&LocalModel> {
        self.local.models.iter().find(|m| m.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
default_model = "local/bonsai-2.5-27b"

[ui]
theme = "low-light"

[providers.openrouter]
type = "openrouter"
base_url = "https://openrouter.ai/api/v1"
api_key_env = "OPENROUTER_API_KEY"

[[local.models]]
id = "bonsai-2.5-27b"
path = "/models/bonsai.gguf"
ctx = "auto"
[local.models.thinking]
levels = ["low", "medium", "xhigh"]
default = { reasoning_effort = "medium" }
off = { enable_thinking = false }
[local.models.sampling.thinking]
temperature = 1.0
top_k = 20
"#;

    #[test]
    fn parses_sample_config() {
        let c: Config = toml::from_str(SAMPLE).unwrap();
        assert_eq!(c.default_model.as_deref(), Some("local/bonsai-2.5-27b"));
        assert_eq!(c.ui.theme, "low-light");
        assert_eq!(c.providers["openrouter"].kind, ProviderType::Openrouter);
        let m = c.local_model("bonsai-2.5-27b").unwrap();
        assert_eq!(m.ctx.fixed(), None);
        assert_eq!(m.sampling.thinking.as_ref().unwrap().top_k, Some(20));
        assert_eq!(c.context.cloud_max_tokens, 200_000);
    }

    #[test]
    fn thinking_kwargs_map_levels() {
        let c: Config = toml::from_str(SAMPLE).unwrap();
        let t = c
            .local_model("bonsai-2.5-27b")
            .unwrap()
            .thinking
            .clone()
            .unwrap();
        assert_eq!(t.kwargs(None).unwrap()["reasoning_effort"], "medium");
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::Off)).unwrap()["enable_thinking"],
            false
        );
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::High)).unwrap()["reasoning_effort"],
            "medium"
        );
        assert_eq!(
            t.kwargs(Some(ReasoningLevel::Max)).unwrap()["reasoning_effort"],
            "xhigh"
        );
    }

    #[test]
    fn empty_config_is_valid() {
        let c: Config = toml::from_str("").unwrap();
        assert_eq!(c, Config::default());
        assert_eq!(c.permissions.default_mode, PermissionMode::Ask);
    }
}
