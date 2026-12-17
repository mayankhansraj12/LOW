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
//!
//! Wire rules (OpenAI's preview limitations for this route):
//! - `store: false` and `stream: true` on every request; `input` is always an array;
//! - the system prompt is the first `input` item, a `developer` message, never top-level
//!   `instructions`: OpenAI's prompt-caching guide says "In the Responses API, models
//!   starting with GPT-6.2 append top-level instructions after input and bill those tokens
//!   at the uncached input rate, even on a cache hit. Put reusable instructions in the
//!   first developer message in input." A mid-conversation system message is a
//!   `developer` message too, never a `system` item;
//! - no `previous_response_id`: the whole history is sent each time, and reasoning is
//!   replayed from its encrypted content;
//! - function tools sit inside a namespace. A hosted tool is sent only when the request
//!   asks for one ([`ChatRequest::server_tools`]: web search as the built-in
//!   `{"type": "web_search"}`, after the namespace), which the engine does on the plan
//!   route only when `[providers.<id>] web_search = true`. Its `web_search_call` items
//!   come back as [`ContentBlock::Opaque`] and replay as they came; the answer's
//!   `url_citation` annotations become [`StreamEvent::Sources`], for display only.
//!
//! Web search refused (`refuses_search`): a 400 to a body that carried the search tool,
//! whose `error.param` is `tools` or the search tool's own `tools[i]`, or whose code or
//! message names `web_search`, "web search" or a "hosted tool", drops the tool and sends
//! the same request again, once. The refusal is remembered per provider id and model
//! ([`FIELD_WEB_SEARCH`] in the refusals store), so later requests and processes leave
//! the tool out, and a note says "ChatGPT plan: web search is not available for this
//! model."
//!
//! Body size (L-01): the plan route refuses an uncompressed body over about 1 MiB and
//! decodes zstd. So on [`OpenAiResponses::plan_route`] a JSON body over [`COMPRESS_OVER`]
//! goes out zstd-compressed with `content-encoding: zstd` (a standard HTTP header, not
//! another client's); a smaller one is sent byte for byte as before. If the route refuses
//! the encoding, that is remembered and the body is sent plain, once. A body still over
//! [`BODY_LIMIT`] is [`ProviderError::BodyTooLarge`] without a request, as is an HTTP 413.
//! `[providers.<id>] body_encoding = "none"` ([`BodyEncoding::None`]) never compresses.
//!
//! Refusals (L-02): an optional field the route refused is remembered in the
//! [`crate::Refusals`] store by provider id, model and field, so a later process (or a new
//! provider value over the same store) leaves it out from the first request.
//!
//! Caching: the route caches a request's prefix on its own, so the body is a pure
//! function of the request (sorted keys, system prompt and tools fixed for an epoch,
//! reasoning replayed byte for byte, no timestamps), and `prompt_cache_key` carries the
//! session's [`ChatRequest::cache_key`] so its turns reach the same cache. On GPT-5.6 and
//! later ([`explicit_cache`]) the request also sets `prompt_cache_options` in explicit
//! mode with up to [`MAX_BREAKPOINTS`] `prompt_cache_breakpoint`s ([`BodyOptions`]); the
//! items that can take one then always use the content-array form, so an item's bytes
//! differ between requests only by the marker. On GPT-6 and later
//! ([`configuration_updates`]) an effort change inside the epoch is a
//! `configuration_update` item, so the top-level `reasoning.effort` (part of the cache
//! key) stays. Each of these is optional like `include`: refused once, it is left out
//! from then on, with a notice and a warning in the log, since the bodies change. The
//! ChatGPT plan route sends none of the three ([`OpenAiResponses::plan_route`]).

use crate::auth::TokenSource;
use crate::http::{self, Secret};
use crate::sse::SseParser;
use crate::{
    CacheKind, CacheProfile, CancellationToken, ChatRequest, EventStream, Provider, ProviderError,
};
use async_trait::async_trait;
use futures_util::StreamExt;
use low_types::{
    BlockKind, CHATGPT_USAGE_URL, CacheTtl, Capabilities, ContentBlock, Control, HostedCall,
    HostedPhase, ImageTokens, InputLimits, MediaDetail, Message, ModelInfo, ProviderKind,
    ProviderNote, ReasoningKind, ReasoningLevel, ResultPart, Role, Route, StopReason, StreamEvent,
    Timings, Usage, result_text,
};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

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

/// What the namespace tells the model about LOW's tools.
const NAMESPACE_DESCRIPTION: &str = "Tools LOW runs on this computer.";

/// The window assumed for a listed model whose catalog entry gives none.
pub const DEFAULT_CONTEXT_WINDOW: u32 = 128_000;

/// The optional fields, by the `error.param` the route names when it refuses one.
const OPT_INCLUDE: &str = "include";
const OPT_SUMMARY: &str = "reasoning.summary";
const OPT_CACHE_KEY: &str = "prompt_cache_key";
const OPT_CACHE_OPTIONS: &str = "prompt_cache_options";
const OPT_BREAKPOINT: &str = "prompt_cache_breakpoint";
const OPT_CONFIG_UPDATE: &str = "configuration_update";

/// The refusals-store field for the hosted web search tool a model refused: remembered
/// per model, so its requests leave the tool out.
pub const FIELD_WEB_SEARCH: &str = "web_search";

/// The refusals-store field for an `input_file` part (a PDF) a model refused: remembered
/// per model, and [`OpenAiResponses::input_limits`] then says `pdf: false`, so the engine
/// sends the PDF's text.
pub const FIELD_INPUT_FILE: &str = "input_file";

/// The refusals-store field for `detail` on an `input_file` part a model refused:
/// remembered per model, and the parts go without it.
pub const FIELD_FILE_DETAIL: &str = "input_file.detail";

/// What the notice says when the plan route refused a PDF for a model.
pub const INPUT_FILE_REFUSED: &str = "The ChatGPT plan route did not take a PDF for this model; \
     LOW sends the text of PDFs from now on. Send the message again.";

/// The room a plan-route request keeps for everything but files: [`BODY_LIMIT`] less this
/// is [`low_types::InputLimits::files_room`].
pub const TEXT_ROOM: u64 = 256 * 1024;

/// What the notice says when the plan route refused web search for a model.
pub const SEARCH_REFUSED: &str = "ChatGPT plan: web search is not available for this model.";

/// Every optional field, for reading the refusals store.
const OPTIONAL_FIELDS: [&str; 9] = [
    OPT_INCLUDE,
    OPT_SUMMARY,
    OPT_CACHE_KEY,
    OPT_CACHE_OPTIONS,
    OPT_BREAKPOINT,
    OPT_CONFIG_UPDATE,
    FIELD_WEB_SEARCH,
    FIELD_INPUT_FILE,
    FIELD_FILE_DETAIL,
];

/// A JSON body larger than this goes out zstd-compressed on the plan route.
pub const COMPRESS_OVER: usize = 768 * 1024;

/// The largest body the plan route takes, as sent (about 1 MiB uncompressed).
pub const BODY_LIMIT: u64 = 1024 * 1024;

/// The refusals-store field for a refused `content-encoding: zstd`, remembered for the
/// whole route ([`ROUTE_WIDE`]), not per model.
pub const FIELD_ENCODING: &str = "content-encoding";

/// The model key of a refusal that holds for every model of the route.
pub const ROUTE_WIDE: &str = "*";

/// Whether request bodies may be compressed (`[providers.<id>] body_encoding`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BodyEncoding {
    /// zstd for a body over [`COMPRESS_OVER`] on the plan route.
    #[default]
    Auto,
    /// Always plain JSON.
    None,
}

/// The most explicit breakpoints a request carries: four cache writes per request, and
/// one kept free as the guide's implicit mode would.
pub const MAX_BREAKPOINTS: usize = 3;

/// The most an image may weigh on the plan route, as sent and before base64: three fit
/// its byte room (plan-attachments 3.4, 5.8).
pub const PLAN_IMAGE_MAX_BYTES: u64 = 250 * 1024;

/// A GPT model id's version, `gpt-6.2-sol` → `(6, 2)`, `gpt-6-luna` → `(6, 0)`.
pub fn gpt_version(model: &str) -> Option<(u32, u32)> {
    let rest = model.strip_prefix("openai/").unwrap_or(model);
    let rest = rest.strip_prefix("gpt-")?;
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(rest.len());
    let mut parts = rest[..end].split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = match parts.next() {
        Some(m) => m.parse().ok()?,
        None => 0,
    };
    Some((major, minor))
}

/// Whether `model` takes `prompt_cache_options` and explicit `prompt_cache_breakpoint`s
/// (GPT-5.6 and later).
pub fn explicit_cache(model: &str) -> bool {
    gpt_version(model).is_some_and(|v| v >= (5, 6))
}

/// Whether `model` takes a `configuration_update` input item to change the effort inside
/// the conversation without rewriting the prefix ("supported GPT-6 and later models").
pub fn configuration_updates(model: &str) -> bool {
    gpt_version(model).is_some_and(|v| v >= (6, 0))
}

/// The route's name for a cache lifetime: its default 30 minutes, or 12 hours.
fn ttl_word(ttl: CacheTtl) -> &'static str {
    match ttl {
        CacheTtl::Short => "30m",
        CacheTtl::Long => "12h",
    }
}

