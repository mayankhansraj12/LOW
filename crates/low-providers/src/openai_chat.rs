//! OpenAI-compatible Chat Completions adapter.
//!
//! One adapter serves llama.cpp `llama-server` (and forks), Ollama, LM Studio, OpenRouter,
//! Groq and OpenAI itself. Differences are captured by [`Dialect`], probed once.
//!
//! Caching: llama-server is asked to keep its KV cache (`cache_prompt`); OpenAI caches
//! prefixes itself and is sent the session's `prompt_cache_key` (dropped for good the
//! first time it is refused); OpenRouter's `anthropic/*` models get Anthropic's
//! `cache_control` ([`openrouter_anthropic`]). Other servers get none of these, since
//! they may reject them. Google models on OpenRouter cache implicitly (Gemini 2.5 and
//! later) and are sent no breakpoint: OpenRouter uses only the last one, and each write
//! is billed.

use crate::efforts::Efforts;
use crate::http::{self, Secret};
use crate::sse::SseParser;
use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
    ServerInfo,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{
    BlockKind, ContentBlock, Control, Message, ModelInfo, ProviderKind, ProviderNote,
    ReasoningLevel, Role, StopReason, StreamEvent, Timings, Usage, result_text,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    LlamaServer,
    Ollama,
    OpenAi,
    OpenRouter,
    /// Venice AI: OpenAI's Chat Completions with `venice_parameters`, `reasoning_content`
    /// and automatic prompt caching. It refuses top-level fields it does not know.
    Venice,
    Generic,
}

impl Dialect {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.to_ascii_lowercase().as_str() {
            "llama" | "llama-server" | "llama.cpp" | "llamacpp" => Dialect::LlamaServer,
            "ollama" => Dialect::Ollama,
            "openai" => Dialect::OpenAi,
            "openrouter" => Dialect::OpenRouter,
            "venice" => Dialect::Venice,
            "generic" | "openai-compatible" | "compat" => Dialect::Generic,
            _ => return None,
        })
    }

    pub fn kind(self) -> ProviderKind {
        match self {
            Dialect::LlamaServer => ProviderKind::LlamaServer,
            Dialect::Ollama => ProviderKind::Ollama,
            Dialect::OpenAi => ProviderKind::OpenAi,
            Dialect::OpenRouter | Dialect::Venice | Dialect::Generic => ProviderKind::OpenAiCompat,
        }
    }

    /// Whether the server takes OpenAI's `prompt_cache_key`. Opt-in: OpenAI's own API and
    /// Venice, which routes by it; other servers may refuse a field they do not know.
    pub fn sends_cache_key(self) -> bool {
        matches!(self, Dialect::OpenAi | Dialect::Venice)
    }

    fn guess_from_url(url: &str) -> Option<Self> {
        if url.contains("api.openai.com") {
            Some(Dialect::OpenAi)
        } else if url.contains("openrouter.ai") {
            Some(Dialect::OpenRouter)
        } else if url.contains("api.venice.ai") {
            Some(Dialect::Venice)
        } else {
            None
        }
    }
}

pub struct OpenAiCompat {
    id: String,
    base_url: String,
    api_key: Option<Secret>,
    http: reqwest::Client,
    dialect: Dialect,
    recurrent: bool,
    read_tps: Arc<Mutex<f32>>,
    /// Extra headers sent with every request (from `[providers.<id>.headers]`).
    headers: Vec<(String, String)>,
    /// The server refused `prompt_cache_key`; it is left out from then on.
    cache_key_refused: AtomicBool,
    /// The effort levels each model takes, as the last model list named them (Venice's
    /// `reasoningEffortOptions`); a model it did not name gets the dialect's own.
    efforts: Mutex<BTreeMap<String, Efforts>>,
}

/// The field OpenAI's prompt-cache routing key travels in.
const CACHE_KEY_FIELD: &str = "prompt_cache_key";

/// Whether an error answer refuses `prompt_cache_key` (by `error.param`, or by naming it
/// in the message as an unknown or unsupported argument).
fn refuses_cache_key(status: u16, body: &str) -> bool {
    if status != 400 {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    let field = |p: &str| v.pointer(p).and_then(Value::as_str).unwrap_or("");
    field("/error/param") == CACHE_KEY_FIELD || field("/error/message").contains(CACHE_KEY_FIELD)
}

/// Normalise a base URL: trim the trailing slash and add `/v1` when no path was given.
pub fn normalize_base_url(url: &str) -> String {
    let url = url.trim().trim_end_matches('/');
    let after_scheme = url.split_once("://").map(|(_, r)| r).unwrap_or(url);
    if after_scheme.contains('/') {
        url.to_string()
    } else {
        format!("{url}/v1")
    }
}

impl OpenAiCompat {
    pub fn new(
        id: impl Into<String>,
        base_url: &str,
        api_key: Option<Secret>,
        dialect: Dialect,
    ) -> Self {
        Self {
            id: id.into(),
            base_url: normalize_base_url(base_url),
            api_key: api_key.filter(|k| !k.is_empty()),
            http: http::client(Duration::from_secs(10)),
            dialect,
            recurrent: false,
            read_tps: Arc::new(Mutex::new(match dialect {
                Dialect::LlamaServer | Dialect::Ollama => 100.0,
                _ => 20_000.0,
            })),
            headers: Vec::new(),
            cache_key_refused: AtomicBool::new(false),
            efforts: Mutex::new(BTreeMap::new()),
        }
    }

    /// Send these headers with every request (e.g. an organisation or routing header).
    pub fn set_headers(&mut self, headers: impl IntoIterator<Item = (String, String)>) {
        self.headers = headers.into_iter().collect();
    }

    /// Build a provider, probing the server to find its dialect.
    pub async fn detect(id: impl Into<String>, base_url: &str, api_key: Option<Secret>) -> Self {
        let mut p = Self::new(id, base_url, api_key, Dialect::Generic);
        if let Some(d) = Dialect::guess_from_url(&p.base_url) {
            p.dialect = d;
        } else if p.get_json(&format!("{}/props", p.root())).await.is_ok() {
            p.dialect = Dialect::LlamaServer;
        } else if p
            .get_json(&format!("{}/api/version", p.root()))
            .await
            .is_ok()
        {
            p.dialect = Dialect::Ollama;
        }
        if matches!(p.dialect, Dialect::LlamaServer | Dialect::Ollama) {
            *p.read_tps.lock().unwrap() = 100.0;
        }
        p
    }

    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Mark the served model as hybrid-recurrent (affects rollback/caching policy).
    pub fn set_recurrent(&mut self, recurrent: bool) {
        self.recurrent = recurrent;
    }

    /// Seed the measured prompt-reading speed (e.g. from `low local bench`).
    pub fn set_read_tps(&self, tps: f32) {
        if tps.is_finite() && tps > 0.0 {
            *self.read_tps.lock().unwrap() = tps;
        }
    }

    /// Server root without the `/v1` suffix (llama-server's native endpoints live here).
    pub fn root(&self) -> String {
        self.base_url
            .strip_suffix("/v1")
            .unwrap_or(&self.base_url)
            .to_string()
    }

    fn auth(&self, rb: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let rb = self
            .headers
            .iter()
            .fold(rb, |rb, (k, v)| rb.header(k.as_str(), v.as_str()));
        match &self.api_key {
            Some(k) => rb.bearer_auth(k.expose()),
            None => rb,
        }
    }

    async fn get_json(&self, url: &str) -> Result<Value, ProviderError> {
        let resp = self
            .auth(self.http.get(url))
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|e| connect_err(url, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(resp).await);
        }
        resp.json()
            .await
            .map_err(|e| ProviderError::Decode(e.to_string()))
    }

    async fn post_json(&self, url: &str, body: &Value) -> Result<Value, ProviderError> {
        let resp = self
            .auth(self.http.post(url))
            .json(body)
            .timeout(Duration::from_secs(60))
            .send()
            .await
            .map_err(|e| connect_err(url, e))?;
        if !resp.status().is_success() {
            return Err(error_from_response(resp).await);
        }
        resp.json()
            .await
            .map_err(|e| ProviderError::Decode(e.to_string()))
    }
}

