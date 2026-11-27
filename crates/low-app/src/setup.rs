//! What onboarding reads and writes, through low-core: keys go to the OS keychain (or the
//! private credentials file), the model choice and servers to config.toml.
//!
//! Key checks, model lists and downloads are host jobs (`JobSpec`); this is the rest. Tests
//! build it over a temporary folder and a `MemoryKeyStore`, so nothing real is touched.

use low_core::config::{self, Paths, ProviderType};
use low_core::models::Machine;
use low_core::secrets::{KeySource, Keys};
use low_view::app::{ApiKey, CloudProvider, LocalInfo, Suggestion};
use std::path::Path;

fn kind(p: CloudProvider) -> ProviderType {
    match p {
        CloudProvider::Anthropic => ProviderType::Anthropic,
        CloudProvider::OpenAi => ProviderType::Openai,
        CloudProvider::OpenRouter => ProviderType::Openrouter,
    }
}

pub struct Setup {
    paths: Paths,
    keys: Keys,
    /// The memory budget for suggestions; `None` probes this computer.
    machine: Option<Machine>,
}

impl Setup {
    /// `keys` should use the same keychain as the host's jobs.
    pub fn new(paths: Paths, keys: Keys) -> Self {
        Self {
            paths,
            keys,
            machine: None,
        }
    }

    /// Suggest local models for this budget instead of probing the computer.
    pub fn with_machine(mut self, machine: Machine) -> Self {
        self.machine = Some(machine);
        self
    }

    /// Where a key for this provider already comes from, for "leave it empty to use …".
    pub fn saved_key(&self, provider: CloudProvider) -> Option<String> {
        let (_, src) = self.keys.lookup(provider.id(), kind(provider), None)?;
        Some(match src {
            KeySource::Env(var) => format!("${var}"),
            KeySource::Keychain(name) => format!("the key in {name}"),
            KeySource::File => "the key saved earlier".to_string(),
        })
    }

    /// The saved key itself, to check it.
    pub fn key(&self, provider: CloudProvider) -> Option<String> {
        let (key, _) = self.keys.lookup(provider.id(), kind(provider), None)?;
        Some(key.expose().to_string())
    }

    /// The model the provider suggests first.
    pub fn suggested_model(&self, provider: CloudProvider) -> Option<String> {
        (provider == CloudProvider::Anthropic)
            .then(|| low_providers::anthropic::DEFAULT_MODEL.to_string())
    }

    pub fn store_key(&self, provider: &str, key: &ApiKey) -> Result<(), String> {
        self.keys
            .save(provider, key.trimmed())
            .map(|_| ())
            .map_err(|e| format!("Could not save the key: {e}"))
    }

    pub fn set_default_model(&self, model: &str) -> Result<(), String> {
        low_core::setup::set_default_model(&self.paths, model).map_err(|e| e.to_string())
    }

    /// `[providers.<name>]` for an OpenAI-compatible server, and its key if it needs one.
    pub fn add_provider(
        &self,
        name: &str,
        base_url: &str,
        key: Option<&ApiKey>,
    ) -> Result<(), String> {
        low_core::setup::add_compatible_provider(
            &self.paths,
            &self.keys,
            name,
            base_url,
            key.map(ApiKey::trimmed),
        )
        .map(|_| ())
        .map_err(|e| format!("{e:#}"))
    }

    /// Register a `.gguf` file as a local model; returns its id.
    pub fn add_local_file(&self, path: &Path) -> Result<String, String> {
        low_core::setup::add_local_file(&self.paths, path).map_err(|e| format!("{e:#}"))
    }

    /// Local models already set up, llama-server, and catalog models that fit here.
    pub async fn local_info(&self) -> LocalInfo {
        let cfg = config::load_user(&self.paths).unwrap_or_default();
        let configured: Vec<&Path> = cfg.local.server_binary.as_deref().into_iter().collect();
        let machine = match &self.machine {
            Some(m) => m.clone(),
            None => Machine::probe(&cfg).await,
        };
        let budget = machine.free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
        let s = low_core::setup::local_suggestions(budget);
        LocalInfo {
            models: cfg.local.models.iter().map(|m| m.id.clone()).collect(),
            server: low_local::binary::discover(&configured).map(|p| Paths::pretty(&p)),
            install_hint: format!(
                "Install llama.cpp with: {}",
                low_core::setup::install_command()
            ),
            machine: format!(
                "{}, {:.1} GB for models",
                machine.about,
                budget as f64 / 1024.0
            ),
            suggestions: s
                .fitting
                .iter()
                .map(|m| Suggestion {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    about: m.about.clone(),
                    size_gb: m.smallest_gb,
                })
                .collect(),
            suggested: s.default,
            too_big: s.too_big,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_core::secrets::MemoryKeyStore;
    use std::sync::Arc;

    #[tokio::test]
    async fn writes_go_through_low_core_and_keys_to_the_keychain() {
        let home = std::env::temp_dir().join(format!("low-app-setup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let store = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(store.clone())).with_env(|_| None);
        let s = Setup::new(paths.clone(), keys).with_machine(Machine {
            free_mib: 12_000,
            about: "a test machine".into(),
        });
        assert_eq!(s.saved_key(CloudProvider::OpenAi), None);
        s.store_key("openai", &ApiKey::new(" sk-test-1 \n"))
            .unwrap();
        assert_eq!(store.saved("openai").as_deref(), Some("sk-test-1"));
        assert_eq!(
            s.saved_key(CloudProvider::OpenAi).as_deref(),
            Some("the key in the test keychain")
        );
        assert_eq!(s.key(CloudProvider::OpenAi).as_deref(), Some("sk-test-1"));
        s.add_provider("lab", "http://10.0.0.5:8000/v1", Some(&ApiKey::new("tok")))
            .unwrap();
        assert_eq!(store.saved("lab").as_deref(), Some("tok"));
        assert!(s.add_provider("openai", "http://x/v1", None).is_err());
        s.set_default_model("lab/qwen").unwrap();
        let cfg = config::load_user(&paths).unwrap();
        assert_eq!(cfg.default_model.as_deref(), Some("lab/qwen"));
        assert_eq!(
            cfg.providers["lab"].base_url.as_deref(),
            Some("http://10.0.0.5:8000/v1")
        );
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(
            !text.contains("sk-test") && !text.contains("tok\""),
            "{text}"
        );
        assert!(s.add_local_file(&home.join("missing.gguf")).is_err());
        let info = s.local_info().await;
        assert!(info.models.is_empty());
        assert!(!info.suggestions.is_empty(), "12 GB fits something");
        assert!(info.machine.starts_with("a test machine"));
        assert_eq!(
            s.suggested_model(CloudProvider::Anthropic).as_deref(),
            Some(low_providers::anthropic::DEFAULT_MODEL)
        );
        let _ = std::fs::remove_dir_all(&home);
    }
}