/// A Responses API provider for one ChatGPT plan slot.
pub struct OpenAiResponses {
    id: String,
    base_url: String,
    auth: Arc<dyn TokenSource>,
    http: reqwest::Client,
    /// Optional fields the route said it does not support; left out from then on.
    dropped: Mutex<BTreeSet<&'static str>>,
    /// Per model, the optional fields the refusals store remembers (read once a model).
    remembered: Mutex<BTreeMap<String, BTreeSet<&'static str>>>,
    /// Where refusals are remembered across processes (L-02); nothing by default.
    refusals: Arc<dyn crate::Refusals>,
    /// Bodies over this many bytes go out zstd-compressed: the plan route's
    /// [`COMPRESS_OVER`], `None` elsewhere or with [`BodyEncoding::None`].
    compress_over: Option<usize>,
    /// The largest body sent: the plan route's [`BODY_LIMIT`].
    limit: Option<u64>,
    /// The route refused compressed bodies (this run, or remembered); `None` until the
    /// store was read.
    encoding_refused: Mutex<Option<bool>>,
    /// The efforts each model takes, as the plan's model list names them; `None` for a
    /// model it does not name ([`OpenAiResponses::with_efforts`]).
    efforts: Arc<EffortsOf>,
}

/// Where a provider learns the efforts a model takes ([`OpenAiResponses::with_efforts`]).
type EffortsOf = dyn Fn(&str) -> Option<Efforts> + Send + Sync;

impl OpenAiResponses {
    /// `base_url` is the API base ending in `/v1`.
    pub fn new(id: impl Into<String>, base_url: &str, auth: Arc<dyn TokenSource>) -> Self {
        Self {
            id: id.into(),
            base_url: base_url.trim_end_matches('/').to_string(),
            auth,
            http: crate::http::client(Duration::from_secs(10)),
            dropped: Mutex::new(BTreeSet::new()),
            remembered: Mutex::new(BTreeMap::new()),
            refusals: Arc::new(crate::NoRefusals),
            compress_over: None,
            limit: None,
            encoding_refused: Mutex::new(None),
            efforts: Arc::new(|_| None),
        }
    }

    /// Whether bodies over [`COMPRESS_OVER`] are compressed on the plan route
    /// (`[providers.<id>] body_encoding`). Elsewhere this changes nothing.
    pub fn with_body_encoding(mut self, encoding: BodyEncoding) -> Self {
        self.compress_over = match encoding {
            BodyEncoding::Auto if self.limit.is_some() => Some(COMPRESS_OVER),
            _ => None,
        };
        self
    }

    /// Where the efforts a model takes come from: the plan's model list, read when a
    /// request is built (it can arrive after the session opened). A model it does not name
    /// gets low, medium and high.
    pub fn with_efforts(
        mut self,
        efforts: impl Fn(&str) -> Option<Efforts> + Send + Sync + 'static,
    ) -> Self {
        self.efforts = Arc::new(efforts);
        self
    }

    /// Remember refused fields in `store` (per provider id, model and field) from now on.
    pub fn with_refusals(mut self, store: Arc<dyn crate::Refusals>) -> Self {
        self.refusals = store;
        self
    }

    /// The store refusals are remembered in.
    pub fn refusals(&self) -> &Arc<dyn crate::Refusals> {
        &self.refusals
    }

    /// The ChatGPT plan route as LOW uses it: without `prompt_cache_options`, explicit
    /// breakpoints or `configuration_update` items. Plan models refuse them (gpt-6-luna
    /// answers `invalid_parameter` for the options and `subscription_sharing_unsupported_
    /// capability` naming only `input` for an update), and each refusal costs a failed
    /// request. The route caches on its own (implicit mode, `prompt_cache_key`); an effort
    /// change replaces the top-level effort, which the engine warns re-reads the
    /// conversation once.
    ///
    /// Bodies over [`COMPRESS_OVER`] go out zstd-compressed, and none over [`BODY_LIMIT`]
    /// is sent ([`BodyEncoding`]).
    pub fn plan_route(id: impl Into<String>, base_url: &str, auth: Arc<dyn TokenSource>) -> Self {
        let mut p = Self::new(id, base_url, auth);
        p.limit = Some(BODY_LIMIT);
        p.compress_over = Some(COMPRESS_OVER);
        for field in [OPT_CACHE_OPTIONS, OPT_BREAKPOINT, OPT_CONFIG_UPDATE] {
            p.drop_field(field);
        }
        p
    }

    /// Whether a body option is on: false once the route refused it, or for the plan
    /// route's defaults ([`OpenAiResponses::plan_route`]).
    pub fn sends(&self, field: &str) -> bool {
        !self
            .dropped
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(field)
    }

    /// The optional fields the refusals store remembers for `model`, read once.
    fn remembered(&self, model: &str) -> BTreeSet<&'static str> {
        let mut map = self.remembered.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(model.to_string())
            .or_insert_with(|| {
                self.refusals
                    .load(&self.id, model)
                    .iter()
                    .filter_map(|f| OPTIONAL_FIELDS.iter().find(|o| **o == f.as_str()))
                    .copied()
                    .collect()
            })
            .clone()
    }

    fn options(&self, model: &str) -> BodyOptions {
        let mut dropped = self
            .dropped
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        dropped.extend(self.remembered(model));
        BodyOptions {
            encrypted_reasoning: !dropped.contains(OPT_INCLUDE),
            reasoning_summary: !dropped.contains(OPT_SUMMARY),
            cache_key: !dropped.contains(OPT_CACHE_KEY),
            cache_options: !dropped.contains(OPT_CACHE_OPTIONS),
            cache_breakpoints: !dropped.contains(OPT_BREAKPOINT),
            configuration_update: !dropped.contains(OPT_CONFIG_UPDATE),
            web_search: !dropped.contains(FIELD_WEB_SEARCH),
            file_detail: !dropped.contains(FIELD_FILE_DETAIL),
            efforts: (self.efforts)(model),
        }
    }

    /// `model` refused `field` of a file part ([`FIELD_INPUT_FILE`], [`FIELD_FILE_DETAIL`]):
    /// remember it for that model, this run and in the store. `false` when that was already
    /// known.
    fn refuse_file_field(&self, model: &str, field: &'static str) -> bool {
        self.refuse_for(model, field)
    }

    /// Remember that `model` refused `field`, this run and in the store. `false` when that
    /// was already known. Checked and recorded under one lock, so of two requests refused
    /// at once exactly one is the first.
    fn refuse_for(&self, model: &str, field: &'static str) -> bool {
        // Read what the store remembers first, so a field it knows is not fresh.
        let _ = self.remembered(model);
        let fresh = self
            .remembered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(model.to_string())
            .or_default()
            .insert(field);
        if fresh {
            self.refusals.remember(&self.id, model, field);
        }
        fresh
    }

    /// What `model` takes of attached files on this route (plan-attachments 4.2, 5.8):
    /// images at 1,568 px and at most 250 KB each, PDFs as `input_file` where the model
    /// reads images and has not refused one, `detail` on them unless refused, and, on the
    /// plan route, [`BODY_LIMIT`] less [`TEXT_ROOM`] of files per request.
    pub fn input_limits(&self, model: &str, caps: Option<&Capabilities>) -> InputLimits {
        let refused = self.remembered(model);
        let vision = caps.is_none_or(|c| c.vision);
        InputLimits {
            route: Route::ChatgptPlan,
            vision,
            pdf: vision && !refused.contains(FIELD_INPUT_FILE),
            image_types: crate::openai_chat::IMAGE_TYPES
                .iter()
                .map(|t| t.to_string())
                .collect(),
            image_edge: 1_568,
            image_max_bytes: PLAN_IMAGE_MAX_BYTES,
            image_tokens: ImageTokens::Patch {
                px: 32,
                max_tokens: 3_000,
                times_1000: 1_200,
            },
            max_images: 1_500,
            pdf_max_pages: 600,
            pdf_max_bytes: low_types::FILE_MAX_BYTES,
            pdf_page_tokens: crate::openai_chat::pdf_page_tokens(model),
            pdf_detail: !refused.contains(FIELD_FILE_DETAIL),
            files_room: self.limit.map(|l| l.saturating_sub(TEXT_ROOM)),
        }
    }

    /// `model` refused the hosted web search tool: leave it out of that model's requests
    /// from now on, and remember it in the store. `false` when that was already known.
    fn refuse_search(&self, model: &str) -> bool {
        self.refuse_for(model, FIELD_WEB_SEARCH)
    }

    /// Whether `model`'s requests leave the hosted web search tool out: it refused it, this
    /// run or as remembered.
    pub fn search_refused(&self, model: &str) -> bool {
        self.remembered(model).contains(FIELD_WEB_SEARCH)
    }

    /// Leave `field` out from now on. `false` when it already was.
    fn drop_field(&self, field: &'static str) -> bool {
        self.dropped
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(field)
    }

    /// `model`'s request refused `field`: leave it out from now on, and remember it in the
    /// store. `false` when it already was left out.
    fn refuse_field(&self, model: &str, field: &'static str) -> bool {
        let fresh = self.drop_field(field);
        if fresh {
            self.refusals.remember(&self.id, model, field);
        }
        fresh
    }

    /// Whether the route refused compressed bodies, this run or as remembered.
    fn encoding_refused(&self) -> bool {
        let mut known = self
            .encoding_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *known.get_or_insert_with(|| {
            self.refusals
                .load(&self.id, ROUTE_WIDE)
                .iter()
                .any(|f| f == FIELD_ENCODING)
        })
    }

    /// The route refused `content-encoding: zstd`: send plain from now on, and remember it.
    /// `false` when that was already known.
    fn refuse_encoding(&self) -> bool {
        if self.encoding_refused() {
            return false;
        }
        let was = self
            .encoding_refused
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .replace(true);
        if was == Some(true) {
            return false;
        }
        self.refusals.remember(&self.id, ROUTE_WIDE, FIELD_ENCODING);
        true
    }

    /// The bytes to send for `json` and whether they are zstd-compressed.
    fn encode(&self, json: Vec<u8>) -> (Vec<u8>, bool) {
        match self.compress_over {
            Some(over) if json.len() > over && !self.encoding_refused() => {
                (crate::body::zstd(&json), true)
            }
            _ => (json, false),
        }
    }

    async fn send(
        &self,
        rb: reqwest::RequestBuilder,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, ProviderError> {
        tokio::select! {
            r = rb.send() => r.map_err(|e| ProviderError::Connect { url: url.to_string(), detail: e.to_string() }),
            _ = cancel.cancelled() => Err(ProviderError::Cancelled),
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
    /// `prompt_cache_key`, when the request has a [`ChatRequest::cache_key`].
    pub cache_key: bool,
    /// `prompt_cache_options` (mode and the tail's lifetime), on [`explicit_cache`] models.
    pub cache_options: bool,
    /// Explicit `prompt_cache_breakpoint`s (needs `cache_options`): user messages and tool
    /// outputs in their content-array form, the epoch's first user message marked with the
    /// stable lifetime and the newest two turns' last items with the tail's. Off, the
    /// cache options ask for implicit mode and the items keep their string form.
    pub cache_breakpoints: bool,
    /// Control messages as `configuration_update` items, on [`configuration_updates`]
    /// models; off, the latest effort change replaces the top-level effort.
    pub configuration_update: bool,
    /// The hosted `web_search` tool, when the request asks for it
    /// ([`ChatRequest::server_tools`]); off once the model refused it.
    pub web_search: bool,
    /// `detail` on an `input_file` part, where the engine set one; off once the model
    /// refused it ([`FIELD_FILE_DETAIL`]).
    pub file_detail: bool,
    /// The efforts the model takes, from the plan's model list; `None` when it does not
    /// say, and the model gets low, medium and high ([`effort_word`]).
    pub efforts: Option<Efforts>,
}

impl Default for BodyOptions {
    fn default() -> Self {
        Self {
            encrypted_reasoning: true,
            reasoning_summary: true,
            cache_key: true,
            cache_options: true,
            cache_breakpoints: true,
            configuration_update: true,
            web_search: true,
            file_detail: true,
            efforts: None,
        }
    }
}

impl BodyOptions {
    /// Whether `model`'s request carries `prompt_cache_options`.
    fn sends_cache_options(&self, model: &str) -> bool {
        self.cache_options && explicit_cache(model)
    }

    /// Whether `model`'s request carries explicit breakpoints.
    fn sends_breakpoints(&self, model: &str) -> bool {
        self.sends_cache_options(model) && self.cache_breakpoints
    }

    /// Whether `model`'s request renders control messages.
    fn sends_configuration_updates(&self, model: &str) -> bool {
        self.configuration_update && configuration_updates(model)
    }
}

/// The route's effort word for `l`. With the model's own `efforts`, a level it takes is
/// sent as it is (`off` as `none`), another as the nearest lower one it takes (else its
/// lowest), and `off` it does not take sends no reasoning settings at all. Without them:
/// low, medium and high as they are, anything above clamped to `high`, and no `off`.
fn effort_word(l: ReasoningLevel, efforts: Option<Efforts>) -> Option<&'static str> {
    let Some(efforts) = efforts else {
        return match l {
            ReasoningLevel::Off => None,
            ReasoningLevel::Low => Some("low"),
            ReasoningLevel::Medium => Some("medium"),
            ReasoningLevel::High | ReasoningLevel::XHigh | ReasoningLevel::Max => Some("high"),
        };
    };
    efforts.fit(l).map(wire_effort)
}

/// The word the route uses for a level.
fn wire_effort(l: ReasoningLevel) -> &'static str {
    match l {
        ReasoningLevel::Off => "none",
        l => l.as_str(),
    }
}

