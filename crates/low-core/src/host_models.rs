//! The host's models: what the model pickers list, and (from Wave 1) `HostModels`, the
//! host's [`crate::engine::ModelSource`], which readies a session's model through the local
//! models hub ([`crate::local_hub`]) before each model step and builds what `Op::SetModel`
//! needs to move a session to another model.
//!
//! [`rows`] builds the list `Host::model_rows` returns (`models.list`): every model the user
//! can choose, grouped by where it comes from: the local models in config.toml, the
//! ChatGPT plan models of each signed-in slot, the models of cloud providers that have an
//! API key, and the models config.toml names for servers. It reads config, the providers
//! that have a key ([`keyed`]: the environment, the keychain and `credentials.toml`, as
//! `keys.status` does) and a [`ModelCache`] of the plans' lists, which need the network and
//! are gathered in the background by [`gather`].

use crate::config::{Config, ProviderType};
use crate::secrets::{self, Keys};
use crate::setup::Endpoints;
use low_types::{ListedModel, ModelRow, ModelRowSource, SignInState};
use std::collections::BTreeSet;

/// The models of one signed-in ChatGPT slot whose sign-in allows plan use.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanModels {
    /// `chatgpt`, or a `[providers]` entry of that type.
    pub slot: String,
    /// What to call the account, e.g. its email.
    pub label: Option<String>,
    /// As the plan lists them, in its order.
    pub models: Vec<ListedModel>,
}

/// The ChatGPT plans' model lists: kept by the host, filled by [`gather`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelCache {
    /// A refresh has been started at least once.
    pub refreshed: bool,
    /// The latest refresh started; an older one that ends later is dropped.
    pub generation: u64,
    /// Signed-in ChatGPT slots with plan use, in the order Settings lists accounts.
    pub plans: Vec<PlanModels>,
}

/// The group heading of a provider's models.
fn group_of(provider: &str, kind: ProviderType) -> String {
    match (provider, kind) {
        ("anthropic", ProviderType::Anthropic) => "Anthropic".into(),
        ("openai", ProviderType::Openai) => "OpenAI".into(),
        ("openrouter", ProviderType::Openrouter) => "OpenRouter".into(),
        ("ollama", ProviderType::Ollama) => "Ollama".into(),
        _ => provider.to_string(),
    }
}

fn source_of(kind: ProviderType) -> ModelRowSource {
    match kind {
        ProviderType::Chatgpt => ModelRowSource::ChatgptPlan,
        ProviderType::Anthropic | ProviderType::Openai | ProviderType::Openrouter => {
            ModelRowSource::ApiKey
        }
        ProviderType::OpenaiCompatible | ProviderType::LlamaServer | ProviderType::Ollama => {
            ModelRowSource::Server
        }
    }
}

/// The cloud providers config.toml knows of, with their kinds: the built-in ones that take
/// a key first, then `[providers]` in order, then the provider of `default_model` when it
/// is neither. ChatGPT slots and `local` are not among them.
fn cloud_providers(cfg: &Config) -> Vec<(String, ProviderType)> {
    let mut out: Vec<(String, ProviderType)> = Vec::new();
    for id in ["anthropic", "openai", "openrouter"] {
        if !cfg.providers.contains_key(id) {
            out.push((id.to_string(), secrets::builtin_kind(id).expect("built in")));
        }
    }
    for (id, pc) in &cfg.providers {
        if pc.kind != ProviderType::Chatgpt && id != "local" {
            out.push((id.clone(), pc.kind));
        }
    }
    if let Some((p, _)) = cfg.default_model.as_deref().and_then(|m| m.split_once('/'))
        && p != "local"
        && !out.iter().any(|(id, _)| id == p)
        && let Some(kind) = secrets::builtin_kind(p).filter(|k| *k != ProviderType::Chatgpt)
    {
        out.push((p.to_string(), kind));
    }
    out
}

