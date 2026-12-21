//! The context engine: what the model sees, and what it costs.
//!
//! Three rules:
//! 1. **Epochs are append-only.** A request is `system + tools + items[epoch start..]`.
//!    Inside an epoch no byte already sent changes, so the local KV cache (and Anthropic's
//!    thinking-block binding) stay valid.
//! 2. **Budget before bytes.** Every tool result is capped before it enters the transcript;
//!    locally the cap is what the model can read in ~15 seconds. The rest is spilled to a file.
//! 3. **Rewrites are explicit and priced.** Compaction or a model change starts a new epoch.
//!
//! What else a request carries is frozen per epoch too: the system prompt in its two cached
//! parts, the provider's server tools (web search), the reasoning display, the cache plan
//! and the top-level effort. An effort change
//! inside an epoch is an appended control message ([`ContextEngine::push_control`]) where
//! the provider takes one (docs/caching.md).

use crate::config::ContextConfig;
use crate::prompt::System;
use crate::tools::ToolOutput;
use low_providers::tokens::{self, Calibrator};
use low_providers::{ChatRequest, ServerTool};
use low_types::{
    CachePlan, CallSummary, Categories, ContentBlock, ContextMeter, Control, EpochReason, ItemId,
    Message, Origin, ReasoningConfig, ReasoningLevel, ResultPart, Role, Sampling, Shown,
    ThinkingDisplay, TokenCount, ToolSpec, TranscriptItem, Usage,
};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct ContextPolicy {
    pub local: bool,
    /// Provider rejects edited history (Anthropic thinking-block binding).
    pub strict_history: bool,
    /// Send earlier reasoning back to the model.
    pub echo_reasoning: bool,
    pub window: u32,
    pub reserved_output: u32,
    pub read_tps: f32,
    pub result_cap_tokens: u32,
    pub warn_at: u32,
    pub compact_at: u32,
}

impl ContextPolicy {
    pub fn new(
        local: bool,
        window: u32,
        max_output: u32,
        read_tps: f32,
        cfg: &ContextConfig,
        strict: bool,
    ) -> Self {
        let window = if local {
            window
        } else {
            window.min(cfg.cloud_max_tokens)
        }
        .max(2048);
        let reserved_output = if local {
            (window / 5).min(8192)
        } else {
            (window / 5).min(max_output.max(1024))
        };
        let usable = window.saturating_sub(reserved_output);
        let read_tps = if read_tps.is_finite() && read_tps > 0.0 {
            read_tps
        } else {
            100.0
        };
        let result_cap_tokens = if local {
            ((read_tps * cfg.max_read_secs_per_result) as u32).clamp(600, 4000)
        } else {
            cfg.cloud_result_cap
        };
        let compact_pct = if local {
            cfg.compact_pct_local
        } else {
            cfg.compact_pct_cloud
        } as u32;
        Self {
            local,
            strict_history: strict,
            echo_reasoning: !local,
            window,
            reserved_output,
            read_tps,
            result_cap_tokens,
            warn_at: usable * cfg.warn_pct as u32 / 100,
            compact_at: usable * compact_pct / 100,
        }
    }

    /// Default `read` window in lines.
    pub fn read_lines(&self) -> usize {
        if self.local {
            (self.result_cap_tokens as usize / 12).clamp(60, 400)
        } else {
            2000
        }
    }

    pub fn list_limit(&self) -> usize {
        if self.local { 50 } else { 200 }
    }

    pub fn usable(&self) -> u32 {
        self.window.saturating_sub(self.reserved_output)
    }
}