fn connect_err(url: &str, e: reqwest::Error) -> ProviderError {
    ProviderError::Connect {
        url: url.to_string(),
        detail: e.to_string(),
    }
}

async fn error_from_response(resp: reqwest::Response) -> ProviderError {
    let status = resp.status().as_u16();
    let retry_after = http::retry_after(resp.headers());
    let body = resp.text().await.unwrap_or_default();
    classify_error(status, &body, retry_after)
}

fn classify_error(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
    let lower = body.to_ascii_lowercase();
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.chars().take(500).collect());
    if lower.contains("exceed_context_size")
        || lower.contains("context length")
        || lower.contains("context_length_exceeded")
        || lower.contains("maximum context")
    {
        return ProviderError::ContextOverflow(message);
    }
    match status {
        401 | 403 => ProviderError::Auth(message),
        _ => ProviderError::Http {
            status,
            body: message,
            retry_after,
        },
    }
}

fn effort_word(level: ReasoningLevel) -> &'static str {
    match level {
        ReasoningLevel::Off => "none",
        ReasoningLevel::Low => "low",
        ReasoningLevel::Medium => "medium",
        ReasoningLevel::High | ReasoningLevel::XHigh | ReasoningLevel::Max => "high",
    }
}

/// The effort the latest control message among `messages` sets, if any: what a provider
/// that cannot render control messages sends at the top level instead (a change in place).
pub(crate) fn latest_effort(messages: &[Message]) -> Option<ReasoningLevel> {
    messages
        .iter()
        .rev()
        .find_map(|m| m.control.map(|Control::Effort { level }| level))
}

/// Whether OpenRouter serves `model` from Anthropic, which takes Anthropic's
/// `cache_control`: explicit breakpoints in message content, and one top-level field for
/// automatic caching of the tail (OpenRouter's prompt-caching guide).
pub fn openrouter_anthropic(model: &str) -> bool {
    model.starts_with("anthropic/")
}

/// Build the request body. Pure and deterministic: identical requests serialise to
/// identical bytes (serde_json maps are sorted), which keeps prefix caches warm.
///
/// Control messages are never sent (no Chat Completions server has such an item); the
/// latest effort change among them replaces the top-level effort.
pub fn build_body(req: &ChatRequest, dialect: Dialect) -> Value {
    build_body_for(req, dialect, None)
}

/// [`build_body`] for a model that takes `efforts`, as its provider's model list names
/// them: a level it takes is sent as it is (`xhigh`, `max`), another as the nearest lower
/// one it takes (else its lowest), and `off` it does not take sends no reasoning settings.
/// Without them, the dialect's own levels.
pub fn build_body_for(req: &ChatRequest, dialect: Dialect, efforts: Option<Efforts>) -> Value {
    let cached = dialect == Dialect::OpenRouter && openrouter_anthropic(&req.model);
    let (stable, tail) = crate::anthropic::cache_ttls(req.cache);
    let mut messages: Vec<Value> = Vec::with_capacity(req.messages.len() + 1);
    if cached {
        // Breakpoints on the two system blocks, as Anthropic's own BP1 and BP2.
        let parts: Vec<Value> = req
            .system_blocks()
            .into_iter()
            .filter(|t| !t.is_empty())
            .map(|t| {
                json!({"type": "text", "text": t,
                    "cache_control": crate::anthropic::cache_control(stable)})
            })
            .collect();
        if !parts.is_empty() {
            messages.push(json!({"role": "system", "content": parts}));
        }
    } else if !req.system.is_empty() {
        messages.push(json!({"role": "system", "content": &*req.system}));
    }
    let result_images = matches!(
        dialect,
        Dialect::OpenAi | Dialect::OpenRouter | Dialect::Venice
    );
    // BP4 where Anthropic's markers are mirrored (plan-attachments 5.4).
    let bp4 = if cached {
        crate::anthropic::media_breakpoint(&req.messages)
    } else {
        None
    };
    for (i, m) in req.messages.iter().enumerate() {
        let at = messages.len();
        convert_message(m, req.echo_reasoning, result_images, dialect, &mut messages);
        if bp4 == Some(i)
            && let Some(part) = messages[at..]
                .last_mut()
                .and_then(|v| v.get_mut("content"))
                .and_then(Value::as_array_mut)
                .and_then(|a| a.last_mut())
                .and_then(Value::as_object_mut)
        {
            part.insert(
                "cache_control".into(),
                crate::anthropic::cache_control(stable),
            );
        }
    }
    let level = latest_effort(&req.messages).or(req.reasoning.level);
    let level = match efforts {
        Some(e) => level.and_then(|l| e.fit(l)),
        None => level,
    };

    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert("messages".into(), Value::Array(messages));
    body.insert("stream".into(), json!(true));
    body.insert("stream_options".into(), json!({"include_usage": true}));
    // Venice deprecates `max_tokens` for this name, as OpenAI did.
    let max_key = if matches!(dialect, Dialect::OpenAi | Dialect::Venice) {
        "max_completion_tokens"
    } else {
        "max_tokens"
    };
    body.insert(max_key.into(), json!(req.max_output));

    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.input_schema
                }})
            })
            .collect();
        body.insert("tools".into(), Value::Array(tools));
        if dialect == Dialect::LlamaServer {
            body.insert("parallel_tool_calls".into(), json!(false));
        }
    }

    let reasoning_on_openai = dialect == Dialect::OpenAi && level.is_some();
    if let Some(s) = &req.sampling {
        if !reasoning_on_openai {
            if let Some(v) = s.temperature {
                body.insert("temperature".into(), json!(v));
            }
            if let Some(v) = s.top_p {
                body.insert("top_p".into(), json!(v));
            }
            if let Some(v) = s.presence_penalty {
                body.insert("presence_penalty".into(), json!(v));
            }
        }
        if matches!(
            dialect,
            Dialect::LlamaServer | Dialect::Ollama | Dialect::OpenRouter | Dialect::Venice
        ) {
            if let Some(v) = s.top_k {
                body.insert("top_k".into(), json!(v));
            }
            if let Some(v) = s.min_p {
                body.insert("min_p".into(), json!(v));
            }
        }
    }

    if let Some(level) = level {
        match dialect {
            // Chat Completions cannot combine tools with reasoning on current OpenAI models.
            Dialect::OpenAi if req.tools.is_empty() => {
                body.insert("reasoning_effort".into(), json!(effort_word(level)));
            }
            Dialect::OpenRouter => {
                let r = if level == ReasoningLevel::Off {
                    json!({"enabled": false})
                } else {
                    json!({"effort": effort_word(level)})
                };
                body.insert("reasoning".into(), r);
            }
            // Venice: off through `reasoning.enabled`, as its guide advises; else the flat
            // effort.
            Dialect::Venice => {
                if level == ReasoningLevel::Off {
                    body.insert("reasoning".into(), json!({"enabled": false}));
                } else if efforts.is_some() {
                    body.insert("reasoning_effort".into(), json!(level.as_str()));
                } else {
                    body.insert("reasoning_effort".into(), json!(effort_word(level)));
                }
            }
            // llama-server: chat_template_kwargs arrive via `extra` (the model profile knows
            // the template's keys). Ollama/generic: no portable control.
            _ => {}
        }
    }

    if dialect == Dialect::LlamaServer {
        body.insert("cache_prompt".into(), json!(true));
        body.insert("return_progress".into(), json!(true));
    }
    if dialect == Dialect::Venice {
        // Venice puts its own system prompt before the caller's unless told not to: LOW's
        // instructions alone, and the same bytes every request.
        body.insert(
            "venice_parameters".into(),
            json!({"include_venice_system_prompt": false}),
        );
    }
    if dialect.sends_cache_key()
        && let Some(key) = req.cache_key.as_deref().filter(|k| !k.is_empty())
    {
        body.insert(CACHE_KEY_FIELD.into(), json!(key));
    }
    if cached {
        // BP3: the provider places the tail's breakpoint itself.
        body.insert(
            "cache_control".into(),
            crate::anthropic::cache_control(tail),
        );
    }
    for (k, v) in &req.extra {
        body.insert(k.clone(), v.clone());
    }
    Value::Object(body)
}

