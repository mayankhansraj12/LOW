//! Anthropic Messages API adapter (raw HTTP; Rust has no official SDK).
//!
//! Wire rules (API version `2026-10-21`):
//! - never send `temperature` / `top_p` / `top_k` (400 on this version);
//! - adaptive thinking; its `display` from [`ChatRequest::thinking_display`]: progress
//!   notes (`"updates"`, beta [`DISPLAY_BETA`]) on the models that write them
//!   ([`writes_updates`]), else summaries, or `"omitted"`; a model that refuses
//!   `"updates"` is asked for summaries from then on;
//! - depth via `output_config.effort` at the top, frozen for an epoch; a change inside it
//!   is a control message rendered as `{"role":"system","content":[],"output_config":…}`
//!   (beta [`MESSAGE_EFFORT_BETA`]) on the models that take it ([`per_message_effort`]);
//!   elsewhere, or once refused, the latest change replaces the top-level effort;
//! - `eager_input_streaming` on every tool (inputs are validated by the engine);
//! - prompt caching: breakpoints BP1 and BP2 on the two system blocks
//!   ([`ChatRequest::system_blocks`], `cache.stable_ttl`) and the top-level automatic one
//!   on the growing tail (`cache.tail_ttl`); a one-hour entry always precedes a
//!   five-minute one, so a longer tail lifts the stable lifetime to match;
//! - history is append-only; thinking blocks (with signatures) and `fallback` blocks are
//!   replayed unchanged, and blocks the API does not want back are dropped at assembly;
//! - check `stop_reason == "refusal"` before using content (partial output is discarded);
//! - web search ([`crate::ServerTool::WebSearch`]) is the server tool
//!   `{"type": "web_search_20260209", "name": "web_search"}` ([`web_search_type`]: the basic
//!   `web_search_20250305` on models without dynamic filtering), after LOW's own tools, so
//!   it sits at the same place in every request. Code execution is never declared beside
//!   it (the dynamic filtering runs its own). Its `server_tool_use` and
//!   `web_search_tool_result` blocks come back as [`ContentBlock::Opaque`] and replay
//!   unchanged; a turn the server paused (`pause_turn`) is sent again as it stands;
//! - a beta feature a model refused is remembered in the [`crate::Refusals`] store (by
//!   provider id, model and field: [`FIELD_UPDATES`], [`FIELD_MESSAGE_EFFORT`]), so a later
//!   process does not ask again until LOW's version changes.