#[derive(Clone, Debug)]
pub struct Epoch {
    pub id: u32,
    pub reason: EpochReason,
    /// The system prompt in its two cached parts.
    pub system: System,
    pub tools: Arc<[ToolSpec]>,
    /// The provider's own tools (web search): changing them mid-conversation would
    /// invalidate the cached prefix and the thinking state, so they are fixed too.
    pub server_tools: Arc<[ServerTool]>,
    /// Frozen extra request fields (e.g. llama.cpp `chat_template_kwargs`).
    pub extra: serde_json::Map<String, serde_json::Value>,
    /// Index of the epoch's first item.
    pub first: usize,
    /// What reasoning blocks bring back, for the whole epoch (a change can make the
    /// provider read everything again, so it waits for the next one).
    pub display: ThinkingDisplay,
    /// How long the provider keeps the stable prefix and the tail.
    pub cache: CachePlan,
    /// The top-level effort, frozen by the epoch's first request ([`ContextEngine::
    /// freeze_effort`]); `None` until then. Changes after it ride as control messages.
    pub effort: Option<ReasoningConfig>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Preflight {
    Ok,
    Warn,
    /// Over the compaction threshold; re-reading after a compaction costs about this long.
    MustCompact {
        reread_secs: f32,
    },
}

/// A tool result after budgeting.
pub struct Admitted {
    pub block: ContentBlock,
    pub tokens: u32,
    pub spilled: Option<PathBuf>,
}

pub struct ContextEngine {
    pub policy: ContextPolicy,
    items: Vec<TranscriptItem>,
    epoch: Epoch,
    next_id: u64,
    pub turn: u32,
    calib: Calibrator,
    system_tokens: u32,
    tools_tokens: u32,
    /// Prompt tokens of the last request, as reported by the provider.
    last_prompt: u32,
    last_output: u32,
    /// Items included in the last request (for reconciliation).
    last_len: usize,
    reminders: Vec<String>,
    spill_dir: PathBuf,
    spill_seq: u32,
    /// The reasoning display and cache plan the next epoch takes.
    next_display: ThinkingDisplay,
    next_cache: CachePlan,
    next_server_tools: Arc<[ServerTool]>,
    /// What the session's model takes of attached files, for the meter's `files_bytes`.
    inputs: Option<Inputs>,
}

/// What the session's route takes of files ([`ContextEngine::set_inputs`]).
#[derive(Clone, Debug)]
struct Inputs {
    limits: low_types::InputLimits,
    pdf: crate::config::PdfSetting,
    model: String,
}

/// The share of `m`'s estimated bytes that its attached files are.
fn files_share(m: &Message) -> f32 {
    let files: usize = m
        .content
        .iter()
        .filter_map(|b| match b {
            ContentBlock::File(f) => Some(crate::attach::estimate_bytes(f)),
            _ => None,
        })
        .sum();
    if files == 0 {
        return 0.0;
    }
    (files as f32 / message_bytes(m, false).max(1) as f32).min(1.0)
}

fn message_bytes(m: &Message, include_thinking: bool) -> usize {
    m.content
        .iter()
        .map(|b| match b {
            ContentBlock::Text { text } => text.len(),
            ContentBlock::Thinking { text, .. } => {
                if include_thinking {
                    text.len()
                } else {
                    0
                }
            }
            ContentBlock::ToolUse {
                name, input, raw, ..
            } => {
                name.len()
                    + raw
                        .as_ref()
                        .map(|r| r.len())
                        .unwrap_or_else(|| input.to_string().len())
                    + 16
            }
            ContentBlock::ToolResult { content, .. } => {
                content
                    .iter()
                    .map(|p| match p {
                        ResultPart::Text { text } => text.len(),
                        _ => 1500 * 4,
                    })
                    .sum::<usize>()
                    + 16
            }
            ContentBlock::Image { .. } => 1500 * 4,
            // A file counts by its facts; the engine sets the item's count from its plan
            // when it is sent (plan-attachments 5.1).
            ContentBlock::File(f) => crate::attach::estimate_bytes(f),
            ContentBlock::Media { data, .. } => data.len() * 3 / 4,
            ContentBlock::Opaque { raw, .. } => raw.len() / 2,
        })
        .sum::<usize>()
        + 8
}

impl ContextEngine {
    pub fn new(
        policy: ContextPolicy,
        system: impl Into<System>,
        tools: Vec<ToolSpec>,
        extra: serde_json::Map<String, serde_json::Value>,
        spill_dir: PathBuf,
    ) -> Self {
        let system = system.into();
        let calib = Calibrator::default();
        let system_tokens = tokens::estimate(&system.joined(), calib.ratio());
        let tools_tokens = tokens::estimate(
            &serde_json::to_string(&tools).unwrap_or_default(),
            calib.ratio(),
        );
        Self {
            policy,
            items: Vec::new(),
            epoch: Epoch {
                id: 0,
                reason: EpochReason::Start,
                system,
                tools: Arc::from(tools),
                server_tools: Arc::from([]),
                extra,
                first: 0,
                display: ThinkingDisplay::default(),
                cache: CachePlan::default(),
                effort: None,
            },
            next_id: 1,
            turn: 0,
            calib,
            system_tokens,
            tools_tokens,
            last_prompt: 0,
            last_output: 0,
            last_len: 0,
            reminders: Vec::new(),
            spill_dir,
            spill_seq: 0,
            next_display: ThinkingDisplay::default(),
            next_cache: CachePlan::default(),
            next_server_tools: Arc::from([]),
            inputs: None,
        }
    }

    /// What the session's model takes of attached files, so the meter says what the
    /// epoch's files add to each request (`ContextMeter::files_bytes`).
    pub fn set_inputs(
        &mut self,
        limits: low_types::InputLimits,
        pdf: crate::config::PdfSetting,
        model: &str,
    ) {
        self.inputs = Some(Inputs {
            limits,
            pdf,
            model: model.to_string(),
        });
    }