/// `result_images`: a tool result's images follow the tool messages as a user message
/// (a `tool` message takes only text). Only where the server is known to take images; a
/// local or unknown server gets the text alone, as before.
///
/// A user message that holds an attached file ([`ContentBlock::Media`]) is rendered part
/// by part in block order (label, file, label, file, the typed text); one without renders
/// exactly as before: its texts joined, then its images.
fn convert_message(
    m: &Message,
    echo_reasoning: bool,
    result_images: bool,
    dialect: Dialect,
    out: &mut Vec<Value>,
) {
    if m.is_control() {
        return;
    }
    match m.role {
        Role::System => out.push(json!({"role": "system", "content": m.text()})),
        Role::User => {
            let ordered = crate::anthropic::has_media(m);
            let mut texts: Vec<&str> = Vec::new();
            let mut images: Vec<(&str, &str)> = Vec::new();
            let mut parts: Vec<Value> = Vec::new();
            let mut from_results: Vec<Value> = Vec::new();
            for b in &m.content {
                match b {
                    ContentBlock::ToolResult {
                        tool_use_id,
                        content,
                        is_error,
                    } => {
                        let mut text = result_text(content);
                        if *is_error && !text.starts_with("Error") {
                            text = format!("Error: {text}");
                        }
                        out.push(
                            json!({"role": "tool", "tool_call_id": tool_use_id, "content": text}),
                        );
                        for p in content {
                            if result_images
                                && let low_types::ResultPart::Image { media_type, data } = p
                            {
                                from_results.push(image_url_part(media_type, data));
                            }
                        }
                    }
                    ContentBlock::Text { text } if ordered => {
                        if !text.is_empty() {
                            parts.push(json!({"type": "text", "text": text}));
                        }
                    }
                    ContentBlock::Image { media_type, data } if ordered => {
                        parts.push(image_url_part(media_type, data))
                    }
                    ContentBlock::Media {
                        media_type,
                        data,
                        name,
                        detail,
                    } => {
                        if let Some(p) =
                            media_part(media_type, data, name.as_deref(), *detail, dialect)
                        {
                            parts.push(p);
                        }
                    }
                    ContentBlock::Text { text } => texts.push(text),
                    ContentBlock::Image { media_type, data } => images.push((media_type, data)),
                    _ => {}
                }
            }
            if !from_results.is_empty() {
                out.push(json!({"role": "user", "content": from_results}));
            }
            if ordered {
                if !parts.is_empty() {
                    out.push(json!({"role": "user", "content": parts}));
                }
                return;
            }
            if images.is_empty() {
                if !texts.is_empty() {
                    out.push(json!({"role": "user", "content": texts.join("\n\n")}));
                }
            } else {
                let mut parts: Vec<Value> = texts
                    .iter()
                    .map(|t| json!({"type": "text", "text": t}))
                    .collect();
                for (mt, data) in images {
                    parts.push(image_url_part(mt, data));
                }
                out.push(json!({"role": "user", "content": parts}));
            }
        }
        Role::Assistant => {
            let mut obj = Map::new();
            obj.insert("role".into(), json!("assistant"));
            obj.insert("content".into(), json!(m.text()));
            if echo_reasoning {
                let thinking = m.thinking();
                if !thinking.is_empty() {
                    obj.insert("reasoning_content".into(), json!(thinking));
                }
            }
            let calls: Vec<Value> = m
                .content
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::ToolUse {
                        id,
                        name,
                        input,
                        raw,
                    } => {
                        let args = raw
                            .clone()
                            .unwrap_or_else(|| serde_json::to_string(input).unwrap_or_default());
                        Some(json!({"id": id, "type": "function",
                            "function": {"name": name, "arguments": args}}))
                    }
                    _ => None,
                })
                .collect();
            if !calls.is_empty() {
                obj.insert("tool_calls".into(), Value::Array(calls));
            }
            out.push(Value::Object(obj));
        }
    }
}

/// An image as a Chat Completions content part (a `data:` URL).
fn image_url_part(media_type: &str, data: &str) -> Value {
    json!({"type": "image_url", "image_url": {"url": format!("data:{media_type};base64,{data}")}})
}

/// An attached file's bytes ([`ContentBlock::Media`]) as a content part: an image as
/// `image_url` with the `detail` the engine chose; a PDF as a `file` part with its name, on
/// every server but llama-server (which takes no files; the engine sends it text). No
/// `detail` on a file: Chat Completions has none.
///
/// `file_data` is a base64 `data:` URL, as OpenAI's file-inputs guide shows for Responses.
/// The Chat Completions reference calls it "the base64 encoded file data", so which form it
/// wants is not verified (plan-attachments 2.2, R-A3); see the test
/// `todo_r_a3_chat_completions_file_data_is_a_data_url`. The bare form is a one-line change
/// here.
fn media_part(
    media_type: &str,
    data: &str,
    name: Option<&str>,
    detail: Option<low_types::MediaDetail>,
    dialect: Dialect,
) -> Option<Value> {
    if media_type.starts_with("image/") {
        let mut v = image_url_part(media_type, data);
        if let Some(d) = detail {
            v["image_url"]["detail"] = json!(match d {
                low_types::MediaDetail::Low => "low",
                low_types::MediaDetail::High => "high",
                low_types::MediaDetail::Auto => "auto",
            });
        }
        return Some(v);
    }
    if dialect == Dialect::LlamaServer {
        return None;
    }
    let mut file = json!({"file_data": format!("data:{media_type};base64,{data}")});
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        file["filename"] = json!(name);
    }
    Some(json!({"type": "file", "file": file}))
}

/// The image types an OpenAI route takes as they are (non-animated GIF: LOW sends a first
/// frame).
pub const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/webp", "image/gif"];

/// Whether an OpenAI model counts an image in 512 px tiles (GPT-4o, GPT-4.1, GPT-5,
/// GPT-5.1 and the o-series) rather than 32 px patches (GPT-5.2 and later).
pub fn openai_tiles(model: &str) -> bool {
    let id = model.strip_prefix("openai/").unwrap_or(model);
    if id.starts_with("gpt-4o") || id.starts_with('o') {
        return true;
    }
    crate::responses::gpt_version(id).is_none_or(|v| v < (5, 2))
}

/// The image share of a native PDF page on an OpenAI model where LOW cannot choose the
/// `detail` (Chat Completions): `auto` is `high` from GPT-5.6, 3,000 tokens, and `low`
/// before, 307 (plan-attachments 5.1).
pub fn pdf_page_tokens(model: &str) -> u32 {
    let id = model.strip_prefix("openai/").unwrap_or(model);
    if crate::responses::gpt_version(id).is_some_and(|v| v >= (5, 6)) {
        3_000
    } else {
        307
    }
}

/// What `model` takes of attached files on a `dialect` server (plan-attachments 4.2).
/// `caps`, when given, says whether it reads images and PDFs (with the configuration's
/// `vision` and `pdf` overrides applied by the caller); else nothing is known and an OpenAI
/// model goes by its id ([`openai_vision`]), any other by nothing.
pub fn input_limits(
    dialect: Dialect,
    model: &str,
    caps: Option<&low_types::Capabilities>,
) -> low_types::InputLimits {
    use low_types::{ImageTokens, InputLimits, Route};
    let types = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    match dialect {
        Dialect::OpenAi => {
            let vision = caps.map_or_else(|| openai_vision(model), |c| c.vision);
            let pdf = caps.map_or(vision, |c| c.pdf);
            InputLimits {
                route: Route::OpenAi,
                vision,
                pdf,
                image_types: types(&IMAGE_TYPES),
                image_edge: 2_048,
                image_max_bytes: 5 * 1024 * 1024,
                image_tokens: if openai_tiles(model) {
                    ImageTokens::Tiles {
                        base: 85,
                        tile: 170,
                    }
                } else {
                    ImageTokens::Patch {
                        px: 32,
                        max_tokens: 3_000,
                        times_1000: 1_200,
                    }
                },
                max_images: 1_500,
                pdf_max_pages: 600,
                pdf_max_bytes: low_types::FILE_MAX_BYTES,
                pdf_page_tokens: pdf_page_tokens(model),
                pdf_detail: false,
                files_room: None,
            }
        }
        Dialect::LlamaServer => InputLimits {
            route: Route::LlamaServer,
            vision: caps.is_some_and(|c| c.vision),
            pdf: false,
            image_types: types(&["image/png", "image/jpeg"]),
            image_edge: 1_024,
            image_max_bytes: 2 * 1024 * 1024,
            image_tokens: ImageTokens::Flat { tokens: 1_024 },
            // Pages as images included (plan-attachments 6.4).
            max_images: 8,
            pdf_max_pages: 0,
            pdf_max_bytes: 0,
            pdf_page_tokens: 0,
            pdf_detail: false,
            files_room: None,
        },
        Dialect::OpenRouter | Dialect::Venice | Dialect::Ollama | Dialect::Generic => {
            let pdf = caps.is_some_and(|c| c.pdf);
            InputLimits {
                route: Route::Compatible,
                vision: caps.is_some_and(|c| c.vision),
                pdf,
                image_types: types(&IMAGE_TYPES),
                image_edge: 1_568,
                image_max_bytes: 5 * 1024 * 1024,
                image_tokens: ImageTokens::Flat { tokens: 1_500 },
                max_images: 100,
                pdf_max_pages: if pdf { 100 } else { 0 },
                pdf_max_bytes: if pdf { low_types::FILE_MAX_BYTES } else { 0 },
                pdf_page_tokens: if pdf { 1_500 } else { 0 },
                pdf_detail: false,
                files_room: None,
            }
        }
    }
}

