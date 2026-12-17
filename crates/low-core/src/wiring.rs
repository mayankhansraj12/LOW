//! Turning a model request and the config into a concrete provider + model, and a session
//! request into an [`EngineConfig`]. Shared by the CLI, the TUI and the app.

use crate::auth::oauth::AuthEndpoints;
use crate::config::{
    Config, Paths, ProviderConfig, ProviderType, SamplingProfiles, ThinkingProfile,
};
use crate::engine::EngineConfig;
use crate::local_provider::Slots;
use crate::secrets::{self, Keys};
use anyhow::{Context, bail};
use low_providers::http::Secret;
use low_providers::openai_chat::{Dialect, OpenAiCompat};
use low_providers::{
    CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError, ServerInfo,
};
use low_types::{ModelRef, PermissionMode, ProviderKind, ReasoningLevel, ServerEvent, StreamEvent};
use std::path::PathBuf;
use std::sync::Arc;

/// Which model to talk to: `provider/model` (or the configured default), or a server URL.
#[derive(Clone, Debug, Default)]
pub struct ModelRequest {
    pub model: Option<String>,
    /// Talk to this OpenAI-compatible server directly.
    pub base_url: Option<String>,
    /// Environment variable holding the key for `base_url`.
    pub api_key_env: Option<String>,
    /// Ask no network for a ChatGPT plan model's window: when neither the config nor the
    /// plan's model list as last read names it, the session opens on a provisional one
    /// and settles it before its first request ([`chatgpt_window`]). The app's sessions
    /// open this way, so a slow network never holds up showing one.
    pub window_later: bool,
}

/// Progress from a local model's server while it starts.
pub type ServerProgress<'a> = &'a (dyn Fn(ServerEvent) + Send + Sync);

pub struct Target {
    pub provider: Arc<dyn Provider>,
    pub model: String,
    pub kind: ProviderKind,
    /// `provider/model` for display.
    pub label: String,
    pub thinking: Option<ThinkingProfile>,
    pub sampling: SamplingProfiles,
    /// Context window the model/server provides.
    pub window: u32,
    /// Measured prompt-reading speed, when known.
    pub read_tps: Option<f32>,
    pub server: Option<low_types::ServerStatus>,
    /// A local server this process started (stopped at exit unless `keep_alive = "always"`).
    pub owned_server: Option<String>,
    /// A fixed price for its requests (tests); `None`: the price book's.
    pub pricing: Option<low_types::Rate>,
}

/// Where providers remember the optional fields a route refused, across processes
/// (`<state>/refusals.toml`; PROV fills it in).
fn refusals(paths: &Paths) -> Arc<dyn low_providers::Refusals> {
    Arc::new(crate::refusals::FileRefusals::new(paths))
}

fn anthropic_target(
    id: &str,
    model: String,
    base_url: Option<&str>,
    env_var: Option<&str>,
    cfg: &Config,
    keys: &Keys,
) -> anyhow::Result<Target> {
    let (key, _) = keys
        .lookup(id, ProviderType::Anthropic, env_var)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "no Anthropic API key: set ANTHROPIC_API_KEY or run `low auth set {id}`"
            )
        })?;
    let fallbacks = cfg.anthropic.fallbacks != "off";
    let info = low_providers::anthropic::model_info(&model);
    let p = low_providers::anthropic::Anthropic::new(id, key, base_url, fallbacks)
        .with_refusals(refusals(keys.paths()));
    Ok(Target {
        provider: Arc::new(p),
        label: format!("{id}/{model}"),
        model,
        kind: ProviderKind::Anthropic,
        thinking: None,
        sampling: SamplingProfiles::default(),
        window: info.context_window,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    })
}

const DEFAULT_LOCAL_URL: &str = "http://127.0.0.1:8080/v1";

/// The window when neither the config nor the catalog names one.
const CHATGPT_DEFAULT_WINDOW: u32 = 128_000;

/// A ChatGPT plan slot as a target. Bails, without the network, when the slot is not
/// signed in or its plan use is off. An empty `model` is the first one the plan lists.
/// The window is the config's, else the one the plan's model list (as last read) names;
/// failing both, the list is asked for now, unless `later` (see
/// [`ModelRequest::window_later`]).
async fn chatgpt_target(
    id: &str,
    model: String,
    pc: Option<&ProviderConfig>,
    keys: &Keys,
    ep: &AuthEndpoints,
    later: bool,
) -> anyhow::Result<Target> {
    use crate::auth::chatgpt::{self, ChatGptAuth};
    use low_types::SignInState;
    let auth = ChatGptAuth::new(id, keys.clone(), keys.paths(), ep.clone());
    let account = auth.account().unwrap_or_default();
    match account.state {
        SignInState::SignedIn => {}
        SignInState::Expired => bail!(
            "your ChatGPT sign-in has expired or was disconnected; sign in again: \
             `low auth login {id}`"
        ),
        SignInState::None | SignInState::SignedOut => {
            bail!("not signed in to ChatGPT: run `low auth login {id}`")
        }
    }
    if !account.plan_usage {
        bail!(
            "ChatGPT plan use isn't enabled for LOW: enable it with `low auth login {id} \
             --consent`, or use an API key"
        );
    }
    let mut window = (!model.is_empty())
        .then(|| configured_window(pc, &model))
        .flatten();
    let mut model = model;
    if (model.is_empty() || window.is_none())
        && let Some(v) = chatgpt::cached_catalog(keys.paths(), id)
    {
        if model.is_empty()
            && let Some(first) = chatgpt::listed(&v).into_iter().next()
        {
            model = first.id;
            window = configured_window(pc, &model);
        }
        if !model.is_empty() && window.is_none() {
            window = chatgpt::window_in(&v, &model);
        }
    }
    if model.is_empty() || (window.is_none() && !later) {
        // The plan's catalog: its first model, and the window it names.
        match chatgpt::catalog(&auth, ep).await {
            Ok(v) => {
                if model.is_empty() {
                    model = chatgpt::listed(&v)
                        .into_iter()
                        .next()
                        .map(|m| m.id)
                        .with_context(|| format!("the ChatGPT plan of `{id}` lists no models"))?;
                    window = configured_window(pc, &model);
                }
                if window.is_none() {
                    window = chatgpt::window_in(&v, &model);
                }
            }
            Err(e) if model.is_empty() => bail!("cannot list the ChatGPT plan's models: {e}"),
            Err(e) => tracing::debug!("no window from the ChatGPT catalog: {e}"),
        }
    }
    let encoding = match pc.map(|c| c.body_encoding).unwrap_or_default() {
        crate::config::BodyEncoding::None => low_providers::responses::BodyEncoding::None,
        crate::config::BodyEncoding::Auto => low_providers::responses::BodyEncoding::Auto,
    };
    let provider = low_providers::responses::OpenAiResponses::plan_route(id, &ep.api, auth)
        .with_body_encoding(encoding)
        .with_refusals(refusals(keys.paths()))
        .with_efforts({
            let (paths, slot) = (keys.paths().clone(), id.to_string());
            move |model| chatgpt::efforts(&paths, &slot, model)
        });
    Ok(Target {
        provider: Arc::new(provider),
        label: format!("{id}/{model}"),
        model,
        kind: ProviderKind::OpenAiResponses,
        thinking: None,
        sampling: SamplingProfiles::default(),
        window: window.unwrap_or(CHATGPT_DEFAULT_WINDOW),
        read_tps: None,
        server: None,
        owned_server: None,
        // Plan usage: there is nothing to price.
        pricing: None,
    })
}

