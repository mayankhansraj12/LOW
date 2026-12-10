//! The decisions behind first-run setup, shared by `low setup` and the app's onboarding:
//! checking an API key without spending tokens, listing the models a provider offers, and
//! suggesting a local model that suits this machine.
//!
//! Requests go to the addresses in [`Endpoints`] (or a provider's configured `base_url`),
//! so tests can point them at a local server. Keys travel only in request headers and
//! never appear in errors.

use crate::auth::oauth::AuthEndpoints;
use crate::catalog::{self, CatalogModel};
use crate::config::edit::Added;
use crate::config::{self, Config, Paths, ProviderConfig, ProviderType, edit};
use crate::local;
use crate::secrets::{self, Keys, Saved};
use anyhow::bail;
use low_types::{KeyCheck, KeyCheckResult, ListedModel, ModelList, Rate};
use serde_json::Value;
use std::path::Path;
use std::time::Duration;

/// Where the built-in providers' APIs live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    /// Anthropic's API root (models are at `/v1/models`).
    pub anthropic: String,
    /// OpenAI's API base, ending in `/v1`.
    pub openai: String,
    /// OpenRouter's API base, ending in `/api/v1`.
    pub openrouter: String,
    /// Venice's API base, ending in `/api/v1`.
    pub venice: String,
    /// Ollama's root (its own API is under `/api`).
    pub ollama: String,
    /// Sign in with ChatGPT, and the API its plan route uses.
    pub chatgpt: AuthEndpoints,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            anthropic: "https://api.anthropic.com".into(),
            openai: "https://api.openai.com/v1".into(),
            openrouter: "https://openrouter.ai/api/v1".into(),
            venice: "https://api.venice.ai/api/v1".into(),
            ollama: "http://127.0.0.1:11434".into(),
            chatgpt: AuthEndpoints::default(),
        }
    }
}

impl Endpoints {
    /// Every provider on one server, each under its usual path (for tests); Venice, whose
    /// path is OpenRouter's, under `/venice`.
    pub fn all_at(root: &str) -> Self {
        let r = root.trim_end_matches('/');
        Self {
            anthropic: r.to_string(),
            openai: format!("{r}/v1"),
            openrouter: format!("{r}/api/v1"),
            venice: format!("{r}/venice/api/v1"),
            ollama: r.to_string(),
            chatgpt: AuthEndpoints::all_at(r),
        }
    }
}

/// Why a provider gave no answer.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The provider refused the key (HTTP 401 or 403).
    #[error("the key was refused (HTTP {0})")]
    Rejected(u16),
    #[error("HTTP {0}")]
    Status(u16),
    #[error("{0}")]
    Unreachable(String),
    #[error("unexpected reply: {0}")]
    BadReply(String),
}

impl FetchError {
    pub fn key_check(&self) -> KeyCheck {
        match self {
            FetchError::Rejected(_) => KeyCheck::Rejected,
            _ => KeyCheck::Unknown,
        }
    }
}

/// GET a JSON document: 10 s to connect, 20 s in all.
pub async fn get_json(url: &str, headers: &[(&str, String)]) -> Result<Value, FetchError> {
    let client = low_providers::http::client(Duration::from_secs(10));
    let mut rb = client.get(url).timeout(Duration::from_secs(20));
    for (k, v) in headers {
        rb = rb.header(*k, v);
    }
    let resp = rb
        .send()
        .await
        .map_err(|e| FetchError::Unreachable(e.to_string()))?;
    match resp.status().as_u16() {
        200..=299 => {}
        s @ (401 | 403) => return Err(FetchError::Rejected(s)),
        s => return Err(FetchError::Status(s)),
    }
    resp.json()
        .await
        .map_err(|e| FetchError::BadReply(e.to_string()))
}