/// The levels a model takes, as its entry in the plan's model list names them
/// (`supported_reasoning_levels`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Efforts(u8);

impl Efforts {
    /// What one entry of a `/models` answer lists in `supported_reasoning_levels`
    /// (`{"effort": "xhigh", …}` or a bare word): `none` as `off`; words LOW has no level
    /// for (`minimal`, …) left out. `None` when the entry has no such list.
    pub fn listed(model: &Value) -> Option<Self> {
        let levels = model.get("supported_reasoning_levels")?.as_array()?;
        Some(Self::of(levels.iter().filter_map(
            |l| match l.get("effort").unwrap_or(l).as_str()? {
                "none" => Some(ReasoningLevel::Off),
                "low" => Some(ReasoningLevel::Low),
                "medium" => Some(ReasoningLevel::Medium),
                "high" => Some(ReasoningLevel::High),
                "xhigh" => Some(ReasoningLevel::XHigh),
                "max" => Some(ReasoningLevel::Max),
                _ => None,
            },
        )))
    }

    /// A set of these levels.
    pub fn of(levels: impl IntoIterator<Item = ReasoningLevel>) -> Self {
        Self(levels.into_iter().fold(0, |m, l| m | Self::bit(l)))
    }

    fn bit(l: ReasoningLevel) -> u8 {
        1 << ReasoningLevel::ALL
            .iter()
            .position(|x| *x == l)
            .unwrap_or(0)
    }

    pub fn contains(self, l: ReasoningLevel) -> bool {
        self.0 & Self::bit(l) != 0
    }

    /// The levels, lowest first.
    pub fn levels(self) -> Vec<ReasoningLevel> {
        ReasoningLevel::ALL
            .into_iter()
            .filter(|l| self.contains(*l))
            .collect()
    }

    /// The level sent for `l`: `l` when taken; `off` not taken sends none; another level
    /// the nearest lower one taken, else the lowest.
    pub fn fit(self, l: ReasoningLevel) -> Option<ReasoningLevel> {
        if self.contains(l) {
            return Some(l);
        }
        if l == ReasoningLevel::Off {
            return None;
        }
        let on = || {
            self.levels()
                .into_iter()
                .filter(|x| *x != ReasoningLevel::Off)
        };
        on().filter(|x| *x <= l).max().or_else(|| on().min())
    }
}

/// The headers that keep a session's requests on the machine holding its cache: the
/// session's cache key (`ChatRequest::cache_key`, a hash of LOW's session id) as
/// `session-id`, `thread-id` and `x-client-request-id`. None without a key.
pub fn session_headers(req: &ChatRequest) -> Vec<(&'static str, String)> {
    match req.cache_key.as_deref().filter(|k| !k.is_empty()) {
        Some(key) => ["session-id", "thread-id", "x-client-request-id"]
            .into_iter()
            .map(|h| (h, key.to_string()))
            .collect(),
        None => Vec::new(),
    }
}

/// The JSON body for `req`: a pure function of the request and the options.
///
/// Built from an allow-list: `req.extra`, `req.sampling` and `req.max_output` are never
/// copied, so no field the route refuses can slip in.
pub fn build_body(req: &ChatRequest, opts: &BodyOptions) -> Value {
    let mut body = Map::new();
    body.insert("model".into(), json!(req.model));
    // The system prompt opens `input` as a developer message, not top-level
    // `instructions`: OpenAI's prompt-caching guide says models from GPT-6.2 append
    // top-level instructions after input and bill them uncached even on a hit, and to
    // "put reusable instructions in the first developer message in input". There it is
    // part of the cached prefix, and of the leading tokens routing hashes.
    let mut input = Vec::new();
    if !req.system.is_empty() {
        input.push(json!({"type": "message", "role": "developer",
            "content": [{"type": "input_text", "text": &*req.system}]}));
    }
    input.extend(input_items(req, opts));
    body.insert("input".into(), Value::Array(input));
    let mut tools: Vec<Value> = Vec::new();
    if !req.tools.is_empty() {
        let fns: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "name": t.name, "description": t.description,
                    "parameters": t.input_schema, "strict": false})
            })
            .collect();
        tools.push(json!({"type": "namespace", "name": NAMESPACE,
            "description": NAMESPACE_DESCRIPTION, "tools": fns}));
    }
    // The route's own tools after LOW's namespace: the same place in every request.
    for t in req.server_tools.iter() {
        match t {
            crate::ServerTool::WebSearch { .. } if opts.web_search => {
                tools.push(json!({"type": "web_search"}))
            }
            crate::ServerTool::WebSearch { .. } => {}
        }
    }
    if !tools.is_empty() {
        body.insert("tools".into(), Value::Array(tools));
    }
    // The epoch's effort, or, when control messages are not rendered, the latest change
    // among them in its place (which rewrites the prefix: the route's cache key holds it).
    let level = if opts.sends_configuration_updates(&req.model) {
        req.reasoning.level
    } else {
        crate::openai_chat::latest_effort(&req.messages).or(req.reasoning.level)
    };
    let word = level.and_then(|l| effort_word(l, opts.efforts));
    if level != Some(ReasoningLevel::Off) || word.is_some() {
        let mut reasoning = Map::new();
        if let Some(word) = word {
            reasoning.insert("effort".into(), json!(word));
        }
        if opts.reasoning_summary && word != Some("none") {
            reasoning.insert("summary".into(), json!("auto"));
        }
        if !reasoning.is_empty() {
            body.insert("reasoning".into(), Value::Object(reasoning));
        }
    }
    if opts.encrypted_reasoning {
        body.insert("include".into(), json!(["reasoning.encrypted_content"]));
    }
    if opts.cache_key
        && let Some(key) = req.cache_key.as_deref().filter(|k| !k.is_empty())
    {
        body.insert(OPT_CACHE_KEY.into(), json!(key));
    }
    if opts.sends_cache_options(&req.model) {
        let mode = if opts.sends_breakpoints(&req.model) {
            "explicit"
        } else {
            "implicit"
        };
        body.insert(
            OPT_CACHE_OPTIONS.into(),
            json!({"mode": mode, "ttl": ttl_word(req.cache.tail_ttl)}),
        );
    }
    body.insert("store".into(), json!(false));
    body.insert("stream".into(), json!(true));
    Value::Object(body)
}

fn image_part(media_type: &str, data: &str) -> Value {
    json!({"type": "input_image", "image_url": format!("data:{media_type};base64,{data}"),
        "detail": "auto"})
}