/// The window config.toml gives model `model` of a provider.
fn configured_window(pc: Option<&ProviderConfig>, model: &str) -> Option<u32> {
    pc.and_then(|pc| pc.models.iter().find(|c| c.id == model))
        .and_then(|c| c.context_window)
}

/// The window of ChatGPT plan model `model` under slot `slot`: the config's, else the one
/// the plan's model list as last read names, else the one it names when asked now (which
/// keeps the list for next time). `None` when the plan does not say or cannot be asked.
/// For a session that opened on a provisional window ([`ModelRequest::window_later`]),
/// before its first request.
pub async fn chatgpt_window(
    cfg: &Config,
    keys: &Keys,
    ep: &AuthEndpoints,
    slot: &str,
    model: &str,
) -> Option<u32> {
    use crate::auth::chatgpt::{self, ChatGptAuth};
    if let Some(w) = configured_window(cfg.providers.get(slot), model) {
        return Some(w);
    }
    if let Some(w) =
        chatgpt::cached_catalog(keys.paths(), slot).and_then(|v| chatgpt::window_in(&v, model))
    {
        return Some(w);
    }
    let auth = ChatGptAuth::new(slot, keys.clone(), keys.paths(), ep.clone());
    match chatgpt::catalog(&auth, ep).await {
        Ok(v) => chatgpt::window_in(&v, model),
        Err(e) => {
            tracing::debug!("no window from the ChatGPT catalog: {e}");
            None
        }
    }
}

/// [`resolve_in`] with the process's default keychain and the production sign-in
/// endpoints.
pub async fn resolve(
    req: &ModelRequest,
    cfg: &Config,
    paths: &Paths,
    on_server: ServerProgress<'_>,
) -> anyhow::Result<Target> {
    let keys = Keys::new(paths);
    resolve_in(req, cfg, paths, on_server, &keys, &AuthEndpoints::default()).await
}

/// The provider and model for `req`, with saved keys and sign-ins read through `keys` and
/// ChatGPT reached at `ep`.
pub async fn resolve_in(
    req: &ModelRequest,
    cfg: &Config,
    paths: &Paths,
    on_server: ServerProgress<'_>,
    keys: &Keys,
    ep: &AuthEndpoints,
) -> anyhow::Result<Target> {
    if let Some(url) = &req.base_url {
        let key = req
            .api_key_env
            .as_ref()
            .and_then(|v| std::env::var(v).ok())
            .map(Secret::new);
        let model = req.model.clone();
        return from_compat(OpenAiCompat::detect("direct", url, key).await, model).await;
    }

    let model_ref: Option<ModelRef> = match req.model.as_ref().or(cfg.default_model.as_ref()) {
        Some(s) if s == "anthropic" || s == "claude" => Some(ModelRef::new(
            "anthropic",
            low_providers::anthropic::DEFAULT_MODEL,
        )),
        // `chatgpt` (or a slot of that type) alone: the first model its plan lists.
        Some(s)
            if !s.contains('/')
                && crate::settings::provider_kind(cfg, s) == ProviderType::Chatgpt =>
        {
            Some(ModelRef::new(s.as_str(), ""))
        }
        Some(s) => Some(
            s.parse()
                .map_err(anyhow::Error::msg)
                .context("invalid --model")?,
        ),
        None => None,
    };
    let Some(r) = model_ref else {
        // No configuration yet: try a llama-server on the default port.
        let p = OpenAiCompat::detect("local", DEFAULT_LOCAL_URL, None).await;
        if p.dialect() == Dialect::LlamaServer {
            return from_compat(p, None).await;
        }
        bail!(
            "no model configured yet.\n  Set one up:                low setup\n  \
             Or use a running server:   low --base-url http://127.0.0.1:8080/v1\n  \
             Or set `default_model` in {}",
            Paths::pretty(&paths.config_file())
        );
    };

    if let Some(pc) = cfg.providers.get(&r.provider) {
        let key = keys
            .lookup(&r.provider, pc.kind, pc.api_key_env.as_deref())
            .map(|(k, _)| k);
        let dialect = match pc.kind {
            ProviderType::LlamaServer => Dialect::LlamaServer,
            ProviderType::Ollama => Dialect::Ollama,
            ProviderType::Openai => Dialect::OpenAi,
            ProviderType::Openrouter => Dialect::OpenRouter,
            ProviderType::Venice => Dialect::Venice,
            ProviderType::OpenaiCompatible => Dialect::Generic,
            ProviderType::Anthropic => {
                return anthropic_target(
                    &r.provider,
                    r.model,
                    pc.base_url.as_deref(),
                    pc.api_key_env.as_deref(),
                    cfg,
                    keys,
                );
            }
            ProviderType::Chatgpt => {
                return chatgpt_target(&r.provider, r.model, Some(pc), keys, ep, req.window_later)
                    .await;
            }
        };
        let url = pc
            .base_url
            .clone()
            .unwrap_or_else(|| default_url(dialect).to_string());
        let mut p = OpenAiCompat::new(r.provider.clone(), &url, key, dialect);
        p.set_headers(pc.headers.clone());
        let mut t = from_compat(p, Some(r.model)).await?;
        // A window from the config wins over what the server reports (or does not).
        if let Some(w) = pc
            .models
            .iter()
            .find(|m| m.id == t.model)
            .and_then(|m| m.context_window)
        {
            t.window = w;
        }
        return Ok(t);
    }

    match r.provider.as_str() {
        "openai" | "openrouter" | "venice" => {
            let (kind, dialect) = match r.provider.as_str() {
                "openai" => (ProviderType::Openai, Dialect::OpenAi),
                "openrouter" => (ProviderType::Openrouter, Dialect::OpenRouter),
                _ => (ProviderType::Venice, Dialect::Venice),
            };
            let Some((key, _)) = keys.lookup(&r.provider, kind, None) else {
                bail!(
                    "no {0} API key: set {1} or run `low auth set {0}`",
                    r.provider,
                    secrets::default_env_var(kind, &r.provider).unwrap_or_default()
                );
            };
            let p = OpenAiCompat::new(r.provider.clone(), default_url(dialect), Some(key), dialect);
            from_compat(p, Some(r.model)).await
        }
        "ollama" => {
            let p = OpenAiCompat::new(
                "ollama",
                default_url(Dialect::Ollama),
                None,
                Dialect::Ollama,
            );
            from_compat(p, Some(r.model)).await
        }
        "local" => {
            let lt = crate::local::ensure_local(paths, cfg, &r.model, on_server)
                .await
                .with_context(|| format!("cannot start local model `{}`", r.model))?;
            let key = Some(Secret::new(lt.record.api_key.clone()));
            let mut p = OpenAiCompat::new("local", &lt.record.base_url, key, Dialect::LlamaServer);
            p.set_recurrent(lt.recurrent);
            if let Some(tps) = lt.read_tps {
                p.set_read_tps(tps);
            }
            let mut t = from_compat(p, None).await?;
            t.provider = Arc::new(Slotted::new(t.provider, &lt.record.model_id));
            t.label = format!("local/{}", lt.record.model_id);
            t.thinking = lt.thinking;
            t.sampling = lt.sampling;
            t.read_tps = lt.read_tps;
            // A re-executed GUI process inherits ownership of the server it adopted.
            let inherited = std::env::var("LOW_OWNED_SERVER").ok().as_deref()
                == Some(lt.record.model_id.as_str());
            if (lt.owned || inherited) && cfg.local.keep_alive == crate::config::KeepAlive::Session
            {
                t.owned_server = Some(lt.record.model_id.clone());
            }
            if let Some(n) = lt.record.n_ctx {
                t.window = n;
            }
            t.server = Some(low_types::ServerStatus {
                model: lt.record.model_id.clone(),
                port: lt.record.port,
                ctx: t.window,
                ready: true,
            });
            Ok(t)
        }
        "anthropic" => anthropic_target("anthropic", r.model, None, None, cfg, keys),
        "chatgpt" => chatgpt_target("chatgpt", r.model, None, keys, ep, req.window_later).await,
        other => {
            bail!("unknown provider `{other}`; add it under [providers.{other}] in config.toml")
        }
    }
}

