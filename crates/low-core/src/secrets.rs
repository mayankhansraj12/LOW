//! API key lookup: environment first, then `<config>/credentials.toml` (mode 0600).
//! Keys never live in `config.toml` and are never logged.

use crate::config::{Paths, ProviderConfig, ProviderType};
use low_providers::http::Secret;
use std::collections::BTreeMap;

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

/// Built-in provider ids and their types (used when no `[providers.<id>]` exists).
pub fn builtin_kind(provider_id: &str) -> Option<ProviderType> {
    Some(match provider_id {
        "anthropic" => ProviderType::Anthropic,
        "openai" => ProviderType::Openai,
        "openrouter" => ProviderType::Openrouter,
        "ollama" => ProviderType::Ollama,
        _ => return None,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeySource {
    Env(String),
    File,
}

fn credentials_path(paths: &Paths) -> std::path::PathBuf {
    paths.config.join("credentials.toml")
}

fn read_credentials(paths: &Paths) -> BTreeMap<String, toml::Table> {
    std::fs::read_to_string(credentials_path(paths))
        .ok()
        .and_then(|t| toml::from_str(&t).ok())
        .unwrap_or_default()
}

fn write_credentials(paths: &Paths, creds: &BTreeMap<String, toml::Table>) -> std::io::Result<()> {
    std::fs::create_dir_all(&paths.config)?;
    let path = credentials_path(paths);
    let text = format!(
        "# API keys for LOW. Keep this file private (it is created readable only by you).\n{}",
        toml::to_string(creds).map_err(std::io::Error::other)?
    );
    let tmp = path.with_extension("toml.tmp");
    {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        use std::io::Write;
        let mut f = opts.open(&tmp)?;
        f.write_all(text.as_bytes())?;
    }
    std::fs::rename(tmp, path)
}

/// Find the key for a provider: its env var, then the credentials file.
pub fn lookup(
    provider_id: &str,
    kind: ProviderType,
    env_var: Option<&str>,
    paths: &Paths,
) -> Option<(Secret, KeySource)> {
    let var = env_var
        .map(str::to_string)
        .or_else(|| default_env_var(kind, provider_id));
    if let Some(var) = var
        && let Ok(v) = std::env::var(&var)
        && !v.trim().is_empty()
    {
        return Some((Secret::new(v.trim()), KeySource::Env(var)));
    }
    let creds = read_credentials(paths);
    let key = creds
        .get(provider_id)?
        .get("api_key")?
        .as_str()?
        .trim()
        .to_string();
    (!key.is_empty()).then(|| (Secret::new(key), KeySource::File))
}

/// Resolve the API key for a configured provider.
pub fn api_key(provider_id: &str, cfg: &ProviderConfig) -> Option<Secret> {
    lookup(
        provider_id,
        cfg.kind,
        cfg.api_key_env.as_deref(),
        &Paths::resolve(),
    )
    .map(|(s, _)| s)
}

pub fn store(paths: &Paths, provider_id: &str, key: &str) -> std::io::Result<std::path::PathBuf> {
    let mut creds = read_credentials(paths);
    let mut t = toml::Table::new();
    t.insert(
        "api_key".into(),
        toml::Value::String(key.trim().to_string()),
    );
    creds.insert(provider_id.to_string(), t);
    write_credentials(paths, &creds)?;
    Ok(credentials_path(paths))
}

pub fn remove(paths: &Paths, provider_id: &str) -> std::io::Result<bool> {
    let mut creds = read_credentials(paths);
    let removed = creds.remove(provider_id).is_some();
    if removed {
        write_credentials(paths, &creds)?;
    }
    Ok(removed)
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

    #[test]
    fn credentials_file_round_trip_and_permissions() {
        let home = std::env::temp_dir().join(format!("low-creds-{}", std::process::id()));
        let paths = Paths::from_env(
            |k| {
                if k == "LOW_HOME" {
                    Some(home.clone())
                } else {
                    None
                }
            },
            None,
        );
        let path = store(&paths, "lowtest", "sk-test-123").unwrap();
        let (k, src) = lookup(
            "lowtest",
            ProviderType::OpenaiCompatible,
            Some("LOW_TEST_NO_SUCH_VAR"),
            &paths,
        )
        .unwrap();
        assert_eq!(k.expose(), "sk-test-123");
        assert_eq!(src, KeySource::File);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        assert!(remove(&paths, "lowtest").unwrap());
        assert!(
            lookup(
                "lowtest",
                ProviderType::OpenaiCompatible,
                Some("LOW_TEST_NO_SUCH_VAR"),
                &paths
            )
            .is_none()
        );
    }
}
