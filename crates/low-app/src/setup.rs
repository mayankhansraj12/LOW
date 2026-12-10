//! What onboarding reads and writes, through low-core: keys go to the OS keychain (or the
//! private credentials file), the model choice and servers to config.toml.
//!
//! Key checks, model lists and downloads are host jobs (`JobSpec`); this is the rest. Tests
//! build it over a temporary folder and a `MemoryKeyStore` with a fixed machine, so nothing
//! real is touched: no hardware probe, no llama-server run, no network.

use low_core::catalog::{self, CatalogModel};
use low_core::config::{self, Config, LocalModel, Paths, ProviderType};
use low_core::models::{self, Machine};
use low_core::secrets::{KeySource, Keys};
use low_local::fit::{self, Verdict};
use low_local::shape::ModelShape;
use low_types::PermissionMode;
use low_view::app::{ApiKey, CloudProvider, Fit, Installed, LocalInfo, Suggestion};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn kind(p: CloudProvider) -> ProviderType {
    match p {
        CloudProvider::ChatGpt => ProviderType::Chatgpt,
        CloudProvider::Anthropic => ProviderType::Anthropic,
        CloudProvider::OpenAi => ProviderType::Openai,
        CloudProvider::OpenRouter => ProviderType::Openrouter,
        CloudProvider::Venice => ProviderType::Venice,
    }
}

/// How long the check that Hugging Face answers may take.
const ONLINE_WAIT: Duration = Duration::from_secs(5);

pub struct Setup {
    paths: Paths,
    keys: Keys,
    /// The memory budget for suggestions; `None` probes this computer (its memory, the
    /// devices llama-server sees and its version).
    machine: Option<Machine>,
    /// Where llama-server is, fixed; `None` looks for it.
    server: Option<Option<PathBuf>>,
    /// Whether models can be downloaded, fixed; `None` asks Hugging Face when the computer
    /// is probed, and takes it as yes with a fixed machine.
    online: Option<bool>,
}

impl Setup {
    /// `keys` should use the same keychain as the host's jobs.
    pub fn new(paths: Paths, keys: Keys) -> Self {
        Self {
            paths,
            keys,
            machine: None,
            server: None,
            online: None,
        }
    }

    /// Suggest local models for this budget instead of probing the computer.
    pub fn with_machine(mut self, machine: Machine) -> Self {
        self.machine = Some(machine);
        self
    }

    /// The keys, with the same keychain as the host's jobs (Settings › Providers).
    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    /// llama-server is here (or, with `None`, nowhere) instead of where it is found.
    pub fn with_server(mut self, server: Option<PathBuf>) -> Self {
        self.server = Some(server);
        self
    }

    /// Whether models can be downloaded, instead of asking Hugging Face.
    pub fn with_online(mut self, online: bool) -> Self {
        self.online = Some(online);
        self
    }

    /// Where a key for this provider already comes from: `$ANTHROPIC_API_KEY`, or "the key
    /// in the macOS Keychain".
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