/// A `local/<id>` server reached without the local models hub (`low -p`, a model the hub
/// does not serve). On a server of several slots ([`crate::local::server_slots`]) each
/// request is pinned to a slot and may ask for several tools at once, as
/// [`crate::local_provider::LocalProvider`] does: the conversation keeps slot 0 and its
/// prompt cache while sub-agents read in the others. With one slot the request is as before.
struct Slotted {
    inner: Arc<dyn Provider>,
    /// The local model id, whose server's slots are looked up at each request.
    model: String,
    slots: Arc<std::sync::Mutex<Slots>>,
}

impl Slotted {
    fn new(inner: Arc<dyn Provider>, model: &str) -> Self {
        Self {
            inner,
            model: model.to_string(),
            slots: Arc::default(),
        }
    }
}

#[async_trait::async_trait]
impl Provider for Slotted {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn kind(&self) -> ProviderKind {
        self.inner.kind()
    }

    async fn list_models(&self) -> Result<Vec<low_types::ModelInfo>, ProviderError> {
        self.inner.list_models().await
    }

    async fn stream(
        &self,
        mut req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let conversation = req.tools.iter().any(|t| t.name == "task");
        let slot = self.slots.lock().unwrap().pick(
            crate::local::server_slots(&self.model),
            req.cache_key.as_deref(),
            conversation,
        );
        let Some(n) = slot else {
            return self.inner.stream(req, cancel).await;
        };
        req.extra.insert("id_slot".into(), serde_json::json!(n));
        req.extra
            .insert("parallel_tool_calls".into(), serde_json::json!(true));
        let agent = req.cache_key.clone().filter(|_| n > 0);
        let stream = self.inner.stream(req, cancel).await?;
        let Some(key) = agent else {
            return Ok(stream);
        };
        // A sub-agent whose answer asks for no tool ended: its slot is free for the next.
        let slots = self.slots.clone();
        Ok(Box::pin(futures_util::StreamExt::inspect(
            stream,
            move |ev| {
                if let Ok(StreamEvent::Finished { stop, .. }) = ev
                    && *stop != low_types::StopReason::ToolUse
                {
                    slots.lock().unwrap().ended(&key);
                }
            },
        )))
    }

    async fn count_tokens(&self, req: &ChatRequest) -> Result<Option<u32>, ProviderError> {
        self.inner.count_tokens(req).await
    }

    async fn server_info(&self) -> Result<ServerInfo, ProviderError> {
        self.inner.server_info().await
    }

    fn cache_profile(&self) -> CacheProfile {
        self.inner.cache_profile()
    }

    fn efforts(&self, model: &str) -> Option<Vec<ReasoningLevel>> {
        self.inner.efforts(model)
    }

    fn input_limits(
        &self,
        model: &str,
        caps: Option<&low_types::Capabilities>,
    ) -> low_types::InputLimits {
        self.inner.input_limits(model, caps)
    }
}

fn default_url(d: Dialect) -> &'static str {
    match d {
        Dialect::LlamaServer | Dialect::Generic => DEFAULT_LOCAL_URL,
        Dialect::Ollama => "http://127.0.0.1:11434/v1",
        Dialect::OpenAi => "https://api.openai.com/v1",
        Dialect::OpenRouter => "https://openrouter.ai/api/v1",
        Dialect::Venice => "https://api.venice.ai/api/v1",
    }
}