/// The models config.toml names for a provider: its `[[providers.<id>.models]]`, then
/// `default_model` when it is one of the provider's.
fn named(cfg: &Config, provider: &str) -> Vec<ListedModel> {
    let mut ids: Vec<String> = cfg
        .providers
        .get(provider)
        .map(|pc| pc.models.iter().map(|m| m.id.clone()).collect())
        .unwrap_or_default();
    if let Some(m) = cfg
        .default_model
        .as_deref()
        .and_then(|m| m.strip_prefix(provider))
        .and_then(|m| m.strip_prefix('/'))
    {
        ids.push(m.to_string());
    }
    ids.into_iter()
        .map(|id| ListedModel {
            id,
            name: None,
            detail: None,
        })
        .collect()
}

/// One group's rows: `listed` in order, without repeats.
fn push_group(
    out: &mut Vec<ModelRow>,
    provider: &str,
    group: &str,
    source: ModelRowSource,
    listed: impl IntoIterator<Item = ListedModel>,
) {
    let mut seen = BTreeSet::new();
    for m in listed {
        if !seen.insert(m.id.clone()) {
            continue;
        }
        out.push(ModelRow {
            id: format!("{provider}/{}", m.id),
            name: m.name.filter(|n| !n.is_empty()).unwrap_or(m.id),
            provider: provider.to_string(),
            group: group.to_string(),
            source,
            state: None,
            fit: None,
            read_tps: None,
        });
    }
}

/// The cloud providers that take an API key and have one (in the environment, the
/// keychain or `credentials.toml`). The keychain may wait for the user: call it off the UI
/// thread.
pub fn keyed(cfg: &Config, keys: &Keys) -> BTreeSet<String> {
    cloud_providers(cfg)
        .into_iter()
        .filter(|(_, kind)| source_of(*kind) == ModelRowSource::ApiKey)
        .filter(|(id, kind)| {
            let env = cfg.providers.get(id).and_then(|p| p.api_key_env.as_deref());
            keys.lookup(id, *kind, env).is_some()
        })
        .map(|(id, _)| id)
        .collect()
}

/// Every model the user can choose, grouped by source: local models, then each ChatGPT
/// plan in `plans`, then the cloud providers in `keyed`, then servers. Local rows carry
/// `read_tps` from config; their `state` and `fit` are the local models hub's to add
/// (Wave 1).
pub fn rows(cfg: &Config, plans: &[PlanModels], keyed: &BTreeSet<String>) -> Vec<ModelRow> {
    let mut out = Vec::new();
    if !cfg.providers.contains_key("local") {
        for m in &cfg.local.models {
            out.push(ModelRow {
                id: format!("local/{}", m.id),
                name: m.id.clone(),
                provider: "local".into(),
                group: "Local models".into(),
                source: ModelRowSource::Local,
                state: None,
                fit: None,
                read_tps: m.read_tps,
            });
        }
    }
    for p in plans {
        let group = match &p.label {
            Some(l) => format!("ChatGPT plan · {l}"),
            None => "ChatGPT plan".into(),
        };
        let listed = p.models.iter().cloned().chain(named(cfg, &p.slot));
        push_group(
            &mut out,
            &p.slot,
            &group,
            ModelRowSource::ChatgptPlan,
            listed,
        );
    }
    let (with_keys, servers): (Vec<_>, Vec<_>) = cloud_providers(cfg)
        .into_iter()
        .partition(|(_, kind)| source_of(*kind) == ModelRowSource::ApiKey);
    for (id, kind) in with_keys {
        if !keyed.contains(&id) {
            continue;
        }
        // Anthropic's own table costs nothing to read; other lists need the network.
        let table = match kind {
            ProviderType::Anthropic => crate::setup::anthropic_table(&id).models,
            _ => Vec::new(),
        };
        let listed = table.into_iter().chain(named(cfg, &id));
        push_group(
            &mut out,
            &id,
            &group_of(&id, kind),
            ModelRowSource::ApiKey,
            listed,
        );
    }
    for (id, kind) in servers {
        push_group(
            &mut out,
            &id,
            &group_of(&id, kind),
            ModelRowSource::Server,
            named(cfg, &id),
        );
    }
    out
}

