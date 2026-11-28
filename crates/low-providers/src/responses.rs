//! OpenAI's Responses API on the ChatGPT plan route (`POST {base}/responses`), used after
//! signing in with ChatGPT.
//!
//! The request body is built from an allow-list ([`build_body`]): the route refuses
//! sampling settings, an output cap, server-side state and hosted tools, so none of
//! [`FORBIDDEN_FIELDS`] is ever sent. LOW's tools go inside one tool namespace
//! ([`NAMESPACE`]). Stream events become [`StreamEvent`]s through [`ResponsesStream`];
//! error answers become [`ProviderError`]s through [`classify`], so the engine retries
//! only what may succeed (never the usage-limit 429).
//!
//! The bearer token comes from a [`TokenSource`] before every request; a 401 asks it once
//! for another token and sends the request again.

use crate::auth::TokenSource;
use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use async_trait::async_trait;
use low_types::{ModelInfo, ProviderKind, StreamEvent};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The tool namespace LOW's own tools are sent in.
pub const NAMESPACE: &str = "low";

/// Top-level request fields the ChatGPT plan route refuses (or that would keep state on
/// the server). Never sent.
pub const FORBIDDEN_FIELDS: [&str; 17] = [
    "background",
    "conversation",
    "max_output_tokens",
    "max_tool_calls",
    "metadata",
    "moderation",
    "multi_agent",
    "prompt",
    "prompt_cache_retention",
    "safety_identifier",
    "temperature",
    "top_logprobs",
    "top_p",
    "truncation",
    "user",
    "previous_response_id",
    "service_tier",
];

/// A Responses API provider for one ChatGPT plan slot.
pub struct OpenAiResponses {
    id: String,
    base_url: String,
    auth: Arc<dyn TokenSource>,
    http: reqwest::Client,
    /// Optional fields the route said it does not support; left out from then on.
    dropped: Mutex<BTreeSet<&'static str>>,
}

impl OpenAiResponses {
    /// `base_url` is the API base ending in `/v1`.
    pub fn new(id: impl Into<String>, base_url: &str, auth: Arc<dyn TokenSource>) -> Self {
        Self {
            id: id.into(),
            base_url: base_url.trim_end_matches('/').to_string(),
            auth,
            http: crate::http::client(Duration::from_secs(10)),
            dropped: Mutex::new(BTreeSet::new()),
        }
    }
}

/// The optional parts of a request body, turned off one by one when the route says it
/// does not support them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyOptions {
    /// `include: ["reasoning.encrypted_content"]`, so reasoning can be replayed.
    pub encrypted_reasoning: bool,
    /// `reasoning.summary: "auto"`, for the reasoning text shown to the user.
    pub reasoning_summary: bool,
}

impl Default for BodyOptions {
    fn default() -> Self {
        Self {
            encrypted_reasoning: true,
            reasoning_summary: true,
        }
    }
}

/// The JSON body for `req`: a pure function of the request and the options.
pub fn build_body(req: &ChatRequest, opts: &BodyOptions) -> Value {
    let _ = (req, opts);
    unimplemented!("not implemented")
}

/// Turns the route's stream events into [`StreamEvent`]s.
pub struct ResponsesStream {
    model: String,
}

impl ResponsesStream {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
        }
    }

    /// Fold in one event (the `data` of an SSE event, with its `type`), adding what it
    /// means to `out`. `Ok(true)` once the response is over.
    pub fn on_event(
        &mut self,
        event: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<bool, ProviderError> {
        let _ = (&self.model, event, out);
        Err(ProviderError::Other("not implemented".into()))
    }
}

/// The error for an answer other than success: its HTTP status, body, `Retry-After`
/// seconds and request id (`x-request-id` or `openai-request-id`), which the text names.
pub fn classify(
    status: u16,
    body: &str,
    retry_after: Option<u64>,
    request_id: Option<&str>,
) -> ProviderError {
    let _ = (status, body, retry_after, request_id);
    ProviderError::Other("not implemented".into())
}

/// The models a `GET {base}/models` answer lists for the picker, in the server's order.
pub fn parse_models(v: &Value) -> Vec<ModelInfo> {
    let _ = v;
    unimplemented!("not implemented")
}

#[async_trait]
impl Provider for OpenAiResponses {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> ProviderKind {
        ProviderKind::OpenAiResponses
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, ProviderError> {
        let _ = (&self.base_url, &self.auth, &self.http, &self.dropped);
        Err(ProviderError::Other("not implemented".into()))
    }

    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let _ = (req, cancel);
        Err(ProviderError::Other("not implemented".into()))
    }

    fn cache_profile(&self) -> CacheProfile {
        CacheProfile {
            kind: CacheKind::AutoPrefix,
            read_tps: 50_000.0,
            strict_history: false,
            recurrent: false,
        }
    }
}