/// `data[].id` of an OpenAI-style model list.
pub fn model_ids(v: &Value) -> Vec<String> {
    v.get("data")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("id")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn bearer(key: &str) -> Vec<(&'static str, String)> {
    vec![("authorization", format!("Bearer {key}"))]
}

fn anthropic_headers(key: &str) -> Vec<(&'static str, String)> {
    vec![
        ("x-api-key", key.to_string()),
        (
            "anthropic-version",
            low_providers::anthropic::API_VERSION.to_string(),
        ),
    ]
}

fn trimmed(base: &str) -> &str {
    base.trim_end_matches('/')
}

/// Model ids an Anthropic key can use. Listing models is free, and tells a mistyped key
/// apart from a working one.
pub async fn anthropic_models(root: &str, key: &str) -> Result<Vec<String>, FetchError> {
    let url = format!("{}/v1/models", trimmed(root));
    get_json(&url, &anthropic_headers(key))
        .await
        .map(|v| model_ids(&v))
}

/// `$4 in / $20 out per million tokens`, from the price book.
pub fn price_line(p: &Rate) -> String {
    format!("${} in / ${} out per million tokens", p.input, p.output)
}

/// The Claude models LOW knows, with prices, and the default one marked.
pub fn anthropic_table(provider: &str) -> ModelList {
    let models = low_providers::anthropic::models();
    let default = models
        .iter()
        .position(|m| m.id == low_providers::anthropic::DEFAULT_MODEL);
    ModelList {
        provider: provider.to_string(),
        base_url: None,
        models: models
            .into_iter()
            .map(|m| ListedModel {
                detail: crate::pricing::PriceBook::shipped()
                    .rate(
                        provider,
                        crate::config::ProviderType::Anthropic,
                        &m.id,
                        None,
                    )
                    .as_ref()
                    .map(price_line),
                name: Some(m.name),
                id: m.id,
            })
            .collect(),
        default,
    }
}

/// Every model an OpenAI key can use, as the API lists them.
pub async fn openai_models(base: &str, key: &str) -> Result<Vec<String>, FetchError> {
    let url = format!("{}/models", trimmed(base));
    get_json(&url, &bearer(key)).await.map(|v| model_ids(&v))
}

/// Chat models only (no audio, image, embedding or legacy completion models), newest
/// names first.
pub fn chat_models(mut ids: Vec<String>) -> Vec<String> {
    const SKIP: [&str; 13] = [
        "audio",
        "realtime",
        "tts",
        "transcribe",
        "whisper",
        "embedding",
        "moderation",
        "image",
        "dall-e",
        "search",
        "davinci",
        "babbage",
        "instruct",
    ];
    ids.retain(|id| {
        (id.starts_with("gpt-") || id.starts_with('o')) && !SKIP.iter().any(|s| id.contains(s))
    });
    ids.sort();
    ids.reverse();
    ids
}

/// Every model OpenRouter offers, sorted. The list is public, so it says nothing about a key.
pub async fn openrouter_models(base: &str) -> Result<Vec<String>, FetchError> {
    let url = format!("{}/models", trimmed(base));
    let mut ids = get_json(&url, &[]).await.map(|v| model_ids(&v))?;
    ids.sort();
    Ok(ids)
}

/// Check an OpenRouter key with its free key-information endpoint.
pub async fn openrouter_key(base: &str, key: &str) -> Result<(), FetchError> {
    let url = format!("{}/key", trimmed(base));
    get_json(&url, &bearer(key)).await.map(|_| ())
}

/// The Venice models an agent can use: the text models that call tools (`model_spec.
/// capabilities.supportsFunctionCalling`), less those Venice is retiring, sorted, each with
/// its name. The list is public, so it says nothing about a key.
pub async fn venice_models(base: &str) -> Result<Vec<(String, Option<String>)>, FetchError> {
    let url = format!("{}/models", trimmed(base));
    get_json(&url, &[]).await.map(|v| venice_tool_models(&v))
}

/// The tool-calling models of a Venice `GET /models` answer (see [`venice_models`]).
pub fn venice_tool_models(v: &serde_json::Value) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = v
        .get("data")
        .and_then(|d| d.as_array())
        .map(|a| {
            a.iter()
                .filter(|m| {
                    m.pointer("/model_spec/capabilities/supportsFunctionCalling")
                        .and_then(|b| b.as_bool())
                        == Some(true)
                        && m.pointer("/model_spec/deprecation").is_none()
                        && m.pointer("/model_spec/offline").and_then(|b| b.as_bool()) != Some(true)
                        && m.get("type")
                            .and_then(|t| t.as_str())
                            .is_none_or(|t| t == "text")
                })
                .filter_map(|m| {
                    let id = m.get("id")?.as_str()?.to_string();
                    let name = m
                        .pointer("/model_spec/name")
                        .and_then(|n| n.as_str())
                        .filter(|n| !n.is_empty() && *n != id)
                        .map(str::to_string);
                    Some((id, name))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Check a Venice key with its free rate-limits endpoint (the model list answers without
/// one).
pub async fn venice_key(base: &str, key: &str) -> Result<(), FetchError> {
    let url = format!("{}/api_keys/rate_limits", trimmed(base));
    get_json(&url, &bearer(key)).await.map(|_| ())
}

/// Ollama's root for a configured address (`http://host:11434/v1` -> `http://host:11434`).
pub fn ollama_root(base: &str) -> &str {
    let b = trimmed(base);
    b.strip_suffix("/v1").unwrap_or(b)
}

/// The models pulled into Ollama (`/api/tags`).
pub async fn ollama_models(root: &str) -> Result<Vec<String>, FetchError> {
    let v = get_json(&format!("{}/api/tags", ollama_root(root)), &[]).await?;
    Ok(v.get("models")
        .and_then(|m| m.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m.get("name")?.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default())
}

/// Where to look for an OpenAI-compatible server's model list: `<url>/v1` first, unless
/// the address already ends in `/v1`.
pub fn compatible_bases(url: &str) -> Vec<String> {
    let url = trimmed(url);
    if url.ends_with("/v1") {
        vec![url.to_string()]
    } else {
        vec![format!("{url}/v1"), url.to_string()]
    }
}

/// The base URL that answered, and its models; `None` when no list could be read.
pub async fn compatible_models(url: &str, key: Option<&str>) -> Option<(String, Vec<String>)> {
    let auth = key
        .filter(|k| !k.is_empty())
        .map(bearer)
        .unwrap_or_default();
    for b in compatible_bases(url) {
        if let Ok(v) = get_json(&format!("{b}/models"), &auth).await {
            return Some((b, model_ids(&v)));
        }
    }
    None
}

/// A name for a new `[providers.<id>]` section: letters, digits, `-` and `_`, and not a
/// built-in provider.
pub fn check_provider_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && secrets::builtin_kind(id).is_none()
        && id != "local";
    if ok {
        Ok(())
    } else {
        Err(format!(
            "`{id}` cannot be used as a name (letters, digits, - and _; not a built-in provider)"
        ))
    }
}

/// Add `[providers.<id>]` for an OpenAI-compatible server at `base_url`, and save its key
/// when it needs one.
pub fn add_compatible_provider(
    paths: &Paths,
    keys: &Keys,
    id: &str,
    base_url: &str,
    key: Option<&str>,
) -> anyhow::Result<Option<Saved>> {
    check_provider_id(id).map_err(anyhow::Error::msg)?;
    let table = format!("providers.{id}");
    edit::set_string(paths, Some(&table), "type", "openai-compatible")?;
    edit::set_string(paths, Some(&table), "base_url", base_url)?;
    Ok(match key.filter(|k| !k.is_empty()) {
        Some(k) => Some(keys.save(id, k)?),
        None => None,
    })
}

/// Make `provider/model` the model `low` and new sessions use.
pub fn set_default_model(paths: &Paths, model: &str) -> Result<(), config::ConfigError> {
    edit::set_string(paths, None, "default_model", model)
}

/// The context window of `model` on the server `[providers.<provider>]`, for when the
/// server does not report it. Other models' entries stay.
pub fn set_model_window(
    paths: &Paths,
    provider: &str,
    model: &str,
    tokens: u32,
) -> Result<(), config::ConfigError> {
    let entry = |id: &str, window: Option<u32>| {
        let mut t = toml::Table::new();
        t.insert("id".into(), toml::Value::String(id.to_string()));
        if let Some(w) = window {
            t.insert("context_window".into(), toml::Value::Integer(i64::from(w)));
        }
        toml::Value::Table(t)
    };
    let cfg = config::load_user(paths)?;
    let mut list: Vec<toml::Value> = cfg
        .providers
        .get(provider)
        .map(|p| {
            p.models
                .iter()
                .filter(|m| m.id != model)
                .map(|m| entry(&m.id, m.context_window))
                .collect()
        })
        .unwrap_or_default();
    list.push(entry(model, Some(tokens)));
    let table = format!("providers.{provider}");
    edit::set_value(paths, Some(&table), "models", toml::Value::Array(list))
}

/// A provider's type, and its `[providers.<id>]` section when it has one.
fn provider_of<'a>(
    cfg: &'a Config,
    provider: &str,
) -> Option<(ProviderType, Option<&'a ProviderConfig>)> {
    match cfg.providers.get(provider) {
        Some(pc) => Some((pc.kind, Some(pc))),
        None => secrets::builtin_kind(provider).map(|k| (k, None)),
    }
}

fn configured_headers(pc: Option<&ProviderConfig>) -> Vec<(&str, String)> {
    pc.map(|pc| {
        pc.headers
            .iter()
            .map(|(k, v)| (k.as_str(), v.clone()))
            .collect()
    })
    .unwrap_or_default()
}

/// Where a configured server without a `base_url` is looked for (as when chatting).
const DEFAULT_SERVER: &str = "http://127.0.0.1:8080/v1";

fn base_or<'a>(pc: Option<&'a ProviderConfig>, default: &'a str) -> &'a str {
    pc.and_then(|p| p.base_url.as_deref()).unwrap_or(default)
}

/// Ask `provider` whether `key` works, without spending tokens. Returns the verdict and a
/// sentence for the user; `Err` when the provider does not take keys or is unknown.
pub async fn check_key(
    ep: &Endpoints,
    cfg: &Config,
    provider: &str,
    key: &str,
) -> Result<(KeyCheckResult, String), String> {
    let (kind, pc) =
        provider_of(cfg, provider).ok_or_else(|| format!("unknown provider `{provider}`"))?;
    let key = key.trim();
    if key.is_empty() {
        return Err("no key given".into());
    }
    let outcome: Result<Vec<String>, FetchError> = match kind {
        ProviderType::Anthropic => anthropic_models(base_or(pc, &ep.anthropic), key).await,
        ProviderType::Openai => openai_models(base_or(pc, &ep.openai), key)
            .await
            .map(chat_models),
        ProviderType::Openrouter => openrouter_key(base_or(pc, &ep.openrouter), key)
            .await
            .map(|_| Vec::new()),
        ProviderType::Venice => venice_key(base_or(pc, &ep.venice), key)
            .await
            .map(|_| Vec::new()),
        ProviderType::OpenaiCompatible | ProviderType::LlamaServer => {
            let base = base_or(pc, DEFAULT_SERVER);
            let mut headers = configured_headers(pc);
            headers.extend(bearer(key));
            get_json(&format!("{}/models", trimmed(base)), &headers)
                .await
                .map(|v| model_ids(&v))
        }
        ProviderType::Ollama => return Err(format!("{provider} does not use an API key")),
        ProviderType::Chatgpt => {
            return Err(format!("{provider} signs in; it takes no API key"));
        }
    };
    let (check, models, message) = match outcome {
        Ok(models) => (KeyCheck::Works, models, "the key works".to_string()),
        Err(e) => match e.key_check() {
            KeyCheck::Rejected => (
                KeyCheck::Rejected,
                Vec::new(),
                format!("{provider} rejected this key"),
            ),
            _ => (
                KeyCheck::Unknown,
                Vec::new(),
                format!("could not check the key right now ({e})"),
            ),
        },
    };
    Ok((
        KeyCheckResult {
            provider: provider.to_string(),
            check,
            models,
        },
        message,
    ))
}

fn plain_list(provider: &str, base_url: Option<String>, ids: Vec<String>) -> ModelList {
    ModelList {
        provider: provider.to_string(),
        base_url,
        models: ids
            .into_iter()
            .map(|id| ListedModel {
                id,
                name: None,
                detail: None,
            })
            .collect(),
        default: None,
    }
}

fn no_key(provider: &str, kind: ProviderType, pc: Option<&ProviderConfig>) -> String {
    let var = pc
        .and_then(|p| p.api_key_env.clone())
        .or_else(|| secrets::default_env_var(kind, provider));
    match var {
        Some(v) => format!("no {provider} API key: set {v} or run `low auth set {provider}`"),
        None => format!("no {provider} API key: run `low auth set {provider}`"),
    }
}

/// The models `provider` offers: a provider id (`local` lists the configured local
/// models), or the address of an OpenAI-compatible server. Saved keys come from `keys`.
pub async fn list_models(
    ep: &Endpoints,
    cfg: &Config,
    keys: &Keys,
    provider: &str,
) -> Result<ModelList, String> {
    if provider.starts_with("http://") || provider.starts_with("https://") {
        return match compatible_models(provider, None).await {
            Some((base, ids)) => Ok(plain_list(provider, Some(base), ids)),
            None => Err(format!(
                "no model list at {provider} (is the server running?)"
            )),
        };
    }
    if provider == "local" && !cfg.providers.contains_key("local") {
        let default = cfg
            .default_model
            .as_deref()
            .and_then(|m| m.strip_prefix("local/"));
        return Ok(ModelList {
            provider: "local".into(),
            base_url: None,
            default: cfg
                .local
                .models
                .iter()
                .position(|m| Some(m.id.as_str()) == default),
            models: cfg
                .local
                .models
                .iter()
                .map(|m| ListedModel {
                    id: m.id.clone(),
                    name: None,
                    detail: Some(Paths::pretty(&m.path)),
                })
                .collect(),
        });
    }
    let (kind, pc) =
        provider_of(cfg, provider).ok_or_else(|| format!("unknown provider `{provider}`"))?;
    if kind == ProviderType::Chatgpt {
        let auth = crate::auth::chatgpt::ChatGptAuth::new(
            provider,
            keys.clone(),
            keys.paths(),
            ep.chatgpt.clone(),
        );
        let models = crate::auth::chatgpt::models(&auth, &ep.chatgpt).await?;
        return Ok(ModelList {
            provider: provider.to_string(),
            base_url: None,
            default: (!models.is_empty()).then_some(0),
            models,
        });
    }
    let key = keys
        .lookup(provider, kind, pc.and_then(|p| p.api_key_env.as_deref()))
        .map(|(k, _)| k);
    match kind {
        ProviderType::Anthropic => {
            let mut list = anthropic_table(provider);
            // Models the API lists beyond the ones LOW knows prices for.
            if let Some(key) = &key
                && let Ok(ids) = anthropic_models(base_or(pc, &ep.anthropic), key.expose()).await
            {
                for id in ids {
                    if !list.models.iter().any(|m| m.id == id) {
                        list.models.push(ListedModel {
                            id,
                            name: None,
                            detail: None,
                        });
                    }
                }
            }
            Ok(list)
        }
        ProviderType::Openai => {
            let key = key.ok_or_else(|| no_key(provider, kind, pc))?;
            let ids = openai_models(base_or(pc, &ep.openai), key.expose())
                .await
                .map_err(|e| format!("{provider}: {e}"))?;
            Ok(plain_list(provider, None, chat_models(ids)))
        }
        ProviderType::Openrouter => {
            let ids = openrouter_models(base_or(pc, &ep.openrouter))
                .await
                .map_err(|e| format!("{provider}: {e}"))?;
            Ok(plain_list(provider, None, ids))
        }
        ProviderType::Venice => {
            let models = venice_models(base_or(pc, &ep.venice))
                .await
                .map_err(|e| format!("{provider}: {e}"))?;
            let mut list = plain_list(provider, None, Vec::new());
            list.models = models
                .into_iter()
                .map(|(id, name)| ListedModel {
                    id,
                    name,
                    detail: None,
                })
                .collect();
            Ok(list)
        }
        ProviderType::Ollama => {
            let root = ollama_root(base_or(pc, &ep.ollama));
            let ids = ollama_models(root)
                .await
                .map_err(|e| format!("Ollama is not answering on {root} ({e})"))?;
            Ok(plain_list(provider, None, ids))
        }
        ProviderType::OpenaiCompatible | ProviderType::LlamaServer => {
            let base = base_or(pc, DEFAULT_SERVER);
            let mut headers = configured_headers(pc);
            if let Some(k) = &key {
                headers.extend(bearer(k.expose()));
            }
            let v = get_json(&format!("{}/models", trimmed(base)), &headers)
                .await
                .map_err(|e| format!("{provider}: {e}"))?;
            Ok(plain_list(provider, None, model_ids(&v)))
        }
        ProviderType::Chatgpt => unreachable!("listed above"),
    }
}

/// Use the llama-server at `binary` for local models (`local.server_binary`).
pub fn set_server_binary(paths: &Paths, binary: &Path) -> anyhow::Result<()> {
    if !binary.is_file() {
        bail!("{} is not a file", binary.display());
    }
    edit::set_string(
        paths,
        Some("local"),
        "server_binary",
        &binary.to_string_lossy(),
    )?;
    Ok(())
}

/// Add a GGUF file already on this computer as `local/<id>` (after reading its header),
/// and return the id. A file configured before keeps its id.
pub fn add_local_file(paths: &Paths, file: &Path) -> anyhow::Result<String> {
    if let Err(e) = low_local::gguf::read_meta(file) {
        bail!("{} is not a readable GGUF file: {e}", file.display());
    }
    let file = low_types::fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    match edit::add_local_model(paths, &local::id_from_path(&file), &file, None)? {
        Added::New(id) | Added::Existing(id) => Ok(id),
    }
}

/// How to install llama.cpp here.
pub fn install_command() -> &'static str {
    if cfg!(target_os = "macos") {
        "brew install llama.cpp"
    } else if cfg!(windows) {
        "winget install llama.cpp"
    } else {
        "brew install llama.cpp, or a release from github.com/ggml-org/llama.cpp/releases"
    }
}

/// The suggested default: the largest catalog model that leaves ~40% of memory for
/// context and the rest of the machine (speed matters more than size on small machines).
pub fn default_pick(fitting: &[&CatalogModel], budget_mib: u64) -> Option<usize> {
    let room = budget_mib as f64 * 0.6 * 1024.0 * 1024.0 / 1e9;
    // A model for images is offered, never the default suggestion.
    let text = |m: &&CatalogModel| !m.tags.iter().any(|t| t == "vision");
    fitting
        .iter()
        .rposition(|m| m.smallest_gb <= room && text(m))
        .or_else(|| fitting.iter().position(text))
        .or((!fitting.is_empty()).then_some(0))
}

/// Catalog models for a machine with `budget_mib` of GPU memory to spare.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalSuggestions {
    /// The ones likely to fit, smallest first.
    pub fitting: Vec<&'static CatalogModel>,
    /// The suggested one, as an index into `fitting`.
    pub default: Option<usize>,
    /// How many were left out as too big.
    pub too_big: usize,
}

/// `budget_mib` is the free GPU memory minus `local.gpu_headroom_mib`.
pub fn local_suggestions(budget_mib: u64) -> LocalSuggestions {
    let fitting: Vec<&'static CatalogModel> = catalog::models()
        .iter()
        .filter(|m| m.likely_fits(budget_mib))
        .collect();
    LocalSuggestions {
        default: default_pick(&fitting, budget_mib),
        too_big: catalog::models().len() - fitting.len(),
        fitting,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemoryKeyStore;
    use crate::testserver::{self, Request, Response};
    use std::sync::Arc;

    #[test]
    fn default_pick_leaves_room_for_context() {
        let pick = |budget: u64| {
            let s = local_suggestions(budget);
            s.default.map(|i| s.fitting[i].id.clone())
        };
        // 16 GB Apple Silicon: ~11 GB for models.
        assert_eq!(pick(11_099).as_deref(), Some("bonsai-2.5-27b"));
        // 8 GB machine.
        assert_eq!(pick(4_700).as_deref(), Some("bonsai-2-9b"));
        // 32 GB.
        assert_eq!(pick(21_000).as_deref(), Some("gpt-oss-20b"));
        // A model for images is never the suggestion while a text model fits: internvl3-2b
        // is the smallest, granite-4.2-3b the one suggested.
        assert_eq!(pick(3_200).as_deref(), Some("granite-4.2-3b"));
        assert_eq!(local_suggestions(3_200).fitting[0].id, "internvl3-2b");
        // Alone, it is still offered.
        assert_eq!(pick(2_700).as_deref(), Some("internvl3-2b"));
        assert_eq!(default_pick(&[], 1000), None);
        let tiny = local_suggestions(0);
        assert!(tiny.fitting.is_empty() && tiny.default.is_none());
        assert_eq!(tiny.too_big, catalog::models().len());
    }

    #[test]
    fn reads_model_lists_and_names() {
        let v: Value = serde_json::from_str(r#"{"data":[{"id":"a"},{"id":"b"},{"x":1}]}"#).unwrap();
        assert_eq!(model_ids(&v), ["a", "b"]);
        let ids = [
            "gpt-5.5",
            "gpt-4o-audio-preview",
            "o4-mini",
            "text-embedding-3",
            "dall-e-3",
        ];
        assert_eq!(
            chat_models(ids.iter().map(|s| s.to_string()).collect()),
            ["o4-mini", "gpt-5.5"]
        );
        assert_eq!(
            compatible_bases("http://h:1234/"),
            ["http://h:1234/v1", "http://h:1234"]
        );
        assert_eq!(compatible_bases("http://h:1234/v1"), ["http://h:1234/v1"]);
        assert_eq!(ollama_root("http://h:11434/v1/"), "http://h:11434");
        assert!(check_provider_id("lab-2_x").is_ok());
        for bad in ["", "openai", "local", "has space", "a/b"] {
            assert!(check_provider_id(bad).is_err(), "{bad}");
        }
        let t = anthropic_table("anthropic");
        let d = &t.models[t.default.unwrap()];
        assert_eq!(d.id, low_providers::anthropic::DEFAULT_MODEL);
        assert!(d.detail.as_deref().unwrap().contains("per million tokens"));
    }

    const GOOD: &str = "sk-good-1234";

    /// One server playing Anthropic, OpenAI, OpenRouter, Ollama and a plain server.
    fn providers(req: &Request) -> Response {
        let auth = req.header("authorization").unwrap_or("");
        match req.path.as_str() {
            "/v1/models" if req.header("anthropic-version").is_some() => {
                if req.header("x-api-key") == Some(GOOD)
                    && req.header("anthropic-version")
                        == Some(low_providers::anthropic::API_VERSION)
                {
                    Response::json(r#"{"data":[{"id":"claude-opus-5-5"},{"id":"claude-new-6"}]}"#)
                } else {
                    Response::status(401)
                }
            }
            "/v1/models" if auth == format!("Bearer {GOOD}") => {
                Response::json(r#"{"data":[{"id":"gpt-5.5"},{"id":"whisper-1"},{"id":"o4-mini"}]}"#)
            }
            "/v1/models" => Response::status(401),
            "/api/v1/models" => Response::json(r#"{"data":[{"id":"z/model"},{"id":"a/model"}]}"#),
            "/api/v1/key" if auth == format!("Bearer {GOOD}") => Response::json("{}"),
            "/api/v1/key" => Response::status(401),
            "/venice/api/v1/models" => Response::json(VENICE_MODELS),
            "/venice/api/v1/api_keys/rate_limits" if auth == format!("Bearer {GOOD}") => {
                Response::json(r#"{"data":{"accessPermitted":true}}"#)
            }
            "/venice/api/v1/api_keys/rate_limits" => {
                Response::new(401, r#"{"error":"Authentication failed"}"#)
            }
            "/api/tags" => Response::json(r#"{"models":[{"name":"qwen3:8b"}]}"#),
            _ => Response::status(404),
        }
    }

    /// Venice's model list: tool-calling models, one without tools, one being retired and
    /// one offline (the shape of `GET /api/v1/models`).
    const VENICE_MODELS: &str = r#"{"object":"list","type":"text","data":[
        {"id":"zai-org-glm-5","type":"text","object":"model","owned_by":"venice.ai",
         "context_length":198000,
         "model_spec":{"name":"GLM 5","availableContextTokens":198000,
           "capabilities":{"supportsFunctionCalling":true,"supportsVision":false}}},
        {"id":"qwen3-vl-235b-a22b","type":"text","object":"model",
         "model_spec":{"name":"Qwen3 VL 235B","availableContextTokens":131072,
           "capabilities":{"supportsFunctionCalling":true,"supportsVision":true}}},
        {"id":"venice-uncensored","type":"text","object":"model",
         "model_spec":{"name":"Venice Uncensored",
           "capabilities":{"supportsFunctionCalling":false}}},
        {"id":"old-model","type":"text","object":"model",
         "model_spec":{"name":"Old","deprecation":{"date":"2026-12-31"},
           "capabilities":{"supportsFunctionCalling":true}}},
        {"id":"resting","type":"text","object":"model",
         "model_spec":{"offline":true,"capabilities":{"supportsFunctionCalling":true}}}
    ]}"#;

    #[test]
    fn venice_lists_only_the_models_that_call_tools() {
        let v: Value = serde_json::from_str(VENICE_MODELS).unwrap();
        assert_eq!(
            venice_tool_models(&v),
            [
                (
                    "qwen3-vl-235b-a22b".to_string(),
                    Some("Qwen3 VL 235B".to_string())
                ),
                ("zai-org-glm-5".to_string(), Some("GLM 5".to_string())),
            ]
        );
    }

    #[tokio::test]
    async fn checks_keys_without_echoing_them() {
        let server = testserver::serve(providers).await;
        let ep = Endpoints::all_at(&server.url);
        let cfg = Config::default();
        for provider in ["anthropic", "openai", "openrouter", "venice"] {
            let (ok, msg) = check_key(&ep, &cfg, provider, GOOD).await.unwrap();
            assert_eq!(ok.check, KeyCheck::Works, "{provider}: {msg}");
            let (bad, msg) = check_key(&ep, &cfg, provider, "sk-wrong-9876")
                .await
                .unwrap();
            assert_eq!(bad.check, KeyCheck::Rejected, "{provider}: {msg}");
            assert!(!msg.contains("sk-wrong") && !msg.contains(GOOD), "{msg}");
        }
        let (openai, _) = check_key(&ep, &cfg, "openai", GOOD).await.unwrap();
        assert_eq!(openai.models, ["o4-mini", "gpt-5.5"]);
        // Nobody listening: the key cannot be judged either way.
        let (unknown, msg) = check_key(
            &Endpoints::all_at(&testserver::closed_url()),
            &cfg,
            "anthropic",
            GOOD,
        )
        .await
        .unwrap();
        assert_eq!(unknown.check, KeyCheck::Unknown, "{msg}");
        assert!(check_key(&ep, &cfg, "ollama", GOOD).await.is_err());
        assert!(check_key(&ep, &cfg, "nobody", GOOD).await.is_err());
        // Only reads, and the key went only in headers.
        assert!(
            server
                .seen()
                .iter()
                .all(|r| r.method == "GET" && !r.path.contains("sk-"))
        );
    }

    #[tokio::test]
    async fn lists_models_for_each_kind_of_provider() {
        let server = testserver::serve(providers).await;
        let ep = Endpoints::all_at(&server.url);
        let home = std::env::temp_dir().join(format!("low-setup-list-{}", std::process::id()));
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let chain = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(chain.clone())).with_env(|_| None);
        let cfg = Config::default();
        let ids = |l: &ModelList| l.models.iter().map(|m| m.id.clone()).collect::<Vec<_>>();

        // OpenAI needs a saved key.
        let e = list_models(&ep, &cfg, &keys, "openai").await.unwrap_err();
        assert!(e.contains("low auth set openai"), "{e}");
        keys.save("openai", GOOD).unwrap();
        let l = list_models(&ep, &cfg, &keys, "openai").await.unwrap();
        assert_eq!(ids(&l), ["o4-mini", "gpt-5.5"]);

        // Claude: LOW's table first (with prices), then what else the API lists.
        keys.save("anthropic", GOOD).unwrap();
        let l = list_models(&ep, &cfg, &keys, "anthropic").await.unwrap();
        assert_eq!(l.models[l.default.unwrap()].id, "claude-opus-5-5");
        assert_eq!(ids(&l).last().map(String::as_str), Some("claude-new-6"));

        let l = list_models(&ep, &cfg, &keys, "openrouter").await.unwrap();
        assert_eq!(ids(&l), ["a/model", "z/model"]);
        // Venice: public, the tool-calling models only, with their names.
        let l = list_models(&ep, &cfg, &keys, "venice").await.unwrap();
        assert_eq!(ids(&l), ["qwen3-vl-235b-a22b", "zai-org-glm-5"]);
        assert_eq!(l.models[1].name.as_deref(), Some("GLM 5"));
        let l = list_models(&ep, &cfg, &keys, "ollama").await.unwrap();
        assert_eq!(ids(&l), ["qwen3:8b"]);

        // A server address: `/v1` is tried first.
        let l = list_models(&ep, &cfg, &keys, &server.url)
            .await
            .unwrap_err();
        assert!(l.contains("no model list"), "{l}");
        let compat = testserver::serve(|r: &Request| match r.path.as_str() {
            "/v1/models" => Response::json(r#"{"data":[{"id":"local-model"}]}"#),
            _ => Response::status(404),
        })
        .await;
        let l = list_models(&ep, &cfg, &keys, &compat.url).await.unwrap();
        assert_eq!(
            l.base_url.as_deref(),
            Some(format!("{}/v1", compat.url).as_str())
        );
        assert_eq!(ids(&l), ["local-model"]);

        assert!(list_models(&ep, &cfg, &keys, "nobody").await.is_err());
        let local = list_models(&ep, &cfg, &keys, "local").await.unwrap();
        assert!(local.models.is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn adds_a_compatible_provider_and_its_key() {
        let home = std::env::temp_dir().join(format!("low-setup-add-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let chain = Arc::new(MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(chain.clone()));
        let saved =
            add_compatible_provider(&paths, &keys, "lab", "http://h:1234/v1", Some("k-1")).unwrap();
        assert!(matches!(saved, Some(Saved::Keychain(_))));
        assert_eq!(chain.saved("lab").as_deref(), Some("k-1"));
        set_default_model(&paths, "lab/m").unwrap();
        let cfg = config::load_user(&paths).unwrap();
        let pc = &cfg.providers["lab"];
        assert_eq!(pc.kind, ProviderType::OpenaiCompatible);
        assert_eq!(pc.base_url.as_deref(), Some("http://h:1234/v1"));
        assert_eq!(cfg.default_model.as_deref(), Some("lab/m"));
        assert!(add_compatible_provider(&paths, &keys, "openai", "http://x", None).is_err());
        // A window for the server's model, then another; changing one keeps the other.
        set_model_window(&paths, "lab", "m", 32_768).unwrap();
        set_model_window(&paths, "lab", "n", 8192).unwrap();
        set_model_window(&paths, "lab", "m", 16_384).unwrap();
        let cfg = config::load_user(&paths).unwrap();
        let windows: Vec<(&str, Option<u32>)> = cfg.providers["lab"]
            .models
            .iter()
            .map(|m| (m.id.as_str(), m.context_window))
            .collect();
        assert_eq!(windows, [("n", Some(8192)), ("m", Some(16_384))]);
        assert_eq!(cfg.providers["lab"].kind, ProviderType::OpenaiCompatible);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn adds_a_gguf_file_and_a_server_binary() {
        let home = std::env::temp_dir().join(format!("low-setup-file-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let file = home.join("My Model-Q4_K.gguf");
        std::fs::write(&file, crate::testserver::model_bytes(0)).unwrap();
        assert_eq!(add_local_file(&paths, &file).unwrap(), "my-model-q4_k");
        assert_eq!(add_local_file(&paths, &file).unwrap(), "my-model-q4_k");
        let junk = home.join("junk.gguf");
        std::fs::write(&junk, b"not a model").unwrap();
        let e = add_local_file(&paths, &junk).unwrap_err();
        assert!(e.to_string().contains("not a readable GGUF"), "{e}");
        assert!(set_server_binary(&paths, &home.join("missing")).is_err());
        set_server_binary(&paths, &file).unwrap();
        let cfg = config::load_user(&paths).unwrap();
        assert_eq!(cfg.local.models.len(), 1);
        assert!(cfg.local.server_binary.is_some());
        let _ = std::fs::remove_dir_all(&home);
    }
}