use crate::http::{self, Secret};
use crate::sse::SseParser;
use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{
    BlockKind, CacheTtl, Capabilities, ContentBlock, Control, HostedCall, HostedPhase, ModelInfo,
    ProviderKind, ProviderNote, ReasoningKind, ReasoningLevel, ResultPart, Role, StopReason,
    StreamEvent, ThinkingDisplay, Timings, Usage,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
/// The beta that lets `thinking.display` be `"updates"` (progress notes).
pub const DISPLAY_BETA: &str = "thinking-display-updates-2026-08-18";
/// The beta that lets a `role: "system"` message carry `output_config.effort`.
pub const MESSAGE_EFFORT_BETA: &str = "mid-conversation-output-config-2026-07-01";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// The models that write short progress updates between tool calls, which
/// `display: "updates"` returns as readable thinking blocks (the thinking page,
/// "Progress updates between tool calls").
pub const UPDATES_MODELS: [&str; 7] = [
    "claude-fable-5-2",
    "claude-mythos-5-2",
    "claude-fable-5-1",
    "claude-mythos-5-1",
    "claude-opus-5-5",
    "claude-sonnet-5-5",
    "claude-fable-5",
];

/// The models that take an effort change in a `role: "system"` message (the per-message
/// effort page); Claude Fable 5 answers it with a 400.
pub const MESSAGE_EFFORT_MODELS: [&str; 8] = [
    "claude-fable-5-2",
    "claude-mythos-5-2",
    "claude-fable-5-1",
    "claude-mythos-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
    "claude-haiku-5-5",
];

/// The models that take the web search tool with dynamic filtering
/// (`web_search_20260209`); others take the basic `web_search_20250305`.
pub const WEB_SEARCH_FILTERING_MODELS: [&str; 13] = [
    "claude-fable-5-2",
    "claude-mythos-5-2",
    "claude-fable-5-1",
    "claude-mythos-5-1",
    "claude-fable-5",
    "claude-mythos-5",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-opus-4-8",
    "claude-opus-4-7",
    "claude-opus-4-6",
    "claude-sonnet-5-5",
    "claude-sonnet-5",
];

/// The refusals-store field for `thinking.display: "updates"`.
pub const FIELD_UPDATES: &str = "thinking.display.updates";
/// The refusals-store field for an effort change in a `role: "system"` message.
pub const FIELD_MESSAGE_EFFORT: &str = "messages.output_config";

/// Whether `model` is one of `ids`, or one of them with a date suffix
/// (`claude-opus-5-5-20261001`).
fn listed(ids: &[&str], model: &str) -> bool {
    ids.iter().any(|id| {
        model == *id
            || model
                .strip_prefix(id)
                .and_then(|r| r.strip_prefix('-'))
                .is_some_and(|d| d.len() >= 8 && d.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// Whether `model` writes progress notes for `display: "updates"`.
pub fn writes_updates(model: &str) -> bool {
    listed(&UPDATES_MODELS, model)
}

/// Whether `model` takes a per-message effort change ([`Control::Effort`]).
pub fn per_message_effort(model: &str) -> bool {
    listed(&MESSAGE_EFFORT_MODELS, model)
}

/// The web search tool's `type` for `model`: the version with dynamic filtering where the
/// model takes it, else the basic one. Sonnet 4.6 takes the filtering version too.
pub fn web_search_type(model: &str) -> &'static str {
    if listed(&WEB_SEARCH_FILTERING_MODELS, model) || listed(&["claude-sonnet-4-6"], model) {
        "web_search_20260209"
    } else {
        "web_search_20250305"
    }
}

/// The server tools of a request as Anthropic tool definitions, in a fixed order. No
/// `eager_input_streaming`: it is not a field of server tools.
pub fn server_tools_json(req: &ChatRequest) -> Vec<Value> {
    req.server_tools
        .iter()
        .map(|t| match t {
            crate::ServerTool::WebSearch { max_uses } => {
                let mut v = json!({"type": web_search_type(&req.model), "name": "web_search"});
                if let Some(n) = max_uses {
                    v["max_uses"] = json!(n);
                }
                v
            }
        })
        .collect()
}

/// Built-in model table. Prices live in `low-core`'s price book (`prices.toml`).
pub fn models() -> Vec<ModelInfo> {
    let caps = |levels: &[ReasoningLevel]| Capabilities {
        pdf: true,
        web_search: true,
        tools: true,
        parallel_tools: true,
        vision: true,
        reasoning: ReasoningKind::Effort {
            levels: levels.to_vec(),
        },
        sampling: false,
        mid_system_messages: true,
        strict_history: true,
    };
    use ReasoningLevel::*;
    let all = [Low, Medium, High, XHigh, Max];
    let m = |id: &str, name: &str| ModelInfo {
        id: id.into(),
        name: name.into(),
        context_window: 1_000_000,
        max_output: 128_000,
        caps: caps(&all),
    };
    vec![
        m("claude-opus-5-5", "Claude Opus 5.5"),
        m("claude-sonnet-5-5", "Claude Sonnet 5.5"),
        m("claude-haiku-5-5", "Claude Haiku 5.5"),
        m("claude-fable-5-2", "Claude Fable 5.2"),
    ]
}

pub fn model_info(id: &str) -> ModelInfo {
    models()
        .into_iter()
        .find(|m| m.id == id)
        .unwrap_or_else(|| {
            let mut m = ModelInfo::simple(id, 200_000);
            m.max_output = 64_000;
            m.caps.sampling = false;
            m.caps.strict_history = true;
            // Every Claude model reads images and PDFs (plan-attachments 6.1).
            m.caps.vision = true;
            m.caps.pdf = true;
            m
        })
}

/// A Claude model id's version: `claude-opus-5-5` → `(5, 5)`, `claude-fable-5` → `(5, 0)`,
/// `claude-haiku-4-5-20251001` → `(4, 5)`; an OpenRouter `anthropic/` prefix is skipped.
/// `None` for an id of another shape (`claude-3-5-sonnet-…`).
pub fn claude_version(model: &str) -> Option<(u32, u32)> {
    let id = model.strip_prefix("anthropic/").unwrap_or(model);
    let mut parts = id.strip_prefix("claude-")?.split(['-', '.']);
    let family = parts.next()?;
    if !family.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let short = |p: &str| p.len() <= 2 && !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
    let major = parts.next().filter(|p| short(p))?.parse().ok()?;
    let minor = match parts.next() {
        Some(p) if short(p) => p.parse().ok()?,
        _ => 0,
    };
    Some((major, minor))
}

/// Whether `model` reads images up to 2,576 px on the long edge and 4,784 tokens: Claude
/// 4.7 and later (plan-attachments 2.1). Others read 1,568 px and 1,568 tokens.
pub fn high_res(model: &str) -> bool {
    claude_version(model).is_some_and(|v| v >= (4, 7))
}

/// The image types Claude takes as they are.
pub const IMAGE_TYPES: [&str; 4] = ["image/jpeg", "image/png", "image/gif", "image/webp"];

/// What `model` takes of attached files (plan-attachments 4.2): images up to 2,576 px on
/// [`high_res`] models, else 1,568; PDFs natively, 600 pages at a 1M window, else 100.
/// `caps`, when given, says whether it reads images and PDFs (the configuration's
/// overrides applied); else [`model_info`] does. A user's `image_detail = "standard"` is
/// the caller's to apply.
pub fn input_limits(model: &str, caps: Option<&Capabilities>) -> low_types::InputLimits {
    let info = model_info(model);
    let caps = caps.unwrap_or(&info.caps);
    let high = high_res(model);
    let big = info.context_window >= 1_000_000;
    low_types::InputLimits {
        route: low_types::Route::Anthropic,
        vision: caps.vision,
        pdf: caps.pdf,
        image_types: IMAGE_TYPES.iter().map(|t| t.to_string()).collect(),
        image_edge: if high { 2_576 } else { 1_568 },
        image_max_bytes: 5 * 1024 * 1024,
        image_tokens: low_types::ImageTokens::Patch {
            px: 28,
            max_tokens: if high { 4_784 } else { 1_568 },
            times_1000: 1_000,
        },
        max_images: if big { 600 } else { 100 },
        pdf_max_pages: if big { 600 } else { 100 },
        pdf_max_bytes: low_types::FILE_MAX_BYTES,
        pdf_page_tokens: 1_568,
        pdf_detail: false,
        files_room: None,
    }
}

/// Models that accept server-side `fallbacks: "default"`; the server may answer with one
/// of them, so the price book knows each id.
pub const FALLBACK_MODELS: [&str; 5] = [
    "claude-fable-5-2",
    "claude-fable-5-1",
    "claude-opus-5-5",
    "claude-opus-5",
    "claude-sonnet-5-5",
];

fn supports_fallbacks(model: &str) -> bool {
    FALLBACK_MODELS.contains(&model)
}

fn effort_word(l: ReasoningLevel) -> &'static str {
    match l {
        // Thinking cannot be switched off on current models; `low` is the floor.
        ReasoningLevel::Off | ReasoningLevel::Low => "low",
        ReasoningLevel::Medium => "medium",
        ReasoningLevel::High => "high",
        ReasoningLevel::XHigh => "xhigh",
        ReasoningLevel::Max => "max",
    }
}

/// The beta features a request body may use, turned off per model when the API refuses
/// one (a 400), and remembered for the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyOptions {
    /// `thinking.display: "updates"` for [`ThinkingDisplay::Notes`]; off, summaries.
    pub updates: bool,
    /// Control messages as `role: "system"` messages; off, the latest effort change
    /// replaces the top-level effort.
    pub message_effort: bool,
}

impl Default for BodyOptions {
    fn default() -> Self {
        Self {
            updates: true,
            message_effort: true,
        }
    }
}

/// A beta feature the API refused for a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Refused {
    Updates,
    MessageEffort,
}

pub struct Anthropic {
    id: String,
    base_url: String,
    key: Secret,
    http: reqwest::Client,
    fallbacks: bool,
    /// Per model, the beta features it refused this run.
    options: Mutex<BTreeMap<String, BodyOptions>>,
    /// Where refusals are remembered across processes (L-02); nothing by default.
    refusals: Arc<dyn crate::Refusals>,
}

/// A model's options as the refusals store remembers them.
fn remembered(fields: &[String]) -> BodyOptions {
    let has = |f: &str| fields.iter().any(|x| x == f);
    BodyOptions {
        updates: !has(FIELD_UPDATES),
        message_effort: !has(FIELD_MESSAGE_EFFORT),
    }
}

impl Anthropic {
    pub fn new(
        id: impl Into<String>,
        key: Secret,
        base_url: Option<&str>,
        fallbacks: bool,
    ) -> Self {
        Self {
            id: id.into(),
            base_url: base_url
                .unwrap_or("https://api.anthropic.com")
                .trim_end_matches('/')
                .to_string(),
            key,
            http: http::client(Duration::from_secs(15)),
            fallbacks,
            options: Mutex::new(BTreeMap::new()),
            refusals: Arc::new(crate::NoRefusals),
        }
    }

    /// Remember refused beta features in `store` (per provider id, model and field) from
    /// now on.
    pub fn with_refusals(mut self, store: Arc<dyn crate::Refusals>) -> Self {
        self.refusals = store;
        self
    }

    /// The store refusals are remembered in.
    pub fn refusals(&self) -> &Arc<dyn crate::Refusals> {
        &self.refusals
    }

    /// The beta features still on for `model`: what this run learnt, else what the
    /// refusals store remembers (read once per model).
    pub fn options(&self, model: &str) -> BodyOptions {
        let mut map = self.options.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(o) = map.get(model) {
            return *o;
        }
        let o = remembered(&self.refusals.load(&self.id, model));
        map.insert(model.to_string(), o);
        o
    }

    /// Turn `what` off for `model`, and remember it. `false` when it already was.
    fn refuse(&self, model: &str, what: Refused) -> bool {
        let _ = self.options(model);
        let was = {
            let mut map = self.options.lock().unwrap_or_else(|e| e.into_inner());
            let o = map.entry(model.to_string()).or_default();
            let flag = match what {
                Refused::Updates => &mut o.updates,
                Refused::MessageEffort => &mut o.message_effort,
            };
            std::mem::replace(flag, false)
        };
        if was {
            let field = match what {
                Refused::Updates => FIELD_UPDATES,
                Refused::MessageEffort => FIELD_MESSAGE_EFFORT,
            };
            self.refusals.remember(&self.id, model, field);
        }
        was
    }

    fn request(&self, path: &str, betas: &[&str]) -> reqwest::RequestBuilder {
        let mut rb = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        if !betas.is_empty() {
            rb = rb.header("anthropic-beta", betas.join(","));
        }
        rb
    }
}

fn tool_result_json(tool_use_id: &str, content: &[ResultPart], is_error: bool) -> Value {
    let parts: Vec<Value> = content
        .iter()
        .map(|p| match p {
            ResultPart::Text { text } => json!({"type": "text", "text": text}),
            ResultPart::Image { media_type, data } => {
                json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
            }
        })
        .collect();
    let mut v = json!({"type": "tool_result", "tool_use_id": tool_use_id, "content": parts});
    if is_error {
        v["is_error"] = json!(true);
    }
    v
}

fn block_json(b: &ContentBlock, role: Role) -> Option<Value> {
    Some(match b {
        ContentBlock::Text { text } if !text.is_empty() => json!({"type": "text", "text": text}),
        ContentBlock::Text { .. } => return None,
        ContentBlock::Thinking {
            text,
            signature,
            origin,
        } => {
            // Only Anthropic thinking goes back (the API drops what the model can't read).
            if *origin != ProviderKind::Anthropic || role != Role::Assistant {
                return None;
            }
            let mut v = json!({"type": "thinking", "thinking": text});
            if let Some(s) = signature {
                v["signature"] = json!(s);
            }
            v
        }
        ContentBlock::ToolUse {
            id, name, input, ..
        } => {
            let input = if input.is_object() {
                input.clone()
            } else {
                json!({})
            };
            json!({"type": "tool_use", "id": id, "name": name, "input": input})
        }
        ContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => tool_result_json(tool_use_id, content, *is_error),
        ContentBlock::Image { media_type, data } => {
            json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data}})
        }
        ContentBlock::Opaque { origin, raw } => {
            if *origin != ProviderKind::Anthropic {
                return None;
            }
            serde_json::from_str(raw).ok()?
        }
        ContentBlock::Media {
            media_type,
            data,
            name,
            ..
        } => media_json(media_type, data, name.as_deref()),
        // The engine expands `File` before a request; one that reaches here is left out.
        ContentBlock::File(_) => return None,
    })
}