/// `detail` as the route spells it.
fn detail_word(d: MediaDetail) -> &'static str {
    match d {
        MediaDetail::Low => "low",
        MediaDetail::High => "high",
        MediaDetail::Auto => "auto",
    }
}

/// An attached file's bytes ([`ContentBlock::Media`]): an `input_image` for an image, else
/// an `input_file` with its name (a PDF), each with the `detail` the engine chose. `detail`
/// on a file is left out once the model refused it.
fn media_part(
    media_type: &str,
    data: &str,
    name: Option<&str>,
    detail: Option<MediaDetail>,
    opts: &BodyOptions,
) -> Value {
    let url = format!("data:{media_type};base64,{data}");
    let (mut v, detail) = if media_type.starts_with("image/") {
        (json!({"type": "input_image", "image_url": url}), detail)
    } else {
        let mut f = json!({"type": "input_file", "file_data": url});
        if let Some(name) = name.filter(|n| !n.is_empty()) {
            f["filename"] = json!(name);
        }
        (f, detail.filter(|_| opts.file_detail))
    };
    if let Some(d) = detail {
        v["detail"] = json!(detail_word(d));
    }
    v
}

/// A reasoning item this adapter saved, to send back as it came. Only with its encrypted
/// content: with `store: false` the server keeps nothing to look an id up in.
fn replayable_reasoning(raw: &str, opts: &BodyOptions) -> Option<Value> {
    if !opts.encrypted_reasoning {
        return None;
    }
    let v: Value = serde_json::from_str(raw).ok()?;
    let ok = v.get("type").and_then(Value::as_str) == Some("reasoning")
        && v.get("encrypted_content")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty());
    ok.then_some(v)
}

/// A hosted tool's call this adapter saved (`web_search_call`), to send back as it came.
fn replayable_call(raw: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(raw).ok()?;
    (v.get("type").and_then(Value::as_str) == Some("web_search_call")).then_some(v)
}

/// Where an input item may take a breakpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// Not a place for one (assistant items, reasoning, developer messages, updates).
    None,
    /// A user message with the user's text: the first one is the epoch's opening.
    UserText,
    /// A tool output, or another user item (images).
    Other,
}

/// The input items being built, each with the message it came from and its [`Slot`].
struct Items<'a> {
    opts: &'a BodyOptions,
    /// Content-array forms, for breakpoints.
    arrays: bool,
    /// Control messages as `configuration_update` items.
    updates: bool,
    echo_reasoning: bool,
    values: Vec<Value>,
    slots: Vec<(usize, Slot)>,
    message: usize,
}

impl Items<'_> {
    fn push(&mut self, v: Value, slot: Slot) {
        self.values.push(v);
        self.slots.push((self.message, slot));
    }
}

/// The breakpoints of a request: the epoch's first user message with the stable
/// lifetime (it closes the tools and the system prompt too), and with the tail's lifetime
/// the newest item that can take one and the newest before the last message holding one,
/// where the previous request put its own (so the entry it wrote is found again). At
/// most [`MAX_BREAKPOINTS`], by index into [`input_items`]: the system prompt's developer
/// item goes in ahead of those in [`build_body`], unmarked and not counted here.
fn breakpoints(slots: &[(usize, Slot)], plan: low_types::CachePlan) -> Vec<(usize, CacheTtl)> {
    let mut out: Vec<(usize, CacheTtl)> = Vec::new();
    if let Some(first) = slots.iter().position(|(_, s)| *s == Slot::UserText) {
        out.push((first, plan.stable_ttl));
    }
    let able = |(_, s): &&(usize, Slot)| *s != Slot::None;
    if let Some(last) = slots.iter().rposition(|s| able(&s)) {
        let msg = slots[last].0;
        let prev = slots
            .iter()
            .enumerate()
            .rev()
            .find(|(_, s)| s.0 < msg && able(s))
            .map(|(i, _)| i);
        for i in prev.into_iter().chain([last]) {
            if !out.iter().any(|(j, _)| *j == i) {
                out.push((i, plan.tail_ttl));
            }
        }
    }
    out.truncate(MAX_BREAKPOINTS);
    out
}

/// Mark the last content part of `item` (a user message's `content`, a tool output's
/// `output`) as the end of a cached prefix.
fn mark(item: &mut Value, ttl: CacheTtl) {
    let key = if item.get("output").is_some() {
        "output"
    } else {
        "content"
    };
    if let Some(part) = item
        .get_mut(key)
        .and_then(Value::as_array_mut)
        .and_then(|a| a.last_mut())
        .and_then(Value::as_object_mut)
    {
        part.insert(
            OPT_BREAKPOINT.into(),
            json!({"mode": "explicit", "ttl": ttl_word(ttl)}),
        );
    }
}

fn input_items(req: &ChatRequest, opts: &BodyOptions) -> Vec<Value> {
    let mut items = Items {
        opts,
        arrays: opts.sends_breakpoints(&req.model),
        updates: opts.sends_configuration_updates(&req.model),
        echo_reasoning: req.echo_reasoning,
        values: Vec::with_capacity(req.messages.len()),
        slots: Vec::with_capacity(req.messages.len()),
        message: 0,
    };
    for (i, m) in req.messages.iter().enumerate() {
        items.message = i;
        message_items(m, &mut items);
    }
    let Items {
        mut values,
        mut slots,
        arrays,
        ..
    } = items;
    // Reasoning with nothing after it answers nothing; the route wants it followed.
    while values
        .last()
        .is_some_and(|v| v.get("type").and_then(Value::as_str) == Some("reasoning"))
    {
        values.pop();
        slots.pop();
    }
    if arrays {
        for (i, ttl) in breakpoints(&slots, req.cache) {
            mark(&mut values[i], ttl);
        }
    }
    values
}

fn message_items(m: &Message, items: &mut Items) {
    let opts = items.opts;
    let echo_reasoning = items.echo_reasoning;
    if let Some(Control::Effort { level }) = m.control {
        // Rendered where the model takes it; elsewhere folded into the top level.
        if items.updates
            && let Some(word) = effort_word(level, opts.efforts)
        {
            items.push(
                json!({"type": OPT_CONFIG_UPDATE, "reasoning": {"effort": word}}),
                Slot::None,
            );
        }
        return;
    }
    match m.role {
        Role::System => {
            let text = m.text();
            if !text.is_empty() {
                items.push(
                    json!({"type": "message", "role": "developer", "content": text}),
                    Slot::None,
                );
            }
        }
        Role::User => {
            let ordered = crate::anthropic::has_media(m);
            let mut texts: Vec<&str> = Vec::new();
            let mut images: Vec<Value> = Vec::new();
            let mut parts: Vec<Value> = Vec::new();
            let mut result_images: Vec<Value> = Vec::new();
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
                        if items.arrays && !text.is_empty() {
                            items.push(
                                json!({"type": "function_call_output", "call_id": tool_use_id,
                                    "output": [{"type": "input_text", "text": text}]}),
                                Slot::Other,
                            );
                        } else {
                            items.push(
                                json!({"type": "function_call_output",
                                    "call_id": tool_use_id, "output": text}),
                                Slot::None,
                            );
                        }
                        for p in content {
                            if let ResultPart::Image { media_type, data } = p {
                                result_images.push(image_part(media_type, data));
                            }
                        }
                    }
                    // A message with a file goes part by part, in block order
                    // (plan-attachments 5.2); one without, as it always has.
                    ContentBlock::Text { text } if !text.is_empty() && ordered => {
                        texts.push(text);
                        parts.push(json!({"type": "input_text", "text": text}));
                    }
                    ContentBlock::Image { media_type, data } if ordered => {
                        parts.push(image_part(media_type, data))
                    }
                    ContentBlock::Media {
                        media_type,
                        data,
                        name,
                        detail,
                    } => parts.push(media_part(media_type, data, name.as_deref(), *detail, opts)),
                    ContentBlock::Text { text } if !text.is_empty() => texts.push(text),
                    ContentBlock::Image { media_type, data } => {
                        images.push(image_part(media_type, data))
                    }
                    _ => {}
                }
            }
            if !result_images.is_empty() {
                items.push(
                    json!({"role": "user", "content": result_images}),
                    Slot::Other,
                );
            }
            if ordered {
                let slot = if texts.is_empty() {
                    Slot::Other
                } else {
                    Slot::UserText
                };
                if !parts.is_empty() {
                    items.push(json!({"role": "user", "content": parts}), slot);
                }
                return;
            }
            let slot = if texts.is_empty() {
                Slot::Other
            } else {
                Slot::UserText
            };
            if images.is_empty() {
                if !texts.is_empty() {
                    let text = texts.join("\n\n");
                    let content = if items.arrays {
                        json!([{"type": "input_text", "text": text}])
                    } else {
                        json!(text)
                    };
                    items.push(json!({"role": "user", "content": content}), slot);
                }
            } else {
                let mut parts: Vec<Value> = texts
                    .iter()
                    .map(|t| json!({"type": "input_text", "text": t}))
                    .collect();
                parts.extend(images);
                items.push(json!({"role": "user", "content": parts}), slot);
            }
        }
        Role::Assistant => {
            for b in &m.content {
                match b {
                    ContentBlock::Text { text } if !text.is_empty() => {
                        items.push(json!({"role": "assistant", "content": text}), Slot::None);
                    }
                    ContentBlock::ToolUse {
                        id,
                        name,
                        input,
                        raw,
                    } => {
                        let args = raw
                            .clone()
                            .unwrap_or_else(|| serde_json::to_string(input).unwrap_or_default());
                        items.push(
                            json!({"type": "function_call", "call_id": id,
                                "name": name, "arguments": args}),
                            Slot::None,
                        );
                    }
                    ContentBlock::Opaque {
                        origin: ProviderKind::OpenAiResponses,
                        raw,
                    } if replayable_call(raw).is_some() => {
                        if let Some(item) = replayable_call(raw) {
                            items.push(item, Slot::None);
                        }
                    }
                    ContentBlock::Thinking {
                        signature: Some(raw),
                        origin: ProviderKind::OpenAiResponses,
                        ..
                    }
                    | ContentBlock::Opaque {
                        origin: ProviderKind::OpenAiResponses,
                        raw,
                    } if echo_reasoning => {
                        if let Some(item) = replayable_reasoning(raw, opts) {
                            items.push(item, Slot::None);
                        }
                    }
                    // Thinking of another origin, or reasoning not to be sent back.
                    _ => {}
                }
            }
        }
    }
}