async fn from_compat(p: OpenAiCompat, model: Option<String>) -> anyhow::Result<Target> {
    let model = match model {
        Some(m) => m,
        None => p
            .list_models()
            .await
            .ok()
            .and_then(|ms| ms.into_iter().next())
            .map(|m| m.id)
            .unwrap_or_else(|| "default".into()),
    };
    let kind = p.dialect().kind();
    let label = format!("{}/{}", low_providers::Provider::id(&p), model);
    let server_ctx = p.server_info().await.ok().and_then(|i| i.n_ctx);
    let listed_ctx = match server_ctx {
        Some(_) => None,
        None => p.list_models().await.ok().and_then(|ms| {
            ms.into_iter()
                .find(|m| m.id == model)
                .map(|m| m.context_window)
        }),
    };
    let window = server_ctx
        .or(listed_ctx)
        .unwrap_or(if kind.is_local() { 8192 } else { 128_000 });
    Ok(Target {
        provider: Arc::new(p),
        model,
        kind,
        label,
        thinking: None,
        sampling: SamplingProfiles::default(),
        window,
        read_tps: None,
        server: None,
        owned_server: None,
        pricing: None,
    })
}

/// Where a session's model runs, for its icon: on this computer (a llama-server LOW runs
/// for `local/…`), with a cloud provider, or on a server the user runs (a `[providers]`
/// entry for an OpenAI-compatible server, llama-server or Ollama, or `--base-url`).
/// `None` for the mock model.
pub fn place(cfg: &Config, model: &ModelRef, kind: ProviderKind) -> Option<low_types::ModelPlace> {
    use low_types::ModelPlace::*;
    if let Some(pc) = cfg.providers.get(&model.provider) {
        return Some(match pc.kind {
            ProviderType::Anthropic
            | ProviderType::Openai
            | ProviderType::Openrouter
            | ProviderType::Venice
            | ProviderType::Chatgpt => Cloud,
            ProviderType::OpenaiCompatible | ProviderType::LlamaServer | ProviderType::Ollama => {
                Server
            }
        });
    }
    Some(match kind {
        ProviderKind::LlamaServer if model.provider == "local" => Local,
        ProviderKind::LlamaServer | ProviderKind::Ollama => Server,
        ProviderKind::OpenAiCompat
            if matches!(model.provider.as_str(), "openrouter" | "venice") =>
        {
            Cloud
        }
        ProviderKind::OpenAiCompat => Server,
        ProviderKind::Anthropic | ProviderKind::OpenAi | ProviderKind::OpenAiResponses => Cloud,
        ProviderKind::Mock => return None,
    })
}

/// What the sessions of a host, or of a terminal `low`, share: the MCP servers.
#[derive(Clone)]
pub struct Shared {
    pub mcp: Arc<crate::mcp::Manager>,
}

impl Shared {
    pub fn new(paths: &Paths, keys: Keys) -> Self {
        Self {
            mcp: crate::mcp::Manager::new(paths.clone(), keys),
        }
    }
}

/// What a session's engine gets besides its config: its MCP servers' tools and its hooks
/// (each `None` when the session has none). The caller adds the model source.
pub fn extras(ec: &EngineConfig, shared: &Shared) -> crate::engine::Extras {
    crate::engine::Extras {
        tools: shared.mcp.source(&ec.config, &ec.cwd, ec.trusted),
        hooks: crate::hooks::from_config(&ec.config, &ec.cwd),
        ..Default::default()
    }
}

/// What a new session needs besides the model.
#[derive(Clone, Debug)]
pub struct SessionOptions {
    /// The project folder the agent works in.
    pub cwd: PathBuf,
    /// Extra allow rules, e.g. `bash(cargo test*)`.
    pub allow: Vec<String>,
    /// Permission mode; `None` uses `permissions.default_mode`.
    pub mode: Option<PermissionMode>,
    /// `--dangerously-auto`: `auto` mode may be chosen without the OS sandbox's check, with
    /// v0.1's auto rules (`fetch` and MCP tools allowed too).
    pub auto_allowed: bool,
    /// `--dangerously-allow-all`: Allow everything may be chosen without the project's
    /// confirmation, also in a headless run (which needs it). Implies `auto_allowed`.
    pub allow_all: bool,
    /// Whether Allow everything is confirmed in the project, as a flag shared with the
    /// host (`crate::acks::Acked`); `None` reads `acks.toml` now (the terminal).
    pub allow_all_acked: Option<crate::acks::Acked>,
    /// `--max-tokens`: output tokens per request; `None` is the route's
    /// ([`default_output`]).
    pub max_output: Option<u32>,
    /// Reasoning effort; `None` uses `default_effort`, else the model's own default.
    pub reasoning: Option<ReasoningLevel>,
    /// `--max-steps`: model requests per message; `None` reads `[agent] max_steps` (200)
    /// at each message, so a change applies from the next one.
    pub max_steps: Option<u32>,
    pub system_extra: Option<String>,
    /// No one is there to approve: asks become denials.
    pub headless: bool,
    /// The project is trusted, so its own rules (`.low/settings.toml`) apply. `None`: as
    /// the project list says, so the terminal and the app agree.
    pub trusted: Option<bool>,
    /// The profile to run with (`--profile`); `None` is the resumed log's, else
    /// `[profiles] default`. A name no profile has falls back to the built-in, and an
    /// earlier version's built-in id (`code`, `general`, `research`) is it.
    pub profile: Option<String>,
}

/// The most output tokens a request asks for where nothing else says: 8192.
pub const DEFAULT_OUTPUT: u32 = 8192;

/// What a Claude model on Anthropic's API may write in one request by default: enough for a
/// long `write`. The API takes it for every Claude model (each writes at least 64,000) and
/// the provider clamps it to the model's own limit.
pub const CLAUDE_OUTPUT: u32 = 32_000;

/// The output tokens a request asks for when `--max-tokens` is not given: [`CLAUDE_OUTPUT`]
/// for a Claude model on the Anthropic route, else [`DEFAULT_OUTPUT`]. Other routes keep
/// the lower number: an OpenAI-compatible server can refuse a value over its model's limit,
/// which LOW does not know, and the ChatGPT plan's route sends none.
pub fn default_output(kind: ProviderKind, model: &str) -> u32 {
    if kind == ProviderKind::Anthropic && model.starts_with("claude-") {
        CLAUDE_OUTPUT
    } else {
        DEFAULT_OUTPUT
    }
}

impl SessionOptions {
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            allow: Vec::new(),
            mode: None,
            auto_allowed: false,
            allow_all: false,
            allow_all_acked: None,
            max_output: None,
            reasoning: None,
            max_steps: None,
            system_extra: None,
            headless: false,
            trusted: None,
            profile: None,
        }
    }
}

