//! The host's models: what the model pickers list, and (from Wave 1) `HostModels`, the
//! host's [`crate::engine::ModelSource`], which readies a session's model through the local
//! models hub ([`crate::local_hub`]) before each model step and builds what `Op::SetModel`
//! needs to move a session to another model.
//!
//! Before a local model's step, `HostModels` also takes the model's lease
//! ([`crate::local_gate`]): a session waits in line while another session's turn has the
//! model, so their requests never interleave on the server. The host gives the lease back
//! when the turn ends.
//!
//! [`rows`] builds the list `Host::model_rows` returns (`models.list`): every model the user
//! can choose, grouped by where it comes from: the local models in config.toml, the
//! ChatGPT plan models of each signed-in slot, the models of cloud providers that have an
//! API key, and the models config.toml names for servers. It reads config, the providers
//! that have a key ([`keyed`]: the environment, the keychain and `credentials.toml`, as
//! `keys.status` does) and a [`ModelCache`] of the plans' lists, which need the network and
//! are gathered in the background by [`gather`].

use crate::auth::oauth::AuthEndpoints;
use crate::config::{Config, Paths, ProviderType};
use crate::engine::{ModelFacts, ModelSource, ModelSwap};
use crate::host::TargetFactory;
use crate::local_hub::{ConfigSource, LocalHub, LocalState, UserKey};
use crate::local_provider::LocalProvider;
use crate::secrets::{self, Keys};
use crate::setup::Endpoints;
use crate::wiring::{self, ModelRequest, Target};
use low_providers::CancellationToken;
use low_types::{
    ListedModel, ModelRef, ModelRow, ModelRowSource, ProviderKind, ServerEvent, ServerStatus,
    SessionProblem, SignInState,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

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
    /// The latest refresh has not ended yet.
    pub pending: bool,
    /// A signed-in slot with plan use whose list could not be read (and none was kept):
    /// the next [`crate::Host::model_rows`] tries again (Settings' Retry).
    pub unread: bool,
    /// Signed-in ChatGPT slots with plan use, in the order Settings lists accounts.
    pub plans: Vec<PlanModels>,
    /// The model lists read from the network of the providers with a key whose list the
    /// pickers show ([`lists_online`]), by provider id.
    pub listed: BTreeMap<String, Vec<ListedModel>>,
}

impl ModelCache {
    /// Whether listing the models should read the lists again in the background: never
    /// read yet, a signed-in plan's list is missing, or a provider in `keyed` whose list is
    /// read online has none yet (its key was just added, or the last read failed), and no
    /// read is under way.
    pub fn wants_refresh(&self, cfg: &Config, keyed: &BTreeSet<String>) -> bool {
        let missing = cloud_providers(cfg).iter().any(|(id, kind)| {
            lists_online(*kind) && keyed.contains(id) && !self.listed.contains_key(id)
        });
        !self.refreshed || ((self.unread || missing) && !self.pending)
    }
}

/// Whether the pickers show a provider's models as it lists them online: Venice's list is
/// public and says what each model can do. Other providers list what config.toml names
/// (Anthropic: LOW's table too).
pub fn lists_online(kind: ProviderType) -> bool {
    kind == ProviderType::Venice
}

/// The group heading of a provider's models.
fn group_of(provider: &str, kind: ProviderType) -> String {
    match (provider, kind) {
        ("anthropic", ProviderType::Anthropic) => "Anthropic".into(),
        ("openai", ProviderType::Openai) => "OpenAI".into(),
        ("openrouter", ProviderType::Openrouter) => "OpenRouter".into(),
        ("venice", ProviderType::Venice) => "Venice".into(),
        ("ollama", ProviderType::Ollama) => "Ollama".into(),
        _ => provider.to_string(),
    }
}