/// A block being streamed, by its `output_index`.
enum Open {
    Text {
        text: String,
        started: bool,
    },
    Reasoning {
        text: String,
        started: bool,
        /// The last summary or content part a delta came for, to separate parts.
        part: Option<(bool, u64)>,
    },
    Call {
        id: String,
        name: String,
        args: String,
    },
}

/// Turns the route's stream events into [`StreamEvent`]s.
pub struct ResponsesStream {
    model: String,
    started: bool,
    open: BTreeMap<u32, Open>,
    calls: bool,
    usage: Usage,
    notes: Vec<ProviderNote>,
    request_id: Option<String>,
    sent_at: Instant,
    first_at: Option<Instant>,
    /// The pages the answer cited (`url_citation` annotations), once per URL: told in
    /// [`StreamEvent::Sources`] before the end.
    sources: Vec<low_types::WebSource>,
    /// The built-in web searches started and not done yet, by output index, as last told
    /// in [`StreamEvent::HostedTool`].
    hosted: BTreeMap<u32, HostedCall>,
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn index_of(v: &Value) -> u32 {
    v.get("output_index").and_then(Value::as_u64).unwrap_or(0) as u32
}

/// The item JSON kept to replay a reasoning item: as it came, less its server-side id
/// (with `store: false` there is nothing on the server to point at).
fn saved_reasoning(item: &Value) -> String {
    let mut item = item.clone();
    if let Some(o) = item.as_object_mut() {
        o.remove("id");
    }
    item.to_string()
}

/// The HTTP status an error code met inside the stream stands for.
fn status_for_code(code: &str) -> u16 {
    match code {
        "subscription_sharing_usage_limit_exceeded" | "rate_limit_exceeded" => 429,
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => 503,
        "subscription_sharing_invalid_user" => 401,
        "subscription_sharing_user_not_eligible"
        | "subscription_sharing_route_not_supported"
        | "chatpass_v2_scope_not_authorized"
        | "chatpass_v2_invalid_authorization_context" => 403,
        "subscription_sharing_unsupported_capability"
        | "context_length_exceeded"
        | "invalid_request_error"
        | "invalid_prompt" => 400,
        _ => 500,
    }
}

impl ResponsesStream {
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            started: false,
            open: BTreeMap::new(),
            calls: false,
            usage: Usage::default(),
            notes: Vec::new(),
            request_id: None,
            sent_at: Instant::now(),
            first_at: None,
            sources: Vec::new(),
            hosted: BTreeMap::new(),
        }
    }

    /// Tell a built-in web search's progress ([`StreamEvent::HostedTool`]), when it says
    /// something new: what the item as it is now (`item`, maybe without its action) or the
    /// phase adds to what was told.
    fn hosted(
        &mut self,
        index: u32,
        phase: HostedPhase,
        item: Option<&Value>,
        item_id: &str,
        out: &mut Vec<StreamEvent>,
    ) {
        let before = self.hosted.get(&index).cloned();
        if before.is_none() && item.is_none() && item_id.is_empty() {
            return;
        }
        let mut call = before.clone().unwrap_or_else(|| HostedCall {
            index,
            phase,
            search: low_types::WebSearch {
                id: item_id.to_string(),
                ..Default::default()
            },
        });
        if let Some(item) = item {
            let seen = low_types::search::openai_call(item);
            // Keep what was told when the item says less (no action yet).
            let s = &mut call.search;
            if !seen.id.is_empty() {
                s.id = seen.id;
            }
            if !seen.query.is_empty() || !phase.live() {
                *s = low_types::WebSearch {
                    id: std::mem::take(&mut s.id),
                    ..seen
                };
            }
        }
        // A phase only goes forward.
        if before.is_none() || phase as u8 > call.phase as u8 || !phase.live() {
            call.phase = phase;
        }
        if before.as_ref() != Some(&call) {
            out.push(StreamEvent::HostedTool(call.clone()));
        }
        if phase.live() {
            self.hosted.insert(index, call);
        } else {
            self.hosted.remove(&index);
        }
    }

    /// Keep an annotation's page, when it is a `url_citation`.
    fn cite(&mut self, a: &Value) {
        if str_of(a, "type") == "url_citation" {
            low_types::search::add_source(
                &mut self.sources,
                low_types::WebSource::new(str_of(a, "url"), str_of(a, "title")),
            );
        }
    }

    fn first_output(&mut self) {
        if self.first_at.is_none() {
            self.first_at = Some(Instant::now());
        }
    }

    /// `input_tokens` is the whole prompt: it holds the cached reads and the cache writes
    /// (`cache_write_tokens`, split by lifetime into 30 minutes and 12 hours).
    fn read_usage(&mut self, u: &Value) {
        // The raw object (counts only, no content), so a route that leaves
        // `cache_write_tokens` out can be told from one that reports 0.
        tracing::debug!(
            model = %self.model,
            cache_write_reported = u.pointer("/input_tokens_details/cache_write_tokens").is_some(),
            usage = %u,
            "responses usage"
        );
        let n = |p: &str| u.pointer(p).and_then(Value::as_u64);
        let input = n("/input_tokens").unwrap_or(0);
        let cached = n("/input_tokens_details/cached_tokens").unwrap_or(0);
        let writes = n("/input_tokens_details/cache_write_tokens").unwrap_or(0);
        let long = n("/input_tokens_details/cache_write_tokens_details/ttl_12h_tokens");
        self.usage = Usage {
            web_searches: 0,
            // The plan route leaves the count out: a 0 there is "unknown" (L-03).
            cache_write_reported: Some(
                u.pointer("/input_tokens_details/cache_write_tokens")
                    .is_some(),
            ),
            input: input.saturating_sub(cached).saturating_sub(writes),
            cache_read: cached,
            cache_write: writes,
            output: n("/output_tokens").unwrap_or(0),
            reasoning: n("/output_tokens_details/reasoning_tokens"),
            cache_write_long: long.filter(|&v| v > 0),
        };
    }

    fn text_delta(&mut self, index: u32, piece: &str, out: &mut Vec<StreamEvent>) {
        self.first_output();
        let open = self.open.entry(index).or_insert(Open::Text {
            text: String::new(),
            started: false,
        });
        if let Open::Text { text, started } = open {
            if !*started {
                *started = true;
                out.push(StreamEvent::BlockStart {
                    index,
                    kind: BlockKind::Text,
                });
            }
            text.push_str(piece);
            out.push(StreamEvent::TextDelta {
                index,
                text: piece.to_string(),
            });
        }
    }

    fn thinking_delta(
        &mut self,
        index: u32,
        key: (bool, u64),
        piece: &str,
        out: &mut Vec<StreamEvent>,
    ) {
        self.first_output();
        let open = self.open.entry(index).or_insert(Open::Reasoning {
            text: String::new(),
            started: false,
            part: None,
        });
        if let Open::Reasoning {
            text,
            started,
            part,
        } = open
        {
            if !*started {
                *started = true;
                out.push(StreamEvent::BlockStart {
                    index,
                    kind: BlockKind::Thinking,
                });
            }
            let mut piece = piece.to_string();
            if part.is_some_and(|p| p != key) && !text.is_empty() {
                piece.insert_str(0, "\n\n");
            }
            *part = Some(key);
            text.push_str(&piece);
            out.push(StreamEvent::ThinkingDelta { index, text: piece });
        }
    }

    /// An output item is complete: its block, from the item itself where it has it.
    fn item_done(&mut self, index: u32, item: &Value, out: &mut Vec<StreamEvent>) {
        let open = self.open.remove(&index);
        match str_of(item, "type") {
            "message" => {
                let (mut text, started) = match open {
                    Some(Open::Text { text, started }) => (text, started),
                    _ => (String::new(), false),
                };
                let parts = item
                    .get("content")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                for part in &parts {
                    for a in part
                        .get("annotations")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        self.cite(a);
                    }
                }
                if text.is_empty() {
                    for part in &parts {
                        text.push_str(str_of(part, "text"));
                        text.push_str(str_of(part, "refusal"));
                    }
                }
                if text.is_empty() && !started {
                    return;
                }
                if !started {
                    out.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::Text,
                    });
                }
                out.push(StreamEvent::BlockStop {
                    index,
                    block: ContentBlock::Text { text },
                });
            }
            "function_call" => {
                let (id, name, args, started) = match open {
                    Some(Open::Call { id, name, args }) => (id, name, args, true),
                    _ => (String::new(), String::new(), String::new(), false),
                };
                let id = if id.is_empty() {
                    str_of(item, "call_id").to_string()
                } else {
                    id
                };
                let name = if name.is_empty() {
                    str_of(item, "name").to_string()
                } else {
                    name
                };
                let args = item
                    .get("arguments")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or(args);
                if !started {
                    out.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                        },
                    });
                }
                self.push_call(index, id, name, args, out);
            }
            "reasoning" => {
                let (mut text, started) = match open {
                    Some(Open::Reasoning { text, started, .. }) => (text, started),
                    _ => (String::new(), false),
                };
                if text.is_empty() {
                    let parts: Vec<&str> = item
                        .get("summary")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .map(|p| str_of(p, "text"))
                        .filter(|t| !t.is_empty())
                        .collect();
                    text = parts.join("\n\n");
                }
                let raw = saved_reasoning(item);
                if text.is_empty() {
                    // Nothing to show: kept only to be sent back, as Anthropic's
                    // redacted thinking is.
                    out.push(StreamEvent::BlockStop {
                        index,
                        block: ContentBlock::Opaque {
                            origin: ProviderKind::OpenAiResponses,
                            raw,
                        },
                    });
                    return;
                }
                if !started {
                    out.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::Thinking,
                    });
                }
                out.push(StreamEvent::BlockStop {
                    index,
                    block: ContentBlock::Thinking {
                        text,
                        signature: Some(raw),
                        origin: ProviderKind::OpenAiResponses,
                    },
                });
            }
            // The built-in web search: told as done for display, sent back as it came.
            "web_search_call" => {
                let phase = match str_of(item, "status") {
                    "failed" | "incomplete" => HostedPhase::Failed,
                    _ => HostedPhase::Done,
                };
                self.hosted(index, phase, Some(item), "", out);
                out.push(StreamEvent::BlockStop {
                    index,
                    block: ContentBlock::Opaque {
                        origin: ProviderKind::OpenAiResponses,
                        raw: item.to_string(),
                    },
                });
            }
            // Items LOW never asks for (other hosted tools): nothing to show or send back.
            _ => {}
        }
    }

    fn push_call(
        &mut self,
        index: u32,
        id: String,
        name: String,
        args: String,
        out: &mut Vec<StreamEvent>,
    ) {
        self.calls = true;
        let input = if args.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&args).unwrap_or_else(|_| Value::String(args.clone()))
        };
        out.push(StreamEvent::BlockStop {
            index,
            block: ContentBlock::ToolUse {
                id,
                name,
                input,
                raw: Some(args),
            },
        });
    }

    /// Close what is still open at the end of the response. Calls whose arguments may be
    /// partial (`complete == false`) are dropped rather than run.
    fn flush(&mut self, complete: bool, out: &mut Vec<StreamEvent>) {
        for (index, open) in std::mem::take(&mut self.open) {
            match open {
                Open::Text { text, started } if started || !text.is_empty() => {
                    if !started {
                        out.push(StreamEvent::BlockStart {
                            index,
                            kind: BlockKind::Text,
                        });
                    }
                    out.push(StreamEvent::BlockStop {
                        index,
                        block: ContentBlock::Text { text },
                    });
                }
                // Reasoning without its item has no encrypted content to send back.
                Open::Reasoning { text, started, .. } if started => {
                    out.push(StreamEvent::BlockStop {
                        index,
                        block: ContentBlock::Thinking {
                            text,
                            signature: None,
                            origin: ProviderKind::OpenAiResponses,
                        },
                    });
                }
                Open::Call { id, name, args } if complete => {
                    self.push_call(index, id, name, args, out)
                }
                _ => {}
            }
        }
    }

    fn finished(&mut self, stop: StopReason, out: &mut Vec<StreamEvent>) {
        let now = Instant::now();
        let first = self.first_at.unwrap_or(now);
        let timings = Timings {
            prompt_n: self.usage.input as u32,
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
            usage: std::mem::take(&mut self.usage),
            timings: Some(timings),
            notes: std::mem::take(&mut self.notes),
        });
    }

    fn failure(&self, err: &Value) -> ProviderError {
        let code = str_of(err, "code");
        let body = json!({"error": err}).to_string();
        classify(
            status_for_code(code),
            &body,
            None,
            self.request_id.as_deref(),
        )
    }

    /// Fold in one event (the `data` of an SSE event, with its `type`), adding what it
    /// means to `out`. `Ok(true)` once the response is over.
    pub fn on_event(
        &mut self,
        event: &Value,
        out: &mut Vec<StreamEvent>,
    ) -> Result<bool, ProviderError> {
        let resp = event.get("response").unwrap_or(&Value::Null);
        match str_of(event, "type") {
            "response.created" | "response.in_progress" => {
                if !self.started {
                    self.started = true;
                    let served = resp.get("model").and_then(Value::as_str);
                    out.push(StreamEvent::Started {
                        model: served.unwrap_or(&self.model).to_string(),
                        notes: false,
                    });
                }
            }
            "response.output_item.added" => {
                let item = event.get("item").unwrap_or(&Value::Null);
                let index = index_of(event);
                if str_of(item, "type") == "web_search_call" {
                    self.hosted(index, HostedPhase::Started, Some(item), "", out);
                }
                if str_of(item, "type") == "function_call" {
                    self.first_output();
                    let id = str_of(item, "call_id").to_string();
                    let name = str_of(item, "name").to_string();
                    out.push(StreamEvent::BlockStart {
                        index,
                        kind: BlockKind::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                        },
                    });
                    self.open.insert(
                        index,
                        Open::Call {
                            id,
                            name,
                            args: str_of(item, "arguments").to_string(),
                        },
                    );
                }
            }
            // The built-in web search's progress. These carry only the item's id: its
            // action (the query, the page) comes with `response.output_item.done`.
            "response.web_search_call.in_progress" => {
                let id = str_of(event, "item_id");
                self.hosted(index_of(event), HostedPhase::Started, None, id, out);
            }
            "response.web_search_call.searching" | "response.web_search_call.completed" => {
                let id = str_of(event, "item_id");
                self.hosted(index_of(event), HostedPhase::Running, None, id, out);
            }
            "response.function_call_arguments.delta" => {
                let index = index_of(event);
                let piece = str_of(event, "delta");
                if let Some(Open::Call { args, .. }) = self.open.get_mut(&index) {
                    args.push_str(piece);
                    out.push(StreamEvent::ToolInputDelta {
                        index,
                        json: piece.to_string(),
                    });
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                self.text_delta(index_of(event), str_of(event, "delta"), out);
            }
            "response.output_text.annotation.added" => {
                if let Some(a) = event.get("annotation") {
                    self.cite(a);
                }
            }
            "response.reasoning_summary_text.delta" => {
                let part = event
                    .get("summary_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                self.thinking_delta(index_of(event), (true, part), str_of(event, "delta"), out);
            }
            "response.reasoning_text.delta" => {
                let part = event
                    .get("content_index")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                self.thinking_delta(index_of(event), (false, part), str_of(event, "delta"), out);
            }
            "response.output_item.done" => {
                let item = event.get("item").unwrap_or(&Value::Null);
                self.item_done(index_of(event), item, out);
            }
            "response.completed" => {
                if let Some(u) = resp.get("usage") {
                    self.read_usage(u);
                }
                self.flush(true, out);
                let stop = if self.calls {
                    StopReason::ToolUse
                } else {
                    StopReason::EndTurn
                };
                self.finished(stop, out);
                return Ok(true);
            }
            "response.incomplete" => {
                if let Some(u) = resp.get("usage") {
                    self.read_usage(u);
                }
                self.flush(false, out);
                let reason = resp
                    .pointer("/incomplete_details/reason")
                    .and_then(Value::as_str)
                    .unwrap_or("incomplete");
                let stop = match reason {
                    "max_output_tokens" => StopReason::MaxTokens,
                    "content_filter" => StopReason::Refusal {
                        category: Some("content_filter".into()),
                    },
                    other => StopReason::Other {
                        detail: other.to_string(),
                    },
                };
                self.finished(stop, out);
                return Ok(true);
            }
            "response.failed" => {
                let err = resp.get("error").cloned().unwrap_or(Value::Null);
                return Err(self.failure(&err));
            }
            "error" => {
                let err = match event.get("error") {
                    Some(e) if e.is_object() => e.clone(),
                    _ => json!({"code": event.get("code"), "message": event.get("message"),
                        "param": event.get("param")}),
                };
                return Err(self.failure(&err));
            }
            _ => {}
        }
        Ok(false)
    }
}