/// An attached file's bytes ([`ContentBlock::Media`]): an `image` block for an image, else
/// a `document` (a PDF) titled with the file's name. No `citations` (plan-attachments 5.6).
fn media_json(media_type: &str, data: &str, name: Option<&str>) -> Value {
    let source = json!({"type": "base64", "media_type": media_type, "data": data});
    if media_type.starts_with("image/") {
        return json!({"type": "image", "source": source});
    }
    let mut v = json!({"type": "document", "source": source});
    if let Some(name) = name.filter(|n| !n.is_empty()) {
        v["title"] = json!(name);
    }
    v
}

/// Whether a message carries an attached file's bytes.
pub(crate) fn has_media(m: &low_types::Message) -> bool {
    m.content
        .iter()
        .any(|b| matches!(b, ContentBlock::Media { .. }))
}

/// The message BP4 goes on (plan-attachments 5.4): the newest user message that holds a
/// [`ContentBlock::Media`] block, the request's last message left out. There the tail's
/// automatic breakpoint already sits on its last block, and an explicit marker on that
/// block with another lifetime is a 400 (one with the same lifetime would add nothing);
/// the marker stays on the file before until a later request moves it on.
pub fn media_breakpoint(messages: &[low_types::Message]) -> Option<usize> {
    let last = messages.iter().rposition(|m| !m.is_control())?;
    messages[..last]
        .iter()
        .rposition(|m| m.role == Role::User && !m.is_control() && has_media(m))
}

fn messages_json(req: &ChatRequest, controls: bool, stable: CacheTtl) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(req.messages.len());
    let bp4 = media_breakpoint(&req.messages);
    for (i, m) in req.messages.iter().enumerate() {
        if let Some(c) = m.control {
            // Rendered where the model takes it; elsewhere folded into the top level.
            if controls {
                let Control::Effort { level } = c;
                out.push(json!({"role": "system", "content": [],
                    "output_config": {"effort": effort_word(level)}}));
            }
            continue;
        }
        let role = match m.role {
            Role::Assistant => "assistant",
            _ => "user",
        };
        let mut content: Vec<Value> = Vec::new();
        // Tool results first in a user turn.
        if m.role == Role::User {
            content.extend(
                m.content
                    .iter()
                    .filter(|b| matches!(b, ContentBlock::ToolResult { .. }))
                    .filter_map(|b| block_json(b, m.role)),
            );
            content.extend(
                m.content
                    .iter()
                    .filter(|b| !matches!(b, ContentBlock::ToolResult { .. }))
                    .filter_map(|b| block_json(b, m.role)),
            );
        } else {
            content.extend(m.content.iter().filter_map(|b| block_json(b, m.role)));
        }
        if content.is_empty() {
            content.push(json!({"type": "text", "text": "(empty)"}));
        }
        // BP4: the newest message with a file, at the stable lifetime, so a long read of
        // an answer does not make the next question write the file to the cache again.
        if bp4 == Some(i)
            && let Some(last) = content.last_mut().and_then(Value::as_object_mut)
        {
            last.insert("cache_control".into(), cache_control(stable));
        }
        out.push(json!({"role": role, "content": content}));
    }
    out
}

/// `cache_control` for a breakpoint of lifetime `ttl`.
pub fn cache_control(ttl: CacheTtl) -> Value {
    match ttl {
        CacheTtl::Short => json!({"type": "ephemeral"}),
        CacheTtl::Long => json!({"type": "ephemeral", "ttl": "1h"}),
    }
}

/// The lifetimes of the stable prefix and of the tail. A longer entry must come before a
/// shorter one, so a tail kept longer than the prefix lifts the prefix to match.
pub fn cache_ttls(plan: low_types::CachePlan) -> (CacheTtl, CacheTtl) {
    (plan.stable_ttl.max(plan.tail_ttl), plan.tail_ttl)
}