/// The profile a session runs with: the one asked for, else the resumed log's, else
/// `[profiles] default`; the built-in when none of them names a profile there is. An
/// earlier version's built-in id is the built-in, quietly ([`crate::profiles::find`]).
pub fn session_profile(
    asked: Option<&str>,
    resumed: Option<&str>,
    config: &Config,
    paths: &Paths,
) -> crate::profiles::ProfileSpec {
    let id = asked.or(resumed).unwrap_or(&config.profiles.default);
    crate::profiles::find(paths, id).unwrap_or_default()
}

/// The config of a session in the folder `cwd`, and whether the folder is trusted: `cfg`
/// (LOW's defaults and config.toml) with the folder's `.low/settings.toml` and
/// `.low/settings.local.toml` laid on it, when the folder is trusted. `trusted: None` asks
/// `trust.toml`, so the terminal and the app agree. The folder's MCP servers and hooks are
/// left out until `trust.toml` approves them as they are now
/// ([`crate::trust::Trust::commands_approved`]). A trusted folder whose settings do not
/// parse is an error naming the file.
pub fn session_config(
    cfg: &Config,
    paths: &Paths,
    cwd: &std::path::Path,
    trusted: Option<bool>,
) -> anyhow::Result<(Config, bool)> {
    // The project list copies old answers into trust.toml the first time.
    let projects = crate::project::Projects::load(paths);
    let trusted = trusted.unwrap_or_else(|| projects.trusted(cwd));
    let commands = trusted && projects.trust().commands_approved(cwd);
    Ok((
        crate::config::project::layered_with(cfg, cwd, trusted, commands)?,
        trusted,
    ))
}