/// The text a ChatGPT plan error ends with: what to quote when reporting it.
fn error_tail(status: Option<u16>, code: &str, request_id: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(s) = status {
        parts.push(format!("HTTP {s}"));
    }
    if !code.is_empty() {
        parts.push(format!("code {code}"));
    }
    if let Some(id) = request_id.filter(|s| !s.is_empty()) {
        parts.push(format!("request {id}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!(" ({})", parts.join(", "))
    }
}

/// The `error.param` of a refusal to support part of the request, if that is what
/// `body` is: the route's unsupported-capability code, or OpenAI's unknown-parameter
/// refusal (whose `param` may be empty, with the field named only in the message).
fn unsupported_param(body: &str) -> Option<String> {
    let v: Value = serde_json::from_str(body).ok()?;
    let err = v.get("error")?;
    let param = str_of(err, "param");
    // Whatever the code (`unknown_parameter`, `unsupported_parameter`, `invalid_parameter`
    // as gpt-6-luna gives for `prompt_cache_options`, or the route's own): a named
    // parameter is returned, and the caller acts only when it is one of LOW's optional
    // fields ([`optional_field`]). Without one, the field may be named in the message.
    if !param.is_empty() {
        return Some(param.to_string());
    }
    let message = str_of(err, "message");
    [
        OPT_CACHE_OPTIONS,
        OPT_BREAKPOINT,
        OPT_CONFIG_UPDATE,
        OPT_CACHE_KEY,
    ]
    .into_iter()
    .find(|f| message.contains(f))
    .map(str::to_string)
}

/// Which of LOW's optional fields `param` names, if any. A parameter inside `input`
/// (`input[4].output`, `input[7].type`) is looked up in the `body` that was sent: a
/// `configuration_update` item, or an item in the content-array form that breakpoints
/// need.
fn optional_field(param: &str, body: &Value) -> Option<&'static str> {
    if param == OPT_INCLUDE || param.starts_with("include[") {
        Some(OPT_INCLUDE)
    } else if param == OPT_SUMMARY {
        Some(OPT_SUMMARY)
    } else if param == OPT_CACHE_KEY {
        Some(OPT_CACHE_KEY)
    } else if param.starts_with(OPT_CACHE_OPTIONS) {
        Some(OPT_CACHE_OPTIONS)
    } else if param.contains(OPT_BREAKPOINT) {
        Some(OPT_BREAKPOINT)
    } else if param.contains(OPT_CONFIG_UPDATE) {
        Some(OPT_CONFIG_UPDATE)
    } else if param == "input" {
        // The whole input named (the plan route's capability refusal): the optional item
        // the sent body carries, the update first.
        let input = body.get("input")?.to_string();
        if input.contains(OPT_CONFIG_UPDATE) {
            Some(OPT_CONFIG_UPDATE)
        } else if input.contains(OPT_BREAKPOINT) {
            Some(OPT_BREAKPOINT)
        } else {
            None
        }
    } else if let Some(rest) = param.strip_prefix("input[") {
        let index: usize = rest.split(']').next()?.parse().ok()?;
        let item = body.get("input")?.get(index)?;
        if str_of(item, "type") == OPT_CONFIG_UPDATE {
            Some(OPT_CONFIG_UPDATE)
        } else if item.get("output").is_some_and(Value::is_array)
            || item.to_string().contains(OPT_BREAKPOINT)
        {
            Some(OPT_BREAKPOINT)
        } else {
            None
        }
    } else {
        None
    }
}

/// The file part `param` names in the `body` that was sent (`input[3].content[1]`, or
/// below it), and the rest of the parameter after it (`.detail`).
fn named_part<'a>(param: &'a str, body: &'a Value) -> Option<(&'a Value, &'a str)> {
    let rest = param.strip_prefix("input[")?;
    let (item, rest) = rest.split_once(']')?;
    let rest = rest.strip_prefix(".content[")?;
    let (part, rest) = rest.split_once(']')?;
    let item: usize = item.parse().ok()?;
    let part: usize = part.parse().ok()?;
    let v = body.get("input")?.get(item)?.get("content")?.get(part)?;
    Some((v, rest))
}