    /// The permission mode new sessions start in.
    pub fn set_default_mode(&self, mode: PermissionMode) -> Result<(), String> {
        config::edit::set_string(
            &self.paths,
            Some("permissions"),
            "default_mode",
            mode.as_str(),
        )
        .map_err(|e| e.to_string())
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

    /// The context window of a server's model, for when the server does not report it.
    pub fn set_model_window(&self, provider: &str, model: &str, tokens: u32) -> Result<(), String> {
        low_core::setup::set_model_window(&self.paths, provider, model, tokens)
            .map_err(|e| e.to_string())
    }

    /// Use the llama-server program at `binary` for local models.
    pub fn set_server_binary(&self, binary: &Path) -> Result<(), String> {
        low_core::setup::set_server_binary(&self.paths, binary).map_err(|e| format!("{e:#}"))
    }

    /// Register a `.gguf` file as a local model; returns its id.
    pub fn add_local_file(&self, path: &Path) -> Result<String, String> {
        low_core::setup::add_local_file(&self.paths, path).map_err(|e| format!("{e:#}"))
    }

    /// This computer, llama-server, the local models already set up, and every catalog
    /// model with the quick fit guess `low setup` makes before any header is read.
    pub async fn local_info(&self) -> LocalInfo {
        let cfg = config::load_user(&self.paths).unwrap_or_default();
        let configured: Vec<&Path> = cfg.local.server_binary.as_deref().into_iter().collect();
        let server = match &self.server {
            Some(s) => s.clone(),
            None => low_local::binary::discover(&configured),
        };
        let (computer, online) = match &self.machine {
            Some(m) => (
                Computer {
                    memory_mib: None,
                    chip: Some(m.about.clone()),
                    free_mib: m.free_mib,
                    version: None,
                },
                self.online.unwrap_or(true),
            ),
            None => {
                let online = async {
                    match self.online {
                        Some(o) => o,
                        None => hub_answers().await,
                    }
                };
                tokio::join!(probe(server.as_deref()), online)
            }
        };
        let free_mib = computer.free_mib;
        let budget_mib = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
        let paths = self.paths.clone();
        let installed_cfg = cfg.clone();
        // Headers of the files set up already: off the runtime's threads.
        let installed =
            tokio::task::spawn_blocking(move || installed(&installed_cfg, &paths, free_mib))
                .await
                .unwrap_or_default();
        let (suggestions, suggested) = suggestions(&cfg, &self.paths, free_mib, budget_mib);
        LocalInfo {
            installed,
            server: server.as_deref().map(Paths::pretty),
            server_version: computer.version,
            install_hint: low_core::setup::install_command().to_string(),
            memory_mib: computer.memory_mib,
            chip: computer.chip,
            budget_mib,
            suggestions,
            suggested,
            online,
        }
    }
}

/// What the computer has for models.
struct Computer {
    memory_mib: Option<u64>,
    chip: Option<String>,
    free_mib: u64,
    /// llama-server's version, e.g. `b6123`.
    version: Option<String>,
}

/// Look at this computer, asking llama-server (when there is one) for its devices and
/// version, as `low_core::local::machine_budget` does.
async fn probe(server: Option<&Path>) -> Computer {
    let hw = tokio::task::spawn_blocking(low_local::hw::probe).await.ok();
    let bin = match server {
        Some(bin) => low_local::binary::probe(bin).await.ok(),
        None => None,
    };
    let Some(mut hw) = hw else {
        return Computer {
            memory_mib: None,
            chip: None,
            free_mib: 0,
            version: None,
        };
    };
    if let Some(p) = &bin {
        hw = low_local::hw::with_devices(hw, p.devices.clone());
    }
    let gpu = hw
        .gpus
        .iter()
        .filter(|g| g.backend != low_local::hw::Backend::Cpu)
        .max_by_key(|g| g.free_mib);
    let chip = gpu
        .map(|g| g.name.clone())
        .or_else(|| Some(hw.cpu.clone()))
        .filter(|c| !c.trim().is_empty());
    Computer {
        memory_mib: Some(hw.ram_total / low_local::MIB).filter(|m| *m > 0),
        chip,
        free_mib: gpu.map_or(hw.ram_available / low_local::MIB, |g| g.free_mib),
        version: bin.and_then(|p| p.build.map(|b| format!("b{b}")).or(p.version)),
    }
}

/// Whether Hugging Face answers at all (any HTTP answer will do), so models can be
/// downloaded.
async fn hub_answers() -> bool {
    let hub = low_local::hf::Hub::from_env();
    let repo = catalog::models()
        .first()
        .map_or("ggml-org", |m| m.repo.as_str());
    let url = format!("{}/api/models/{repo}", hub.endpoint().trim_end_matches('/'));
    let asked = low_core::setup::get_json(&url, &[]);
    match tokio::time::timeout(ONLINE_WAIT, asked).await {
        Ok(Err(low_core::setup::FetchError::Unreachable(_))) | Err(_) => false,
        Ok(_) => true,
    }
}

fn verdict(v: Verdict) -> Fit {
    match v {
        Verdict::Fits => Fit::Fits,
        Verdict::Tight => Fit::Tight,
        Verdict::NoFit => Fit::TooBig,
    }
}

/// A catalog model is installed when a configured model came from its repo.
fn from_repo(paths: &Paths, m: &LocalModel, repo: &str) -> bool {
    let marker = format!("/{repo}/");
    m.path.starts_with(models::model_dir(paths, repo))
        || m.source.as_deref().is_some_and(|s| s.contains(&marker))
}

/// The configured local models that are not catalog models, each planned against
/// `free_mib` from its own header.
fn installed(cfg: &Config, paths: &Paths, free_mib: u64) -> Vec<Installed> {
    let prefs = low_core::local::base_prefs(cfg);
    cfg.local
        .models
        .iter()
        .filter(|m| {
            !catalog::models()
                .iter()
                .any(|c| from_repo(paths, m, &c.repo))
        })
        .map(|m| {
            let plan = low_local::gguf::read_meta(&m.path)
                .ok()
                .filter(|_| free_mib > 0)
                .map(|meta| fit::plan(&ModelShape::from_meta(&meta), free_mib, &prefs));
            Installed {
                id: m.id.clone(),
                file: m
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                bytes: std::fs::metadata(&m.path).map_or(0, |md| md.len()),
                fit: plan.as_ref().map_or(Fit::Unknown, |p| verdict(p.verdict)),
                ctx: plan
                    .as_ref()
                    .filter(|p| p.verdict != Verdict::NoFit)
                    .map(|p| p.n_ctx),
            }
        })
        .collect()
}

/// The quick guess before any header is read ([`CatalogModel::likely_fits`]): tight when
/// it would not fit in 95% of the budget, and unknown when nothing is known of the memory.
/// The model manager's overview judges catalog models the same way.
fn quick_fit(m: &CatalogModel, free_mib: u64, budget_mib: u64) -> Fit {
    if free_mib == 0 {
        Fit::Unknown
    } else if !m.likely_fits(budget_mib) {
        Fit::TooBig
    } else if !m.likely_fits(budget_mib * 95 / 100) {
        Fit::Tight
    } else {
        Fit::Fits
    }
}

/// Every catalog model, those that may fit first (smallest first), then those that do not,
/// and the one `low setup` would pick.
fn suggestions(
    cfg: &Config,
    paths: &Paths,
    free_mib: u64,
    budget_mib: u64,
) -> (Vec<Suggestion>, Option<usize>) {
    let mib = (1024 * 1024) as f64;
    let mut all: Vec<Suggestion> = catalog::models()
        .iter()
        .map(|m| Suggestion {
            id: m.id.clone(),
            name: m.name.clone(),
            about: m.about.clone(),
            license: m.license.clone(),
            size_gb: m.smallest_gb,
            fit: quick_fit(m, free_mib, budget_mib),
            need_mib: (m.smallest_gb * 1e9 / mib + 1536.0).round() as u64,
            ctx: None,
            installed: cfg
                .local
                .models
                .iter()
                .find(|l| from_repo(paths, l, &m.repo))
                .map(|l| l.id.clone()),
        })
        .collect();
    // Stable: smallest first within each part.
    all.sort_by_key(|s| s.fit == Fit::TooBig);
    let pick = low_core::setup::local_suggestions(budget_mib);
    let suggested = pick
        .default
        .and_then(|i| pick.fitting.get(i))
        .filter(|_| free_mib > 0)
        .and_then(|m| all.iter().position(|s| s.id == m.id));
    (all, suggested)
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
        let s = Setup::new(paths.clone(), keys)
            .with_machine(Machine {
                free_mib: 12_000,
                about: "a test machine".into(),
            })
            .with_server(None);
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
        s.set_model_window("lab", "qwen", 16_384).unwrap();
        s.set_default_model("lab/qwen").unwrap();
        s.set_default_mode(PermissionMode::AcceptEdits).unwrap();
        let cfg = config::load_user(&paths).unwrap();
        assert_eq!(cfg.default_model.as_deref(), Some("lab/qwen"));
        assert_eq!(cfg.permissions.default_mode, PermissionMode::AcceptEdits);
        assert_eq!(
            cfg.providers["lab"].base_url.as_deref(),
            Some("http://10.0.0.5:8000/v1")
        );
        assert_eq!(cfg.providers["lab"].models[0].context_window, Some(16_384));
        let text = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(
            !text.contains("sk-test") && !text.contains("tok\""),
            "{text}"
        );
        assert!(s.add_local_file(&home.join("missing.gguf")).is_err());
        assert!(s.set_server_binary(&home.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn the_computer_is_judged_against_the_catalog() {
        let home = std::env::temp_dir().join(format!("low-app-setup-info-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let keys = Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::new())));
        // About 8 GB for models: some catalog models fit, the largest do not.
        let s = Setup::new(paths.clone(), keys)
            .with_machine(Machine {
                free_mib: 9_216,
                about: "a test machine".into(),
            })
            .with_server(Some(PathBuf::from("/opt/llama/bin/llama-server")))
            .with_online(false);
        let info = s.local_info().await;
        assert!(info.installed.is_empty());
        assert_eq!(info.server.as_deref(), Some("/opt/llama/bin/llama-server"));
        assert_eq!(info.server_version, None, "the binary is not run");
        assert!(!info.online);
        assert_eq!(info.budget_mib, 9_216 - 1024);
        assert_eq!(info.chip.as_deref(), Some("a test machine"));
        assert!(
            info.machine_line()
                .starts_with("This computer: a test machine, about 8.0 GB")
        );
        assert_eq!(info.suggestions.len(), catalog::models().len());
        let first_too_big = info
            .suggestions
            .iter()
            .position(|m| m.fit == Fit::TooBig)
            .expect("the largest models do not fit");
        assert!(first_too_big > 0, "some fit");
        assert!(
            info.suggestions[first_too_big..]
                .iter()
                .all(|m| m.fit == Fit::TooBig),
            "those that do not fit come last"
        );
        let suggested = &info.suggestions[info.suggested.unwrap()];
        assert_ne!(suggested.fit, Fit::TooBig);
        assert!(!info.install_hint.is_empty());
        // Nothing is known of the memory: the fit is unknown and nothing is suggested.
        let s = Setup::new(
            paths.clone(),
            Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::new()))),
        )
        .with_machine(Machine {
            free_mib: 0,
            about: "self-test".into(),
        })
        .with_server(None);
        let info = s.local_info().await;
        assert!(info.suggestions.iter().all(|m| m.fit == Fit::Unknown));
        assert_eq!(info.suggested, None);
        assert_eq!(info.server, None);
        assert!(info.online, "a fixed machine takes the connection as there");
        let _ = std::fs::remove_dir_all(&home);
    }
}