    /// Bytes the epoch's files add to each request, before base64.
    pub fn files_bytes(&self) -> u64 {
        let Some(i) = &self.inputs else {
            return 0;
        };
        self.epoch_items()
            .iter()
            .flat_map(|it| &it.message.content)
            .filter_map(|b| match b {
                ContentBlock::File(f) => {
                    let sent = crate::attach::decide(f, &i.limits, i.pdf, &i.model);
                    Some(crate::attach::sent_bytes(f, &i.limits, &sent))
                }
                _ => None,
            })
            .sum()
    }

    /// The reasoning display and cache plan requests take (`[ui] reasoning`, `[cache]`):
    /// from the next epoch, or at once while nothing of this one was sent.
    pub fn set_request_settings(&mut self, display: ThinkingDisplay, cache: CachePlan) {
        self.next_display = display;
        self.next_cache = cache;
        if self.epoch_items().is_empty() {
            self.epoch.display = display;
            self.epoch.cache = cache;
        }
    }

    /// The server tools requests offer: from the next epoch, or at once while nothing of
    /// this one was sent.
    pub fn set_server_tools(&mut self, tools: Vec<ServerTool>) {
        self.next_server_tools = Arc::from(tools);
        if self.epoch_items().is_empty() {
            self.epoch.server_tools = self.next_server_tools.clone();
        }
    }

    /// Fix the epoch's top-level effort at what its first request sends; later calls keep
    /// it. Returns the frozen value.
    pub fn freeze_effort(&mut self, reasoning: ReasoningConfig) -> ReasoningConfig {
        self.epoch.effort.get_or_insert(reasoning).clone()
    }

    /// Change the frozen top-level effort in place: the provider reads the conversation
    /// again, so only where no control message can carry the change.
    pub fn set_top_effort(&mut self, reasoning: ReasoningConfig) {
        self.epoch.effort = Some(reasoning);
    }

    /// The effort the epoch's last control message set, if any.
    pub fn control_effort(&self) -> Option<ReasoningLevel> {
        self.epoch_items()
            .iter()
            .rev()
            .find_map(|i| i.message.control.map(|Control::Effort { level }| level))
    }

    /// Append a control message (an effort change from here on): an item of its own, so
    /// everything before it stays byte for byte as it was sent.
    pub fn push_control(&mut self, control: Control) -> TranscriptItem {
        self.push(Origin::Control, Message::control(control))
    }

    pub fn items(&self) -> &[TranscriptItem] {
        &self.items
    }

    /// Id the next pushed item will get.
    pub fn next_item_id(&self) -> ItemId {
        ItemId(self.next_id)
    }

    /// Restore a saved transcript (resume). Items before `epoch_first` are kept for display
    /// but are not sent; token counts are re-estimated until the first response.
    pub fn restore(&mut self, items: Vec<TranscriptItem>, epoch_first: usize, epoch_id: u32) {
        self.next_id = items.iter().map(|i| i.id.0).max().unwrap_or(0) + 1;
        self.turn = items.last().map(|i| i.turn).unwrap_or(0);
        self.epoch.id = epoch_id;
        self.epoch.first = epoch_first.min(items.len());
        self.items = items;
        self.last_prompt = 0;
        self.last_output = 0;
        self.last_len = 0;
    }

    pub fn epoch(&self) -> &Epoch {
        &self.epoch
    }

    /// Items sent to the model in the current epoch.
    pub fn epoch_items(&self) -> &[TranscriptItem] {
        &self.items[self.epoch.first..]
    }

    fn estimate(&self, m: &Message) -> u32 {
        let bytes = message_bytes(m, self.policy.echo_reasoning);
        ((bytes as f32 / self.calib.ratio()).ceil() as u32).max(1)
    }

    fn push(&mut self, origin: Origin, message: Message) -> TranscriptItem {
        self.push_shown(origin, message, Shown::default())
    }

    fn push_shown(&mut self, origin: Origin, message: Message, shown: Shown) -> TranscriptItem {
        let tokens = TokenCount {
            n: self.estimate(&message),
            exact: false,
        };
        let item = TranscriptItem {
            id: ItemId(self.next_id),
            epoch: self.epoch.id,
            turn: self.turn,
            origin,
            message,
            tokens,
            shown,
        };
        self.next_id += 1;
        self.items.push(item.clone());
        item
    }

    fn take_reminders(&mut self, content: &mut Vec<ContentBlock>) {
        for r in self.reminders.drain(..) {
            content.push(ContentBlock::Text {
                text: format!("<system-reminder>\n{r}\n</system-reminder>"),
            });
        }
    }

