//! API key lookup: environment first, then (later) the OS keychain.
//! Keys never live in `config.toml` and are never logged.

use crate::config::{ProviderConfig, ProviderType};
use low_providers::http::Secret;

/// Conventional environment variable for a provider type.
pub fn default_env_var(kind: ProviderType, provider_id: &str) -> Option<String> {
    let v = match kind {
        ProviderType::Anthropic => "ANTHROPIC_API_KEY",
        ProviderType::Openai => "OPENAI_API_KEY",
        ProviderType::Openrouter => "OPENROUTER_API_KEY",
        ProviderType::LlamaServer | ProviderType::Ollama => return None,
        ProviderType::OpenaiCompatible => {
            return match provider_id {
                "groq" => Some("GROQ_API_KEY".into()),
                "together" => Some("TOGETHER_API_KEY".into()),
                "deepseek" => Some("DEEPSEEK_API_KEY".into()),
                "mistral" => Some("MISTRAL_API_KEY".into()),
                _ => None,
            };
        }
    };
    Some(v.to_string())
}

/// Resolve the API key for a provider.
pub fn api_key(provider_id: &str, cfg: &ProviderConfig) -> Option<Secret> {
    let var = cfg
        .api_key_env
        .clone()
        .or_else(|| default_env_var(cfg.kind, provider_id))?;
    std::env::var(&var)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .map(|v| Secret::new(v.trim()))
}

/// Names of environment variables that look like credentials. Child processes
/// (`bash` tool, MCP servers) get an environment with these removed.
pub fn is_secret_var(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.ends_with("_API_KEY")
        || n.ends_with("_TOKEN")
        || n.ends_with("_SECRET")
        || n.ends_with("_PASSWORD")
        || n == "HF_TOKEN"
        || n.starts_with("AWS_SECRET")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_var_detection() {
        assert!(is_secret_var("ANTHROPIC_API_KEY"));
        assert!(is_secret_var("github_token"));
        assert!(!is_secret_var("PATH"));
        assert!(!is_secret_var("TOKENIZERS_PARALLELISM"));
    }
}