/// The `thinking.display` a request asks for.
pub fn display(req: &ChatRequest, opts: &BodyOptions) -> &'static str {
    match req.thinking_display {
        ThinkingDisplay::Notes if opts.updates && writes_updates(&req.model) => "updates",
        ThinkingDisplay::Notes | ThinkingDisplay::Summaries => "summarized",
        ThinkingDisplay::Off => "omitted",
    }
}

/// Whether a request body asks for progress notes: what it really sent, so a model that
/// refused `"updates"` (or an `extra` that replaced `thinking`) gets no notes.
pub fn asks_updates(body: &Value) -> bool {
    body.pointer("/thinking/display").and_then(Value::as_str) == Some("updates")
}

/// Whether control messages are rendered for this request.
fn renders_controls(req: &ChatRequest, opts: &BodyOptions) -> bool {
    opts.message_effort && per_message_effort(&req.model)
}

/// The effort a request sends at its top level: the request's own, or, when its control
/// messages are not rendered, the latest effort change among them (a change in place).
fn top_effort(req: &ChatRequest, controls: bool) -> Option<ReasoningLevel> {
    let changed = (!controls)
        .then(|| crate::openai_chat::latest_effort(&req.messages))
        .flatten();
    changed.or(req.reasoning.level)
}

/// The `anthropic-beta` values a request needs, in a fixed order.
pub fn betas(req: &ChatRequest, fallbacks: bool, opts: &BodyOptions) -> Vec<&'static str> {
    let mut out = Vec::new();
    if fallbacks && supports_fallbacks(&req.model) {
        out.push(FALLBACK_BETA);
    }
    if display(req, opts) == "updates" {
        out.push(DISPLAY_BETA);
    }
    if renders_controls(req, opts) && req.messages.iter().any(|m| m.is_control()) {
        out.push(MESSAGE_EFFORT_BETA);
    }
    out
}

/// Request body with every beta feature on (see [`build_body_with`]).
pub fn build_body(req: &ChatRequest, fallbacks: bool) -> Value {
    build_body_with(req, fallbacks, &BodyOptions::default())
}

/// Request body. Deterministic for identical requests (prompt caching is a prefix match);
/// send it with [`betas`].
pub fn build_body_with(req: &ChatRequest, fallbacks: bool, opts: &BodyOptions) -> Value {
    let info = model_info(&req.model);
    let (stable, tail) = cache_ttls(req.cache);
    let controls = renders_controls(req, opts);
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert(
        "max_tokens".into(),
        json!(req.max_output.clamp(1024, info.max_output)),
    );
    body.insert("stream".into(), json!(true));
    // BP1 on block A (the same across projects and days), BP2 on block B.
    let system: Vec<Value> = req
        .system_blocks()
        .into_iter()
        .filter(|t| !t.is_empty())
        .map(|t| json!({"type": "text", "text": t, "cache_control": cache_control(stable)}))
        .collect();
    if !system.is_empty() {
        body.insert("system".into(), Value::Array(system));
    }
    body.insert(
        "messages".into(),
        Value::Array(messages_json(req, controls, stable)),
    );
    if !req.tools.is_empty() || !req.server_tools.is_empty() {
        let mut tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema, "eager_input_streaming": true}))
            .collect();
        // The provider's own tools after LOW's: the same place in every request.
        tools.extend(server_tools_json(req));
        body.insert("tools".into(), Value::Array(tools));
    }
    body.insert(
        "thinking".into(),
        json!({"type": "adaptive", "display": display(req, opts)}),
    );
    if let Some(level) = top_effort(req, controls) {
        body.insert(
            "output_config".into(),
            json!({"effort": effort_word(level)}),
        );
    }
    // BP3: auto-place a cache breakpoint on the growing tail.
    body.insert("cache_control".into(), cache_control(tail));
    if fallbacks && supports_fallbacks(&req.model) {
        body.insert("fallbacks".into(), json!("default"));
    }
    for (k, v) in &req.extra {
        body.insert(k.clone(), v.clone());
    }
    Value::Object(body)
}

/// The beta feature a 400 refuses, if it names one this request used: per-message effort
/// (`messages.N.output_config: Extra inputs are not permitted`, or `… requires a model
/// that supports per-turn effort`) or the `"updates"` display (an unknown `display`
/// value, or the beta refused).
fn refused_feature(status: u16, body: &str, updates: bool, controls: bool) -> Option<Refused> {
    if status != 400 {
        return None;
    }
    let msg = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| body.to_string())
        .to_ascii_lowercase();
    let effort = msg.contains("per-turn effort")
        || msg.contains(MESSAGE_EFFORT_BETA)
        || (msg.contains("output_config") && msg.contains("messages."));
    if controls && effort {
        return Some(Refused::MessageEffort);
    }
    let display = msg.contains(DISPLAY_BETA)
        || (msg.contains("display") && (msg.contains("thinking") || msg.contains("updates")));
    (updates && display).then_some(Refused::Updates)
}

/// Whether an error says the organisation's spend limit is reached (a 429 of type
/// `enforced_spend_limit_reached`, or a message naming the spend limit).
fn spend_limit(kind: &str, msg: &str) -> bool {
    let words = format!("{kind} {msg}").to_ascii_lowercase();
    words.contains("spend_limit") || words.contains("spend limit")
}