    /// Queue a note for the model; it rides on the next user-role message (append-only).
    pub fn queue_reminder(&mut self, text: impl Into<String>) {
        self.reminders.push(text.into());
    }

    /// A note of the engine's own after the model's answer, as a user-role message of its
    /// own (with any notes queued meanwhile), so the model goes on from it in the same
    /// turn. Appended like any item: nothing already sent changes. Frontends do not show it.
    pub fn push_reminder(&mut self, text: impl Into<String>) -> TranscriptItem {
        self.reminders.insert(0, text.into());
        let mut content = Vec::new();
        self.take_reminders(&mut content);
        self.push(Origin::Reminder, Message::new(Role::User, content))
    }

    pub fn push_user(&mut self, text: String) -> TranscriptItem {
        self.push_user_shown(text, Shown::default())
    }

    /// [`Self::push_user`], with how frontends show it (the text as typed, attachments).
    pub fn push_user_shown(&mut self, text: String, shown: Shown) -> TranscriptItem {
        self.push_user_with(text, Vec::new(), shown)
    }

    /// A user message with `images` ([`ContentBlock::Image`]s) before its text, as the
    /// providers advise; a message of images alone has no text block.
    pub fn push_user_with(
        &mut self,
        text: String,
        images: Vec<ContentBlock>,
        shown: Shown,
    ) -> TranscriptItem {
        self.turn += 1;
        let mut content = images;
        if content.is_empty() || !text.is_empty() {
            content.push(ContentBlock::Text { text });
        }
        self.take_reminders(&mut content);
        self.push_shown(Origin::User, Message::new(Role::User, content), shown)
    }

    /// [`Self::push_user_with`] for a message with attached files (and images) first:
    /// its count is its text's estimate plus `files_tokens`, the files' plans.
    pub fn push_user_files(
        &mut self,
        text: String,
        blocks: Vec<ContentBlock>,
        files_tokens: u32,
        shown: Shown,
    ) -> TranscriptItem {
        let mut item = self.push_user_with(text, blocks, shown);
        let rest = Message::new(
            Role::User,
            item.message
                .content
                .iter()
                .filter(|b| !matches!(b, ContentBlock::File(_)))
                .cloned()
                .collect(),
        );
        item.tokens.n = self.estimate(&rest) + files_tokens;
        if let Some(last) = self.items.last_mut() {
            last.tokens = item.tokens;
        }
        item
    }

    pub fn push_assistant(&mut self, msg: Message) -> TranscriptItem {
        self.push(Origin::Assistant, msg)
    }

    /// [`Self::push_assistant`], with how frontends show it (how long it reasoned).
    pub fn push_assistant_shown(&mut self, msg: Message, shown: Shown) -> TranscriptItem {
        self.push_shown(Origin::Assistant, msg, shown)
    }

    /// Keep how a tool call went with the answer `item` that made it (what frontends show;
    /// the model reads nothing new).
    pub fn note_tool(&mut self, item: ItemId, call: CallSummary) {
        if let Some(it) = self.items.iter_mut().rev().find(|i| i.id == item) {
            it.shown.tools.push(call);
        }
    }

    pub fn push_tool_results(&mut self, blocks: Vec<ContentBlock>) -> TranscriptItem {
        self.push_tool_results_shown(blocks, Shown::default())
    }

    /// [`Self::push_tool_results`], with how frontends show it (text the user steered with).
    pub fn push_tool_results_shown(
        &mut self,
        mut blocks: Vec<ContentBlock>,
        shown: Shown,
    ) -> TranscriptItem {
        self.take_reminders(&mut blocks);
        self.push_shown(Origin::ToolResults, Message::new(Role::User, blocks), shown)
    }

    /// Current per-result cap: the policy cap, limited to 25% of what is left.
    pub fn result_cap(&self) -> u32 {
        let free = self.policy.usable().saturating_sub(self.meter().used);
        self.policy.result_cap_tokens.min((free / 4).max(600))
    }

    /// Budget a tool result: cap it, spill the rest to a file, count it.
    pub fn admit(&mut self, tool: &str, call_id: &str, out: &ToolOutput) -> Admitted {
        self.admit_as(tool, call_id, out, None)
    }

    /// Hand a batch of `n` results the numbers of the files they may spill to, in call
    /// order, whatever order they are admitted in ([`Self::admit_as`]): the first of them.
    pub fn reserve_spills(&mut self, n: usize) -> u32 {
        let first = self.spill_seq + 1;
        self.spill_seq += u32::try_from(n).unwrap_or(u32::MAX);
        first
    }