enum Acc {
    Text(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        args: String,
    },
}

/// Turns Chat Completions chunks into normalised [`StreamEvent`]s.
pub struct ChatStreamState {
    model: String,
    origin: ProviderKind,
    blocks: Vec<Acc>,
    thinking: Option<usize>,
    text: Option<usize>,
    tools: BTreeMap<u64, usize>,
    finish: Option<String>,
    usage: Option<Usage>,
    timings: Option<Timings>,
    started: bool,
    sent_at: Instant,
    first_token_at: Option<Instant>,
    notes: Vec<ProviderNote>,
}

impl ChatStreamState {
    pub fn new(model: impl Into<String>, origin: ProviderKind) -> Self {
        Self {
            model: model.into(),
            origin,
            blocks: Vec::new(),
            thinking: None,
            text: None,
            tools: BTreeMap::new(),
            finish: None,
            usage: None,
            timings: None,
            started: false,
            sent_at: Instant::now(),
            first_token_at: None,
            notes: Vec::new(),
        }
    }

    pub fn on_chunk(&mut self, v: &Value, out: &mut Vec<StreamEvent>) {
        if !self.started {
            self.started = true;
            let model = v
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or(&self.model)
                .to_string();
            out.push(StreamEvent::Started {
                model,
                notes: false,
            });
        }
        if let Some(p) = v.get("prompt_progress").filter(|p| p.is_object()) {
            let n = |k: &str| p.get(k).and_then(Value::as_f64).unwrap_or(0.0);
            out.push(StreamEvent::ReadProgress {
                processed: n("processed") as u32,
                total: n("total") as u32,
                cached: n("cache") as u32,
                ms: n("time_ms"),
            });
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.usage = Some(parse_usage(u));
        }
        if let Some(t) = v.get("timings").filter(|t| t.is_object()) {
            self.timings = Some(parse_timings(t));
        }
        let Some(choices) = v.get("choices").and_then(Value::as_array) else {
            return;
        };
        for choice in choices {
            if let Some(d) = choice.get("delta") {
                let reasoning = d
                    .get("reasoning_content")
                    .or_else(|| d.get("reasoning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty());
                if let Some(r) = reasoning {
                    self.mark_first_token();
                    let idx = self.block_for(BlockSlot::Thinking, out);
                    if let Acc::Thinking(s) = &mut self.blocks[idx] {
                        s.push_str(r);
                    }
                    out.push(StreamEvent::ThinkingDelta {
                        index: idx as u32,
                        text: r.to_string(),
                    });
                }
                if let Some(c) = d
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    self.mark_first_token();
                    let idx = self.block_for(BlockSlot::Text, out);
                    if let Acc::Text(s) = &mut self.blocks[idx] {
                        s.push_str(c);
                    }
                    out.push(StreamEvent::TextDelta {
                        index: idx as u32,
                        text: c.to_string(),
                    });
                }
                if let Some(calls) = d.get("tool_calls").and_then(Value::as_array) {
                    for tc in calls {
                        self.mark_first_token();
                        self.on_tool_delta(tc, out);
                    }
                }
            }
            if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
                self.finish = Some(f.to_string());
            }
        }
    }

    fn mark_first_token(&mut self) {
        if self.first_token_at.is_none() {
            self.first_token_at = Some(Instant::now());
        }
    }

    fn block_for(&mut self, slot: BlockSlot, out: &mut Vec<StreamEvent>) -> usize {
        let existing = match slot {
            BlockSlot::Thinking => self.thinking,
            BlockSlot::Text => self.text,
        };
        if let Some(i) = existing {
            return i;
        }
        let i = self.blocks.len();
        let (acc, kind) = match slot {
            BlockSlot::Thinking => (Acc::Thinking(String::new()), BlockKind::Thinking),
            BlockSlot::Text => (Acc::Text(String::new()), BlockKind::Text),
        };
        self.blocks.push(acc);
        match slot {
            BlockSlot::Thinking => self.thinking = Some(i),
            BlockSlot::Text => self.text = Some(i),
        }
        out.push(StreamEvent::BlockStart {
            index: i as u32,
            kind,
        });
        i
    }

    fn on_tool_delta(&mut self, tc: &Value, out: &mut Vec<StreamEvent>) {
        let tool_index = tc.get("index").and_then(Value::as_u64).unwrap_or(0);
        let func = tc.get("function");
        let name_part = func
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let args_part = func
            .and_then(|f| f.get("arguments"))
            .and_then(Value::as_str)
            .unwrap_or("");
        // A call is keyed by its `index`, but a delta that names another call's `id` starts
        // a new one: Venice numbers the turn, not the call, so parallel calls can share an
        // index. Servers send the id with a call's first delta only (or the same id again).
        let new_id = tc
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty());
        let current = self
            .tools
            .get(&tool_index)
            .copied()
            .filter(|&i| match &self.blocks[i] {
                Acc::Tool { id, .. } => new_id.is_none_or(|n| n == id),
                _ => true,
            });
        let idx = match current {
            Some(i) => {
                if let Acc::Tool { name, .. } = &mut self.blocks[i]
                    && name.is_empty()
                {
                    name.push_str(name_part);
                }
                i
            }
            None => {
                let i = self.blocks.len();
                let id = tc
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("call_{}", i));
                self.blocks.push(Acc::Tool {
                    id: id.clone(),
                    name: name_part.to_string(),
                    args: String::new(),
                });
                self.tools.insert(tool_index, i);
                out.push(StreamEvent::BlockStart {
                    index: i as u32,
                    kind: BlockKind::ToolUse {
                        id,
                        name: name_part.to_string(),
                    },
                });
                i
            }
        };
        if !args_part.is_empty() {
            if let Acc::Tool { args, .. } = &mut self.blocks[idx] {
                args.push_str(args_part);
            }
            out.push(StreamEvent::ToolInputDelta {
                index: idx as u32,
                json: args_part.into(),
            });
        }
    }

    /// Emit the block stops and the final event.
    pub fn finish(self, out: &mut Vec<StreamEvent>) {
        let mut has_tools = false;
        for (i, acc) in self.blocks.into_iter().enumerate() {
            let block = match acc {
                Acc::Text(text) => ContentBlock::Text { text },
                Acc::Thinking(text) => ContentBlock::Thinking {
                    text,
                    signature: None,
                    origin: self.origin,
                },
                Acc::Tool { id, name, args } => {
                    has_tools = true;
                    let input = if args.trim().is_empty() {
                        json!({})
                    } else {
                        serde_json::from_str(&args).unwrap_or_else(|_| Value::String(args.clone()))
                    };
                    ContentBlock::ToolUse {
                        id,
                        name,
                        input,
                        raw: Some(args),
                    }
                }
            };
            out.push(StreamEvent::BlockStop {
                index: i as u32,
                block,
            });
        }
        let stop = match self.finish.as_deref() {
            _ if has_tools => StopReason::ToolUse,
            Some("stop") | None => StopReason::EndTurn,
            Some("tool_calls") | Some("function_call") => StopReason::ToolUse,
            Some("length") => StopReason::MaxTokens,
            Some("content_filter") => StopReason::Refusal { category: None },
            Some(other) => StopReason::Other {
                detail: other.to_string(),
            },
        };
        let (usage, timings) = match self.timings {
            Some(t) => {
                let mut ttft = t.clone();
                ttft.ttft_ms = self
                    .first_token_at
                    .map(|f| (f - self.sent_at).as_secs_f64() * 1000.0);
                let usage = Usage {
                    web_searches: 0,
                    cache_write_reported: None,
                    input: t.prompt_n as u64,
                    cache_read: t.cache_n as u64,
                    cache_write: 0,
                    output: t.predicted_n as u64,
                    reasoning: None,
                    cache_write_long: None,
                };
                (usage, Some(ttft))
            }
            None => {
                let usage = self.usage.unwrap_or_default();
                let now = Instant::now();
                let first = self.first_token_at.unwrap_or(now);
                let timings = Timings {
                    prompt_n: usage.input as u32,
                    prompt_ms: (first - self.sent_at).as_secs_f64() * 1000.0,
                    predicted_n: usage.output as u32,
                    predicted_ms: (now - first).as_secs_f64() * 1000.0,
                    cache_n: usage.cache_read as u32,
                    ttft_ms: Some((first - self.sent_at).as_secs_f64() * 1000.0),
                };
                (usage, Some(timings))
            }
        };
        out.push(StreamEvent::Finished {
            stop,
            usage,
            timings,
            notes: self.notes,
        });
    }
}