fn classify(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
    let v: Option<Value> = serde_json::from_str(body).ok();
    let kind = v
        .as_ref()
        .and_then(|v| v.pointer("/error/type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let msg = v
        .as_ref()
        .and_then(|v| v.pointer("/error/message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| body.chars().take(400).collect());
    if msg.to_ascii_lowercase().contains("prompt is too long") {
        return ProviderError::ContextOverflow(msg);
    }
    if spend_limit(kind, &msg) {
        // Not a rate limit: no wait makes it pass, so it is not retried.
        return ProviderError::Other(format!("Anthropic: {msg}"));
    }
    match (status, kind) {
        (401, _) | (_, "authentication_error") => ProviderError::Auth(msg),
        (403, _) | (_, "permission_error") => {
            ProviderError::Auth(format!("permission denied: {msg}"))
        }
        _ => ProviderError::Http {
            status,
            body: format!("{kind}: {msg}")
                .trim_start_matches(": ")
                .to_string(),
            retry_after,
        },
    }
}

enum Acc {
    Text(String),
    Thinking {
        text: String,
        signature: String,
    },
    Tool {
        id: String,
        name: String,
        json: String,
    },
    /// Blocks LOW does not interpret (redacted_thinking, fallback, server tool results):
    /// kept as JSON.
    Opaque(Value),
    /// A server tool's call (`server_tool_use`): kept as JSON like [`Acc::Opaque`], with
    /// its input streamed as `input_json_delta`s.
    Server {
        block: Value,
        json: String,
        /// A `web_search` call: the query last told in [`StreamEvent::HostedTool`], and
        /// when. `None` for other server tools.
        told: Option<(String, Instant)>,
    },
}

/// How often a web search's query is told again while it is typed.
const QUERY_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// A `server_tool_use` block's web search as far as it streamed: its id and query.
fn server_search(block: &Value, json: &str) -> low_types::WebSearch {
    let streamed = (!json.trim().is_empty())
        .then(|| low_types::search::partial_string(json, "query"))
        .flatten();
    let query = streamed.unwrap_or_else(|| {
        block
            .pointer("/input/query")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    });
    low_types::WebSearch {
        id: block
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        query,
        ..Default::default()
    }
}

fn hosted(index: u32, phase: HostedPhase, search: low_types::WebSearch) -> StreamEvent {
    StreamEvent::HostedTool(HostedCall {
        index,
        phase,
        search,
    })
}

/// Turns Messages API SSE events into normalised [`StreamEvent`]s.
pub struct AnthropicStream {
    blocks: Vec<(u32, Acc)>,
    usage: Usage,
    stop: Option<String>,
    stop_category: Option<String>,
    requested_model: String,
    served_model: Option<String>,
    started: bool,
    sent_at: Instant,
    first_at: Option<Instant>,
    /// Notes from before the answer (a beta feature refused and dropped).
    notes: Vec<ProviderNote>,
    /// Whether the request that answered asked for progress notes
    /// (`thinking.display: "updates"`): told in `Started.notes`.
    pub updates: bool,
    /// The pages the text cited (`citations` of a web search result), once per URL: told
    /// in [`StreamEvent::Sources`] before the end. Shown only; text replays without them.
    sources: Vec<low_types::WebSource>,
}

impl AnthropicStream {
    pub fn new(model: &str) -> Self {
        Self {
            blocks: Vec::new(),
            usage: Usage::default(),
            stop: None,
            stop_category: None,
            requested_model: model.to_string(),
            served_model: None,
            started: false,
            sent_at: Instant::now(),
            first_at: None,
            notes: Vec::new(),
            updates: false,
            sources: Vec::new(),
        }
    }

    /// Keep a citation's page, when it names one (a web search result's location).
    fn cite(&mut self, c: &Value) {
        let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("");
        low_types::search::add_source(
            &mut self.sources,
            low_types::WebSource::new(s("url"), s("title")),
        );
    }

    fn acc(&mut self, index: u32) -> Option<&mut Acc> {
        self.blocks
            .iter_mut()
            .find(|(i, _)| *i == index)
            .map(|(_, a)| a)
    }

    fn read_usage(&mut self, u: &Value) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64);
        if let Some(v) = n("input_tokens") {
            self.usage.input = v;
        }
        if let Some(v) = n("cache_read_input_tokens") {
            self.usage.cache_read = v;
        }
        if let Some(v) = n("cache_creation_input_tokens") {
            self.usage.cache_write = v;
        }
        // The part written with the one-hour lifetime; the rest has the default five minutes.
        if let Some(v) = u
            .pointer("/cache_creation/ephemeral_1h_input_tokens")
            .and_then(Value::as_u64)
        {
            self.usage.cache_write_long = Some(v).filter(|&v| v > 0);
        }
        if let Some(v) = n("output_tokens") {
            self.usage.output = v;
        }
    }

    /// Handle one SSE event. Returns an error event for `error` frames.
    pub fn on_event(
        &mut self,
        data: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<(), ProviderError> {
        let ty = data.get("type").and_then(Value::as_str).unwrap_or("");
        match ty {
            "message_start" => {
                let msg = data.get("message").cloned().unwrap_or(Value::Null);
                self.served_model = msg.get("model").and_then(Value::as_str).map(str::to_string);
                if let Some(u) = msg.get("usage") {
                    self.read_usage(u);
                }
                if !self.started {
                    self.started = true;
                    out.push(StreamEvent::Started {
                        model: self
                            .served_model
                            .clone()
                            .unwrap_or_else(|| self.requested_model.clone()),
                        notes: self.updates,
                    });
                }
                // What the prompt cost is known now: an interrupted request still has it.
                if !self.usage.is_empty() {
                    out.push(StreamEvent::PromptUsage {
                        usage: self.usage.clone(),
                    });
                }
            }
            "content_block_start" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                let cb = data.get("content_block").cloned().unwrap_or(Value::Null);
                let kind = cb.get("type").and_then(Value::as_str).unwrap_or("");
                if self.first_at.is_none() {
                    self.first_at = Some(Instant::now());
                }
                let acc = match kind {
                    "text" => {
                        for c in cb
                            .get("citations")
                            .and_then(Value::as_array)
                            .into_iter()
                            .flatten()
                        {
                            self.cite(c);
                        }
                        out.push(StreamEvent::BlockStart {
                            index,
                            kind: BlockKind::Text,
                        });
                        Acc::Text(
                            cb.get("text")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        )
                    }
                    "thinking" => {
                        out.push(StreamEvent::BlockStart {
                            index,
                            kind: BlockKind::Thinking,
                        });
                        Acc::Thinking {
                            text: cb
                                .get("thinking")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            signature: cb
                                .get("signature")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                        }
                    }
                    "tool_use" => {
                        let id = cb
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let name = cb
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        out.push(StreamEvent::BlockStart {
                            index,
                            kind: BlockKind::ToolUse {
                                id: id.clone(),
                                name: name.clone(),
                            },
                        });
                        Acc::Tool {
                            id,
                            name,
                            json: String::new(),
                        }
                    }
                    "server_tool_use" => {
                        let search = cb.get("name").and_then(Value::as_str) == Some("web_search");
                        let told = search.then(|| {
                            let s = server_search(&cb, "");
                            let query = s.query.clone();
                            out.push(hosted(index, HostedPhase::Started, s));
                            (query, Instant::now())
                        });
                        Acc::Server {
                            block: cb,
                            json: String::new(),
                            told,
                        }
                    }
                    // A web search's results: told as done, the search as the answer
                    // will keep it, before the block is kept as it came.
                    "web_search_tool_result" => {
                        let id = cb.get("tool_use_id").and_then(Value::as_str).unwrap_or("");
                        let call = self.blocks.iter().find_map(|(i, a)| match a {
                            Acc::Server { block, json, .. }
                                if !id.is_empty()
                                    && block.get("id").and_then(Value::as_str) == Some(id) =>
                            {
                                let input = serde_json::from_str::<Value>(json).ok();
                                let query = input
                                    .as_ref()
                                    .or(block.get("input"))
                                    .and_then(|v| v.get("query"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                Some((*i, query.to_string()))
                            }
                            _ => None,
                        });
                        let (at, query) = call.unwrap_or((index, String::new()));
                        let mut search = low_types::WebSearch {
                            id: id.to_string(),
                            query,
                            ..Default::default()
                        };
                        low_types::search::anthropic_result(&cb, &mut search);
                        let phase = match search.failed() {
                            true => HostedPhase::Failed,
                            false => HostedPhase::Done,
                        };
                        out.push(hosted(at, phase, search));
                        if let Some(note) = server_tool_error(&cb) {
                            self.notes.push(note);
                        }
                        Acc::Opaque(cb)
                    }
                    _ => {
                        if let Some(note) = server_tool_error(&cb) {
                            self.notes.push(note);
                        }
                        Acc::Opaque(cb)
                    }
                };
                self.blocks.push((index, acc));
            }
            "content_block_delta" => {
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                let delta = data.get("delta").cloned().unwrap_or(Value::Null);
                let dty = delta.get("type").and_then(Value::as_str).unwrap_or("");
                let s = |k: &str| {
                    delta
                        .get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                if dty == "citations_delta"
                    && let Some(c) = delta.get("citation")
                {
                    self.cite(c);
                }
                match (dty, self.acc(index)) {
                    ("text_delta", Some(Acc::Text(t))) => {
                        let piece = s("text");
                        t.push_str(&piece);
                        out.push(StreamEvent::TextDelta { index, text: piece });
                    }
                    ("thinking_delta", Some(Acc::Thinking { text, .. })) => {
                        let piece = s("thinking");
                        text.push_str(&piece);
                        out.push(StreamEvent::ThinkingDelta { index, text: piece });
                    }
                    ("signature_delta", Some(Acc::Thinking { signature, .. })) => {
                        signature.push_str(&s("signature"))
                    }
                    ("input_json_delta", Some(Acc::Tool { json, .. })) => {
                        let piece = s("partial_json");
                        json.push_str(&piece);
                        out.push(StreamEvent::ToolInputDelta { index, json: piece });
                    }
                    ("input_json_delta", Some(Acc::Server { block, json, told })) => {
                        json.push_str(&s("partial_json"));
                        // A web search's query, told as it is typed, at most every
                        // `QUERY_EVERY` (the whole of it comes at the block's stop).
                        if let Some((last, at)) = told {
                            let now = Instant::now();
                            let search = server_search(block, json);
                            if search.query != *last
                                && (last.is_empty() || now.duration_since(*at) >= QUERY_EVERY)
                            {
                                *last = search.query.clone();
                                *at = now;
                                out.push(hosted(index, HostedPhase::Started, search));
                            }
                        }
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                // A web search's query is whole: the search runs now.
                let index = data.get("index").and_then(Value::as_u64).unwrap_or(0) as u32;
                if let Some(Acc::Server {
                    block,
                    json,
                    told: Some((last, at)),
                }) = self.acc(index)
                {
                    let search = server_search(block, json);
                    *last = search.query.clone();
                    *at = Instant::now();
                    out.push(hosted(index, HostedPhase::Running, search));
                }
            }
            "message_delta" => {
                if let Some(d) = data.get("delta") {
                    if let Some(r) = d.get("stop_reason").and_then(Value::as_str) {
                        self.stop = Some(r.to_string());
                    }
                    if let Some(c) = d.pointer("/stop_details/category").and_then(Value::as_str) {
                        self.stop_category = Some(c.to_string());
                    }
                }
                if let Some(u) = data.get("usage") {
                    self.read_usage(u);
                }
            }
            "message_stop" | "ping" => {}
            "error" => {
                let kind = data
                    .pointer("/error/type")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let msg = data
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("stream error");
                let status = match kind {
                    "overloaded_error" => 529,
                    "rate_limit_error" => 429,
                    "api_error" => 500,
                    _ => 400,
                };
                return Err(classify(
                    status,
                    &json!({"error": {"type": kind, "message": msg}}).to_string(),
                    None,
                ));
            }
            _ => {}
        }
        Ok(())
    }

    pub fn finish(mut self, out: &mut Vec<StreamEvent>) {
        let stop = match self.stop.as_deref() {
            Some("end_turn") | Some("stop_sequence") | None => StopReason::EndTurn,
            Some("tool_use") => StopReason::ToolUse,
            Some("max_tokens") => StopReason::MaxTokens,
            Some("refusal") => StopReason::Refusal {
                category: self.stop_category.clone(),
            },
            Some("pause_turn") => StopReason::PauseTurn,
            Some("model_context_window_exceeded") => StopReason::ContextOverflow,
            Some(other) => StopReason::Other {
                detail: other.to_string(),
            },
        };
        let mut notes = std::mem::take(&mut self.notes);
        self.blocks.sort_by_key(|(i, _)| *i);
        let last_fallback = self
            .blocks
            .iter()
            .rposition(|(_, a)| matches!(a, Acc::Opaque(v) if v.get("type").and_then(Value::as_str) == Some("fallback")));
        if let Some(fb) = last_fallback
            && let (_, Acc::Opaque(v)) = &self.blocks[fb]
        {
            let from = v
                .pointer("/from/model")
                .and_then(Value::as_str)
                .unwrap_or("?");
            let to = v
                .pointer("/to/model")
                .and_then(Value::as_str)
                .unwrap_or("?");
            notes.push(ProviderNote {
                text: format!("{from} declined; {to} answered instead"),
            });
        }
        if let Some(served) = &self.served_model
            && served != &self.requested_model
            && last_fallback.is_none()
        {
            notes.push(ProviderNote {
                text: format!("served by {served}"),
            });
        }
        // A refusal's partial output is not a usable answer: keep nothing.
        if !matches!(stop, StopReason::Refusal { .. }) {
            for (pos, (index, acc)) in self.blocks.into_iter().enumerate() {
                // Before the final fallback boundary, thinking/tool blocks belong to the
                // declined attempt and must not be echoed back.
                let before_boundary = last_fallback.is_some_and(|fb| pos < fb);
                let block = match acc {
                    Acc::Text(text) => ContentBlock::Text { text },
                    Acc::Thinking { .. } if before_boundary => continue,
                    Acc::Thinking { text, signature } => ContentBlock::Thinking {
                        text,
                        signature: (!signature.is_empty()).then_some(signature),
                        origin: ProviderKind::Anthropic,
                    },
                    Acc::Tool { .. } if before_boundary => continue,
                    Acc::Tool { id, name, json } => {
                        let input = if json.trim().is_empty() {
                            json!({})
                        } else {
                            serde_json::from_str(&json)
                                .unwrap_or_else(|_| Value::String(json.clone()))
                        };
                        ContentBlock::ToolUse {
                            id,
                            name,
                            input,
                            raw: None,
                        }
                    }
                    Acc::Server { .. } if before_boundary => continue,
                    Acc::Server {
                        mut block, json, ..
                    } => {
                        // The input as it streamed, else as the start event carried it.
                        if !json.trim().is_empty()
                            && let Ok(input) = serde_json::from_str::<Value>(&json)
                        {
                            block["input"] = input;
                        }
                        ContentBlock::Opaque {
                            origin: ProviderKind::Anthropic,
                            raw: block.to_string(),
                        }
                    }
                    Acc::Opaque(v) => {
                        let t = v.get("type").and_then(Value::as_str).unwrap_or("");
                        if before_boundary
                            && matches!(
                                t,
                                "redacted_thinking" | "server_tool_use" | "web_search_tool_result"
                            )
                        {
                            continue;
                        }
                        ContentBlock::Opaque {
                            origin: ProviderKind::Anthropic,
                            raw: v.to_string(),
                        }
                    }
                };
                out.push(StreamEvent::BlockStop { index, block });
            }
        }
        let now = Instant::now();
        let first = self.first_at.unwrap_or(now);
        let timings = Timings {
            prompt_n: (self.usage.input + self.usage.cache_write) as u32,
            prompt_ms: (first - self.sent_at).as_secs_f64() * 1000.0,
            predicted_n: self.usage.output as u32,
            predicted_ms: (now - first).as_secs_f64() * 1000.0,
            cache_n: self.usage.cache_read as u32,
            ttft_ms: Some((first - self.sent_at).as_secs_f64() * 1000.0),
        };
        if !self.sources.is_empty() {
            out.push(StreamEvent::Sources {
                sources: std::mem::take(&mut self.sources),
            });
        }
        out.push(StreamEvent::Finished {
            stop,
            usage: self.usage,
            timings: Some(timings),
            notes,
        });
    }
}

/// A note for a server tool's result that is an error: the API answers HTTP 200 with an
/// error object as the result's `content` (a success is a list).
fn server_tool_error(block: &Value) -> Option<ProviderNote> {
    let ty = block.get("type").and_then(Value::as_str)?;
    if !ty.ends_with("_tool_result") {
        return None;
    }
    let content = block.get("content")?;
    let code = content.get("error_code").and_then(Value::as_str)?;
    let what = match ty {
        "web_search_tool_result" => "Web search",
        _ => "A server tool",
    };
    Some(ProviderNote {
        text: format!("{what} failed ({code})."),
    })
}

#[async_trait]
impl Provider for Anthropic {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::Anthropic
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        Ok(models())
    }

    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let url = format!("{}/v1/messages", self.base_url);
        let sent_at = Instant::now();
        let mut notes = Vec::new();
        let (resp, updates) = loop {
            let opts = self.options(&req.model);
            let body = build_body_with(&req, self.fallbacks, &opts);
            let betas = betas(&req, self.fallbacks, &opts);
            let send = self.request("/v1/messages", &betas).json(&body).send();
            let resp = tokio::select! {
                r = send => r.map_err(|e| ProviderError::Connect { url: url.clone(), detail: e.to_string() })?,
                _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
            };
            if resp.status().is_success() {
                break (resp, asks_updates(&body));
            }
            let status = resp.status().as_u16();
            let retry = http::retry_after(resp.headers());
            let text = resp.text().await.unwrap_or_default();
            let updates = betas.contains(&DISPLAY_BETA);
            let controls = betas.contains(&MESSAGE_EFFORT_BETA);
            if let Some(what) = refused_feature(status, &text, updates, controls) {
                // This body carried the feature. Refused first here: say so once. Refused
                // first by another request at the same time: it is off now, so this one
                // goes again without it too, quietly.
                if !self.refuse(&req.model, what) {
                    continue;
                }
                let text = match what {
                    Refused::Updates => format!(
                        "{} did not accept progress notes (`thinking.display: \"updates\"`); \
                         LOW asks it for reasoning summaries from now on.",
                        req.model
                    ),
                    Refused::MessageEffort => format!(
                        "{} did not accept an effort change inside the conversation; LOW \
                         changes the effort for the whole request instead, which re-reads \
                         the cached conversation.",
                        req.model
                    ),
                };
                tracing::warn!(provider = %self.id, model = %req.model, ?what, "{text}");
                notes.push(ProviderNote { text });
                continue;
            }
            return Err(classify(status, &text, retry));
        };
        let (tx, rx) = mpsc::channel::<Result<StreamEvent, ProviderError>>(256);
        let model = req.model.clone();
        tokio::spawn(async move {
            let mut bytes = resp.bytes_stream();
            let mut sse = SseParser::new();
            let mut st = AnthropicStream::new(&model);
            st.sent_at = sent_at;
            st.notes = notes;
            st.updates = updates;
            let mut out = Vec::new();
            loop {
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
                    let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                        continue;
                    };
                    if let Err(e) = st.on_event(&v, &mut out) {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                    for e in out.drain(..) {
                        if tx.send(Ok(e)).await.is_err() {
                            return;
                        }
                    }
                }
                if eof {
                    break;
                }
            }
            st.finish(&mut out);
            for e in out.drain(..) {
                if tx.send(Ok(e)).await.is_err() {
                    return;
                }
            }
        });
        Ok(Box::pin(futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|i| (i, rx)) },
        )))
    }

    async fn count_tokens(&self, req: &ChatRequest) -> Result<Option<u32>, ProviderError> {
        let opts = self.options(&req.model);
        let full = build_body_with(req, false, &opts);
        let mut body = Map::new();
        for k in ["model", "system", "messages", "tools", "thinking"] {
            if let Some(v) = full.get(k) {
                body.insert(k.into(), v.clone());
            }
        }
        let resp = self
            .request("/v1/messages/count_tokens", &betas(req, false, &opts))
            .json(&Value::Object(body))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|e| ProviderError::Connect {
                url: self.base_url.clone(),
                detail: e.to_string(),
            })?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(classify(status, &text, None));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Decode(e.to_string()))?;
        Ok(v.get("input_tokens")
            .and_then(Value::as_u64)
            .map(|n| n as u32))
    }

    fn input_limits(&self, model: &str, caps: Option<&Capabilities>) -> low_types::InputLimits {
        input_limits(model, caps)
    }

    fn cache_profile(&self) -> CacheProfile {
        CacheProfile {
            kind: CacheKind::Explicit,
            read_tps: 50_000.0,
            strict_history: true,
            recurrent: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{Message, ReasoningConfig, ToolSpec};
    use std::sync::Arc;

    fn req() -> ChatRequest {
        let mut r = ChatRequest::simple(
            "claude-opus-5-5",
            vec![
                Message::user_text("hi"),
                Message::new(
                    Role::Assistant,
                    vec![
                        ContentBlock::Thinking {
                            text: "plan".into(),
                            signature: Some("sig".into()),
                            origin: ProviderKind::Anthropic,
                        },
                        ContentBlock::Thinking {
                            text: "local".into(),
                            signature: None,
                            origin: ProviderKind::LlamaServer,
                        },
                        ContentBlock::ToolUse {
                            id: "toolu_1".into(),
                            name: "read".into(),
                            input: json!({"path": "a"}),
                            raw: None,
                        },
                    ],
                ),
                Message::new(
                    Role::User,
                    vec![
                        ContentBlock::Text {
                            text: "<system-reminder>mode</system-reminder>".into(),
                        },
                        ContentBlock::ToolResult {
                            tool_use_id: "toolu_1".into(),
                            content: vec![ResultPart::text("x")],
                            is_error: false,
                        },
                    ],
                ),
            ],
        );
        r.system = Arc::from("You are low.");
        r.tools = Arc::from(vec![ToolSpec {
            name: "read".into(),
            description: "Read".into(),
            input_schema: json!({"type": "object"}),
        }]);
        r.reasoning = ReasoningConfig {
            level: Some(ReasoningLevel::XHigh),
        };
        r.sampling = Some(low_types::Sampling {
            temperature: Some(0.2),
            ..Default::default()
        });
        r.max_output = 8192;
        r
    }

    #[test]
    fn body_follows_the_2026_rules() {
        let b = build_body(&req(), true);
        assert!(
            b.get("temperature").is_none() && b.get("top_p").is_none() && b.get("top_k").is_none()
        );
        // Progress notes by default (D8), on a model that writes them.
        assert_eq!(
            b["thinking"],
            json!({"type": "adaptive", "display": "updates"})
        );
        assert_eq!(b["output_config"]["effort"], "xhigh");
        // D9: an hour on the system prompt, five minutes on the tail.
        assert_eq!(
            b["system"][0]["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
        assert_eq!(b["cache_control"], json!({"type": "ephemeral"}));
        assert_eq!(
            betas(&req(), true, &BodyOptions::default()),
            [FALLBACK_BETA, DISPLAY_BETA]
        );
        assert_eq!(b["tools"][0]["eager_input_streaming"], true);
        assert_eq!(b["fallbacks"], "default");
        let msgs = b["messages"].as_array().unwrap();
        let asst = msgs[1]["content"].as_array().unwrap();
        assert_eq!(
            asst.len(),
            2,
            "llama thinking dropped, anthropic thinking kept"
        );
        assert_eq!(asst[0]["signature"], "sig");
        // Tool results lead the user turn.
        assert_eq!(msgs[2]["content"][0]["type"], "tool_result");
        assert_eq!(msgs[2]["content"][1]["type"], "text");
        let no_fb = build_body(&req(), false);
        assert!(no_fb.get("fallbacks").is_none());
    }

    fn run(events: &[&str]) -> Vec<StreamEvent> {
        let mut st = AnthropicStream::new("claude-opus-5-5");
        let mut out = Vec::new();
        for e in events {
            st.on_event(&serde_json::from_str(e).unwrap(), &mut out)
                .unwrap();
        }
        st.finish(&mut out);
        out
    }

    #[test]
    fn stream_assembles_thinking_text_and_tools() {
        let ev = run(&[
            r#"{"type":"message_start","message":{"id":"m","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_read_input_tokens":2000,"cache_creation_input_tokens":0,"output_tokens":1}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"Let me look."}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"EqQB"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Reading."}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_9","name":"read","input":{}}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"path\": \"a.rs\"}"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":42}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        let blocks: Vec<&ContentBlock> = ev
            .iter()
            .filter_map(|e| match e {
                StreamEvent::BlockStop { block, .. } => Some(block),
                _ => None,
            })
            .collect();
        assert!(
            matches!(blocks[0], ContentBlock::Thinking { signature: Some(s), .. } if s == "EqQB")
        );
        assert!(matches!(blocks[1], ContentBlock::Text { text } if text == "Reading."));
        assert!(
            matches!(blocks[2], ContentBlock::ToolUse { input, .. } if input["path"] == "a.rs")
        );
        match ev.last().unwrap() {
            StreamEvent::Finished { stop, usage, .. } => {
                assert_eq!(*stop, StopReason::ToolUse);
                assert_eq!(usage.cache_read, 2000);
                assert_eq!(usage.output, 42);
            }
            _ => panic!(),
        }
    }

    #[test]
    fn fallback_boundary_drops_declined_thinking_and_keeps_the_block() {
        let ev = run(&[
            r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"output_tokens":0}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"x","signature":"s"}}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":"partial "}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"fallback","from":{"model":"claude-opus-5-5"},"to":{"model":"claude-opus-4-8"}}}"#,
            r#"{"type":"content_block_start","index":3,"content_block":{"type":"text","text":"continued"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#,
        ]);
        let blocks: Vec<&ContentBlock> = ev
            .iter()
            .filter_map(|e| match e {
                StreamEvent::BlockStop { block, .. } => Some(block),
                _ => None,
            })
            .collect();
        assert_eq!(blocks.len(), 3);
        assert!(matches!(blocks[0], ContentBlock::Text { .. }));
        assert!(
            matches!(blocks[1], ContentBlock::Opaque { raw, .. } if raw.contains("\"fallback\""))
        );
        let notes = match ev.last().unwrap() {
            StreamEvent::Finished { notes, .. } => notes.clone(),
            _ => panic!(),
        };
        assert!(notes[0].text.contains("claude-opus-4-8 answered instead"));
    }

    #[test]
    fn refusals_discard_partial_output() {
        let ev = run(&[
            r#"{"type":"message_start","message":{"model":"claude-opus-5-5","usage":{"input_tokens":5,"output_tokens":0}}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":"Sure, "}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"refusal","stop_details":{"type":"refusal","category":"cyber"}},"usage":{"output_tokens":2}}"#,
        ]);
        assert!(
            !ev.iter()
                .any(|e| matches!(e, StreamEvent::BlockStop { .. }))
        );
        assert!(
            matches!(ev.last(), Some(StreamEvent::Finished { stop: StopReason::Refusal { category: Some(c) }, .. }) if c == "cyber")
        );
    }

    #[test]
    fn errors_map_to_provider_errors() {
        assert!(matches!(
            classify(
                400,
                r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 1200000 tokens > 1000000 maximum"}}"#,
                None
            ),
            ProviderError::ContextOverflow(_)
        ));
        assert!(matches!(
            classify(
                401,
                r#"{"error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
                None
            ),
            ProviderError::Auth(_)
        ));
        assert!(
            classify(
                529,
                r#"{"error":{"type":"overloaded_error","message":"Overloaded"}}"#,
                None
            )
            .retryable()
        );
    }

    #[test]
    fn a_spend_limit_429_is_not_retried_and_a_rate_limit_is() {
        let rate = classify(
            429,
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"Number of request tokens has exceeded your per-minute rate limit"}}"#,
            Some(7),
        );
        assert!(rate.retryable());
        assert_eq!(rate.retry_after_secs(), Some(7));
        for body in [
            r#"{"type":"error","error":{"type":"enforced_spend_limit_reached","message":"You have reached your specified workspace API usage limits."}}"#,
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"This request would exceed your organization's monthly spend limit."}}"#,
        ] {
            let e = classify(429, body, None);
            assert!(!e.retryable(), "{e}");
            assert_eq!(e.retry_after_secs(), None);
            let ProviderError::Other(text) = &e else {
                panic!("{e:?}")
            };
            assert!(text.starts_with("Anthropic: "), "{text}");
            let said = serde_json::from_str::<Value>(body).unwrap()["error"]["message"]
                .as_str()
                .unwrap()
                .to_string();
            assert!(text.ends_with(&said), "the provider's own words: {text}");
        }
    }
}