/// The plan models of every signed-in ChatGPT slot whose sign-in allows plan use, asked
/// of OpenAI. A list that cannot be read now keeps what `old` had for the slot. Run it in
/// the background: it reads the keychain and the network.
pub async fn gather(cfg: Config, keys: Keys, ep: Endpoints, old: &[PlanModels]) -> ModelCache {
    let accounts = {
        let keys = keys.clone();
        tokio::task::spawn_blocking(move || crate::settings::account_status(&cfg, &keys))
            .await
            .unwrap_or_default()
    };
    let mut plans = Vec::new();
    for (slot, info, _) in accounts {
        if info.state != SignInState::SignedIn || !info.plan_usage {
            continue;
        }
        let auth = crate::auth::chatgpt::ChatGptAuth::new(
            &slot,
            keys.clone(),
            keys.paths(),
            ep.chatgpt.clone(),
        );
        let models = match crate::auth::chatgpt::models(&auth, &ep.chatgpt).await {
            Ok(m) => m,
            Err(e) => {
                tracing::debug!("the {slot} plan's models could not be read: {e}");
                match old.iter().find(|p| p.slot == slot) {
                    Some(p) => p.models.clone(),
                    None => continue,
                }
            }
        };
        plans.push(PlanModels {
            slot,
            label: info.label,
            models,
        });
    }
    ModelCache {
        refreshed: true,
        generation: 0,
        plans,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(id: &str, name: Option<&str>) -> ListedModel {
        ListedModel {
            id: id.into(),
            name: name.map(str::to_string),
            detail: None,
        }
    }

    #[test]
    fn rows_group_every_model_by_where_it_comes_from() {
        let cfg: Config = toml::from_str(
            r#"
default_model = "openai/gpt-6.2"

[local]
[[local.models]]
id = "granite-4.2-3b"
path = "/models/granite.gguf"
read_tps = 412.5

[providers.work-proxy]
type = "openai-compatible"
base_url = "http://127.0.0.1:9000/v1"
models = [{ id = "qwen-coder" }]

[providers.chatgpt-work]
type = "chatgpt"
"#,
        )
        .unwrap();
        let plans = [PlanModels {
            slot: "chatgpt".into(),
            label: Some("ada@example.com".into()),
            models: vec![
                listed("gpt-6.2-sol", Some("GPT-6.2 Sol")),
                listed("gpt-6.1-sol", None),
            ],
        }];
        let rows = rows(&cfg, &plans, &["openai".to_string()].into());
        let ids: Vec<(&str, &str, ModelRowSource)> = rows
            .iter()
            .map(|r| (r.id.as_str(), r.group.as_str(), r.source))
            .collect();
        assert_eq!(
            ids,
            [
                (
                    "local/granite-4.2-3b",
                    "Local models",
                    ModelRowSource::Local
                ),
                (
                    "chatgpt/gpt-6.2-sol",
                    "ChatGPT plan · ada@example.com",
                    ModelRowSource::ChatgptPlan
                ),
                (
                    "chatgpt/gpt-6.1-sol",
                    "ChatGPT plan · ada@example.com",
                    ModelRowSource::ChatgptPlan
                ),
                ("openai/gpt-6.2", "OpenAI", ModelRowSource::ApiKey),
                (
                    "work-proxy/qwen-coder",
                    "work-proxy",
                    ModelRowSource::Server
                ),
            ]
        );
        assert_eq!(rows[0].read_tps, Some(412.5));
        assert_eq!(rows[0].provider, "local");
        assert_eq!(rows[1].name, "GPT-6.2 Sol");
        assert_eq!(rows[2].name, "gpt-6.1-sol");
        assert!(rows.iter().all(|r| r.state.is_none() && r.fit.is_none()));
    }

    #[test]
    fn anthropic_with_a_key_lists_its_own_table() {
        let cfg = Config::default();
        let none = rows(&cfg, &[], &BTreeSet::new());
        assert!(none.is_empty(), "{none:?}");
        let rows = rows(&cfg, &[], &["anthropic".to_string()].into());
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.provider == "anthropic"
            && r.group == "Anthropic"
            && r.source == ModelRowSource::ApiKey
            && r.id.starts_with("anthropic/")));
    }
}
