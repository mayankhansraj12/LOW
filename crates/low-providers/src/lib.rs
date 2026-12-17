//! Model providers for LOW.
//!
//! Every backend implements [`Provider`] and emits the normalised
//! [`low_types::StreamEvent`] sequence, so the engine never sees wire formats.

pub mod anthropic;
pub mod auth;
pub mod efforts;
pub mod http;
pub mod mock;
pub mod openai_chat;
pub mod responses;
pub mod sse;
pub mod tokens;

use async_trait::async_trait;
use futures_util::Stream;
use low_types::{
    CachePlan, Message, ModelInfo, ProviderKind, ReasoningConfig, Sampling, StreamEvent,
    ThinkingDisplay, ToolSpec,
};
use std::pin::Pin;
use std::sync::Arc;
pub use tokio_util::sync::CancellationToken;

pub type EventStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, ProviderError>> + Send>>;

/// One model request. Built by the context engine as a pure function of session state,
/// so identical state always produces byte-identical requests (prefix-cache friendly).
#[derive(Clone, Debug)]
pub struct ChatRequest {
    pub model: String,
    /// The whole system prompt: [`join_system`] of [`ChatRequest::system_parts`], for
    /// providers that take one string. Set both with [`ChatRequest::set_system`].
    pub system: Arc<str>,
    /// The system prompt in its two cached parts (plan-frontier 3.4.1). `[0]`, block A: the
    /// profile's base prompt, the same across projects, sessions and days (Anthropic
    /// breakpoint BP1, `cache.stable_ttl`). `[1]`, block B: the environment line, extra,
    /// the skills index and memory (BP2, `cache.stable_ttl`); it changes with the project,
    /// the day and a memory reload. Either may be empty. Read them with
    /// [`ChatRequest::system_blocks`], which falls back to `system` alone when a caller set
    /// only that.
    pub system_parts: [Arc<str>; 2],
    pub tools: Arc<[ToolSpec]>,
    pub messages: Arc<[Message]>,
    pub max_output: u32,
    pub sampling: Option<Sampling>,
    pub reasoning: ReasoningConfig,
    /// Send earlier reasoning back to the model. Local policy defaults to `false`.
    pub echo_reasoning: bool,
    /// Extra top-level request fields (e.g. llama.cpp `chat_template_kwargs`).
    pub extra: serde_json::Map<String, serde_json::Value>,
    /// A stable key for provider-side prompt caching: the same on every request of a
    /// session, different across sessions, and never anything that identifies the user
    /// (see [`cache_key`]). Sent only to providers known to accept one (OpenAI's
    /// `prompt_cache_key`); `None` sends nothing.
    pub cache_key: Option<String>,
    /// What the model's reasoning blocks bring back (`[ui] reasoning`, frozen per epoch:
    /// a change of the thinking configuration can make the provider read the whole prompt
    /// again). See [`ThinkingDisplay`] for each provider's rendering.
    pub thinking_display: ThinkingDisplay,
    /// How long the provider keeps the stable prefix and the tail (`[cache]`). Providers
    /// with explicit breakpoints place them as [`CachePlan`] says; others ignore it.
    pub cache: CachePlan,
    /// The provider's own tools to offer beside `tools` (web search), fixed for the epoch:
    /// a change of the tool list invalidates cached and thinking state. Empty sends
    /// nothing, so a request without them is byte-for-byte as before.
    pub server_tools: Arc<[ServerTool]>,
}

/// A tool the provider runs itself. Its blocks come back as
/// [`low_types::ContentBlock::Opaque`]
/// and replay unchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerTool {
    /// Anthropic's `web_search` server tool; OpenAI Responses' built-in `web_search`.
    WebSearch { max_uses: Option<u32> },
}

/// Optional request fields a provider refused, remembered per provider instance id, model
/// and field across processes (`low_core::refusals::FileRefusals` over
/// `<state>/refusals.toml`), so an update or a new process asks once more only when LOW's
/// version changed. The default remembers nothing.
pub trait Refusals: Send + Sync {
    /// The fields `provider` refused for `model`.
    fn load(&self, provider: &str, model: &str) -> Vec<String> {
        let _ = (provider, model);
        Vec::new()
    }

    /// `provider` refused `field` for `model`.
    fn remember(&self, provider: &str, model: &str, field: &str) {
        let _ = (provider, model, field);
    }
}