    /// [`Self::admit`], spilling to the file numbered `spill` (from
    /// [`Self::reserve_spills`]) when given, else to the next one.
    pub fn admit_as(
        &mut self,
        tool: &str,
        call_id: &str,
        out: &ToolOutput,
        spill: Option<u32>,
    ) -> Admitted {
        let cap = self.result_cap();
        let ratio = self.calib.ratio();
        let est = tokens::estimate(&out.text, ratio);
        let (text, spilled) = if est <= cap {
            (out.text.clone(), None)
        } else {
            let seq = match spill {
                Some(n) => n,
                None => {
                    self.spill_seq += 1;
                    self.spill_seq
                }
            };
            let path = self.spill_dir.join(format!("{seq:04}-{tool}.txt"));
            let saved = write_spill(&self.spill_dir, &path, &out.text).is_ok();
            let budget = (cap as f32 * ratio) as usize;
            let (head_share, tail_share) = if tool == "bash" {
                (0.4, 0.6)
            } else {
                (0.6, 0.4)
            };
            let lines: Vec<&str> = out.text.lines().collect();
            let mut head = Vec::new();
            let mut used = 0usize;
            for l in &lines {
                if used + l.len() + 1 > (budget as f32 * head_share) as usize {
                    break;
                }
                used += l.len() + 1;
                head.push(*l);
            }
            let mut tail = Vec::new();
            used = 0;
            for l in lines.iter().rev() {
                if tail.len() + head.len() >= lines.len()
                    || used + l.len() + 1 > (budget as f32 * tail_share) as usize
                {
                    break;
                }
                used += l.len() + 1;
                tail.push(*l);
            }
            tail.reverse();
            let omitted_lines = lines.len().saturating_sub(head.len() + tail.len());
            let omitted_tokens = est.saturating_sub(cap);
            let where_ = if saved {
                format!(
                    "Full output saved to {} — read it with offset/limit or grep it.",
                    path.display()
                )
            } else {
                "The full output could not be saved.".to_string()
            };
            let text = format!(
                "{}\n… [{omitted_lines} lines (~{omitted_tokens} tokens) omitted to save context. {where_}]\n{}",
                head.join("\n"),
                tail.join("\n")
            );
            (text, saved.then_some(path))
        };
        let tokens = tokens::estimate(&text, ratio);
        let _ = call_id;
        Admitted {
            block: ContentBlock::ToolResult {
                tool_use_id: call_id.to_string(),
                content: vec![ResultPart::Text { text }],
                is_error: out.is_error,
            },
            tokens,
            spilled,
        }
    }

    /// Build the next request. Pure: same state, same bytes.
    pub fn build_request(
        &self,
        model: &str,
        max_output: u32,
        sampling: Option<Sampling>,
        reasoning: ReasoningConfig,
    ) -> ChatRequest {
        let messages: Vec<Message> = self
            .epoch_items()
            .iter()
            .map(|i| i.message.clone())
            .collect();
        let System { base, rest } = self.epoch.system.clone();
        ChatRequest {
            server_tools: self.epoch.server_tools.clone(),
            model: model.to_string(),
            system: self.epoch.system.joined(),
            system_parts: [base, rest],
            tools: self.epoch.tools.clone(),
            messages: Arc::from(messages),
            max_output,
            sampling,
            reasoning,
            echo_reasoning: self.policy.echo_reasoning,
            extra: self.epoch.extra.clone(),
            cache_key: None,
            thinking_display: self.epoch.display,
            cache: self.epoch.cache,
        }
    }

    /// Reconcile estimates with what the provider reported for the last request.
    pub fn observe_usage(&mut self, usage: &Usage, included_items: usize) {
        let reported = usage.prompt_total() as u32;
        if reported == 0 {
            return;
        }
        // Items added since the previous request get the difference.
        let known: u32 = self.system_tokens
            + self.tools_tokens
            + self.items
                [self.epoch.first..self.epoch.first + self.last_len.min(self.epoch_items().len())]
                .iter()
                .map(|i| i.tokens.n)
                .sum::<u32>();
        let new_range = self.epoch.first + self.last_len.min(self.epoch_items().len())
            ..self.epoch.first + included_items;
        let new_est: u32 = self.items[new_range.clone()]
            .iter()
            .map(|i| i.tokens.n)
            .sum();
        if new_est > 0 && self.last_prompt > 0 {
            let actual = reported
                .saturating_sub(self.last_prompt + self.last_output)
                .max(1);
            let bytes: usize = self.items[new_range.clone()]
                .iter()
                .map(|i| message_bytes(&i.message, self.policy.echo_reasoning))
                .sum();
            self.calib.observe(bytes, actual);
            let scale = actual as f32 / new_est as f32;
            for it in &mut self.items[new_range] {
                it.tokens = TokenCount {
                    n: ((it.tokens.n as f32 * scale).round() as u32).max(1),
                    exact: true,
                };
            }
        } else if self.last_prompt == 0 && known + new_est > 0 {
            let bytes: usize = self.epoch.system.len()
                + self.items[new_range]
                    .iter()
                    .map(|i| message_bytes(&i.message, self.policy.echo_reasoning))
                    .sum::<usize>();
            self.calib
                .observe(bytes, reported.saturating_sub(self.tools_tokens));
        }
        self.last_prompt = reported;
        self.last_output = usage.output as u32;
        self.last_len = included_items;
    }