#[derive(Clone, Copy)]
enum BlockSlot {
    Thinking,
    Text,
}

fn parse_usage(u: &Value) -> Usage {
    let n = |p: &str| u.pointer(p).and_then(Value::as_u64).unwrap_or(0);
    let prompt = n("/prompt_tokens");
    let cached = n("/prompt_tokens_details/cached_tokens");
    // Chat Completions has no lifetime split: its writes have the default 30 minutes.
    let writes = n("/prompt_tokens_details/cache_write_tokens");
    let reasoning = u
        .pointer("/completion_tokens_details/reasoning_tokens")
        .and_then(Value::as_u64);
    Usage {
        web_searches: 0,
        cache_write_reported: None,
        input: prompt.saturating_sub(cached).saturating_sub(writes),
        cache_read: cached,
        cache_write: writes,
        output: n("/completion_tokens"),
        reasoning,
        cache_write_long: None,
    }
}

fn parse_timings(t: &Value) -> Timings {
    let f = |k: &str| t.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    Timings {
        prompt_n: f("prompt_n") as u32,
        prompt_ms: f("prompt_ms"),
        predicted_n: f("predicted_n") as u32,
        predicted_ms: f("predicted_ms"),
        cache_n: f("cache_n") as u32,
        ttft_ms: None,
    }
}