/// Remembers nothing: what the providers used before the store existed.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRefusals;

impl Refusals for NoRefusals {}

/// The system prompt as one string: block A, a blank line, block B; an empty part and its
/// blank line left out.
pub fn join_system(a: &str, b: &str) -> Arc<str> {
    match (a.is_empty(), b.is_empty()) {
        (_, true) => Arc::from(a),
        (true, false) => Arc::from(b),
        (false, false) => Arc::from(format!("{a}\n\n{b}")),
    }
}

impl ChatRequest {
    /// Set the system prompt from its two parts; `system` becomes their join.
    pub fn set_system(&mut self, a: impl Into<Arc<str>>, b: impl Into<Arc<str>>) {
        let (a, b) = (a.into(), b.into());
        self.system = join_system(&a, &b);
        self.system_parts = [a, b];
    }

    /// Blocks A and B as a provider that splits the system prompt sends them: the two
    /// parts when `system` is their join, else `system` alone as block A (a caller that set
    /// only `system`).
    pub fn system_blocks(&self) -> [&str; 2] {
        let [a, b] = &self.system_parts;
        if *join_system(a, b) == *self.system {
            [a, b]
        } else {
            [&self.system, ""]
        }
    }

    pub fn simple(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            server_tools: std::sync::Arc::from([]),
            model: model.into(),
            system: Arc::from(""),
            system_parts: [Arc::from(""), Arc::from("")],
            tools: Arc::from(Vec::new()),
            messages: Arc::from(messages),
            max_output: 4096,
            sampling: None,
            reasoning: ReasoningConfig::default(),
            echo_reasoning: false,
            extra: Default::default(),
            cache_key: None,
            thinking_display: ThinkingDisplay::default(),
            cache: CachePlan::default(),
        }
    }
}

/// The prompt-cache key for a session: `low-` and 16 hex digits of a hash of `seed` (the
/// session id), so it is stable for the session, differs between sessions and carries
/// nothing that names the user or the machine. FNV-1a, so it never changes between builds.
pub fn cache_key(seed: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in seed.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("low-{h:016x}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheKind {
    /// A local KV cache that is reused only for an identical token prefix.
    LocalKv,
    /// Explicit cache breakpoints (Anthropic `cache_control`).
    Explicit,
    /// Automatic prefix caching on the provider side.
    AutoPrefix,
    None,
}

/// What a backend's caching behaviour means for context policy.
#[derive(Clone, Debug)]
pub struct CacheProfile {
    pub kind: CacheKind,
    /// Prompt-reading speed in tokens/s (measured when possible).
    pub read_tps: f32,
    /// Provider rejects edited history.
    pub strict_history: bool,
    /// Hybrid recurrent model: rollback only to server checkpoints.
    pub recurrent: bool,
}

/// Live information a provider can report about the serving side.
#[derive(Clone, Debug, Default)]
pub struct ServerInfo {
    /// Context size actually allocated by the server (llama-server `n_ctx`).
    pub n_ctx: Option<u32>,
    pub model_path: Option<String>,
    pub chat_template: Option<String>,
    pub build: Option<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("cannot reach {url}: {detail}")]
    Connect { url: String, detail: String },
    #[error("HTTP {status}: {body}")]
    Http {
        status: u16,
        body: String,
        retry_after: Option<u64>,
    },
    #[error("authentication failed: {0}")]
    Auth(String),
    /// A sign-in (ChatGPT) is missing, expired or refused; the text is the whole sentence
    /// to show, with the command that fixes it.
    #[error("{0}")]
    SignIn(String),
    #[error("context window exceeded: {0}")]
    ContextOverflow(String),
    #[error("unexpected response: {0}")]
    Decode(String),
    #[error("request cancelled")]
    Cancelled,
    /// The request body is larger than the route takes (the ChatGPT plan route: about
    /// 1 MiB). Reported before sending when the body is known to be too big, or from an
    /// HTTP 413. The engine treats it as a context overflow.
    #[error("the request is {bytes} bytes; this route takes at most {limit}")]
    BodyTooLarge { bytes: u64, limit: u64 },
    #[error("{0}")]
    Other(String),
}