/// Which file field a 400 refuses, when the `body` that was sent has an `input_file` part:
/// [`FIELD_FILE_DETAIL`] when `error.param` is that part's `detail` (or the message names
/// `detail` beside a file), else [`FIELD_INPUT_FILE`] when the param is that part (or
/// below it), or the message names `input_file`, `file_data` or a file input. `None` for a
/// body without one, and for a refusal of anything else.
fn refused_file_field(status: u16, text: &str, body: &Value) -> Option<&'static str> {
    if status != 400 || !body.get("input")?.to_string().contains("\"input_file\"") {
        return None;
    }
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let err = v.get("error").unwrap_or(&Value::Null);
    let param = str_of(err, "param");
    if let Some((part, rest)) = named_part(param, body) {
        if str_of(part, "type") != "input_file" {
            return None;
        }
        return Some(if rest.starts_with(".detail") {
            FIELD_FILE_DETAIL
        } else {
            FIELD_INPUT_FILE
        });
    }
    if !param.is_empty() && param != "input" {
        return None;
    }
    let words = format!(
        "{} {} {}",
        str_of(err, "code"),
        str_of(err, "message"),
        if err.is_null() { text } else { "" }
    )
    .to_ascii_lowercase();
    let file = ["input_file", "file_data", "file input", "file inputs"]
        .iter()
        .any(|w| words.contains(w));
    if !file {
        None
    } else if words.contains("detail") {
        Some(FIELD_FILE_DETAIL)
    } else {
        Some(FIELD_INPUT_FILE)
    }
}

/// Whether an error answer to a compressed body refuses the encoding: 415, or a 400 that
/// names it.
fn refuses_encoding(status: u16, body: &str) -> bool {
    if status == 415 {
        return true;
    }
    if status != 400 {
        return false;
    }
    let lower = body.to_ascii_lowercase();
    [
        "content-encoding",
        "content encoding",
        "zstd",
        "decompress",
        "compressed",
    ]
    .iter()
    .any(|w| lower.contains(w))
}

/// Whether a 400 answer refuses the hosted web search tool of the `body` that was sent:
/// its `error.param` is `tools` or names the search tool's own entry (`tools[1]`,
/// `tools[1].type`), or its code or message names `web_search`, "web search" or a "hosted
/// tool". A body without the tool is never refused for it, and a parameter naming LOW's
/// own namespace (`tools[0]`) is not the search tool.
fn refuses_search(status: u16, text: &str, body: &Value) -> bool {
    let tools = body.get("tools").and_then(Value::as_array);
    let at = tools.and_then(|t| t.iter().position(|v| str_of(v, "type") == "web_search"));
    let Some(at) = at else {
        return false;
    };
    if status != 400 {
        return false;
    }
    let v: Value = serde_json::from_str(text).unwrap_or(Value::Null);
    let err = v.get("error").unwrap_or(&Value::Null);
    let param = str_of(err, "param");
    if param == "tools" {
        return true;
    }
    if let Some(rest) = param.strip_prefix("tools[") {
        return rest.split(']').next().and_then(|i| i.parse::<usize>().ok()) == Some(at);
    }
    let words = format!(
        "{} {} {}",
        str_of(err, "code"),
        str_of(err, "message"),
        if err.is_null() { text } else { "" }
    )
    .to_ascii_lowercase();
    ["web_search", "web search", "hosted tool", "hosted_tool"]
        .iter()
        .any(|w| words.contains(w))
}

/// What leaving `field` out changes, for the notice that says it was refused.
fn dropped_meaning(field: &str) -> &'static str {
    match field {
        OPT_INCLUDE => "earlier reasoning is no longer sent back",
        OPT_SUMMARY => "reasoning summaries are no longer shown",
        OPT_CACHE_KEY => "requests are no longer routed to the session's cache",
        OPT_CACHE_OPTIONS => "the route keeps cached prompts for its default time",
        OPT_BREAKPOINT => "the route places its own cache breakpoint",
        OPT_CONFIG_UPDATE => {
            "an effort change now rewrites the request, so the next one re-reads the cache"
        }
        _ => "the request changes",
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
    let v: Option<Value> = serde_json::from_str(body).ok();
    let err = v
        .as_ref()
        .and_then(|v| v.get("error"))
        .filter(|e| e.is_object());
    let code = err.map(|e| str_of(e, "code")).unwrap_or("");
    let param = err.map(|e| str_of(e, "param")).unwrap_or("");
    let message = err
        .and_then(|e| e.get("message"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| {
            v.as_ref()
                .and_then(|v| v.get("detail"))
                .map(|d| match d.as_str() {
                    Some(s) => s.to_string(),
                    None => d.to_string(),
                })
        })
        .unwrap_or_else(|| body.trim().chars().take(400).collect());
    tracing::debug!(
        status,
        code,
        request_id = request_id.unwrap_or(""),
        "the ChatGPT plan route refused a request"
    );
    let tail = error_tail(Some(status), code, request_id);
    let http_tail = error_tail(None, code, request_id);
    let other = |text: &str| ProviderError::Other(format!("{text}{tail}"));
    match code {
        "subscription_sharing_usage_limit_exceeded" => {
            return ProviderError::Other(format!(
                "Usage limit reached. Review your plan or app limit in ChatGPT settings: \
                 {CHATGPT_USAGE_URL}{tail}"
            ));
        }
        "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable" => {
            return ProviderError::Http {
                status: 503,
                body: format!(
                    "ChatGPT plan usage is temporarily unavailable. Your sign-in was kept.{http_tail}"
                ),
                retry_after,
            };
        }
        "subscription_sharing_user_not_eligible" => {
            return other(
                "Your ChatGPT plan can't be used in LOW for this account, workspace or policy. \
                 Use another account or an API key.",
            );
        }
        "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => {
            return other(
                "This sign-in doesn't authorise ChatGPT plan use for LOW. \
                 Choose Enable ChatGPT plan usage.",
            );
        }
        "subscription_sharing_route_not_supported" => {
            return other("LOW sent a request this route does not support. Please report it.");
        }
        "subscription_sharing_invalid_user" => {
            return ProviderError::SignIn(format!(
                "OpenAI could not validate this ChatGPT account for plan use. \
                 Your sign-in was kept.{tail}"
            ));
        }
        "subscription_sharing_unsupported_capability" => {
            return match param {
                "model" => other("This model isn't available on your plan; pick another."),
                "" => other(&format!(
                    "The ChatGPT plan route does not support this request: {}.",
                    message.trim_end_matches('.')
                )),
                p => other(&format!("The ChatGPT plan route does not support `{p}`.")),
            };
        }
        "context_length_exceeded" => return ProviderError::ContextOverflow(message),
        _ => {}
    }
    match status {
        401 => ProviderError::SignIn(format!(
            "OpenAI could not validate this ChatGPT account for plan use. \
             Your sign-in was kept.{tail}"
        )),
        403 => other(&format!(
            "OpenAI refused this request (403): {}. This can be a policy or region restriction.",
            message.trim_end_matches('.')
        )),
        503 => ProviderError::Http {
            status,
            body: format!(
                "ChatGPT plan usage is temporarily unavailable. Your sign-in was kept.{http_tail}"
            ),
            retry_after,
        },
        _ => ProviderError::Http {
            status,
            body: format!("{message}{http_tail}"),
            retry_after,
        },
    }
}