    /// Use another policy from now on: the model's real window became known, or the session
    /// moved to another model. What was sent stays as it is; only the budgets change.
    pub fn set_policy(&mut self, policy: ContextPolicy) {
        self.policy = policy;
    }

    /// Forget what the provider reported of earlier requests, and the tokenizer's measured
    /// ratio: another model reads the conversation next, with a tokenizer and a cache of
    /// its own. Counts are estimates again until its first answer.
    pub fn forget_usage(&mut self) {
        self.calib = Calibrator::default();
        self.last_prompt = 0;
        self.last_output = 0;
        self.last_len = 0;
        for it in &mut self.items {
            it.tokens.exact = false;
        }
    }

    /// About how many tokens `text` is, at the measured ratio.
    pub fn tokens_of(&self, text: &str) -> u32 {
        tokens::estimate(text, self.calib.ratio())
    }

    /// About how many bytes of text make one token, as measured so far.
    pub fn bytes_per_token(&self) -> f32 {
        self.calib.ratio()
    }

    pub fn set_read_tps(&mut self, tps: f32) {
        if tps.is_finite() && tps > 1.0 {
            self.policy.read_tps = tps;
        }
    }

    pub fn meter(&self) -> ContextMeter {
        let mut by = Categories {
            system: self.system_tokens,
            tools: self.tools_tokens,
            ..Default::default()
        };
        for it in self.epoch_items() {
            let n = it.tokens.n;
            match it.origin {
                Origin::User | Origin::Mention => {
                    let files = (n as f32 * files_share(&it.message)).round() as u32;
                    by.files += files.min(n);
                    by.user += n - files.min(n);
                }
                Origin::Assistant => {
                    let thinking = if self.policy.echo_reasoning {
                        tokens::estimate(&it.message.thinking(), self.calib.ratio()).min(n)
                    } else {
                        0
                    };
                    by.thinking += thinking;
                    by.assistant += n - thinking;
                }
                Origin::ToolResults => by.tool_results += n,
                Origin::Reminder | Origin::Control => by.user += n,
                Origin::Summary => by.memory += n,
                Origin::Pin => by.pins += n,
            }
        }
        let estimated = by.total();
        let used = if self.last_prompt > 0 {
            let after: u32 = self
                .epoch_items()
                .iter()
                .skip(self.last_len)
                .map(|i| i.tokens.n)
                .sum();
            self.last_prompt + self.last_output + after
        } else {
            estimated
        };
        let cached_prefix = if self.policy.local {
            self.last_prompt + self.last_output
        } else {
            0
        };
        ContextMeter {
            files_bytes: self.files_bytes(),
            window: self.policy.window,
            used,
            reserved_output: self.policy.reserved_output,
            free: self.policy.usable().saturating_sub(used),
            by,
            cached_prefix: cached_prefix.min(used),
            read_tps: self.policy.read_tps,
            full_reread_secs: used as f32 / self.policy.read_tps.max(1.0),
            warn_at: self.policy.warn_at,
            compact_at: self.policy.compact_at,
            epoch: self.epoch.id,
        }
    }

    pub fn preflight(&self) -> Preflight {
        let m = self.meter();
        if m.used >= self.policy.compact_at {
            Preflight::MustCompact {
                reread_secs: m.full_reread_secs,
            }
        } else if m.used >= self.policy.warn_at {
            Preflight::Warn
        } else {
            Preflight::Ok
        }
    }

    /// Start a new epoch whose first message carries `summary` (used by compaction).
    pub fn start_epoch(&mut self, reason: EpochReason, summary: Option<String>) -> u32 {
        self.epoch.id += 1;
        self.epoch.reason = reason;
        self.epoch.first = self.items.len();
        self.epoch.display = self.next_display;
        self.epoch.cache = self.next_cache;
        self.epoch.server_tools = self.next_server_tools.clone();
        self.epoch.effort = None;
        self.last_prompt = 0;
        self.last_output = 0;
        self.last_len = 0;
        if let Some(s) = summary {
            let m = Message::user_text(s);
            self.push(Origin::Summary, m);
        }
        self.epoch.id
    }