impl ProviderError {
    /// Whether retrying the same request may succeed.
    pub fn retryable(&self) -> bool {
        match self {
            ProviderError::Connect { .. } => true,
            ProviderError::Http { status, .. } => *status == 429 || *status >= 500,
            _ => false,
        }
    }

    pub fn retry_after_secs(&self) -> Option<u64> {
        match self {
            ProviderError::Http { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

#[async_trait]
pub trait Provider: Send + Sync {
    /// Configured provider id, e.g. `local` or `anthropic`.
    fn id(&self) -> &str;
    fn kind(&self) -> ProviderKind;
    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError>;
    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError>;
    /// Exact prompt token count for a request, when the backend can tell us cheaply.
    async fn count_tokens(&self, _req: &ChatRequest) -> Result<Option<u32>, ProviderError> {
        Ok(None)
    }
    /// Live server information (local backends).
    async fn server_info(&self) -> Result<ServerInfo, ProviderError> {
        Ok(ServerInfo::default())
    }
    fn cache_profile(&self) -> CacheProfile;
    /// The effort levels `model` takes, lowest first, as the provider's model list last
    /// named them; `None` when it has not said.
    fn efforts(&self, model: &str) -> Option<Vec<low_types::ReasoningLevel>> {
        let _ = model;
        None
    }
    /// What `model` takes of attached files (plan-attachments 4.2), given what is known of
    /// its capabilities. The default takes text only.
    fn input_limits(
        &self,
        model: &str,
        caps: Option<&low_types::Capabilities>,
    ) -> low_types::InputLimits {
        let _ = (model, caps);
        low_types::InputLimits::text_only()
    }
}

/// Collect a stream into the final assistant message (used by headless mode and tests).
pub async fn collect(
    mut stream: EventStream,
) -> Result<
    (
        Message,
        low_types::StopReason,
        low_types::Usage,
        Option<low_types::Timings>,
    ),
    ProviderError,
> {
    use futures_util::StreamExt;
    let mut blocks: Vec<(u32, low_types::ContentBlock)> = Vec::new();
    while let Some(ev) = stream.next().await {
        match ev? {
            StreamEvent::BlockStop { index, block } => blocks.push((index, block)),
            StreamEvent::Finished {
                stop,
                usage,
                timings,
                ..
            } => {
                blocks.sort_by_key(|(i, _)| *i);
                let msg = Message::new(
                    low_types::Role::Assistant,
                    blocks.into_iter().map(|(_, b)| b).collect(),
                );
                return Ok((msg, stop, usage, timings));
            }
            _ => {}
        }
    }
    Err(ProviderError::Decode(
        "stream ended without a finish event".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_prompt_is_the_join_of_its_parts() {
        let mut r = ChatRequest::simple("m", Vec::new());
        r.set_system("You are LOW.", "Working in /p.");
        assert_eq!(&*r.system, "You are LOW.\n\nWorking in /p.");
        assert_eq!(r.system_blocks(), ["You are LOW.", "Working in /p."]);
        r.set_system("A", "");
        assert_eq!((&*r.system, r.system_blocks()), ("A", ["A", ""]));
        r.set_system("", "B");
        assert_eq!(&*r.system, "B");
        // A caller that set only `system`: it is block A.
        r.system = Arc::from("Only this.");
        assert_eq!(r.system_blocks(), ["Only this.", ""]);
    }
}

/// zstd for request bodies the route takes compressed (`content-encoding: zstd`; the
/// ChatGPT plan route, L-01). PROV decides when to use it; bodies under the threshold are
/// sent as they are.
pub mod body {
    /// A body compressed at zstd's fastest level, as one frame.
    pub fn zstd(body: &[u8]) -> Vec<u8> {
        ruzstd::encoding::compress_to_vec(body, ruzstd::encoding::CompressionLevel::Fastest)
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn a_body_compresses_and_decodes_to_the_same_bytes() {
            let body =
                br#"{"input":[{"role":"user","content":"hello hello hello hello"}]}"#.repeat(64);
            let packed = super::zstd(&body);
            assert!(
                packed.len() < body.len() / 4,
                "{} of {}",
                packed.len(),
                body.len()
            );
            let mut out = Vec::new();
            let mut dec = ruzstd::decoding::StreamingDecoder::new(packed.as_slice()).unwrap();
            std::io::Read::read_to_end(&mut dec, &mut out).unwrap();
            assert_eq!(out, body);
        }
    }
}