fn source_of(kind: ProviderType) -> ModelRowSource {
    match kind {
        ProviderType::Chatgpt => ModelRowSource::ChatgptPlan,
        ProviderType::Anthropic
        | ProviderType::Openai
        | ProviderType::Openrouter
        | ProviderType::Venice => ModelRowSource::ApiKey,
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
    for id in crate::settings::KEYED {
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

/// A price per million tokens as the picker says it: `$4`, `$2.50`, `$0.10`.
fn dollars(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("${v:.0}")
    } else {
        format!("${v:.2}")
    }
}

/// The picker's hint for a row (F4-05): the API price, input then output per million
/// tokens ("$4 / $20"); "Plan" for a ChatGPT plan; "Local · 118 tok/s" for a local model,
/// with its measured reading speed when known. A server or an unpriced model has none.
/// See [`with_images`] for a model that reads images.
fn hint(
    book: &crate::pricing::PriceBook,
    cfg: &Config,
    source: ModelRowSource,
    provider: &str,
    model: &str,
    read_tps: Option<f32>,
) -> Option<String> {
    match source {
        ModelRowSource::ChatgptPlan => Some("Plan".into()),
        ModelRowSource::Local => Some(match read_tps {
            Some(t) if t > 0.0 => format!("Local · {t:.0} tok/s"),
            _ => "Local".into(),
        }),
        ModelRowSource::ApiKey => {
            let kind = crate::settings::provider_kind(cfg, provider);
            let r = book.rate(provider, kind, model, None)?;
            Some(format!("{} / {}", dollars(r.input), dollars(r.output)))
        }
        _ => None,
    }
}

/// `hint` with "reads images" after it (or alone) when `vision`.
fn with_images(hint: Option<String>, vision: bool) -> Option<String> {
    use low_view::app::READS_IMAGES;
    match (hint, vision) {
        (Some(h), true) => Some(format!("{h} · {READS_IMAGES}")),
        (None, true) => Some(READS_IMAGES.to_string()),
        (h, false) => h,
    }
}

/// Whether config.toml says `model` of `provider` reads images
/// (`[[providers.<id>.models]] vision = true`).
fn vision(cfg: &Config, provider: &str, model: &str) -> bool {
    cfg.providers
        .get(provider)
        .and_then(|pc| pc.models.iter().find(|m| m.id == model))
        .and_then(|m| m.vision)
        .unwrap_or(false)
}

/// Whether config.toml hides `model` of `provider` from the pickers (`[providers.<id>]
/// hide`). The default model stays, so the picker can always show what is in use.
fn hidden(cfg: &Config, provider: &str, model: &str) -> bool {
    let default = cfg.default_model.as_deref() == Some(&format!("{provider}/{model}"));
    !default
        && cfg
            .providers
            .get(provider)
            .is_some_and(|pc| pc.hide.iter().any(|h| h == model))
}

/// One group's rows: `listed` in order, without repeats or hidden models.
fn push_group(
    out: &mut Vec<ModelRow>,
    cfg: &Config,
    book: &crate::pricing::PriceBook,
    provider: &str,
    group: &str,
    source: ModelRowSource,
    listed: impl IntoIterator<Item = ListedModel>,
) {
    let mut seen = BTreeSet::new();
    for m in listed {
        if !seen.insert(m.id.clone()) || hidden(cfg, provider, &m.id) {
            continue;
        }
        out.push(ModelRow {
            hint: with_images(
                hint(book, cfg, source, provider, &m.id, None),
                vision(cfg, provider, &m.id),
            ),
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

/// [`rows`], with each local model's server as `hub` knows it and the fit last planned for
/// its file (see [`crate::models::cached_fit`]). Runs no program and reads no model file.
pub fn rows_with(
    cfg: &Config,
    paths: &Paths,
    hub: &LocalHub,
    plans: &[PlanModels],
    listed: &BTreeMap<String, Vec<ListedModel>>,
    keyed: &BTreeSet<String>,
) -> Vec<ModelRow> {
    let mut out = rows(cfg, plans, listed, keyed);
    for r in out.iter_mut().filter(|r| r.source == ModelRowSource::Local) {
        let id = r.id.strip_prefix("local/").unwrap_or(&r.id);
        r.state = Some(hub.state(id));
        r.fit = cfg
            .local_model(id)
            .and_then(|m| crate::models::cached_fit(paths, &m.path));
    }
    out
}

/// Every model the user can choose, grouped by source: local models, then each ChatGPT
/// plan in `plans`, then the cloud providers in `keyed`, then servers. Local rows carry
/// `read_tps` from config; [`rows_with`] adds their `state` and `fit`.
pub fn rows(
    cfg: &Config,
    plans: &[PlanModels],
    listed: &BTreeMap<String, Vec<ListedModel>>,
    keyed: &BTreeSet<String>,
) -> Vec<ModelRow> {
    let mut out = Vec::new();
    let (book, _) = crate::pricing::PriceBook::for_config(cfg);
    if !cfg.providers.contains_key("local") {
        for m in &cfg.local.models {
            let local = hint(
                &book,
                cfg,
                ModelRowSource::Local,
                "local",
                &m.id,
                m.read_tps,
            );
            out.push(ModelRow {
                hint: with_images(local, m.mmproj.is_some()),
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
            cfg,
            &book,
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
        // Anthropic's own table costs nothing to read; a list read online is cached.
        let table = match kind {
            ProviderType::Anthropic => crate::setup::anthropic_table(&id).models,
            _ => listed.get(&id).cloned().unwrap_or_default(),
        };
        let listed = table.into_iter().chain(named(cfg, &id));
        push_group(
            &mut out,
            cfg,
            &book,
            &id,
            &group_of(&id, kind),
            ModelRowSource::ApiKey,
            listed,
        );
    }
    for (id, kind) in servers {
        push_group(
            &mut out,
            cfg,
            &book,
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
pub async fn gather(cfg: Config, keys: Keys, ep: Endpoints, old: &ModelCache) -> ModelCache {
    let (accounts, keyed) = {
        let (cfg, keys) = (cfg.clone(), keys.clone());
        tokio::task::spawn_blocking(move || {
            (
                crate::settings::account_status(&cfg, &keys),
                keyed(&cfg, &keys),
            )
        })
        .await
        .unwrap_or_default()
    };
    let old_plans = &old.plans;
    let mut plans = Vec::new();
    let mut unread = false;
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
                match old_plans.iter().find(|p| p.slot == slot) {
                    Some(p) => p.models.clone(),
                    None => {
                        unread = true;
                        continue;
                    }
                }
            }
        };
        plans.push(PlanModels {
            slot,
            label: info.label,
            models,
        });
    }
    // The lists read online, of the providers with a key; one that cannot be read now
    // keeps what `old` had.
    let mut listed = BTreeMap::new();
    for (id, kind) in cloud_providers(&cfg) {
        if !lists_online(kind) || !keyed.contains(&id) {
            continue;
        }
        let base = cfg
            .providers
            .get(&id)
            .and_then(|p| p.base_url.clone())
            .unwrap_or_else(|| ep.venice.clone());
        match crate::setup::venice_models(&base).await {
            Ok(models) => {
                let models = models
                    .into_iter()
                    .map(|(id, name)| ListedModel {
                        id,
                        name,
                        detail: None,
                    })
                    .collect();
                listed.insert(id, models);
            }
            Err(e) => {
                tracing::debug!("the {id} models could not be read: {e}");
                match old.listed.get(&id) {
                    Some(m) => {
                        listed.insert(id, m.clone());
                    }
                    None => unread = true,
                }
            }
        }
    }
    ModelCache {
        refreshed: true,
        generation: 0,
        pending: false,
        unread,
        plans,
        listed,
    }
}

// ---------------------------------------------------------------------------------------
// HostModels: the host's ModelSource
// ---------------------------------------------------------------------------------------

/// What every session's [`HostModels`] shares: the hub, and how the host builds targets.
pub struct ModelsEnv {
    pub hub: Arc<LocalHub>,
    pub config: ConfigSource,
    pub paths: Paths,
    pub keys: Keys,
    pub chatgpt: AuthEndpoints,
    /// The host's `TargetFactory` (tests, the bridge's mock), used instead of resolving.
    pub targets: Option<TargetFactory>,
    /// The memory to plan with, in MiB (`HostConfig::machine`); `None` probes the machine.
    pub free_mib: Option<u64>,
    /// Local models stopped on purpose (Stop) since they last loaded: an answer their stop
    /// cut off is no crash.
    pub stopped: Mutex<BTreeSet<String>>,
}

impl ModelsEnv {
    /// Local model `id` is being stopped on purpose.
    pub fn stopping(&self, id: &str) {
        self.stopped.lock().unwrap().insert(id.to_string());
    }
}

/// A [`ModelSource`] for a session outside a host: the terminal `low`. A local model the
/// hub serves opens without its server ([`Standalone::open_local`]) and loads through
/// `hub`, a local models hub of its own, when the session's first message needs it, as
/// do the models `/model` moves it to; another model is ready as the caller made it
/// ([`Standalone::started_on`]). The caller stops the hub's servers with
/// [`LocalHub::shutdown`] when it is done. Call it from inside a tokio runtime.
pub fn standalone(cfg: Config, paths: Paths) -> (Arc<Standalone>, Arc<LocalHub>) {
    let starter = Arc::new(crate::local_hub::ManagerStarter::new(paths.clone()));
    standalone_with(cfg, paths, starter)
}

/// [`standalone`], with servers started by `starter` (a fake in tests).
pub fn standalone_with(
    cfg: Config,
    paths: Paths,
    starter: Arc<dyn crate::local_hub::Starter>,
) -> (Arc<Standalone>, Arc<LocalHub>) {
    let config = Arc::new(Mutex::new(cfg));
    let source = config.clone();
    let read: ConfigSource = Arc::new(move || source.lock().unwrap().clone());
    let hub = LocalHub::new(paths.clone(), read.clone(), starter);
    let keys = Keys::new(&paths);
    let env = Arc::new(ModelsEnv {
        hub: hub.clone(),
        config: read,
        paths,
        keys,
        chatgpt: Endpoints::default().chatgpt,
        targets: None,
        free_mib: None,
        stopped: Mutex::new(BTreeSet::new()),
    });
    let models = Standalone {
        inner: HostModels::new(env, None),
        started_on: Mutex::new(None),
        config,
    };
    (Arc::new(models), hub)
}

/// [`standalone`]'s source: [`HostModels`], except for a model the caller readied while
/// the session is on it.
pub struct Standalone {
    inner: HostModels,
    /// The model the caller readied, until the session moves to another.
    started_on: Mutex<Option<ModelRef>>,
    /// The configuration its models and hub read.
    config: Arc<Mutex<Config>>,
}

impl Standalone {
    /// The session's model for `req` (or the configured default). A local model the hub
    /// serves opens without its server ([`Standalone::open_local`]); any other is resolved
    /// now, `on_server` hearing of a server that starts for it, and is ready as made. A
    /// local model whose config cannot say what to load (a server another program started
    /// for a name config.toml does not know) is resolved too, so its server is adopted.
    pub async fn open(
        &self,
        req: &ModelRequest,
        on_server: wiring::ServerProgress<'_>,
    ) -> anyhow::Result<Target> {
        let env = &self.inner.env;
        let cfg = (env.config)();
        if let Some(m) = requested(&cfg, req).filter(|m| lazy_local(&cfg, m)) {
            match self.open_local(&m.model) {
                Ok(t) => return Ok(t),
                Err(e) => tracing::debug!("{m} does not open lazily: {e}"),
            }
        }
        let t =
            wiring::resolve_in(req, &cfg, &env.paths, on_server, &env.keys, &env.chatgpt).await?;
        let model = t
            .label
            .parse()
            .unwrap_or_else(|_| ModelRef::new("local", t.model.clone()));
        self.started_on(model);
        Ok(t)
    }

    /// Read `cfg` from now on: a model added or changed while `low` runs can be chosen
    /// with `/model`, and the hub starts servers with the new `[local]` settings. A server
    /// running keeps its settings until it starts again.
    pub fn reload(&self, cfg: Config) {
        *self.config.lock().unwrap() = cfg;
    }

    /// The configuration it reads now.
    pub fn config(&self) -> Config {
        self.config.lock().unwrap().clone()
    }

    /// The session starts on `model`, which the caller readied (a cloud model, a server
    /// it runs): there is nothing to do for it until the session moves to another.
    pub fn started_on(&self, model: ModelRef) {
        *self.started_on.lock().unwrap() = Some(model);
    }

    /// The session starts on local model `name`, which the hub serves: its target from
    /// config alone ([`local_target`]). Nothing starts now; its first message loads it,
    /// or uses the server that runs for it already.
    pub fn open_local(&self, name: &str) -> Result<Target, String> {
        let cfg = (self.inner.env.config)();
        let (key, target) = local_target(&cfg, &self.inner.env.paths, &self.inner.env.hub, name)?;
        *self.inner.local.lock().unwrap() = Some(key);
        Ok(target)
    }

    /// The hub's key of the session's local model now, if it has one.
    pub fn local(&self) -> Option<String> {
        self.inner.local()
    }

    /// Follow the session's events (an attach of its engine) so the hub knows when a
    /// turn, or a compaction outside one, uses its local model: an idle server stops
    /// only between turns. Ends when the engine does.
    pub fn follow(
        self: &Arc<Self>,
        user: UserKey,
        mut events: tokio::sync::mpsc::UnboundedReceiver<low_types::Event>,
    ) {
        use low_types::Event;
        let me = self.clone();
        tokio::spawn(async move {
            let hub = me.inner.env.hub.clone();
            let mut holding: Option<String> = None;
            let mut in_turn = false;
            while let Some(ev) = events.recv().await {
                let begins = matches!(ev, Event::TurnStarted { .. })
                    || matches!(&ev, Event::CompactionStarted(c) if !c.in_turn);
                let ends = matches!(ev, Event::TurnFinished { .. })
                    || (matches!(ev, Event::CompactionFinished { .. }) && !in_turn);
                if matches!(ev, Event::TurnStarted { .. }) {
                    in_turn = true;
                }
                if matches!(ev, Event::TurnFinished { .. }) {
                    in_turn = false;
                }
                if begins
                    && holding.is_none()
                    && let Some(m) = me.local()
                {
                    hub.turn_began(&m, user.clone());
                    holding = Some(m);
                }
                if ends && let Some(m) = holding.take() {
                    hub.turn_ended(&m, user.clone());
                }
            }
            if let Some(m) = holding {
                hub.turn_ended(&m, user);
            }
        });
    }

    /// For `/app`: the server of the session's local model, when the hub started it and
    /// it is ready, under `keep_alive = "session"`. The hub lets go of it (its shutdown
    /// leaves it running), so the app can adopt it; the caller stops it when the app does
    /// not take it. `None`: nothing loaded, or not this process's to hand over.
    pub fn hand_over(&self) -> Option<String> {
        let cfg = (self.inner.env.config)();
        if cfg.local.keep_alive != crate::config::KeepAlive::Session {
            return None;
        }
        let key = self.local()?;
        self.inner.env.hub.hand_over(&key).then_some(key)
    }
}

#[async_trait::async_trait]
impl ModelSource for Standalone {
    async fn ready(
        &self,
        model: &ModelRef,
        progress: &(dyn Fn(ServerEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<Option<ModelFacts>, String> {
        if self.started_on.lock().unwrap().as_ref() == Some(model) {
            return Ok(None);
        }
        self.inner.ready(model, progress, cancel).await
    }

    async fn switch(&self, from: &ModelRef, to: &ModelRef) -> Result<ModelSwap, String> {
        let swap = self.inner.switch(from, to).await?;
        *self.started_on.lock().unwrap() = None;
        Ok(swap)
    }

    fn problem(&self, model: &ModelRef, error: &str) -> Option<SessionProblem> {
        self.inner.problem(model, error)
    }

    fn stopped_on_purpose(&self, model: &ModelRef) -> bool {
        self.inner.stopped_on_purpose(model)
    }
}

/// Whether `model` is a local model the hub serves: `local/<id>`, with no
/// `[providers.local]` that sends `local` elsewhere.
pub fn lazy_local(cfg: &Config, model: &ModelRef) -> bool {
    model.provider == "local" && !cfg.providers.contains_key("local")
}

/// The model `req` names, or `default_model`.
pub fn requested(cfg: &Config, req: &ModelRequest) -> Option<ModelRef> {
    if req.base_url.is_some() {
        return None;
    }
    req.model
        .as_ref()
        .or(cfg.default_model.as_ref())
        .and_then(|m| m.parse().ok())
}

/// The model a saved session opens on when the local one it used is no longer configured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StandIn {
    /// `provider/model`.
    pub model: String,
    /// What the session's viewers are told.
    pub note: String,
}

/// Another model for a saved session whose local model `model` is not configured any more:
/// `default_model` when it is a local one, else the first configured local model, else
/// `default_model`, so a conversation kept on this computer moves to a cloud model only
/// when there is no local one. `None` when `model` can be used, or nothing else can.
pub fn stand_in(cfg: &Config, model: &str) -> Option<StandIn> {
    let missing =
        |m: &ModelRef| lazy_local(cfg, m) && crate::local::resolve_model(cfg, &m.model).is_err();
    let gone: ModelRef = model.parse().ok()?;
    if !missing(&gone) {
        return None;
    }
    let default = cfg
        .default_model
        .as_ref()
        .and_then(|m| m.parse::<ModelRef>().ok())
        .filter(|m| !missing(m));
    let first_local = || {
        let m = cfg.local.models.first()?;
        Some(ModelRef::new("local", m.id.clone())).filter(|m| lazy_local(cfg, m))
    };
    let to = match default {
        Some(m) if lazy_local(cfg, &m) => m,
        other => first_local().or(other)?,
    };
    let cloud = if lazy_local(cfg, &to) {
        ""
    } else {
        " It does not run on this computer: your next message sends it this conversation."
    };
    Some(StandIn {
        note: format!(
            "This chat used {gone}, which is not in your models any more. It continues on \
             {to}.{cloud} You can choose another model."
        ),
        model: to.to_string(),
    })
}

/// The target of local model `name` from config alone: no server starts, no model file is
/// read. The window is provisional ([`crate::local::provisional_window`]) until the
/// session's first model step readies the server. Returns the hub's key for the model too.
pub fn local_target(
    cfg: &Config,
    paths: &Paths,
    hub: &Arc<LocalHub>,
    name: &str,
) -> Result<(String, Target), String> {
    let m = crate::local::resolve_model(cfg, name).map_err(|e| e.to_string())?;
    let id = if m.config.is_some() {
        m.id.clone()
    } else {
        name.to_string()
    };
    let record = hub.record(&id);
    let shape = crate::models::cached_shape(paths, &m.path);
    let window = crate::local::provisional_window(cfg, paths, &id, record.as_ref());
    let thinking = m
        .config
        .as_ref()
        .and_then(|c| c.thinking.clone())
        .or_else(|| shape.as_ref().and_then(crate::local::auto_thinking));
    let read_tps = m.config.as_ref().and_then(|c| c.read_tps);
    let recurrent = shape.as_ref().is_some_and(|s| s.is_recurrent());
    let server = match hub.state(&id) {
        LocalState::Ready { port, ctx, .. } => Some(ServerStatus {
            model: id.clone(),
            port,
            ctx: if ctx > 0 { ctx } else { window },
            ready: true,
        }),
        _ => None,
    };
    let target = Target {
        provider: Arc::new(LocalProvider::new(hub.clone(), &id, read_tps, recurrent)),
        model: id.clone(),
        kind: ProviderKind::LlamaServer,
        label: format!("local/{id}"),
        thinking,
        sampling: m
            .config
            .as_ref()
            .map(|c| c.sampling.clone())
            .unwrap_or_default(),
        window: server.as_ref().map_or(window, |s| s.ctx),
        read_tps,
        server,
        owned_server: None,
        pricing: None,
    };
    Ok((id, target))
}

/// One open session's [`ModelSource`]: it readies a local model through the hub before
/// each model step and moves the session to another model for `Op::SetModel`, holding
/// the session's place among the users of its local model.
pub struct HostModels {
    env: Arc<ModelsEnv>,
    /// The session, once it has its id.
    user: OnceLock<UserKey>,
    /// The hub's key of the session's local model, when it has one.
    local: Mutex<Option<String>>,
    /// The ChatGPT plan model whose window this session's engine has settled
    /// ([`HostModels::plan_window`]).
    settled: Mutex<Option<ModelRef>>,
}

/// How long a session's first request waits for its ChatGPT plan model's window
/// ([`wiring::chatgpt_window`]) before it goes on with the provisional one.
const PLAN_WINDOW_WAIT: Duration = Duration::from_secs(5);

impl HostModels {
    pub fn new(env: Arc<ModelsEnv>, local: Option<String>) -> Self {
        Self {
            env,
            user: OnceLock::new(),
            local: Mutex::new(local),
            settled: Mutex::new(None),
        }
    }

    /// A new engine starts on this source (opening, or waking from hibernation): its
    /// ChatGPT plan model's window is settled again before its first request.
    pub fn engine_started(&self) {
        *self.settled.lock().unwrap() = None;
    }

    /// A ChatGPT plan model's window, once for each engine and model: the session opened
    /// without asking the network ([`ModelRequest::window_later`]), so the window may be
    /// provisional. `None` for other models, or when the plan does not say in time.
    async fn plan_window(&self, model: &ModelRef) -> Option<ModelFacts> {
        if self.env.targets.is_some() {
            return None;
        }
        let cfg = (self.env.config)();
        if crate::settings::provider_kind(&cfg, &model.provider) != ProviderType::Chatgpt {
            return None;
        }
        {
            let mut settled = self.settled.lock().unwrap();
            if settled.as_ref() == Some(model) {
                return None;
            }
            *settled = Some(model.clone());
        }
        let ask = wiring::chatgpt_window(
            &cfg,
            &self.env.keys,
            &self.env.chatgpt,
            &model.provider,
            &model.model,
        );
        let window = tokio::time::timeout(PLAN_WINDOW_WAIT, ask).await.ok()??;
        Some(ModelFacts {
            window,
            read_tps: None,
            server: None,
            thinking: None,
        })
    }

    /// The session's next engine starts on local model `local` (the hub's key), or on none:
    /// a model it used before is let go.
    pub fn restart_on(&self, local: Option<String>) {
        let old = std::mem::replace(&mut *self.local.lock().unwrap(), local.clone());
        if old == local {
            return;
        }
        let Some(user) = self.user.get() else { return };
        if let Some(old) = old {
            self.env.hub.gate(&old).release(user);
            self.env.hub.release(&old, user.clone());
        }
        if let Some(new) = local {
            self.env.hub.retain(&new, user.clone());
        }
    }

    /// The session is `user`: it uses its local model from now on.
    pub fn attach(&self, user: UserKey) {
        if self.user.set(user.clone()).is_ok()
            && let Some(m) = self.local.lock().unwrap().as_deref()
        {
            self.env.hub.retain(m, user);
        }
    }

    /// The session's local model now (the hub's key), if it has one.
    pub fn local(&self) -> Option<String> {
        self.local.lock().unwrap().clone()
    }

    /// The session closed: it no longer uses its model.
    pub fn detach(&self) {
        if let (Some(user), Some(m)) = (self.user.get(), self.local()) {
            self.env.hub.gate(&m).release(user);
            self.env.hub.release(&m, user.clone());
        }
    }

    /// The session's turn ended: its local model's lease goes to the next in line.
    pub fn release_lease(&self) {
        if let (Some(user), Some(m)) = (self.user.get(), self.local()) {
            self.env.hub.gate(&m).release(user);
        }
    }

    /// The session waits on its user (an approval, a question), or goes on: after a while
    /// its model may be lent to a session that waits for it.
    pub fn waiting_on_user(&self, waiting: bool) {
        if let (Some(user), Some(m)) = (self.user.get(), self.local()) {
            self.env.hub.gate(&m).waiting_on_user(user, waiting);
        }
    }

    /// Whether the hub serves `model` for this host.
    fn served(&self, model: &ModelRef) -> bool {
        let cfg = (self.env.config)();
        lazy_local(&cfg, model)
            && (self.env.targets.is_none() || self.env.hub.manages(&model.model))
    }

    /// The hub's key for `model`, a local model the hub serves.
    fn key_of(&self, model: &ModelRef) -> String {
        match self.local() {
            Some(k) if model.model == k => k,
            _ => {
                let cfg = (self.env.config)();
                cfg.local_model(&model.model)
                    .map_or_else(|| model.model.clone(), |m| m.id.clone())
            }
        }
    }
}

#[async_trait::async_trait]
impl ModelSource for HostModels {
    async fn ready(
        &self,
        model: &ModelRef,
        progress: &(dyn Fn(ServerEvent) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<Option<ModelFacts>, String> {
        if !self.served(model) {
            return Ok(self.plan_window(model).await);
        }
        let hub = &self.env.hub;
        let key = self.key_of(model);
        // In line behind the sessions whose turns came first; the lease is kept until the
        // host gives it back at the end of the turn.
        if let Some(user) = self.user.get()
            && hub.gate(&key).acquire(user, cancel).await.is_none()
        {
            return Err("cancelled while waiting for the model".into());
        }
        let mut events = hub.subscribe();
        let wanted = key.clone();
        let ensure = hub.ensure(&wanted, cancel);
        tokio::pin!(ensure);
        let target = loop {
            tokio::select! {
                r = &mut ensure => break r,
                ev = events.recv() => match ev {
                    Ok(ev) if ev.model == key => match ev.event {
                        // What the server projects it needs, against the budget it was
                        // planned with (in `free_mib`) when the hub knows it.
                        ServerEvent::Projection { needed_mib, free_mib } => {
                            let budget = match hub.state(&key) {
                                LocalState::Loading { budget_mib: Some(b), .. } => b,
                                _ => free_mib,
                            };
                            progress(ServerEvent::Projection { needed_mib, free_mib: budget });
                        }
                        e @ (ServerEvent::Loading { .. }
                        | ServerEvent::Log { .. }
                        | ServerEvent::Stage { .. }) => progress(e),
                        // The engine says these from the result.
                        ServerEvent::Ready { .. } | ServerEvent::Exited { .. } => {}
                    },
                    Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(_) => {}
                },
            }
        }
        .map_err(|e| e.to_string())?;
        // Loaded again: a stop before this was on purpose, a later one is not.
        self.env.stopped.lock().unwrap().remove(&key);
        let cfg = (self.env.config)();
        let window = match target.record.n_ctx {
            Some(n) if n > 0 => n,
            _ => crate::local::provisional_window(&cfg, &self.env.paths, &key, None),
        };
        Ok(Some(ModelFacts {
            window,
            read_tps: target.read_tps,
            server: Some(ServerStatus {
                model: key.clone(),
                port: target.record.port,
                ctx: window,
                ready: true,
            }),
            thinking: target.thinking,
        }))
    }

    async fn switch(&self, from: &ModelRef, to: &ModelRef) -> Result<ModelSwap, String> {
        let cfg = (self.env.config)();
        let req = ModelRequest {
            model: Some(to.to_string()),
            window_later: true,
            ..Default::default()
        };
        let (key, target) = match &self.env.targets {
            Some(f) => {
                let t = f(&req).map_err(|e| format!("{e:#}"))?;
                let key = self.served(to).then(|| self.key_of(to));
                (key, t)
            }
            None if lazy_local(&cfg, to) => {
                let (k, t) = local_target(&cfg, &self.env.paths, &self.env.hub, &to.model)?;
                (Some(k), t)
            }
            None => {
                let t = wiring::resolve_in(
                    &req,
                    &cfg,
                    &self.env.paths,
                    &|_| {},
                    &self.env.keys,
                    &self.env.chatgpt,
                )
                .await
                .map_err(|e| format!("{e:#}"))?;
                (None, t)
            }
        };
        // The old model's memory is freed before the new one loads (on the next turn).
        let old = self.local.lock().unwrap().take();
        if let (Some(user), Some(old)) = (self.user.get(), old.as_deref())
            && Some(old) != key.as_deref()
        {
            self.env.hub.gate(old).release(user);
            self.env.hub.release_now(old, user.clone());
        }
        let _ = from;
        if let (Some(user), Some(k)) = (self.user.get(), key.as_deref()) {
            self.env.hub.retain(k, user.clone());
        }
        *self.local.lock().unwrap() = key;
        // A ChatGPT plan model's window is settled before the next request.
        *self.settled.lock().unwrap() = None;
        let model_ref = target.label.parse().unwrap_or_else(|_| to.clone());
        Ok(ModelSwap {
            provider: target.provider,
            model: target.model,
            model_ref,
            kind: target.kind,
            window: target.window,
            thinking: target.thinking,
            sampling: target.sampling,
            read_tps: target.read_tps,
            strict_history: target.kind == ProviderKind::Anthropic,
            server: target.server,
            pricing: target.pricing,
        })
    }

    fn hold_for_prewarm(&self, model: &ModelRef) -> bool {
        let Some(user) = self.user.get() else {
            return false;
        };
        if !self.served(model) {
            return false;
        }
        let key = self.key_of(model);
        let hub = &self.env.hub;
        if !matches!(hub.state(&key), LocalState::Ready { .. }) {
            return false;
        }
        let gate = hub.gate(&key);
        if gate.view().last_holder.as_ref() == Some(user) {
            // Its prompt is in the cache already.
            return false;
        }
        gate.try_acquire(user).is_some()
    }

    fn prewarmed(&self, model: &ModelRef) {
        if let Some(user) = self.user.get() {
            self.env.hub.gate(&self.key_of(model)).release(user);
        }
    }

    fn problem(&self, model: &ModelRef, error: &str) -> Option<SessionProblem> {
        if !self.served(model) || error == crate::local::STOPPED {
            return None;
        }
        let key = self.key_of(model);
        if error.starts_with("llama-server not found") {
            return Some(SessionProblem::LlamaMissing);
        }
        if error.contains("does not fit on this machine") {
            let cfg = (self.env.config)();
            let free = self.env.free_mib.unwrap_or_else(|| {
                let hw = low_local::hw::probe();
                hw.gpu_free_mib()
                    .unwrap_or(hw.ram_available / low_local::MIB)
            });
            if let Some(p) = crate::models::no_memory(&cfg, &self.env.paths, &key, free) {
                return Some(p);
            }
        }
        let running = self.env.hub.record(&key).map(|r| r.log);
        Some(SessionProblem::LoadFailed {
            log_tail: crate::models::server_log(
                &self.env.paths,
                &key,
                running.as_deref(),
                LOAD_FAILED_LINES,
            ),
            model: key,
        })
    }

    fn stopped_on_purpose(&self, model: &ModelRef) -> bool {
        self.served(model)
            && self
                .env
                .stopped
                .lock()
                .unwrap()
                .contains(&self.key_of(model))
    }
}

/// The server log lines a load-failed banner shows.
pub const LOAD_FAILED_LINES: usize = 20;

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
        let rows = rows(
            &cfg,
            &plans,
            &BTreeMap::new(),
            &["openai".to_string()].into(),
        );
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
        let none = rows(&cfg, &[], &BTreeMap::new(), &BTreeSet::new());
        assert!(none.is_empty(), "{none:?}");
        let rows = rows(
            &cfg,
            &[],
            &BTreeMap::new(),
            &["anthropic".to_string()].into(),
        );
        assert!(!rows.is_empty());
        assert!(rows.iter().all(|r| r.provider == "anthropic"
            && r.group == "Anthropic"
            && r.source == ModelRowSource::ApiKey
            && r.id.starts_with("anthropic/")));
    }

    #[test]
    fn rows_carry_a_hint_and_leave_out_hidden_models() {
        let cfg: Config = toml::from_str(
            r#"
default_model = "anthropic/claude-sonnet-5-5"

[[local.models]]
id = "fast"
path = "/m/fast.gguf"
read_tps = 118.4

[[local.models]]
id = "new"
path = "/m/new.gguf"

[[local.models]]
id = "eyes"
path = "/m/eyes.gguf"
mmproj = "/m/mmproj-eyes.gguf"
read_tps = 90

[providers.anthropic]
type = "anthropic"
hide = ["claude-haiku-5-5", "claude-sonnet-5-5"]

[providers.box]
type = "openai-compatible"
base_url = "http://127.0.0.1:9/v1"
models = [{ id = "pixtral", vision = true }, { id = "plain" }]

[providers.chatgpt]
type = "chatgpt"
hide = ["gpt-6.1-sol"]
"#,
        )
        .unwrap();
        let plans = [PlanModels {
            slot: "chatgpt".into(),
            label: None,
            models: vec![listed("gpt-6.2-sol", None), listed("gpt-6.1-sol", None)],
        }];
        let rows = rows(
            &cfg,
            &plans,
            &BTreeMap::new(),
            &["anthropic".to_string()].into(),
        );
        let hint = |id: &str| {
            rows.iter()
                .find(|r| r.id == id)
                .unwrap_or_else(|| panic!("{id} in {rows:?}"))
                .hint
                .clone()
        };
        assert_eq!(hint("local/fast").as_deref(), Some("Local · 118 tok/s"));
        assert_eq!(hint("local/new").as_deref(), Some("Local"));
        assert_eq!(
            hint("local/eyes").as_deref(),
            Some("Local · 90 tok/s · reads images")
        );
        assert_eq!(hint("box/pixtral").as_deref(), Some("reads images"));
        assert_eq!(hint("box/plain"), None);
        assert_eq!(hint("chatgpt/gpt-6.2-sol").as_deref(), Some("Plan"));
        assert_eq!(
            hint("anthropic/claude-opus-5-5").as_deref(),
            Some("$4 / $20")
        );
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert!(!ids.contains(&"chatgpt/gpt-6.1-sol"), "{ids:?}");
        assert!(!ids.contains(&"anthropic/claude-haiku-5-5"), "{ids:?}");
        assert!(
            ids.contains(&"anthropic/claude-sonnet-5-5"),
            "the default model stays: {ids:?}"
        );
        assert_eq!(dollars(0.1), "$0.10");
        assert_eq!(dollars(2.5), "$2.50");
    }

    #[test]
    fn an_unread_plan_list_is_read_again_unless_a_read_is_under_way() {
        let (cfg, none) = (Config::default(), BTreeSet::new());
        let mut c = ModelCache::default();
        assert!(c.wants_refresh(&cfg, &none), "never read");
        c.refreshed = true;
        assert!(!c.wants_refresh(&cfg, &none));
        c.unread = true;
        assert!(c.wants_refresh(&cfg, &none), "Retry");
        c.pending = true;
        assert!(!c.wants_refresh(&cfg, &none), "one read at a time");
    }

    #[test]
    fn a_venice_key_brings_venices_list_into_the_pickers() {
        let cfg = Config::default();
        let venice: BTreeSet<String> = ["venice".to_string()].into();
        let mut c = ModelCache {
            refreshed: true,
            ..ModelCache::default()
        };
        // A key just added, its list not read yet: read it. Without a key, nothing to read.
        assert!(c.wants_refresh(&cfg, &venice));
        assert!(!c.wants_refresh(&cfg, &BTreeSet::new()));
        c.pending = true;
        assert!(!c.wants_refresh(&cfg, &venice), "one read at a time");
        c.pending = false;
        c.listed.insert(
            "venice".into(),
            vec![
                listed("zai-org-glm-5", Some("GLM 5")),
                listed("qwen3-coder", None),
            ],
        );
        assert!(!c.wants_refresh(&cfg, &venice));
        let rows = rows(&cfg, &[], &c.listed, &venice);
        let venice_rows: Vec<(&str, &str, &str)> = rows
            .iter()
            .filter(|r| r.provider == "venice")
            .map(|r| (r.id.as_str(), r.name.as_str(), r.group.as_str()))
            .collect();
        assert_eq!(
            venice_rows,
            [
                ("venice/zai-org-glm-5", "GLM 5", "Venice"),
                ("venice/qwen3-coder", "qwen3-coder", "Venice"),
            ]
        );
        assert!(
            rows.iter()
                .all(|r| r.provider != "venice" || r.source == ModelRowSource::ApiKey)
        );
        // The list stays out while there is no key.
        assert!(
            rows_without_key(&cfg, &c)
                .iter()
                .all(|r| r.provider != "venice")
        );
    }

    #[tokio::test]
    async fn the_background_read_fetches_venices_list_and_keeps_it_when_offline() {
        use crate::testserver::{self, Request, Response};
        let server = testserver::serve(|r: &Request| match r.path.as_str() {
            "/venice/api/v1/models" => Response::json(
                r#"{"data":[{"id":"zai-org-glm-5","type":"text","model_spec":{"name":"GLM 5",
                    "capabilities":{"supportsFunctionCalling":true}}},
                  {"id":"no-tools","type":"text","model_spec":{
                    "capabilities":{"supportsFunctionCalling":false}}}]}"#,
            ),
            _ => Response::status(404),
        })
        .await;
        let home = std::env::temp_dir().join(format!("low-venice-list-{}", std::process::id()));
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let store = Arc::new(crate::secrets::MemoryKeyStore::new());
        let keys = Keys::with_store(&paths, Some(store)).with_env(|_| None);
        let cfg = Config::default();
        let ep = Endpoints::all_at(&server.url);

        // No key: nothing is read.
        let c = gather(
            cfg.clone(),
            keys.clone(),
            ep.clone(),
            &ModelCache::default(),
        )
        .await;
        assert!(c.listed.is_empty() && !c.unread);
        assert!(server.seen().is_empty());

        keys.save("venice", "venice-test-key").unwrap();
        let c = gather(cfg.clone(), keys.clone(), ep, &ModelCache::default()).await;
        assert_eq!(c.listed["venice"], [listed("zai-org-glm-5", Some("GLM 5"))]);
        assert!(!c.unread);
        // The list is public: the key never goes with it.
        assert!(
            server
                .seen()
                .iter()
                .all(|r| r.header("authorization").is_none())
        );

        // Offline: the list read before is kept; with none before, it is read again later.
        let closed = Endpoints::all_at(&testserver::closed_url());
        let kept = gather(cfg.clone(), keys.clone(), closed.clone(), &c).await;
        assert_eq!(kept.listed, c.listed);
        assert!(!kept.unread);
        let first = gather(cfg, keys, closed, &ModelCache::default()).await;
        assert!(first.listed.is_empty() && first.unread);
        let _ = std::fs::remove_dir_all(&home);
    }

    fn rows_without_key(cfg: &Config, c: &ModelCache) -> Vec<ModelRow> {
        rows(cfg, &[], &c.listed, &BTreeSet::new())
    }

    #[tokio::test]
    async fn a_standalone_session_is_ready_on_its_model_and_switches_to_another() {
        let home = std::env::temp_dir().join(format!("low-standalone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let cfg: Config = toml::from_str(
            "[[local.models]]\nid = \"tiny\"\npath = \"/m/tiny.gguf\"\n[[local.models]]\nid = \"other\"\npath = \"/m/other.gguf\"\n",
        )
        .unwrap();
        let tiny = ModelRef::new("local", "tiny");
        let (source, hub) = standalone(cfg, paths);
        source.started_on(tiny.clone());
        let never = CancellationToken::new();
        let ready = source.ready(&tiny, &|_| {}, &never).await;
        assert!(matches!(ready, Ok(None)), "the caller started it");
        assert!(
            source
                .switch(&tiny, &ModelRef::new("local", "ghost"))
                .await
                .is_err()
        );
        let swap = source
            .switch(&tiny, &ModelRef::new("local", "other"))
            .await
            .unwrap();
        assert_eq!(swap.model_ref, ModelRef::new("local", "other"));
        assert_eq!(swap.kind, ProviderKind::LlamaServer);
        assert!(swap.server.is_none(), "it loads on the next turn");
        hub.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }
}