pub fn engine_config(
    opts: &SessionOptions,
    cfg: &Config,
    paths: &Paths,
    target: &Target,
    resume: Option<crate::session::LoadedSession>,
) -> anyhow::Result<EngineConfig> {
    let (mut config, trusted) = session_config(cfg, paths, &opts.cwd, opts.trusted)?;
    // The command line comes last: its rules add to the others, and its mode and effort
    // win over every file's.
    for rule in &opts.allow {
        if !config.permissions.allow.contains(rule) {
            config.permissions.allow.push(rule.clone());
        }
    }
    // A user profile's default mode comes before config.toml's; a mode asked for on the
    // command line or by the app wins over both.
    let resumed = resume.as_ref().and_then(|r| r.profile.as_deref());
    let profile = session_profile(opts.profile.as_deref(), resumed, &config, paths);
    let mut mode = opts
        .mode
        .or(profile.info.default_mode)
        .unwrap_or(config.permissions.default_mode);
    let auto_basis =
        crate::sandbox::auto_basis(&config, paths, opts.auto_allowed || opts.allow_all);
    if mode == PermissionMode::Auto && !auto_basis.allowed() {
        bail!("{}", crate::permissions::AUTO_NEEDS);
    }
    let allow_all_acked = if opts.allow_all {
        crate::acks::Acked::new(true)
    } else {
        opts.allow_all_acked
            .clone()
            .unwrap_or_else(|| crate::acks::Acked::of(paths, &opts.cwd))
    };
    // A default of Allow everything holds only where it was confirmed (and a headless
    // run has the flag); elsewhere the chat starts in Ask, and the engine says why.
    if opts.mode.is_none()
        && mode == PermissionMode::AllowAll
        && (!allow_all_acked.get() || (opts.headless && !opts.allow_all))
    {
        mode = PermissionMode::Ask;
    }
    if mode == PermissionMode::AllowAll {
        if opts.headless && !opts.allow_all {
            bail!("{}", crate::permissions::ALLOW_ALL_HEADLESS);
        }
        if !allow_all_acked.get() {
            bail!("{}", crate::permissions::ALLOW_ALL_NEEDS);
        }
    }
    let model_ref: ModelRef = target
        .label
        .parse()
        .unwrap_or_else(|_| ModelRef::new("local", target.model.clone()));
    let skills = crate::skills::enabled(
        crate::skills::discover(paths, &opts.cwd, trusted),
        &config.skills.disabled,
    );
    Ok(EngineConfig {
        profile,
        skills,
        provider: target.provider.clone(),
        model: target.model.clone(),
        model_ref,
        kind: target.kind,
        window: target.window,
        max_output: opts.max_output.unwrap_or(0),
        thinking: target.thinking.clone(),
        sampling: target.sampling.clone(),
        reasoning: opts.reasoning.or(config.default_effort),
        mode,
        auto_allowed: auto_basis.allowed(),
        auto_basis,
        allow_all_acked,
        trusted,
        cwd: opts.cwd.clone(),
        config,
        paths: paths.clone(),
        headless: opts.headless,
        max_steps: opts.max_steps.unwrap_or(0),
        read_tps: target.read_tps,
        strict_history: target.kind == ProviderKind::Anthropic,
        system_extra: opts.system_extra.clone(),
        server: target.server.clone(),
        resume,
        pricing: target.pricing.clone(),
        // config.toml's folders, before the project's are laid on (plan 4.1).
        sandbox_roots: cfg.permissions.add_dirs.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_providers::mock::MockProvider;

    fn mock_target() -> Target {
        Target {
            provider: Arc::new(MockProvider::new([])),
            model: "demo".into(),
            kind: ProviderKind::Mock,
            label: "mock/demo".into(),
            thinking: None,
            sampling: SamplingProfiles::default(),
            window: 32_768,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        }
    }

    #[tokio::test]
    async fn the_local_route_pins_each_request_to_a_slot_of_a_server_of_several() {
        use low_providers::mock::MockReply;
        async fn ask(p: &Slotted, key: &str) {
            let mut req = ChatRequest::simple("m", vec![]);
            req.cache_key = Some(key.into());
            let s = p.stream(req, CancellationToken::new()).await.unwrap();
            let _: Vec<_> = futures_util::StreamExt::collect(s).await;
        }
        let tool = || MockReply::tool("t", "read", serde_json::json!({}));
        let mock = Arc::new(MockProvider::new([
            MockReply::text("one slot"),
            MockReply::text("parent"),
            tool(),
            tool(),
            MockReply::text("agent-a is done"),
            MockReply::text("agent-c"),
        ]));
        let p = Slotted::new(mock.clone(), "wiring-slotted-model");
        let sent = |i: usize| mock.requests.lock().unwrap()[i].extra.clone();

        // One slot (a server LOW does not know): the request is as before.
        ask(&p, "parent").await;
        assert!(sent(0).is_empty(), "{:?}", sent(0));

        crate::local::note_slots("wiring-slotted-model", 3);
        ask(&p, "parent").await;
        ask(&p, "agent-a").await;
        ask(&p, "agent-b").await;
        let slot = |i: usize| sent(i)["id_slot"].as_u64();
        assert_eq!((slot(1), slot(2), slot(3)), (Some(0), Some(1), Some(2)));
        assert_eq!(sent(1)["parallel_tool_calls"], serde_json::json!(true));
        // Each keeps its slot while it asks for tools.
        ask(&p, "agent-a").await;
        assert_eq!(slot(4), Some(1));
        // "agent-a" answered without asking for a tool: its slot is the next sub-agent's.
        ask(&p, "agent-c").await;
        assert_eq!(slot(5), Some(1));
        crate::local::forget_slots("wiring-slotted-model");
    }

    #[tokio::test]
    async fn a_chatgpt_model_needs_a_sign_in_and_takes_its_window_from_the_plan() {
        use crate::auth::fake::FakeOpenAi;
        use crate::secrets::MemoryKeyStore;
        let home = std::env::temp_dir().join(format!("low-wiring-chatgpt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let keys = Keys::with_store(&paths, Some(Arc::new(MemoryKeyStore::new())));
        let fake = FakeOpenAi::start().await;
        let ep = fake.endpoints();
        let mut cfg = Config::default();
        let req = |m: &str| ModelRequest {
            model: Some(m.into()),
            ..ModelRequest::default()
        };
        let resolve = async |cfg: &Config, m: &str| {
            resolve_in(&req(m), cfg, &paths, &|_| {}, &keys, &ep).await
        };

        let e = resolve(&cfg, "chatgpt/gpt-6.2-sol")
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("low auth login chatgpt"), "{e}");
        assert!(fake.requests().is_empty(), "no network before signing in");

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let on = move |p: crate::auth::chatgpt::LoginProgress| {
            if let crate::auth::chatgpt::LoginProgress::OpenUrl(u) = p {
                let _ = tx.send(u);
            }
        };
        let opts = crate::auth::chatgpt::LoginOptions::default();
        let browser = async {
            let url = rx.recv().await.unwrap();
            fake.browse(&url).await.unwrap();
        };
        let cancel = low_providers::CancellationToken::new();
        let (signed, ()) = tokio::join!(
            crate::auth::chatgpt::login(&keys, &paths, &ep, opts, &on, cancel),
            browser
        );
        signed.unwrap();

        let t = resolve(&cfg, "chatgpt/gpt-6.1-sol").await.unwrap();
        assert_eq!(t.kind, ProviderKind::OpenAiResponses);
        assert_eq!(t.label, "chatgpt/gpt-6.1-sol");
        assert_eq!(t.window, 200_000, "from the plan's catalog");
        assert!(t.pricing.is_none());
        let t = resolve(&cfg, "chatgpt").await.unwrap();
        assert_eq!(t.model, "gpt-6.2-sol", "the first listed model");
        assert_eq!(t.window, 400_000);
        let t = resolve(&cfg, "chatgpt/unlisted").await.unwrap();
        assert_eq!(t.window, 128_000);

        // The list as it was last read answers without the network, and `window_later`
        // asks nothing for a window it does not name.
        let seen = fake.requests_to("/v1/models").len();
        let t = resolve(&cfg, "chatgpt/gpt-6.2-sol").await.unwrap();
        assert_eq!(t.window, 400_000);
        let later = ModelRequest {
            window_later: true,
            ..req("chatgpt/unlisted")
        };
        let t = resolve_in(&later, &cfg, &paths, &|_| {}, &keys, &ep)
            .await
            .unwrap();
        assert_eq!(t.window, 128_000, "provisional");
        assert_eq!(fake.requests_to("/v1/models").len(), seen);
        assert_eq!(
            chatgpt_window(&cfg, &keys, &ep, "chatgpt", "gpt-6.1-sol").await,
            Some(200_000)
        );
        assert_eq!(fake.requests_to("/v1/models").len(), seen);

        // A window from the config wins, without asking the catalog.
        let seen = fake.requests_to("/v1/models").len();
        let pc: ProviderConfig = toml::from_str(
            "type = \"chatgpt\"\nbase_url = \"https://elsewhere.example/v1\"\n\
             models = [{ id = \"gpt-6.1-sol\", context_window = 64000 }]",
        )
        .unwrap();
        cfg.providers.insert("chatgpt".into(), pc);
        let t = resolve(&cfg, "chatgpt/gpt-6.1-sol").await.unwrap();
        assert_eq!(t.window, 64_000);
        assert_eq!(fake.requests_to("/v1/models").len(), seen);

        // Another slot is its own sign-in.
        let pc: ProviderConfig = toml::from_str("type = \"chatgpt\"").unwrap();
        cfg.providers.insert("chatgpt-work".into(), pc);
        let e = resolve(&cfg, "chatgpt-work")
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("low auth login chatgpt-work"), "{e}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_profile_s_default_mode_comes_before_the_config_s_and_after_the_flag() {
        let home = std::env::temp_dir().join(format!("low-wiring-profile-{}", fastrand::u32(..)));
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::from_env(
            |k| (k == "LOW_HOME").then(|| home.join("low")),
            Some(home.clone()),
        );
        let profiles = crate::profiles::dir(&paths);
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(profiles.join("careful.toml"), "default_mode = \"plan\"\n").unwrap();
        let cfg = Config::default();
        let careful = SessionOptions {
            profile: Some("careful".into()),
            ..SessionOptions::new(dir.clone())
        };
        let ec = engine_config(&careful, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::Plan, "its own mode");
        assert_eq!(ec.profile.id(), "careful");
        let asked = SessionOptions {
            mode: Some(PermissionMode::AcceptEdits),
            ..careful
        };
        let ec = engine_config(&asked, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::AcceptEdits, "the flag wins");
        // Research of earlier versions is the one built-in, in the user's mode.
        let research = SessionOptions {
            profile: Some("research".into()),
            ..SessionOptions::new(dir.clone())
        };
        let ec = engine_config(&research, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.profile, crate::profiles::ProfileSpec::default());
        assert_eq!(ec.mode, cfg.permissions.default_mode);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn an_earlier_built_in_id_anywhere_is_the_one_built_in() {
        let home = std::env::temp_dir().join(format!("low-wiring-legacy-{}", fastrand::u32(..)));
        let paths = Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let builtin = crate::profiles::ProfileSpec::default();
        let mut cfg = Config::default();
        for id in ["code", "general", "research"] {
            // Asked for (`--profile`), a resumed log's, and `[profiles] default`.
            assert_eq!(session_profile(Some(id), None, &cfg, &paths), builtin);
            assert_eq!(session_profile(None, Some(id), &cfg, &paths), builtin);
            cfg.profiles.default = id.into();
            assert_eq!(session_profile(None, None, &cfg, &paths), builtin);
        }
        // A config that names a profile that is gone falls back to it too.
        cfg.profiles.default = "gone".into();
        assert_eq!(session_profile(None, None, &cfg, &paths), builtin);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn allow_all_needs_its_confirmation_and_headless_needs_the_flag() {
        let home = std::env::temp_dir().join(format!("low-wiring-allow-{}", fastrand::u32(..)));
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::from_env(
            |k| (k == "LOW_HOME").then(|| home.join("low")),
            Some(home.clone()),
        );
        let cfg = Config::default();
        let opts = SessionOptions {
            mode: Some(PermissionMode::AllowAll),
            ..SessionOptions::new(dir.clone())
        };
        let e = engine_config(&opts, &cfg, &paths, &mock_target(), None)
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("confirmation"), "{e}");
        // Confirmed in the project: the terminal may start in it, a headless run not.
        crate::acks::Acks::load(&paths).ack(&dir).unwrap();
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::AllowAll);
        assert!(ec.allow_all_acked.get());
        let headless = SessionOptions {
            headless: true,
            ..opts.clone()
        };
        let e = engine_config(&headless, &cfg, &paths, &mock_target(), None)
            .err()
            .unwrap()
            .to_string();
        assert!(e.contains("--dangerously-allow-all"), "{e}");
        // The flag is enough anywhere, and implies --dangerously-auto.
        crate::acks::Acks::load(&paths).forget_all().unwrap();
        let flagged = SessionOptions {
            allow_all: true,
            ..headless
        };
        let ec = engine_config(&flagged, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::AllowAll);
        assert!(ec.allow_all_acked.get() && ec.auto_allowed);
        // A flag the host shares wins over the file.
        let shared = crate::acks::Acked::new(true);
        let hosted = SessionOptions {
            allow_all_acked: Some(shared.clone()),
            ..SessionOptions::new(dir.clone())
        };
        let ec = engine_config(&hosted, &cfg, &paths, &mock_target(), None).unwrap();
        shared.set(false);
        assert!(!ec.allow_all_acked.get(), "one flag");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// `default_mode = "allow-all"` holds in a folder where Allow everything was
    /// confirmed, and for a headless run only with the flag; elsewhere the chat starts in
    /// Ask. A resumed chat follows the same rule.
    #[test]
    fn a_default_of_allow_everything_holds_only_where_it_was_confirmed() {
        let home = std::env::temp_dir().join(format!("low-wiring-default-{}", fastrand::u32(..)));
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let paths = Paths::from_env(
            |k| (k == "LOW_HOME").then(|| home.join("low")),
            Some(home.clone()),
        );
        let mut cfg = Config::default();
        cfg.permissions.default_mode = PermissionMode::AllowAll;
        let opts = SessionOptions::new(dir.clone());
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::Ask, "not confirmed here");
        crate::acks::Acks::load(&paths).ack(&dir).unwrap();
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::AllowAll, "confirmed here");
        let headless = SessionOptions {
            headless: true,
            ..opts.clone()
        };
        let ec = engine_config(&headless, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.mode, PermissionMode::Ask, "headless without the flag");
        // Another folder of the same config is not confirmed.
        let other = home.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let ec = engine_config(
            &SessionOptions::new(other),
            &cfg,
            &paths,
            &mock_target(),
            None,
        )
        .unwrap();
        assert_eq!(ec.mode, PermissionMode::Ask);
        // A mode asked for on the command line is not a default: it still needs it.
        crate::acks::Acks::load(&paths).forget_all().unwrap();
        let asked = SessionOptions {
            mode: Some(PermissionMode::AllowAll),
            ..opts
        };
        assert!(engine_config(&asked, &cfg, &paths, &mock_target(), None).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_output_budget_is_the_routes_unless_one_is_asked_for() {
        assert_eq!(
            default_output(ProviderKind::Anthropic, "claude-opus-5-5"),
            32_000
        );
        for (kind, model) in [
            (ProviderKind::Anthropic, "some-other-model"),
            (ProviderKind::OpenAiCompat, "claude-opus-5-5"),
            (ProviderKind::OpenAi, "gpt-6"),
            (ProviderKind::LlamaServer, "qwen"),
        ] {
            assert_eq!(default_output(kind, model), 8_192, "{kind:?} {model}");
        }
        let paths = Paths::from_env(|_| None, Some(PathBuf::from("/nowhere")));
        let cfg = Config::default();
        let opts = SessionOptions::new(PathBuf::from("/p"));
        assert_eq!((opts.max_output, opts.max_steps), (None, None));
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(
            (ec.max_output, ec.max_steps),
            (0, 0),
            "decided by the engine"
        );
        let opts = SessionOptions {
            max_output: Some(4_000),
            max_steps: Some(7),
            ..opts
        };
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!((ec.max_output, ec.max_steps), (4_000, 7));
    }

    #[test]
    fn the_default_effort_applies_unless_one_is_asked_for() {
        let paths = Paths::from_env(|_| None, Some(PathBuf::from("/nowhere")));
        let mut cfg = Config::default();
        let opts = SessionOptions::new(PathBuf::from("/p"));
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.reasoning, None, "the model decides");
        cfg.default_effort = Some(ReasoningLevel::High);
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.reasoning, Some(ReasoningLevel::High));
        let opts = SessionOptions {
            reasoning: Some(ReasoningLevel::Low),
            ..opts
        };
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.reasoning, Some(ReasoningLevel::Low), "--effort wins");
    }

    #[test]
    fn a_projects_add_dirs_widen_the_edit_guard_but_never_the_sandbox() {
        let home = std::env::temp_dir().join(format!("low-wiring-dirs-{}", fastrand::u32(..)));
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(
            dir.join(".low/settings.toml"),
            "[permissions]\nadd_dirs = [\"/project/wants/this\"]\n",
        )
        .unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = Config::default();
        cfg.permissions.add_dirs.push("/mine".into());
        let mut opts = SessionOptions::new(dir.clone());
        opts.trusted = Some(true);
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        let guard = &ec.config.permissions.add_dirs;
        assert!(guard.contains(&"/mine".into()) && guard.contains(&"/project/wants/this".into()));
        assert_eq!(ec.sandbox_roots, vec![std::path::PathBuf::from("/mine")]);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_projects_own_rules_apply_only_when_it_is_trusted() {
        let home = std::env::temp_dir().join(format!("low-wiring-trust-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(
            dir.join(".low/settings.toml"),
            "[permissions]\nallow = [\"bash(make*)\"]\nask = [\"bash(git *)\"]\ndeny = [\"bash(git push*)\"]\n",
        )
        .unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = Config::default();
        cfg.permissions.allow.push("bash(cargo test*)".into());
        let build = |opts: &SessionOptions| engine_config(opts, &cfg, &paths, &mock_target(), None);
        let rules = |ec: &EngineConfig| {
            let p = &ec.config.permissions;
            (p.allow.clone(), p.ask.clone(), p.deny.clone())
        };

        // Told by the caller (the app's host).
        let mut opts = SessionOptions::new(dir.clone());
        opts.trusted = Some(false);
        let ec = build(&opts).unwrap();
        assert!(!ec.trusted);
        let mine: (Vec<String>, Vec<String>, Vec<String>) =
            (vec!["bash(cargo test*)".into()], Vec::new(), Vec::new());
        assert_eq!(rules(&ec), mine);
        opts.trusted = Some(true);
        opts.allow = vec!["bash(ls*)".into()];
        let ec = build(&opts).unwrap();
        assert!(ec.trusted);
        assert_eq!(
            rules(&ec),
            (
                vec![
                    "bash(cargo test*)".to_string(),
                    "bash(make*)".into(),
                    "bash(ls*)".into()
                ],
                vec!["bash(git *)".to_string()],
                vec!["bash(git push*)".to_string()]
            )
        );

        // Not told (the terminal): `trust.toml` decides, and an undecided folder is not
        // trusted.
        let opts = SessionOptions::new(dir.clone());
        assert!(!build(&opts).unwrap().trusted);
        let mut projects = crate::project::Projects::load(&paths);
        let p = projects.add(&dir).unwrap();
        let trust = |on| low_types::ProjectFlags {
            trusted: Some(on),
            ..Default::default()
        };
        projects.update(&p.id, &trust(true)).unwrap();
        projects.save().unwrap();
        let ec = build(&opts).unwrap();
        assert!(ec.trusted);
        assert!(
            ec.config
                .permissions
                .deny
                .contains(&"bash(git push*)".into())
        );

        // A trusted project whose file does not parse does not start, and says which file.
        std::fs::write(dir.join(".low/settings.toml"), "[permissions\n").unwrap();
        let e = build(&opts).err().unwrap().to_string();
        assert!(e.contains("settings.toml"), "{e}");
        projects.update(&p.id, &trust(false)).unwrap();
        projects.save().unwrap();
        assert_eq!(rules(&build(&opts).unwrap()), mine, "not read at all");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn five_layers_from_defaults_to_flags() {
        let home = std::env::temp_dir().join(format!("low-wiring-layers-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(
            dir.join(".low/settings.toml"),
            "default_effort = \"medium\"\n[permissions]\nallow = [\"bash(make*)\"]\ndefault_mode = \"accept-edits\"\n[context]\nwarn_pct = 60\n",
        )
        .unwrap();
        std::fs::write(
            dir.join(".low/settings.local.toml"),
            "default_effort = \"high\"\n[permissions]\ndeny = [\"bash(make install*)\"]\n",
        )
        .unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = Config {
            default_effort: Some(ReasoningLevel::Low),
            ..Default::default()
        };
        cfg.permissions.allow.push("bash(cargo test*)".into());
        cfg.context.warn_pct = 50;
        cfg.context.compact_pct_cloud = 75;
        let mut opts = SessionOptions::new(dir.clone());
        opts.trusted = Some(true);
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        let p = &ec.config.permissions;
        assert_eq!(p.allow, ["bash(cargo test*)", "bash(make*)"]);
        assert_eq!(p.deny, ["bash(make install*)"]);
        assert_eq!(ec.mode, PermissionMode::AcceptEdits, "the project's");
        assert_eq!(
            ec.reasoning,
            Some(ReasoningLevel::High),
            "local over project"
        );
        assert_eq!(ec.config.context.warn_pct, 60, "project over user");
        assert_eq!(ec.config.context.compact_pct_cloud, 75, "user over default");
        assert_eq!(ec.config.context.compact_pct_local, 90, "the default");

        // Flags win over every file.
        opts.reasoning = Some(ReasoningLevel::Off);
        opts.mode = Some(PermissionMode::Plan);
        opts.allow = vec!["bash(ls*)".into(), "bash(make*)".into()];
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.reasoning, Some(ReasoningLevel::Off));
        assert_eq!(ec.mode, PermissionMode::Plan);
        assert_eq!(
            ec.config.permissions.allow,
            ["bash(cargo test*)", "bash(make*)", "bash(ls*)"]
        );
        // Rules add up, and deny still wins over allow whatever layer each came from: the
        // local file's deny beats the project's and the flags' allow.
        use crate::permissions::{Permissions, Verdict};
        let perms = Permissions::new(
            &ec.config.permissions,
            PermissionMode::Ask,
            &dir,
            crate::permissions::AutoBasis::None,
        );
        let bash = |c: &str| perms.check(&crate::tools::Bash, &serde_json::json!({"command": c}));
        assert_eq!(bash("make test"), Verdict::Allow);
        assert_eq!(bash("cargo test -q"), Verdict::Allow);
        assert!(matches!(bash("make install"), Verdict::Deny { .. }));

        // Untrusted: neither project file counts.
        opts.trusted = Some(false);
        opts.reasoning = None;
        opts.mode = None;
        let ec = engine_config(&opts, &cfg, &paths, &mock_target(), None).unwrap();
        assert_eq!(ec.reasoning, Some(ReasoningLevel::Low));
        assert_eq!(ec.mode, PermissionMode::Ask);
        assert!(ec.config.permissions.deny.is_empty());
        assert_eq!(ec.config.context.warn_pct, 50);
        let _ = std::fs::remove_dir_all(&home);
    }
}