/// The models a `GET /models` answer lists, with what each can take: a llama-server's
/// window and vision from its `/props` (`default_generation_settings.n_ctx`,
/// `modalities.vision`), OpenRouter's from each entry (`context_length`,
/// `architecture.input_modalities`), Venice's from each entry's `model_spec`
/// (`availableContextTokens`, `capabilities.supportsVision` and `supportsFunctionCalling`),
/// OpenAI's vision from the model id ([`openai_vision`]).
/// No route here offers a web search server tool.
pub fn parse_models(v: &Value, dialect: Dialect, props: Option<&Value>) -> Vec<ModelInfo> {
    let n_ctx = props
        .and_then(|p| p.pointer("/default_generation_settings/n_ctx"))
        .and_then(Value::as_u64)
        .map(|n| n.min(u32::MAX as u64) as u32);
    let props_vision = props
        .and_then(|p| p.pointer("/modalities/vision"))
        .and_then(Value::as_bool);
    v.get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|m| {
                    let id = m.get("id").and_then(Value::as_str)?;
                    let ctx = n_ctx
                        .or_else(|| {
                            m.get("context_length")
                                .or_else(|| m.pointer("/model_spec/availableContextTokens"))
                                .and_then(Value::as_u64)
                                .map(|c| c.min(u32::MAX as u64) as u32)
                        })
                        .unwrap_or(8192);
                    let venice = |k: &str| {
                        m.pointer(&format!("/model_spec/capabilities/{k}"))
                            .and_then(Value::as_bool)
                    };
                    let mut info = ModelInfo::simple(id, ctx);
                    let listed = m
                        .pointer("/architecture/input_modalities")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().any(|x| x.as_str() == Some("image")));
                    info.caps.vision = match dialect {
                        Dialect::LlamaServer => props_vision.unwrap_or(false),
                        Dialect::OpenAi => openai_vision(id),
                        Dialect::Venice => venice("supportsVision").unwrap_or(false),
                        _ => listed.unwrap_or(false),
                    };
                    if dialect == Dialect::Venice
                        && let Some(tools) = venice("supportsFunctionCalling")
                    {
                        info.caps.tools = tools;
                    }
                    if dialect == Dialect::Venice
                        && let Some(efforts) = venice_efforts(m)
                    {
                        info.caps.reasoning = low_types::ReasoningKind::Effort {
                            levels: efforts.levels(),
                        };
                    }
                    // OpenAI reads a PDF wherever it reads images; elsewhere only the
                    // configuration says so (plan-attachments 6.1).
                    info.caps.pdf = dialect == Dialect::OpenAi && info.caps.vision;
                    Some(info)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The efforts a Venice model takes: its `model_spec.capabilities.reasoningEffortOptions`
/// when `supportsReasoningEffort` is on. `None` for a model whose effort cannot be set.
fn venice_efforts(m: &Value) -> Option<Efforts> {
    let caps = m.pointer("/model_spec/capabilities")?;
    if caps.get("supportsReasoningEffort").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let words = caps.get("reasoningEffortOptions")?.as_array()?;
    Some(Efforts::words(words.iter().filter_map(Value::as_str)))
}

/// Whether an OpenAI model id takes image input: GPT-4o, GPT-4.1 and later GPT models, and
/// the o3 and o4 reasoning models, less the audio, speech, embedding and image-making ones.
pub fn openai_vision(id: &str) -> bool {
    let id = id.strip_prefix("openai/").unwrap_or(id);
    const NOT: [&str; 7] = [
        "audio",
        "realtime",
        "tts",
        "transcribe",
        "embedding",
        "image",
        "search",
    ];
    if NOT.iter().any(|w| id.contains(w)) {
        return false;
    }
    if id.starts_with("gpt-4o") || id.starts_with("o3") || id.starts_with("o4") {
        return true;
    }
    crate::responses::gpt_version(id).is_some_and(|v| v >= (4, 1))
}

#[async_trait]
impl Provider for OpenAiCompat {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        self.dialect.kind()
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let v = self.get_json(&format!("{}/models", self.base_url)).await?;
        let props = if self.dialect == Dialect::LlamaServer {
            self.get_json(&format!("{}/props", self.root())).await.ok()
        } else {
            None
        };
        if self.dialect == Dialect::Venice {
            let listed = v.get("data").and_then(Value::as_array);
            let efforts = listed
                .into_iter()
                .flatten()
                .filter_map(|m| Some((m.get("id")?.as_str()?.to_string(), venice_efforts(m)?)));
            *self.efforts.lock().unwrap_or_else(|e| e.into_inner()) = efforts.collect();
        }
        Ok(parse_models(&v, self.dialect, props.as_ref()))
    }

    fn efforts(&self, model: &str) -> Option<Vec<ReasoningLevel>> {
        let known = self.efforts.lock().unwrap_or_else(|e| e.into_inner());
        known.get(model).map(|e| e.levels())
    }

    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let url = format!("{}/chat/completions", self.base_url);
        let mut notes = Vec::new();
        let sent_at = Instant::now();
        let resp = loop {
            let efforts = self
                .efforts
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&req.model)
                .copied();
            let mut body = build_body_for(&req, self.dialect, efforts);
            let with_key = if self.cache_key_refused.load(Ordering::Relaxed) {
                if let Some(o) = body.as_object_mut() {
                    o.remove(CACHE_KEY_FIELD);
                }
                false
            } else {
                body.get(CACHE_KEY_FIELD).is_some()
            };
            let send = self.auth(self.http.post(&url)).json(&body).send();
            let resp = tokio::select! {
                r = send => r.map_err(|e| connect_err(&url, e))?,
                _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            };
            if resp.status().is_success() {
                break resp;
            }
            let status = resp.status().as_u16();
            let retry_after = http::retry_after(resp.headers());
            let text = resp.text().await.unwrap_or_default();
            if with_key && refuses_cache_key(status, &text) {
                // Refused first by another request at the same time: it is left out now,
                // so this one goes again without it too, quietly.
                if self.cache_key_refused.swap(true, Ordering::Relaxed) {
                    continue;
                }
                tracing::info!(
                    provider = %self.id,
                    "the server refused `prompt_cache_key`; sending without it"
                );
                notes.push(ProviderNote {
                    text: format!(
                        "`{}` does not accept `{CACHE_KEY_FIELD}`; LOW no longer sends it.",
                        self.id
                    ),
                });
                continue;
            }
            return Err(classify_error(status, &text, retry_after));
        };

        let (tx, rx) = mpsc::channel::<Result<StreamEvent, ProviderError>>(256);
        let origin = self.dialect.kind();
        let read_tps = self.read_tps.clone();
        let model = req.model.clone();
        tokio::spawn(async move {
            let mut bytes = resp.bytes_stream();
            let mut sse = SseParser::new();
            let mut state = ChatStreamState::new(model, origin);
            state.sent_at = sent_at;
            state.notes = notes;
            let mut out = Vec::new();
            'read: loop {
                let chunk = tokio::select! {
                    c = bytes.next() => c,
                    _ = cancel.cancelled() => {
                        let _ = tx.send(Err(ProviderError::Cancelled)).await;
                        return;
                    }
                };
                let (events, eof) = match chunk {
                    Some(Ok(b)) => (sse.push(&b), false),
                    Some(Err(e)) => {
                        let _ = tx
                            .send(Err(ProviderError::Other(format!("stream broke: {e}"))))
                            .await;
                        return;
                    }
                    None => (sse.finish().into_iter().collect::<Vec<_>>(), true),
                };
                for ev in events {
                    let data = ev.data.trim();
                    if data.is_empty() {
                        continue;
                    }
                    if data == "[DONE]" {
                        break 'read;
                    }
                    let v: Value = match serde_json::from_str(data) {
                        Ok(v) => v,
                        Err(e) => {
                            tracing::warn!("skipping malformed chunk: {e}");
                            continue;
                        }
                    };
                    if let Some(err) = v.get("error") {
                        let body = err.to_string();
                        let status = err.get("code").and_then(Value::as_u64).unwrap_or(500) as u16;
                        let _ = tx.send(Err(classify_error(status, &body, None))).await;
                        return;
                    }
                    state.on_chunk(&v, &mut out);
                    for e in out.drain(..) {
                        if tx.send(Ok(e)).await.is_err() {
                            return; // receiver dropped: stop reading (closes the connection)
                        }
                    }
                }
                if eof {
                    break;
                }
            }
            let measured = state.timings.as_ref().and_then(Timings::read_tps);
            state.finish(&mut out);
            if let Some(tps) = measured {
                *read_tps.lock().unwrap() = tps;
            }
            for e in out.drain(..) {
                if tx.send(Ok(e)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Box::pin(futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|item| (item, rx)) },
        )))
    }

    async fn count_tokens(&self, req: &ChatRequest) -> Result<Option<u32>, ProviderError> {
        if self.dialect != Dialect::LlamaServer {
            return Ok(None);
        }
        let mut body = build_body(req, self.dialect);
        if let Some(obj) = body.as_object_mut() {
            for k in [
                "stream",
                "stream_options",
                "cache_prompt",
                "return_progress",
                "max_tokens",
            ] {
                obj.remove(k);
            }
        }
        let rendered = self
            .post_json(&format!("{}/apply-template", self.root()), &body)
            .await?;
        let Some(prompt) = rendered.get("prompt").and_then(Value::as_str) else {
            return Ok(None);
        };
        let toks = self
            .post_json(
                &format!("{}/tokenize", self.root()),
                &json!({"content": prompt, "add_special": true, "parse_special": true}),
            )
            .await?;
        Ok(toks
            .get("tokens")
            .and_then(Value::as_array)
            .map(|a| a.len() as u32))
    }

    async fn server_info(&self) -> Result<ServerInfo, ProviderError> {
        if self.dialect != Dialect::LlamaServer {
            return Ok(ServerInfo::default());
        }
        let v = self.get_json(&format!("{}/props", self.root())).await?;
        Ok(ServerInfo {
            n_ctx: v
                .pointer("/default_generation_settings/n_ctx")
                .and_then(Value::as_u64)
                .map(|n| n as u32),
            model_path: v
                .get("model_path")
                .and_then(Value::as_str)
                .map(str::to_string),
            chat_template: v
                .get("chat_template")
                .and_then(Value::as_str)
                .map(str::to_string),
            build: v
                .get("build_info")
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }

    fn input_limits(
        &self,
        model: &str,
        caps: Option<&low_types::Capabilities>,
    ) -> low_types::InputLimits {
        input_limits(self.dialect, model, caps)
    }

    fn cache_profile(&self) -> CacheProfile {
        let read_tps = *self.read_tps.lock().unwrap();
        let kind = match self.dialect {
            Dialect::LlamaServer | Dialect::Ollama => CacheKind::LocalKv,
            Dialect::OpenAi | Dialect::OpenRouter | Dialect::Venice => CacheKind::AutoPrefix,
            Dialect::Generic => CacheKind::None,
        };
        CacheProfile {
            kind,
            read_tps,
            strict_history: false,
            recurrent: self.recurrent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{ReasoningConfig, ResultPart, Sampling, ToolSpec};

    fn req_with_history() -> ChatRequest {
        let mut r = ChatRequest::simple(
            "bonsai",
            vec![
                Message::user_text("list files"),
                Message::new(
                    Role::Assistant,
                    vec![
                        ContentBlock::Thinking {
                            text: "use glob".into(),
                            signature: None,
                            origin: ProviderKind::LlamaServer,
                        },
                        ContentBlock::ToolUse {
                            id: "c1".into(),
                            name: "glob".into(),
                            input: json!({"pattern": "*"}),
                            raw: Some("{\"pattern\": \"*\"}".into()),
                        },
                    ],
                ),
                Message::new(
                    Role::User,
                    vec![ContentBlock::ToolResult {
                        tool_use_id: "c1".into(),
                        content: vec![ResultPart::text("a.rs\nb.rs")],
                        is_error: false,
                    }],
                ),
            ],
        );
        r.system = Arc::from("You are low.");
        r.tools = Arc::from(vec![ToolSpec {
            name: "glob".into(),
            description: "Find files".into(),
            input_schema: json!({"type": "object"}),
        }]);
        r.sampling = Some(Sampling {
            temperature: Some(1.0),
            top_k: Some(20),
            ..Default::default()
        });
        r.reasoning = ReasoningConfig {
            level: Some(ReasoningLevel::Medium),
        };
        r.extra.insert(
            "chat_template_kwargs".into(),
            json!({"reasoning_effort": "medium"}),
        );
        r
    }

    #[test]
    fn llama_body_has_cache_fields_raw_args_and_no_reasoning_echo() {
        let b = build_body(&req_with_history(), Dialect::LlamaServer);
        assert_eq!(b["cache_prompt"], json!(true));
        assert_eq!(b["return_progress"], json!(true));
        assert_eq!(b["top_k"], json!(20));
        assert_eq!(b["chat_template_kwargs"]["reasoning_effort"], "medium");
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(msgs[0]["role"], "system");
        assert_eq!(
            msgs[2]["tool_calls"][0]["function"]["arguments"],
            "{\"pattern\": \"*\"}"
        );
        assert!(msgs[2].get("reasoning_content").is_none());
        assert_eq!(msgs[3]["role"], "tool");
        assert_eq!(msgs[3]["tool_call_id"], "c1");
    }

    #[test]
    fn body_is_deterministic() {
        let a = serde_json::to_string(&build_body(&req_with_history(), Dialect::LlamaServer));
        let b = serde_json::to_string(&build_body(&req_with_history(), Dialect::LlamaServer));
        assert_eq!(a.unwrap(), b.unwrap());
    }

    #[test]
    fn openai_drops_sampling_with_reasoning_and_uses_completion_tokens() {
        let mut r = req_with_history();
        r.tools = Arc::from(Vec::new());
        let b = build_body(&r, Dialect::OpenAi);
        assert!(b.get("temperature").is_none());
        assert!(b.get("top_k").is_none());
        assert_eq!(b["reasoning_effort"], "medium");
        assert!(b.get("max_completion_tokens").is_some());
    }

    #[test]
    fn only_openai_is_sent_the_cache_key() {
        let mut r = req_with_history();
        r.extra.clear();
        r.cache_key = Some(crate::cache_key("session-a"));
        let b = build_body(&r, Dialect::OpenAi);
        assert_eq!(b["prompt_cache_key"], json!(crate::cache_key("session-a")));
        assert!(b.get("prompt_cache_retention").is_none());
        assert_eq!(
            serde_json::to_string(&b).unwrap(),
            serde_json::to_string(&build_body(&r, Dialect::OpenAi)).unwrap(),
            "stable within a session"
        );
        r.cache_key = Some(crate::cache_key("session-b"));
        assert_ne!(
            build_body(&r, Dialect::OpenAi)["prompt_cache_key"],
            b["prompt_cache_key"]
        );
        for d in [
            Dialect::LlamaServer,
            Dialect::Ollama,
            Dialect::OpenRouter,
            Dialect::Generic,
        ] {
            assert!(!d.sends_cache_key());
            assert!(build_body(&r, d).get("prompt_cache_key").is_none(), "{d:?}");
        }
        r.cache_key = None;
        assert!(
            build_body(&r, Dialect::OpenAi)
                .get("prompt_cache_key")
                .is_none()
        );
    }

    #[test]
    fn only_openrouters_anthropic_models_get_cache_control() {
        let mut r = req_with_history();
        r.extra.clear();
        r.set_system("You are low.", "Working in /p.");
        r.model = "anthropic/claude-sonnet-5-5".into();
        let b = build_body(&r, Dialect::OpenRouter);
        let long = json!({"type": "ephemeral", "ttl": "1h"});
        assert_eq!(b["messages"][0]["content"][0]["cache_control"], long);
        assert_eq!(b["messages"][0]["content"][1]["text"], "Working in /p.");
        assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));
        for (model, d) in [
            ("google/gemini-3-pro", Dialect::OpenRouter),
            ("openai/gpt-6.2-sol", Dialect::OpenRouter),
            ("anthropic/claude-sonnet-5-5", Dialect::Generic),
            ("anthropic/claude-sonnet-5-5", Dialect::LlamaServer),
        ] {
            r.model = model.into();
            let b = build_body(&r, d);
            assert!(!b.to_string().contains("cache_control"), "{model} {d:?}");
            assert_eq!(
                b["messages"][0]["content"],
                "You are low.\n\nWorking in /p."
            );
        }
    }

    #[test]
    fn control_messages_are_never_sent() {
        let mut r = req_with_history();
        let mut msgs = r.messages.to_vec();
        msgs.push(Message::control(Control::Effort {
            level: ReasoningLevel::Low,
        }));
        r.messages = Arc::from(msgs);
        for d in [
            Dialect::LlamaServer,
            Dialect::Ollama,
            Dialect::OpenAi,
            Dialect::OpenRouter,
            Dialect::Venice,
            Dialect::Generic,
        ] {
            let b = build_body(&r, d);
            let msgs = b["messages"].as_array().unwrap();
            assert_eq!(msgs.len(), 4, "{d:?}: {b}");
            assert_eq!(msgs.iter().filter(|m| m["role"] == "system").count(), 1);
        }
        // The change is made at the top where the dialect has an effort setting.
        assert_eq!(
            build_body(&r, Dialect::OpenRouter)["reasoning"],
            json!({"effort": "low"})
        );
        r.tools = Arc::from(Vec::new());
        assert_eq!(build_body(&r, Dialect::OpenAi)["reasoning_effort"], "low");
    }

    #[test]
    fn a_venice_model_gets_the_efforts_its_list_names() {
        use ReasoningLevel::*;
        let sent = |level, efforts| {
            let mut r = req_with_history();
            r.extra.clear();
            r.reasoning = ReasoningConfig { level: Some(level) };
            let b = build_body_for(&r, Dialect::Venice, efforts);
            (b["reasoning_effort"].clone(), b["reasoning"].clone())
        };
        // Unknown: high at most.
        assert_eq!(sent(Max, None).0, "high");
        // Listed: as it is, else the nearest lower one it takes, else its lowest.
        let kimi = Some(Efforts::words(["none", "low", "high", "max"]));
        assert_eq!(sent(Max, kimi).0, "max");
        assert_eq!(sent(XHigh, kimi).0, "high");
        assert_eq!(sent(Medium, kimi).0, "low");
        assert_eq!(sent(Off, kimi).1, json!({"enabled": false}));
        // `off` a model does not take: no reasoning settings at all.
        let claude = Some(Efforts::words(["low", "medium", "high", "xhigh", "max"]));
        assert_eq!(sent(Off, claude), (Value::Null, Value::Null));
        assert_eq!(sent(XHigh, claude).0, "xhigh");
    }

    #[test]
    fn venice_models_list_their_efforts() {
        use ReasoningLevel::*;
        let v = json!({"data": [
            {"id": "kimi-k3", "model_spec": {"capabilities": {"supportsReasoning": true,
                "supportsReasoningEffort": true,
                "reasoningEffortOptions": ["none", "low", "high", "max"]}}},
            {"id": "inkling-2-mini", "model_spec": {"capabilities": {
                "supportsReasoningEffort": true,
                "reasoningEffortOptions": ["minimal", "low", "xhigh"]}}},
            {"id": "seed-2-1-turbo", "model_spec": {"capabilities": {
                "supportsReasoning": true, "supportsReasoningEffort": false}}},
        ]});
        let ms = parse_models(&v, Dialect::Venice, None);
        let effort = |i: usize| match &ms[i].caps.reasoning {
            low_types::ReasoningKind::Effort { levels } => Some(levels.clone()),
            _ => None,
        };
        assert_eq!(effort(0), Some(vec![Off, Low, High, Max]));
        assert_eq!(
            effort(1),
            Some(vec![Low, XHigh]),
            "minimal has no level in LOW"
        );
        assert_eq!(effort(2), None);
    }

    #[test]
    fn venice_body_keeps_venices_prompt_out_and_uses_its_names() {
        let mut r = req_with_history();
        r.extra.clear();
        r.reasoning = ReasoningConfig { level: None };
        r.cache_key = Some("s-1".into());
        r.echo_reasoning = true;
        let b = build_body(&r, Dialect::Venice);
        assert_eq!(
            b["venice_parameters"],
            json!({"include_venice_system_prompt": false})
        );
        assert_eq!(b["max_completion_tokens"], json!(r.max_output));
        assert!(b.get("max_tokens").is_none());
        assert_eq!(b["prompt_cache_key"], "s-1");
        assert_eq!(b["top_k"], json!(20));
        assert!(b.get("reasoning").is_none() && b.get("reasoning_effort").is_none());
        assert!(!b.to_string().contains("cache_control"));
        let msgs = b["messages"].as_array().unwrap();
        assert_eq!(
            msgs[0],
            json!({"role": "system", "content": "You are low."})
        );
        // Venice takes the reasoning back on an assistant message, as its schema lists.
        assert_eq!(msgs[2]["reasoning_content"], "use glob");
        // Only fields Venice's request schema lists: it refuses others with a 400.
        let known = [
            "model",
            "messages",
            "stream",
            "stream_options",
            "max_completion_tokens",
            "tools",
            "temperature",
            "top_p",
            "top_k",
            "min_p",
            "presence_penalty",
            "reasoning",
            "reasoning_effort",
            "prompt_cache_key",
            "venice_parameters",
        ];
        for k in b.as_object().unwrap().keys() {
            assert!(known.contains(&k.as_str()), "{k}");
        }
        // An effort, should one be set: flat, and off through `reasoning.enabled`.
        r.reasoning.level = Some(ReasoningLevel::High);
        assert_eq!(build_body(&r, Dialect::Venice)["reasoning_effort"], "high");
        r.reasoning.level = Some(ReasoningLevel::Off);
        let b = build_body(&r, Dialect::Venice);
        assert_eq!(b["reasoning"], json!({"enabled": false}));
        assert!(b.get("reasoning_effort").is_none());
    }

    #[test]
    fn venice_is_known_by_name_and_address() {
        assert_eq!(Dialect::parse("venice"), Some(Dialect::Venice));
        assert_eq!(
            Dialect::guess_from_url("https://api.venice.ai/api/v1"),
            Some(Dialect::Venice)
        );
        assert_eq!(Dialect::Venice.kind(), ProviderKind::OpenAiCompat);
        assert!(Dialect::Venice.sends_cache_key());
    }

    #[test]
    fn venice_models_say_what_each_takes() {
        let v = json!({"object": "list", "data": [
            {"id": "qwen3-vl-235b-a22b", "context_length": 131072,
             "model_spec": {"availableContextTokens": 131072, "capabilities":
                {"supportsVision": true, "supportsFunctionCalling": true}}},
            {"id": "venice-uncensored", "model_spec": {"availableContextTokens": 32768,
             "capabilities": {"supportsVision": false, "supportsFunctionCalling": false}}}
        ]});
        let ms = parse_models(&v, Dialect::Venice, None);
        assert_eq!(ms[0].context_window, 131072);
        assert!(ms[0].caps.vision && ms[0].caps.tools);
        // No `context_length`: the spec's own count.
        assert_eq!(ms[1].context_window, 32768);
        assert!(!ms[1].caps.vision && !ms[1].caps.tools);
        // Elsewhere a `model_spec` is not read.
        assert!(!parse_models(&v, Dialect::Generic, None)[0].caps.vision);
    }

    #[test]
    fn cache_key_refusals_are_recognised() {
        assert!(refuses_cache_key(
            400,
            r#"{"error":{"message":"Unknown parameter: 'prompt_cache_key'.","type":"invalid_request_error","param":"prompt_cache_key","code":"unknown_parameter"}}"#
        ));
        assert!(refuses_cache_key(
            400,
            r#"{"error":{"message":"Unrecognized request argument supplied: prompt_cache_key","type":"invalid_request_error","param":null,"code":null}}"#
        ));
        assert!(!refuses_cache_key(
            400,
            r#"{"error":{"message":"bad model","param":"model"}}"#
        ));
        assert!(!refuses_cache_key(
            500,
            r#"{"error":{"param":"prompt_cache_key"}}"#
        ));
    }

    #[test]
    fn openai_cached_tokens_are_read() {
        let mut st = ChatStreamState::new("gpt", ProviderKind::OpenAi);
        let mut out = Vec::new();
        for c in [
            r#"{"choices":[{"delta":{"content":"ok"},"finish_reason":"stop"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":2000,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":1792}}}"#,
        ] {
            st.on_chunk(&serde_json::from_str(c).unwrap(), &mut out);
        }
        st.finish(&mut out);
        match out.last().unwrap() {
            StreamEvent::Finished { usage, .. } => {
                assert_eq!(usage.cache_read, 1792);
                assert_eq!(usage.input, 208);
                assert_eq!(usage.prompt_total(), 2000);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    fn run(chunks: &[&str]) -> Vec<StreamEvent> {
        let mut st = ChatStreamState::new("m", ProviderKind::LlamaServer);
        let mut out = Vec::new();
        for c in chunks {
            st.on_chunk(&serde_json::from_str(c).unwrap(), &mut out);
        }
        st.finish(&mut out);
        out
    }

    #[test]
    fn llama_stream_with_reasoning_text_and_timings() {
        let ev = run(&[
            r#"{"choices":[{"delta":{"role":"assistant","reasoning_content":"think"}}],"model":"bonsai"}"#,
            r#"{"choices":[{"delta":{"content":"Hello"}}]}"#,
            r#"{"choices":[{"delta":{"content":", world"},"finish_reason":"stop"}],"timings":{"cache_n":10,"prompt_n":18,"prompt_ms":150.0,"predicted_n":7,"predicted_ms":470.0}}"#,
        ]);
        assert!(matches!(&ev[0], StreamEvent::Started { model, .. } if model == "bonsai"));
        let stops: Vec<&ContentBlock> = ev
            .iter()
            .filter_map(|e| match e {
                StreamEvent::BlockStop { block, .. } => Some(block),
                _ => None,
            })
            .collect();
        assert!(matches!(stops[0], ContentBlock::Thinking { text, .. } if text == "think"));
        assert!(matches!(stops[1], ContentBlock::Text { text } if text == "Hello, world"));
        match ev.last().unwrap() {
            StreamEvent::Finished {
                stop,
                usage,
                timings,
                ..
            } => {
                assert_eq!(*stop, StopReason::EndTurn);
                assert_eq!(usage.cache_read, 10);
                assert_eq!(usage.input, 18);
                assert_eq!(timings.as_ref().unwrap().predicted_n, 7);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tool_call_arguments_are_assembled_and_kept_raw() {
        let ev = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"read","arguments":"{\"pa"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"x.rs\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
        ]);
        let tool = ev
            .iter()
            .find_map(|e| match e {
                StreamEvent::BlockStop {
                    block: b @ ContentBlock::ToolUse { .. },
                    ..
                } => Some(b),
                _ => None,
            })
            .unwrap();
        match tool {
            ContentBlock::ToolUse {
                id,
                name,
                input,
                raw,
            } => {
                assert_eq!(id, "call_a");
                assert_eq!(name, "read");
                assert_eq!(input["path"], "x.rs");
                assert_eq!(raw.as_deref(), Some("{\"path\":\"x.rs\"}"));
            }
            _ => unreachable!(),
        }
        assert!(matches!(
            ev.last(),
            Some(StreamEvent::Finished {
                stop: StopReason::ToolUse,
                ..
            })
        ));
    }

    #[test]
    fn calls_that_share_an_index_are_told_apart_by_id() {
        // Venice numbers the turn, not the call: two calls at index 0.
        let ev = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"read","arguments":"{\"path\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"a.rs\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","type":"function","function":{"name":"read","arguments":"{\"path\":\"b.rs\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            r#"{"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5},"cost":{"usd":0.0001}}"#,
        ]);
        let calls: Vec<(String, Value)> = ev
            .iter()
            .filter_map(|e| match e {
                StreamEvent::BlockStop {
                    block: ContentBlock::ToolUse { id, input, .. },
                    ..
                } => Some((id.clone(), input.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            calls,
            [
                ("call_a".to_string(), json!({"path": "a.rs"})),
                ("call_b".to_string(), json!({"path": "b.rs"})),
            ]
        );
        // The same id again is the same call.
        let ev = run(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"read","arguments":"{\"pa"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"arguments":"th\":\"x\"}"}}]}}]}"#,
        ]);
        let n = ev
            .iter()
            .filter(|e| {
                matches!(
                    e,
                    StreamEvent::BlockStop {
                        block: ContentBlock::ToolUse { .. },
                        ..
                    }
                )
            })
            .count();
        assert_eq!(n, 1);
    }

    #[test]
    fn errors_are_classified() {
        assert!(matches!(
            classify_error(400, r#"{"error":{"type":"exceed_context_size_error","message":"too long"}}"#, None),
            ProviderError::ContextOverflow(m) if m == "too long"
        ));
        assert!(matches!(
            classify_error(401, "nope", None),
            ProviderError::Auth(_)
        ));
        assert!(classify_error(503, "busy", Some(2)).retryable());
    }

    #[test]
    fn base_urls_are_normalised() {
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8080"),
            "http://127.0.0.1:8080/v1"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:8080/v1/"),
            "http://127.0.0.1:8080/v1"
        );
        assert_eq!(
            normalize_base_url("https://openrouter.ai/api/v1"),
            "https://openrouter.ai/api/v1"
        );
    }
}