/// The models a `GET {base}/models` answer lists for the picker, in the server's order.
///
/// Only entries with `visibility: "list"` are kept. The id is the `slug` (what requests
/// send) and the name its `display_name`; the efforts are its `supported_reasoning_levels`
/// ([`Efforts::listed`]), else low, medium and high.
pub fn parse_models(v: &Value) -> Vec<ModelInfo> {
    let Some(models) = v.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    models
        .iter()
        .filter(|m| str_of(m, "visibility") == "list")
        .filter_map(|m| {
            let slug = m.get("slug").and_then(Value::as_str)?;
            if slug.is_empty() {
                return None;
            }
            let window = ["context_window", "max_context_window"]
                .iter()
                .find_map(|k| m.get(*k).and_then(Value::as_u64))
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .unwrap_or(DEFAULT_CONTEXT_WINDOW);
            let mut info = ModelInfo::simple(slug, window);
            if let Some(name) = m.get("display_name").and_then(Value::as_str)
                && !name.is_empty()
            {
                info.name = name.to_string();
            }
            let vision = m
                .get("input_modalities")
                .and_then(Value::as_array)
                .is_none_or(|a| a.iter().any(|x| x.as_str() == Some("image")));
            use ReasoningLevel::*;
            info.caps = Capabilities {
                // A model that reads images reads a PDF's pages (plan-attachments 6.1).
                pdf: vision,
                web_search: false,
                tools: true,
                parallel_tools: true,
                vision,
                reasoning: ReasoningKind::Effort {
                    levels: Efforts::listed(m).map_or(vec![Low, Medium, High], Efforts::levels),
                },
                sampling: false,
                mid_system_messages: true,
                strict_history: false,
            };
            Some(info)
        })
        .collect()
}

/// The request id of an answer, for error texts and logs.
fn request_id(headers: &reqwest::header::HeaderMap) -> Option<String> {
    ["x-request-id", "openai-request-id"]
        .iter()
        .find_map(|k| headers.get(*k)?.to_str().ok().map(str::to_string))
}

async fn error_of(resp: reqwest::Response) -> (u16, String, Option<u64>, Option<String>) {
    let status = resp.status().as_u16();
    let retry = http::retry_after(resp.headers());
    let id = request_id(resp.headers());
    let text = resp.text().await.unwrap_or_default();
    (status, text, retry, id)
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
        let url = format!("{}/models", self.base_url);
        let cancel = CancellationToken::new();
        let mut token = self.auth.token().await?;
        let mut renewed = false;
        let resp = loop {
            let rb = self
                .http
                .get(&url)
                .bearer_auth(token.expose())
                .timeout(Duration::from_secs(30));
            let resp = self.send(rb, &url, &cancel).await?;
            if resp.status().as_u16() == 401 && !renewed {
                renewed = true;
                token = self.auth.rejected(&token).await?;
                continue;
            }
            break resp;
        };
        if !resp.status().is_success() {
            let (status, text, retry, id) = error_of(resp).await;
            return Err(classify(status, &text, retry, id.as_deref()));
        }
        let v: Value = resp
            .json()
            .await
            .map_err(|e| ProviderError::Decode(e.to_string()))?;
        Ok(parse_models(&v))
    }

    async fn stream(
        &self,
        req: ChatRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let url = format!("{}/responses", self.base_url);
        let mut token: Secret = self.auth.token().await?;
        let mut renewed = false;
        let mut notes = Vec::new();
        let sent_at = Instant::now();
        let resp = loop {
            let body = build_body(&req, &self.options(&req.model));
            let json =
                serde_json::to_vec(&body).map_err(|e| ProviderError::Other(e.to_string()))?;
            let plain = json.len();
            let (bytes, zstd) = self.encode(json);
            let sent = bytes.len() as u64;
            if let Some(limit) = self.limit
                && sent > limit
            {
                tracing::debug!(provider = %self.id, plain, sent, zstd, limit, "request body too large");
                return Err(ProviderError::BodyTooLarge { bytes: sent, limit });
            }
            if zstd {
                tracing::debug!(provider = %self.id, plain, sent, "request body sent zstd-compressed");
            }
            let mut rb = self
                .http
                .post(&url)
                .bearer_auth(token.expose())
                .header("content-type", "application/json")
                .header("accept", "text/event-stream");
            if zstd {
                rb = rb.header("content-encoding", "zstd");
            }
            // The plan route routes a request to a cache by its session headers, not the
            // body's `prompt_cache_key`: without them each request may reach a machine with
            // nothing cached. LOW's own per-session key, never another client's identity.
            for (name, value) in session_headers(&req) {
                rb = rb.header(name, value);
            }
            let rb = rb.body(bytes);
            let resp = self.send(rb, &url, &cancel).await?;
            let status = resp.status().as_u16();
            if resp.status().is_success() {
                break resp;
            }
            if status == 401 && !renewed {
                renewed = true;
                token = self.auth.rejected(&token).await?;
                continue;
            }
            let (status, text, retry, id) = error_of(resp).await;
            if status == 413 {
                return Err(ProviderError::BodyTooLarge {
                    bytes: sent,
                    limit: self.limit.unwrap_or(BODY_LIMIT),
                });
            }
            // A refusal is recorded by the first request it reaches. Another request refused
            // the same at the same time was built before that: it goes again once as the
            // route now takes it, quietly (the first gave the notice). A body that would
            // not change is not sent again.
            let raced = || build_body(&req, &self.options(&req.model)) != body;
            if zstd && refuses_encoding(status, &text) {
                if !self.refuse_encoding() {
                    continue;
                }
                tracing::warn!(
                    provider = %self.id,
                    status,
                    request_id = id.as_deref().unwrap_or(""),
                    "the ChatGPT plan route refused a compressed body; sending it plain"
                );
                notes.push(ProviderNote {
                    text: "The ChatGPT plan route does not take compressed requests; LOW sends \
                           them plain from now on, so a very long conversation may need \
                           compacting sooner."
                        .into(),
                });
                continue;
            }
            if let Some(field) = refused_file_field(status, &text, &body) {
                let fresh = self.refuse_file_field(&req.model, field);
                if fresh {
                    tracing::warn!(
                        provider = %self.id,
                        model = %req.model,
                        field,
                        request_id = id.as_deref().unwrap_or(""),
                        "the ChatGPT plan route refused a file part"
                    );
                }
                if field == FIELD_FILE_DETAIL {
                    if fresh {
                        // The same request again without `detail` on its files, once.
                        notes.push(ProviderNote {
                            text: "The ChatGPT plan route does not take `detail` on a PDF \
                                   for this model; LOW sends PDFs without it from now on."
                                .into(),
                        });
                        continue;
                    }
                    if raced() {
                        continue;
                    }
                } else {
                    // The adapter has only the PDF's bytes: the engine, asking
                    // `input_limits` again, sends its text from now on.
                    return Err(ProviderError::Http {
                        status,
                        body: format!(
                            "{INPUT_FILE_REFUSED}{}",
                            error_tail(None, "", id.as_deref())
                        ),
                        retry_after: None,
                    });
                }
            }
            if status == 400
                && let Some(param) = unsupported_param(&text)
                && let Some(field) = optional_field(&param, &body)
            {
                if self.refuse_field(&req.model, field) {
                    // A refused field changes every later body: the notice and the log keep
                    // that visible, so a prefix change is never silent.
                    tracing::warn!(
                        provider = %self.id,
                        model = %req.model,
                        field,
                        param = %param,
                        request_id = id.as_deref().unwrap_or(""),
                        "the ChatGPT plan route refused an optional field; sending without it"
                    );
                    notes.push(ProviderNote {
                        text: format!(
                            "The ChatGPT plan route does not support `{field}`; LOW no longer \
                             asks for it ({}).",
                            dropped_meaning(field)
                        ),
                    });
                    continue;
                }
                if raced() {
                    continue;
                }
            }
            if refuses_search(status, &text, &body) {
                if self.refuse_search(&req.model) {
                    // The same request again without the tool, once; the model's later
                    // requests leave it out too, so its prefix changes only here.
                    tracing::warn!(
                        provider = %self.id,
                        model = %req.model,
                        request_id = id.as_deref().unwrap_or(""),
                        "the ChatGPT plan route refused web search; sending without it"
                    );
                    notes.push(ProviderNote {
                        text: SEARCH_REFUSED.into(),
                    });
                    continue;
                }
                if raced() {
                    continue;
                }
            }
            return Err(classify(status, &text, retry, id.as_deref()));
        };
        let rid = request_id(resp.headers());
        let (tx, rx) = mpsc::channel::<Result<StreamEvent, ProviderError>>(256);
        let model = req.model.clone();
        tokio::spawn(async move {
            let mut bytes = resp.bytes_stream();
            let mut sse = SseParser::new();
            let mut st = ResponsesStream::new(model);
            st.sent_at = sent_at;
            st.notes = notes;
            st.request_id = rid;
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
                            .send(Err(ProviderError::Other(format!(
                                "The response was cut off before it completed ({e})."
                            ))))
                            .await;
                        return;
                    }
                    None => (sse.finish().into_iter().collect::<Vec<_>>(), true),
                };
                for ev in events {
                    let Ok(mut v) = serde_json::from_str::<Value>(&ev.data) else {
                        continue;
                    };
                    if v.get("type").is_none()
                        && let (Some(name), Some(o)) = (ev.event, v.as_object_mut())
                    {
                        o.insert("type".into(), json!(name));
                    }
                    let terminal = st.on_event(&v, &mut out);
                    for e in out.drain(..) {
                        if tx.send(Ok(e)).await.is_err() {
                            return;
                        }
                    }
                    match terminal {
                        Ok(false) => {}
                        Ok(true) => return,
                        Err(e) => {
                            let _ = tx.send(Err(e)).await;
                            return;
                        }
                    }
                }
                if eof {
                    break;
                }
            }
            let _ = tx
                .send(Err(ProviderError::Other(
                    "The response was cut off before it completed.".into(),
                )))
                .await;
        });
        Ok(Box::pin(futures_util::stream::unfold(
            rx,
            |mut rx| async move { rx.recv().await.map(|i| (i, rx)) },
        )))
    }

    fn input_limits(&self, model: &str, caps: Option<&Capabilities>) -> InputLimits {
        OpenAiResponses::input_limits(self, model, caps)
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