    pub fn replace_system(
        &mut self,
        system: impl Into<System>,
        tools: Vec<ToolSpec>,
        extra: serde_json::Map<String, serde_json::Value>,
    ) {
        let system = system.into();
        self.system_tokens = tokens::estimate(&system.joined(), self.calib.ratio());
        self.tools_tokens = tokens::estimate(
            &serde_json::to_string(&tools).unwrap_or_default(),
            self.calib.ratio(),
        );
        self.epoch.system = system;
        self.epoch.tools = Arc::from(tools);
        self.epoch.extra = extra;
    }

    /// Drop everything after `item` (suffix-only: earlier bytes stay valid).
    pub fn rewind_to(&mut self, item: ItemId) -> bool {
        let Some(pos) = self.items.iter().position(|i| i.id == item) else {
            return false;
        };
        if pos < self.epoch.first {
            return false;
        }
        self.items.truncate(pos);
        self.last_len = self.last_len.min(self.items.len() - self.epoch.first);
        self.turn = self.items.last().map(|i| i.turn).unwrap_or(0);
        true
    }
}

/// Write a spill file as a new file. The session's folder may be written by commands (on
/// Linux, or with the sandbox off), and LOW writes here outside the sandbox: a link a
/// command put at the file's path is removed, never written through, and a spill folder
/// that is a link is refused.
fn write_spill(dir: &std::path::Path, path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(dir)?;
    if std::fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(std::io::Error::other("the spill folder is a symbolic link"));
    }
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.custom_flags(libc::O_NOFOLLOW);
    }
    o.open(path)?.write_all(text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::ContentBlock;
    use serde_json::json;

    fn engine(local: bool) -> ContextEngine {
        let policy =
            ContextPolicy::new(local, 65_536, 8192, 118.0, &ContextConfig::default(), false);
        ContextEngine::new(
            policy,
            "You are low.",
            Vec::new(),
            Default::default(),
            std::env::temp_dir().join("low-ctx-test"),
        )
    }

    #[test]
    fn local_policy_sizes_caps_to_reading_speed() {
        let e = engine(true);
        // 118 tok/s * 15 s = 1770 tokens
        assert_eq!(e.policy.result_cap_tokens, 1770);
        assert_eq!(e.policy.read_lines(), 147);
        assert!(!e.policy.echo_reasoning);
        let cloud = engine(false);
        assert_eq!(cloud.policy.result_cap_tokens, 10_000);
        assert_eq!(cloud.policy.read_lines(), 2000);
    }

    #[test]
    fn requests_only_ever_grow_at_the_end() {
        let mut e = engine(true);
        let mut prev = String::new();
        for i in 0..20 {
            match i % 3 {
                0 => {
                    e.push_user(format!("question {i}"));
                }
                1 => {
                    e.push_assistant(Message::new(
                        Role::Assistant,
                        vec![ContentBlock::ToolUse {
                            id: format!("c{i}"),
                            name: "read".into(),
                            input: json!({"path": "a"}),
                            raw: None,
                        }],
                    ));
                }
                _ => {
                    if i % 2 == 0 {
                        e.queue_reminder("mode changed to accept-edits");
                    }
                    let out = ToolOutput::ok("x".repeat(100 * i));
                    let a = e.admit("read", &format!("c{}", i - 1), &out);
                    e.push_tool_results(vec![a.block]);
                }
            }
            let req = e.build_request("m", 1024, None, ReasoningConfig::default());
            let s = serde_json::to_string(&*req.messages).unwrap();
            let body = s.trim_end_matches(']');
            assert!(
                body.starts_with(prev.trim_end_matches(']')),
                "prefix changed at step {i}"
            );
            prev = s;
            assert_eq!(&*req.system, "You are low.");
        }
    }

    #[test]
    fn large_results_are_capped_and_spilled() {
        let mut e = engine(true);
        let big: String = (0..5000)
            .map(|i| format!("line {i} of a very long build log\n"))
            .collect();
        let a = e.admit("bash", "c1", &ToolOutput::ok(big));
        let ContentBlock::ToolResult { content, .. } = &a.block else {
            panic!()
        };
        let ResultPart::Text { text } = &content[0] else {
            panic!()
        };
        assert!(a.tokens <= 1900, "{}", a.tokens);
        assert!(text.contains("omitted to save context"));
        assert!(text.contains("line 4999"), "tail kept for bash");
        let spill = a.spilled.unwrap();
        assert!(
            std::fs::read_to_string(&spill)
                .unwrap()
                .contains("line 2500")
        );
    }

    #[test]
    fn a_batch_spills_to_the_files_it_reserved_whatever_order_it_ends_in() {
        let mut e = engine(true);
        let big: String = (0..5000).map(|i| format!("report line {i}\n")).collect();
        let first = e.reserve_spills(3);
        assert_eq!(first, 1);
        // The third ends first, then the first; the second is small.
        let c = e.admit_as("task", "t3", &ToolOutput::ok(big.clone()), Some(first + 2));
        let a = e.admit_as("task", "t1", &ToolOutput::ok(big.clone()), Some(first));
        let b = e.admit_as("task", "t2", &ToolOutput::ok("short"), Some(first + 1));
        let name = |p: &Option<std::path::PathBuf>| {
            p.as_ref()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
        };
        assert_eq!(name(&a.spilled).as_deref(), Some("0001-task.txt"));
        assert_eq!(b.spilled, None);
        assert_eq!(name(&c.spilled).as_deref(), Some("0003-task.txt"));
        // What comes after the batch takes the next number.
        let d = e.admit("bash", "c9", &ToolOutput::ok(big));
        assert_eq!(name(&d.spilled).as_deref(), Some("0004-bash.txt"));
    }

    /// A link a command put where a spill file goes is replaced, never written through;
    /// a spill folder that is a link gets nothing, and the result says it was not saved.
    #[cfg(unix)]
    #[test]
    fn a_spill_never_writes_through_a_link() {
        let d = std::env::temp_dir().join(format!(
            "low-ctx-spill-link-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let spill = d.join("session/spill");
        std::fs::create_dir_all(&spill).unwrap();
        let outside = d.join("outside");
        std::fs::create_dir_all(&outside).unwrap();
        let target = outside.join("victim.txt");
        std::fs::write(&target, "keep\n").unwrap();
        std::os::unix::fs::symlink(&target, spill.join("0001-bash.txt")).unwrap();
        let policy =
            ContextPolicy::new(true, 65_536, 8192, 118.0, &ContextConfig::default(), false);
        let mut e = ContextEngine::new(
            policy,
            "You are low.",
            Vec::new(),
            Default::default(),
            spill.clone(),
        );
        let big: String = (0..5000).map(|i| format!("output line {i}\n")).collect();
        let a = e.admit("bash", "c1", &ToolOutput::ok(big.clone()));
        let path = a.spilled.expect("spilled");
        assert_eq!(path, spill.join("0001-bash.txt"));
        assert!(!std::fs::symlink_metadata(&path).unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), big);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep\n");

        // The spill folder itself swapped for a link to the folder outside.
        std::fs::remove_dir_all(&spill).unwrap();
        std::os::unix::fs::symlink(&outside, &spill).unwrap();
        let b = e.admit("bash", "c2", &ToolOutput::ok(big));
        assert_eq!(b.spilled, None);
        let ContentBlock::ToolResult { content, .. } = &b.block else {
            panic!()
        };
        let ResultPart::Text { text } = &content[0] else {
            panic!()
        };
        assert!(text.contains("could not be saved"), "{text}");
        assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn usage_reconciliation_makes_counts_exact() {
        let mut e = engine(true);
        e.push_user("hello".into());
        e.observe_usage(
            &Usage {
                input: 50,
                ..Default::default()
            },
            1,
        );
        e.push_assistant(Message::assistant_text("hi there"));
        e.push_user("now read the whole file please".into());
        e.observe_usage(
            &Usage {
                input: 20,
                cache_read: 50 + 10,
                output: 0,
                ..Default::default()
            },
            3,
        );
        assert!(e.items()[2].tokens.exact);
        let m = e.meter();
        assert_eq!(m.used, 80);
        assert_eq!(m.cached_prefix, 80);
    }

    #[test]
    fn rewind_is_a_suffix_drop() {
        let mut e = engine(true);
        let a = e.push_user("one".into());
        e.push_assistant(Message::assistant_text("1"));
        let b = e.push_user("two".into());
        e.push_assistant(Message::assistant_text("2"));
        assert!(e.rewind_to(b.id));
        assert_eq!(e.items().len(), 2);
        assert_eq!(e.items()[0].id, a.id);
    }

    #[test]
    fn a_new_policy_changes_the_budgets_and_forgetting_usage_goes_back_to_estimates() {
        let mut e = engine(true);
        e.push_user("hello".into());
        e.observe_usage(
            &Usage {
                input: 500,
                ..Default::default()
            },
            1,
        );
        assert_eq!(e.meter().used, 500);
        let wider =
            ContextPolicy::new(true, 131_072, 8192, 118.0, &ContextConfig::default(), false);
        let compact_at = wider.compact_at;
        e.set_policy(wider);
        let m = e.meter();
        assert_eq!((m.window, m.compact_at, m.used), (131_072, compact_at, 500));
        e.forget_usage();
        let m = e.meter();
        assert!(m.used < 500 && m.cached_prefix == 0, "{m:?}");
        assert!(e.items().iter().all(|i| !i.tokens.exact));
    }
}
