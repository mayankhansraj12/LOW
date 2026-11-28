//! Anthropic Messages API adapter (raw HTTP; Rust has no official SDK).
//!
//! Wire rules (API version `2026-10-21`):
//! - never send `temperature` / `top_p` / `top_k` (400 on this version);
//! - adaptive thinking with summarised display; depth via `output_config.effort`;
//! - `eager_input_streaming` on every tool (inputs are validated by the engine);
//! - prompt caching: a breakpoint on the system prompt plus top-level auto placement;
//! - history is append-only; thinking blocks (with signatures) and `fallback` blocks are
//!   replayed unchanged, and blocks the API does not want back are dropped at assembly;
//! - check `stop_reason == "refusal"` before using content (partial output is discarded).

use crate::http::{self, Secret};
use crate::sse::SseParser;
use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{
    BlockKind, Capabilities, ContentBlock, ModelInfo, ProviderKind, ProviderNote, ReasoningKind,
    ReasoningLevel, ResultPart, Role, StopReason, StreamEvent, Timings, Usage,
};
use serde_json::{Map, Value, json};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
pub const DEFAULT_MODEL: &str = "claude-opus-5-5";

/// Built-in model table. Prices live in `low-core`'s price book (`prices.toml`).
pub fn models() -> Vec<ModelInfo> {
    let caps = |levels: &[ReasoningLevel]| Capabilities {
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
            m
        })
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

pub struct Anthropic {
    id: String,
    base_url: String,
    key: Secret,
    http: reqwest::Client,
    fallbacks: bool,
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
        }
    }

    fn request(&self, path: &str, fallbacks: bool) -> reqwest::RequestBuilder {
        let mut rb = self
            .http
            .post(format!("{}{path}", self.base_url))
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        if fallbacks {
            rb = rb.header("anthropic-beta", FALLBACK_BETA);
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
    })
}

fn messages_json(req: &ChatRequest) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(req.messages.len());
    for m in req.messages.iter() {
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
        out.push(json!({"role": role, "content": content}));
    }
    out
}

/// Request body. Deterministic for identical requests (prompt caching is a prefix match).
pub fn build_body(req: &ChatRequest, fallbacks: bool) -> Value {
    let info = model_info(&req.model);
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    body.insert(
        "max_tokens".into(),
        json!(req.max_output.clamp(1024, info.max_output)),
    );
    body.insert("stream".into(), json!(true));
    if !req.system.is_empty() {
        body.insert(
            "system".into(),
            json!([{"type": "text", "text": &*req.system, "cache_control": {"type": "ephemeral"}}]),
        );
    }
    body.insert("messages".into(), Value::Array(messages_json(req)));
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema, "eager_input_streaming": true}))
            .collect();
        body.insert("tools".into(), Value::Array(tools));
    }
    body.insert(
        "thinking".into(),
        json!({"type": "adaptive", "display": "summarized"}),
    );
    if let Some(level) = req.reasoning.level {
        body.insert(
            "output_config".into(),
            json!({"effort": effort_word(level)}),
        );
    }
    // Auto-place a cache breakpoint on the growing tail.
    body.insert("cache_control".into(), json!({"type": "ephemeral"}));
    if fallbacks && supports_fallbacks(&req.model) {
        body.insert("fallbacks".into(), json!("default"));
    }
    for (k, v) in &req.extra {
        body.insert(k.clone(), v.clone());
    }
    Value::Object(body)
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
    /// Blocks LOW does not interpret (redacted_thinking, fallback, server tools): kept as JSON.
    Opaque(Value),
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
        }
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
                    _ => Acc::Opaque(cb),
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
                    _ => {}
                }
            }
            "content_block_stop" => {}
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
        let mut notes = Vec::new();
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
                    Acc::Opaque(v) => {
                        let t = v.get("type").and_then(Value::as_str).unwrap_or("");
                        if before_boundary && matches!(t, "redacted_thinking" | "server_tool_use") {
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
        out.push(StreamEvent::Finished {
            stop,
            usage: self.usage,
            timings: Some(timings),
            notes,
        });
    }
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
        let use_fallbacks = self.fallbacks && supports_fallbacks(&req.model);
        let body = build_body(&req, self.fallbacks);
        let url = format!("{}/v1/messages", self.base_url);
        let sent_at = Instant::now();
        let send = self
            .request("/v1/messages", use_fallbacks)
            .json(&body)
            .send();
        let resp = tokio::select! {
            r = send => r.map_err(|e| ProviderError::Connect { url: url.clone(), detail: e.to_string() })?,
            _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
        };
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let retry = http::retry_after(resp.headers());
            let text = resp.text().await.unwrap_or_default();
            return Err(classify(status, &text, retry));
        }
        let (tx, rx) = mpsc::channel::<Result<StreamEvent, ProviderError>>(256);
        let model = req.model.clone();
        tokio::spawn(async move {
            let mut bytes = resp.bytes_stream();
            let mut sse = SseParser::new();
            let mut st = AnthropicStream::new(&model);
            st.sent_at = sent_at;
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
        let full = build_body(req, false);
        let mut body = Map::new();
        for k in ["model", "system", "messages", "tools", "thinking"] {
            if let Some(v) = full.get(k) {
                body.insert(k.into(), v.clone());
            }
        }
        let resp = self
            .request("/v1/messages/count_tokens", false)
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
        assert_eq!(
            b["thinking"],
            json!({"type": "adaptive", "display": "summarized"})
        );
        assert_eq!(b["output_config"]["effort"], "xhigh");
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["cache_control"]["type"], "ephemeral");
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
}
