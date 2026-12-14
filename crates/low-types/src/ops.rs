//! The engine <-> frontend contract.
//!
//! Frontends send [`Op`]s and receive [`Event`]s. On attach they get a [`Snapshot`].
//! Everything here is serialisable so the same types serve JSONL sessions,
//! `--output-format stream-json` and (later) a socket protocol.

use crate::{
    BlockKind, CallSummary, CheckpointId, ItemId, Message, ModelRef, QueueId, ReasoningControl,
    ReasoningLevel, RequestId, SessionId, SessionStats, StopReason, Timings, ToolCall, ToolCallId,
    ToolKind, ToolSummary, TurnStats, Usage,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PermissionMode {
    /// Read-only exploration; edits and commands are denied with an explanation.
    Plan,
    /// Edits and commands ask first (default).
    #[default]
    Ask,
    /// Edits inside the workspace are allowed; commands still ask.
    AcceptEdits,
    /// Everything allowed except high-risk actions. Requires an explicit opt-in.
    Auto,
    /// "Allow everything": edits inside the write roots, every command, `fetch` and MCP
    /// tools run without asking; sensitive stores, `deny` rules, `ask` rules, leaving the
    /// sandbox and a short "cannot be undone" set still stop or ask (plan 3.1.3). Only
    /// for a project the user confirmed it in ([`crate::AllowAllInfo::acked`]), never a
    /// default, never in the Shift+Tab cycle, never written to the session's log.
    AllowAll,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Plan => "plan",
            PermissionMode::Ask => "ask",
            PermissionMode::AcceptEdits => "accept-edits",
            PermissionMode::Auto => "auto",
            PermissionMode::AllowAll => "allow-all",
        }
    }

    /// Every mode, in ladder order: Plan · Ask · Accept edits · Auto · Allow everything.
    pub const LADDER: [PermissionMode; 5] = [
        PermissionMode::Plan,
        PermissionMode::Ask,
        PermissionMode::AcceptEdits,
        PermissionMode::Auto,
        PermissionMode::AllowAll,
    ];

    /// The modes a session offers, in ladder order ([`Snapshot::modes`]): `auto` only when
    /// it was enabled at startup; `allow-all` always (choosing it needs the project's
    /// confirmation, which the engine checks).
    pub fn offered(auto_allowed: bool) -> Vec<PermissionMode> {
        Self::LADDER
            .into_iter()
            .filter(|m| *m != PermissionMode::Auto || auto_allowed)
            .collect()
    }

    /// Shift+Tab cycling order. `auto` is only reachable when it was enabled at startup;
    /// `allow-all` never is, and cycling from it goes back to `ask`.
    pub fn next(self, auto_allowed: bool) -> Self {
        match self {
            PermissionMode::Ask => PermissionMode::AcceptEdits,
            PermissionMode::AcceptEdits => PermissionMode::Plan,
            PermissionMode::Plan if auto_allowed => PermissionMode::Auto,
            PermissionMode::Plan | PermissionMode::Auto | PermissionMode::AllowAll => {
                PermissionMode::Ask
            }
        }
    }
}

impl fmt::Display for PermissionMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PermissionMode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().replace('_', "-").as_str() {
            "plan" => Ok(PermissionMode::Plan),
            "ask" | "default" => Ok(PermissionMode::Ask),
            "accept-edits" | "acceptedits" | "edits" => Ok(PermissionMode::AcceptEdits),
            "auto" => Ok(PermissionMode::Auto),
            "allow-all" | "allowall" | "bypass" | "yolo" => Ok(PermissionMode::AllowAll),
            other => Err(format!(
                "unknown mode `{other}` (use plan, ask, accept-edits, auto or allow-all)"
            )),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Decision {
    AllowOnce,
    /// Allow matching calls for the rest of the session.
    AllowSession,
    /// Allow matching calls for the rest of the session, and save the request's
    /// `suggested_rule` in the project's `.low/settings.toml`, which later sessions read
    /// when the project is trusted. Without a suggested rule nothing is saved.
    AllowProject,
    /// Allow every call of the request's tool for the rest of the session ("Allow every
    /// bash call this session"; edits grant `edit` and `write`, an MCP call its server's
    /// tools). Offered only when the request's `scopes` has `tool`.
    AllowTool,
    Deny {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feedback: Option<String>,
    },
}

/// What an approval may grant, as the card's choices (plan 3.1.2). The request lists the
/// ones it offers in [`ApprovalRequest::scopes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalScope {
    /// This call only: [`Decision::AllowOnce`].
    Once,
    /// The request's `rules` for this session: [`Decision::AllowSession`].
    Rule,
    /// Every call of the tool for this session: [`Decision::AllowTool`].
    Tool,
    /// The request's `rules`, saved to the project's `.low/settings.toml`:
    /// [`Decision::AllowProject`].
    Project,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewKind {
    Diff,
    Command,
    Text,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: RequestId,
    pub call: ToolCall,
    pub kind: ToolKind,
    /// e.g. `edit src/lib.rs` or `bash cargo test`
    pub title: String,
    /// What the call does in the model's words (`bash`'s `description`, "Run the parser
    /// tests"): the card asks "{label}?" instead of "Allow {title}?".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    pub preview_kind: PreviewKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub risk: Vec<String>,
    /// Rule that "allow for session/project" would add, e.g. `bash(cargo test*)`. Kept
    /// for older clients: the first of `rules`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_rule: Option<String>,
    /// The choices this request offers, in the card's order. Empty from an older engine
    /// (and for plan approvals): offer once, session and project as before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scopes: Vec<ApprovalScope>,
    /// The rules `rule` and `project` grant, one per part of a compound command, e.g.
    /// `["bash(cargo test*)", "bash(npm test*)"]`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
    /// Why only "once" is offered, for the line under the card's header ("Asked every
    /// time: runs as administrator").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// The sub-agent that asks, by its task's description; `None` for the session's own
    /// calls. The call is then the parent's `task` call.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AskRequest {
    pub id: RequestId,
    pub question: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Command {
    Compact,
    Clear,
    Pin {
        text: String,
    },
    Unpin {
        id: u32,
    },
    MemoryReload,
    /// Append a line to the project's `LOW.md` (the `# note` shortcut).
    Remember {
        text: String,
    },
    ContextReport,
    Stats,
    /// `/usage`: tokens and cost over `range` (`day`, `week`, `month`, `all`, `session`),
    /// answered by [`Event::Report`] titled `Usage`.
    Usage {
        range: String,
    },
    /// The composer's `!command`: run it the way the model's `bash` tool runs, with the same
    /// permission check (so `ask` mode asks first), shown as a tool call. With
    /// `add_to_context` its output goes to the model with the next message; without, only
    /// the user sees it. Waits for a running turn to finish.
    RunShell {
        command: String,
        #[serde(default)]
        add_to_context: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Op {
    /// A message from the user. `images` go to the model as image blocks before the text
    /// (a model without vision refuses them with a notice); left out when there are none.
    /// `files` are files staged in the host's store (plan-attachments 4.1): they go before
    /// the text, each as a label and its body, in the form the engine plans for the
    /// session's model; a file that cannot go refuses the message with a notice. A message
    /// with files or images never steers a running turn. Left out when there are none.
    UserMessage {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImageData>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<crate::FileSend>,
    },
    /// Steer the running turn: while tools run, `text` is held until the step's results
    /// are assembled and then goes in that same user message ([`Shown::steer`]); while the
    /// model writes its final answer it becomes the next user message; when idle it is a
    /// plain message. With `queued`, the engine takes that waiting message
    /// ([`Snapshot::queued`]) and steers with it in one step ([`Event::Queued`] follows);
    /// `text` is then ignored when empty.
    Steer {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        queued: Option<QueueId>,
    },
    /// Take back a message that waits for the running turn to end ([`Snapshot::queued`]),
    /// so it is never sent. A message the engine has taken already is not touched; a notice
    /// says so. Answered at once, also while a turn runs.
    Unqueue {
        id: QueueId,
    },
    Interrupt,
    Approval {
        request: RequestId,
        decision: Decision,
    },
    AskAnswer {
        request: RequestId,
        answer: String,
    },
    SetMode {
        mode: PermissionMode,
    },
    SetModel {
        model: ModelRef,
    },
    SetReasoning {
        level: Option<ReasoningLevel>,
    },
    /// Rename the session (written to its log, so lists show it from now on). Applied at
    /// once, also while a turn runs.
    SetTitle {
        title: String,
    },
    Command {
        command: Command,
    },
    Rewind {
        to: ItemId,
        conversation: bool,
        files: bool,
    },
    /// Put a file the session changed back to its content before the session first changed
    /// it (delete it if the session created it), and tell the model. Paths are relative to the
    /// session's folder or absolute. Answered by [`Event::FileReverted`], or a notice if the
    /// session never changed that file. Waits for a running turn to finish.
    RevertFile {
        path: String,
    },
    /// Put some hunks of a changed file back as they were before the session changed them
    /// (the Review tab's Revert, plan-frontier 5.2). `hunks` are 0-based positions among the
    /// `@@` hunks of the [`Event::Diff`] whose `rev` is given, in any order. If the file's
    /// content is no longer `rev`, nothing is reverted: the engine says so in a notice and
    /// sends [`Event::Changes`] and a fresh [`Event::Diff`]. Otherwise it applies the inverse
    /// of those hunks, records it as a change (so a rewind undoes it), tells the model ("The
    /// user reverted lines 40–47 of src/lexer.rs"), and sends [`Event::Changes`] and a fresh
    /// [`Event::Diff`] (or [`Event::FileReverted`] when nothing changed is left). Waits for a
    /// running turn to finish, as [`Op::RevertFile`] does.
    RevertHunks {
        path: String,
        rev: String,
        hunks: Vec<u32>,
    },
    /// Ask for a unified diff of a changed file, from before the session changed it to now.
    /// Answered by [`Event::Diff`] (or a notice if the session has no changes to that file),
    /// also while a turn runs.
    FileDiff {
        path: String,
    },
    /// The user edited the plan (the Plan tab, plan-frontier 5.2): the whole list as it is
    /// to be now. Items keep their [`Todo::id`]; a new item has id 0 and is given one. The
    /// engine replaces its list, sends [`Event::Todos`] and queues a reminder for the model
    /// ("The user edited the todo list: …"). During a turn it applies at the next step
    /// boundary.
    EditTodos {
        todos: Vec<Todo>,
    },
    /// Ask which files `Rewind { to, files: true, .. }` would change, without changing them.
    /// Answered by [`Event::RewindPreview`], also while a turn runs.
    RewindPreview {
        to: ItemId,
    },
    /// Read the system prompt and the tools into the local server's cache while the user
    /// types, so the first message starts sooner. Sent by the host when a session comes on
    /// screen and its model is ready and free; it never starts a server. At most once per
    /// context epoch; ignored while a turn runs.
    Prewarm,
    /// Read the configuration again (config.toml and the trusted project's files), after
    /// Settings changed it (plan-tui-settings 5.5). What a session may change at once
    /// applies at once; what would change a request's prefix waits for the next context
    /// epoch; what only a new session takes is left. A file that does not parse changes
    /// nothing and is said once in a notice. Answered by nothing else.
    Reconfigure,
    /// Flush and stop at the next safe point (used for the TUI <-> GUI handover).
    Suspend,
    Shutdown,
    /// Stop one sub-agent of the running turn, by its `task` call. Answered at once, also
    /// while a turn runs; nothing happens when it is not live.
    StopAgent {
        call: ToolCallId,
    },
    /// Stop a background command and everything it started ([`ProcessNode::id`], `b1`).
    /// Answered by [`Event::Process`] with `stopped`, also while a turn runs; nothing
    /// happens when it is not running. Lane B2.
    StopProcess {
        id: String,
    },
    /// The running `bash` call `call` goes on in the background ("Keep running in the
    /// background"): the call returns at once and the process joins the table. Nothing
    /// happens when that call is not running. Lane B2.
    BackgroundCall {
        call: ToolCallId,
    },
}

impl Op {
    /// A user message with no images or files: `Op::user("fix the parser")`.
    pub fn user(text: impl Into<String>) -> Op {
        Op::UserMessage {
            text: text.into(),
            images: Vec::new(),
            files: Vec::new(),
        }
    }
}

/// An image the user attached to a message: PNG or JPEG, base64. The bridge builds it from
/// a path after checking the file's signature and the 5 MB cap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageData {
    /// `image/png` or `image/jpeg`.
    pub media_type: String,
    /// Base64 data.
    pub data: String,
}

/// The largest image a message may carry, in bytes before base64.
pub const IMAGE_MAX_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    User,
    Assistant,
    ToolResults,
    Reminder,
    Summary,
    Pin,
    Mention,
    /// A control message ([`crate::Message::control`]): it changes how the model goes on
    /// (its effort) without changing what came before. Not shown.
    Control,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenCount {
    pub n: u32,
    /// True once reconciled against provider-reported usage.
    pub exact: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TranscriptItem {
    pub id: ItemId,
    pub epoch: u32,
    pub turn: u32,
    pub origin: Origin,
    pub message: Message,
    pub tokens: TokenCount,
    /// How frontends show the item where that is more than its message; never sent to the
    /// model. Left out when there is nothing, and by older versions.
    #[serde(default, skip_serializing_if = "Shown::is_empty")]
    pub shown: Shown,
}

/// What frontends show of a [`TranscriptItem`] beside, or instead of, its message.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    /// A user message with `@` mentions: the text as the user typed it, for its bubble. The
    /// message the model reads is this text with the attached files after it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// The files and lines those mentions attached, in the order typed: the bubble's file
    /// chips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// An answer's tool calls that finished, each as [`Event::ToolFinished`] summed it up,
    /// so a transcript rebuilt later shows them as they were shown live. The session log
    /// keeps these in records of their own, after the answer's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<CallSummary>,
    /// An answer's reasoning blocks, in order: how long each took, in milliseconds, from
    /// its first piece to the start of the next block ("Thought for 14 s", ui-spec.md
    /// 11.4 D5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reasoning_ms: Vec<u64>,
    /// An answer's thinking blocks that are progress notes ([`Event::BlockStart::note`]),
    /// by their index in the message's content, ascending: frontends rebuild them as
    /// narration. They still count among `reasoning_ms`'s blocks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<u32>,
    /// A tool-results item that carries text the user steered with ([`Op::Steer`]): that
    /// text, which frontends show as the user's message after the step's results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub steer: Option<String>,
    /// A user message's attached images, counted: the bubble's image chips.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub images: u32,
    /// An answer's cited pages (Anthropic's `citations`, OpenAI's `url_citation`
    /// annotations), once per URL in the order first cited: the "Sources" row under it.
    /// Never sent back to the provider.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<crate::WebSource>,
    /// A user message's attached files: how each went in the request that sent it, in the
    /// order of its `File` blocks, for its card ("PDF · 12 pages · as text"). Left out by
    /// older versions; a later model change does not rewrite it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<crate::Sent>,
}

impl Shown {
    pub fn is_empty(&self) -> bool {
        self.text.is_none()
            && self.attachments.is_empty()
            && self.tools.is_empty()
            && self.reasoning_ms.is_empty()
            && self.notes.is_empty()
            && self.steer.is_none()
            && self.images == 0
            && self.sources.is_empty()
            && self.files.is_empty()
    }

    /// The content block at `index` is a progress note.
    pub fn is_note(&self, index: usize) -> bool {
        u32::try_from(index).is_ok_and(|i| self.notes.binary_search(&i).is_ok())
    }
}

/// A file, or some of its lines, that an `@` mention attached to a user message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// As mentioned: relative to the session's folder (`src/lib.rs`), or absolute.
    pub path: String,
    /// The first and last line attached, when they are not the whole file (`[40, 52]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[u32; 2]>,
    /// How many lines were attached.
    pub lines: u32,
}

/// A compaction: the model sums up the conversation so far, and a new epoch starts from
/// that summary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    /// The tokens of conversation it sums up.
    pub tokens: u32,
    /// It runs inside a turn (before the message it makes room for, or when the model found
    /// the context full), which goes on after it. Otherwise it is [`Command::Compact`], and
    /// the session is busy only until it ends.
    pub in_turn: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Categories {
    pub system: u32,
    pub tools: u32,
    pub memory: u32,
    pub pins: u32,
    pub user: u32,
    pub assistant: u32,
    pub thinking: u32,
    pub tool_results: u32,
    pub images: u32,
    /// Files attached in this epoch ("Attached files"). Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub files: u32,
}

impl Categories {
    pub fn total(&self) -> u32 {
        self.system
            + self.tools
            + self.memory
            + self.pins
            + self.user
            + self.assistant
            + self.thinking
            + self.tool_results
            + self.images
            + self.files
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ContextMeter {
    /// Effective window (server n_ctx locally, capped model window in the cloud).
    pub window: u32,
    pub used: u32,
    pub reserved_output: u32,
    pub free: u32,
    pub by: Categories,
    /// Tokens known to be served from cache on the next request.
    pub cached_prefix: u32,
    /// Measured or assumed prompt-reading speed.
    pub read_tps: f32,
    /// Seconds to re-read the whole context from scratch (what a compaction costs locally).
    pub full_reread_secs: f32,
    pub warn_at: u32,
    pub compact_at: u32,
    pub epoch: u32,
    /// Bytes the epoch's files add to each request, before base64. Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub files_bytes: u64,
}

impl ContextMeter {
    pub fn percent(&self) -> f32 {
        if self.window == 0 {
            0.0
        } else {
            self.used as f32 * 100.0 / self.window as f32
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Todo {
    /// The item's own number in the session, from 1, kept while its text is kept (the
    /// engine matches a new list to the last by text), so a frontend can follow a row
    /// across changes. 0: not given one yet (an item the user adds with [`Op::EditTodos`],
    /// or a list from an older engine). Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: u32,
    pub text: String,
    pub status: TodoStatus,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

impl Todo {
    pub fn new(text: impl Into<String>, status: TodoStatus) -> Self {
        Self {
            id: 0,
            text: text.into(),
            status,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ServerEvent {
    Loading {
        model: String,
    },
    /// The server's own memory projection, read from its log before weights load.
    Projection {
        needed_mib: u64,
        free_mib: u64,
    },
    Ready {
        ctx: u32,
        port: u16,
    },
    Log {
        line: String,
    },
    Exited {
        code: Option<i32>,
    },
    /// A load reached a stage (read from the server's log). `progress` is the share of
    /// the whole load done, 0 to 1, and `eta_ms` the time left, both against the last
    /// recorded load of the same model and server settings; absent without a record.
    Stage {
        stage: crate::LoadStage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eta_ms: Option<u64>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerStatus {
    pub model: String,
    pub port: u16,
    pub ctx: u32,
    pub ready: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpochReason {
    Start,
    Compaction,
    MemoryReload,
    ModelChange,
    ReasoningChange,
    Clear,
    Resume,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: SessionId,
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub created: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReadProgressInfo {
    pub processed: u32,
    pub total: u32,
    pub cached: u32,
    pub tok_per_s: f32,
}

/// The in-flight part of a turn (what is streaming right now).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveTurn {
    pub turn: u32,
    pub text: String,
    pub thinking: String,
    pub tool_input: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadProgressInfo>,
    /// The model writes a compaction's summary ([`Event::CompactionStarted`]). `text` and
    /// `thinking` stay empty meanwhile: the summary is not an answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compaction: Option<Compaction>,
    /// The tool call that runs, or waits for the user, now. The answer's calls after it
    /// have not started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolCallId>,
    /// Every call of a batch of sub-agents that has not finished, in call order; `tool`
    /// stays the first, for an older reader. Left out when it would repeat `tool`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolCallId>,
    /// The web calls the provider ran in the answer so far ([`Event::HostedTool`]), the
    /// newest state of each, in order. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosted: Vec<crate::HostedCall>,
}

/// What the session changed in one file, measured from a baseline: the file's content before
/// the session first changed it (in a rewind preview, its content at that checkpoint).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChangeSummary {
    /// Relative to the session's folder when inside it, else absolute.
    pub path: String,
    /// The file did not exist at the baseline, so reverting it deletes it.
    pub created: bool,
    /// Lines added and removed, from the baseline to now.
    pub added: u32,
    pub removed: u32,
    /// Tool calls that changed the file since the baseline.
    pub edits: u32,
    /// The `@@` hunks of the file's diff from the baseline to now (0 for a binary file).
    /// `None` from a host that does not count them; the apps then count the hunks of the
    /// diffs they have loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunks: Option<u32>,
    /// The file existed at the baseline and does not now, so reverting it restores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// The file is binary at the baseline or now: its diff has no lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// How many `bash` commands changed the file since the baseline (of `edits`), as the
    /// command checkpoints found (plan-windows-shell 2.4). Left out when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub commands: u32,
    /// A command changed it, and its content then was too large to keep: its size in
    /// bytes. It cannot be put back. Left out when everything was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unkept: Option<u64>,
}

/// Where a background command is ([`ProcessNode::state`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessState {
    #[default]
    Running,
    /// It ended with exit code 0.
    Exited,
    /// It ended with another exit code, or by a signal.
    Failed,
    /// LOW stopped it; [`ProcessNode::why`] says who.
    Stopped,
}

/// Why a background command was stopped ([`ProcessNode::why`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProcessStop {
    /// The user's Stop ([`Op::StopProcess`]).
    User,
    /// The model's `bash_kill`.
    Model,
    /// The session closed, or LOW quit or handed over.
    Closed,
    /// A rewind to a message before it started.
    Rewind,
    /// It outlived a crash of LOW and was stopped when the session opened again.
    Crashed,
}

/// A background command (`bash` with `background`, plan-windows-shell 2.3): the whole
/// node, sent as [`Event::Process`] whenever it changes and listed in
/// [`Snapshot::processes`]. A quiet process sends nothing; a busy one its counters at
/// most once a second.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessNode {
    /// `b1`, `b2`, … in the session; never reused.
    pub id: String,
    /// The `bash` call that started it.
    pub call: ToolCallId,
    pub command: String,
    /// The call's label ("Start the dev server"); left out when it had none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub state: ProcessState,
    /// Who stopped it, when `stopped`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<ProcessStop>,
    /// Its exit code, once it ended with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<i32>,
    /// When it started and ended, milliseconds since 1970.
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_ms: Option<u64>,
    /// What it printed so far: lines and bytes.
    pub lines: u64,
    pub bytes: u64,
    /// The file that holds all it printed (`<session>/spill/b1.txt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<String>,
    /// The shell's process id, while it runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// It runs in the OS sandbox. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sandboxed: bool,
}

impl ProcessNode {
    pub fn running(&self) -> bool {
        self.state == ProcessState::Running
    }
}

// A session has a few of these at most, so the size spread does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Pending {
    Approval(ApprovalRequest),
    Ask(AskRequest),
}

/// A message sent while a turn ran, waiting for the engine to take it when the turn ends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueuedMessage {
    /// The same for as long as it waits; [`Op::Unqueue`] takes it back by this.
    pub id: QueueId,
    pub text: String,
}

/// A note the user pinned ([`Command::Pin`]): it stays in front of the model for the rest
/// of the session, across compactions. Numbered from 1 in the order pinned;
/// [`Command::Unpin`] takes the number, and the pins after it move up one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub id: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub session: SessionInfo,
    pub items: Vec<TranscriptItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveTurn>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Pending>,
    pub meter: ContextMeter,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub todos: Vec<Todo>,
    /// Files the session has changed and not reverted, in the order it first changed them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<FileChangeSummary>,
    /// The pinned notes, by number.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
    /// Messages sent while the turn ran, waiting for it to end, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<QueuedMessage>,
    pub mode: PermissionMode,
    pub model: ModelRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningLevel>,
    /// What the model accepts for [`Op::SetReasoning`]; `None` when that is not known, and
    /// frontends offer every level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_control: Option<ReasoningControl>,
    pub stats: SessionStats,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerStatus>,
    /// The turn is in progress (frontends disable sending).
    #[serde(default)]
    pub busy: bool,
    /// What keeps the session from going on as it is, for its banner (ui-spec.md 6.11);
    /// [`Event::Problem`] changes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<crate::SessionProblem>,
    /// Where the model runs, for its icon; `None` when not known (frontends guess).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<crate::ModelPlace>,
    /// Whether this session offers auto mode (the OS sandbox is verified, or LOW was
    /// started with `--dangerously-auto`). `None` from an engine that does not say;
    /// frontends then use what the host told them at start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_allowed: Option<bool>,
    /// The modes this session offers, in ladder order ([`PermissionMode::offered`]).
    /// Empty from an engine that does not say: frontends then offer plan, ask,
    /// accept-edits, and auto when `auto_allowed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<PermissionMode>,
    /// Who pays for the session's model, and how; `None` from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<crate::Billing>,
    /// The price its requests are costed at, when one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<crate::Rate>,
    /// The profile the session runs with (`code`, `general`, `research` or the user's
    /// own), fixed for the epoch; `None` from an engine that does not say (`code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Whether the session's model reads images; `None` when not known (frontends offer
    /// no images).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// What the session's model takes of attached files (plan-attachments 4.2), so a
    /// frontend plans a tray without asking; `None` from an engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<crate::InputLimits>,
    /// The running turn's sub-agents, each with its newest steps (at most 50). Left out
    /// when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<crate::AgentSnapshot>,
    /// Why the session's model is not offered sub-agents; `None` when it is, or from an
    /// engine that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents_off: Option<crate::AgentsOff>,
    /// The session's background commands, running or ended, by id. Left out when there
    /// are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<ProcessNode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Event {
    TurnStarted {
        turn: u32,
    },
    ReadProgress(ReadProgressInfo),
    BlockStart {
        index: u32,
        kind: BlockKind,
        /// A thinking block that is a progress note the model wrote between tool calls
        /// (`ThinkingDisplay::Notes`, plan-frontier 3.2): frontends show its text as
        /// narration, not as reasoning. The block is still echoed back to the model as the
        /// thinking block it is. Left out when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        note: bool,
    },
    TextDelta {
        index: u32,
        text: String,
    },
    ThinkingDelta {
        index: u32,
        text: String,
    },
    ToolInputDelta {
        index: u32,
        json: String,
    },
    /// A web call the provider runs itself, as it runs ([`crate::StreamEvent::HostedTool`]):
    /// for display only. Frontends show it as a live step with `search.id` as its call;
    /// the answer's [`Event::ItemCommitted`] then carries the same call, finished.
    HostedTool(crate::HostedCall),
    ItemCommitted(TranscriptItem),
    ApprovalRequested(ApprovalRequest),
    AskRequested(AskRequest),
    /// The user answered an approval ([`Op::Approval`]), which no longer waits. When
    /// `allowed`, the call runs from now on: frontends show it running at once, not at its
    /// first output. A call denied finishes next.
    ApprovalDecided {
        request: RequestId,
        call: ToolCallId,
        allowed: bool,
    },
    ToolStarted {
        call: ToolCallId,
        name: String,
        title: String,
        /// What the call does in the model's words, 5 to 10 words (`bash`'s `description`,
        /// plan-frontier 3.2 layer 3): the row's label and the approval's question, with
        /// the title as the line under it. Left out when the call has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    ToolOutput {
        call: ToolCallId,
        chunk: String,
    },
    ToolFinished {
        call: ToolCallId,
        summary: ToolSummary,
    },
    /// One request that joins the running turn, as it ends: every request of the turn is
    /// told, a compaction's summary request and a request cut off partway (recorded
    /// `partial`, with what the provider had counted) included. A turn's `TurnStats` is the
    /// sum of these, so a parent's turn holds exactly the requests its sub-agents recorded.
    /// A request outside a turn is not told: a `/compact` updates the session's stats, and a
    /// pre-warm joins no totals.
    Usage {
        usage: Usage,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timings: Option<Timings>,
        /// What the request cost, priced by the engine that ran it (a sub-agent's own).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        /// A metered request that had no price. Left out when false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        unpriced: bool,
    },
    Context(ContextMeter),
    Todos {
        todos: Vec<Todo>,
    },
    /// The pinned notes, whole, after one was pinned or unpinned.
    Pins {
        pins: Vec<Pin>,
    },
    /// The messages waiting to be sent, whole, whenever that changes: one was queued, taken
    /// back ([`Op::Unqueue`]), or taken by the engine (its turn starts next).
    Queued {
        messages: Vec<QueuedMessage>,
    },
    ModeChanged {
        mode: PermissionMode,
    },
    ModelChanged {
        model: ModelRef,
        /// What an effort picker may offer for the new model, as [`Snapshot`] says it;
        /// `None` when it is not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reasoning_control: Option<ReasoningControl>,
        /// Where the new model runs, as [`Snapshot::place`] says it; `None` when not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<crate::ModelPlace>,
        /// Who pays for the new model, as [`Snapshot::billing`] says it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        billing: Option<crate::Billing>,
        /// The new model's price, as [`Snapshot::price`] says it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        price: Option<crate::Rate>,
        /// Whether the new model reads images, as [`Snapshot::vision`] says it; `None` when
        /// it is not known yet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vision: Option<bool>,
        /// What the new model takes of attached files, as [`Snapshot::inputs`] says it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        inputs: Option<crate::InputLimits>,
        /// Why the new model is not offered sub-agents, as [`Snapshot::agents_off`] says it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agents_off: Option<crate::AgentsOff>,
    },
    ReasoningChanged {
        level: Option<ReasoningLevel>,
    },
    EpochStarted {
        epoch: u32,
        reason: EpochReason,
    },
    /// The model starts summing up the conversation for a new epoch. Until
    /// [`Event::CompactionFinished`], the reading progress and block starts that come are
    /// that summary's (its text is not sent: it is not an answer), so frontends show them as
    /// the compaction's progress and add no cells for them.
    CompactionStarted(Compaction),
    /// The compaction ended: when `ok`, [`Event::EpochStarted`] came just before; otherwise
    /// a notice says why it failed. Unless it ran in a turn, the session is idle again.
    CompactionFinished {
        ok: bool,
        /// Outside a turn: the session's totals now, its summary request included (in a
        /// turn, the turn's own totals carry it). Left out by older engines.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stats: Option<SessionStats>,
    },
    CheckpointCreated {
        id: CheckpointId,
        item: ItemId,
    },
    Server(ServerEvent),
    Notice {
        level: Level,
        text: String,
    },
    /// Text report for commands such as `/context` or `/stats`.
    Report {
        title: String,
        body: String,
    },
    Rewound {
        to: ItemId,
    },
    /// A tool changed a file. `created`, `added` and `removed` compare the file now with its
    /// content before the session first changed it, the same numbers as its
    /// [`Snapshot::changes`] entry, so a frontend can replace its row; so are `hunks`,
    /// `deleted` and `binary` ([`FileChangeSummary`]), left out by an older engine.
    FileChanged {
        path: String,
        call: ToolCallId,
        created: bool,
        added: u32,
        removed: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hunks: Option<u32>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        deleted: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        binary: bool,
    },
    /// The user reverted a file ([`Op::RevertFile`]); it is no longer among the changes.
    FileReverted {
        path: String,
    },
    /// The whole list of changed files, sent when it changes all at once (a rewind that
    /// restored files).
    Changes {
        files: Vec<FileChangeSummary>,
    },
    /// Answer to [`Op::FileDiff`]: a unified diff with `a/` and `b/` headers (`/dev/null` for
    /// a side where the file does not exist); empty when the content is unchanged.
    Diff {
        path: String,
        unified: String,
        /// The content the diff was made from: the first 16 hex digits of the file's
        /// sha256 now, or `absent` when there is no file. [`Op::RevertHunks`] names it.
        /// Left out by older engines.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        rev: String,
    },
    /// Answer to [`Op::RewindPreview`]: the files a rewind to `to` with `files: true` would
    /// change, measured from their content at that checkpoint (`created`: the rewind deletes
    /// the file). Empty when `to` is not a checkpoint.
    RewindPreview {
        to: ItemId,
        files: Vec<FileChangeSummary>,
        /// What else the rewind does or cannot do, in sentences ("Also undoes what 2
        /// commands changed (5 files).", "Stops 1 background command started after this
        /// message."). Left out when there is nothing to say.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    TurnFinished {
        reason: StopReason,
        stats: TurnStats,
    },
    Suspended,
    /// The session's problem changed ([`Snapshot::problem`]): one to show in its banner, or
    /// `None` once it is over.
    Problem(Option<crate::SessionProblem>),
    /// A sub-agent of the running turn changed: its whole node.
    Agent(crate::AgentNode),
    /// One step of a sub-agent started or changed: put by `step.id`.
    AgentStep {
        call: ToolCallId,
        step: crate::AgentStep,
    },
    /// This engine waits for something that is not the user (every engine says it; a
    /// parent reads it from its sub-agents).
    Held(Hold),
    /// A background command started or changed: its whole node, put by `id`.
    Process(ProcessNode),
}

/// What an engine waits for that is not the user ([`Event::Held`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Hold {
    /// A request was refused for rate and goes again after `secs`.
    Retry { secs: u32, attempt: u32, of: u32 },
    /// A sub-agent's command waits for another sub-agent's command to end.
    Command { call: ToolCallId },
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sub-agents' events and op, as the plan for parallel sub-agents writes them (3.3).
    #[test]
    fn sub_agent_events_and_the_stop_op_round_trip() {
        let lines = [
            r#"{"type":"agent","data":{"call":"toolu_02","turn":6,"title":"Check the lexer tests","status":"waiting","phase":"tool","step":"bash cargo test lexer","steps":2,"actions":3,"tokens_in":12400,"tokens_out":310,"cost_usd":0.0061,"started_ms":1796217123000,"session":"20261202-1412-k3f9aq","log":"/Users/me/.local/state/low/sessions/5c1e0a9f3b7d/20261202-1405-p2m8xd/agents/20261202-1412-k3f9aq.jsonl","pending":[7]}}"#,
            r#"{"type":"agent_step","data":{"call":"toolu_02","step":{"id":"toolu_c7","title":"bash cargo test lexer","label":"Run the lexer tests","state":"waiting","at_ms":1796217131000}}}"#,
            r#"{"type":"held","data":{"type":"retry","data":{"secs":8,"attempt":1,"of":3}}}"#,
            r#"{"type":"held","data":{"type":"command","data":{"call":"toolu_c9"}}}"#,
        ];
        for line in lines {
            let e: Event = serde_json::from_str(line).unwrap();
            assert_eq!(serde_json::to_string(&e).unwrap(), line);
        }
        let op = Op::StopAgent {
            call: "toolu_02".into(),
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(s, r#"{"type":"stop_agent","data":{"call":"toolu_02"}}"#);
        assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);

        // A live turn with one call writes no list; an older one reads without it.
        let live = LiveTurn {
            tool: Some("toolu_01".into()),
            ..Default::default()
        };
        let s = serde_json::to_string(&live).unwrap();
        assert!(!s.contains("tools"), "{s}");
        let batch = LiveTurn {
            tools: vec!["toolu_01".into(), "toolu_02".into()],
            ..live
        };
        let s = serde_json::to_string(&batch).unwrap();
        assert!(s.contains(r#""tools":["toolu_01","toolu_02"]"#), "{s}");
        assert_eq!(serde_json::from_str::<LiveTurn>(&s).unwrap(), batch);
    }

    #[test]
    fn events_serialise_with_type_and_data() {
        let e = Event::Todos {
            todos: vec![Todo {
                id: 1,
                text: "x".into(),
                status: TodoStatus::Done,
            }],
        };
        let s = serde_json::to_string(&e).unwrap();
        assert!(s.starts_with("{\"type\":\"todos\""));
        let back: Event = serde_json::from_str(&s).unwrap();
        assert_eq!(back, e);
        let op = Op::SetMode {
            mode: PermissionMode::AcceptEdits,
        };
        let s = serde_json::to_string(&op).unwrap();
        assert!(s.contains("accept-edits"));
    }

    #[test]
    fn file_change_messages_round_trip_and_old_snapshots_load() {
        let row = FileChangeSummary {
            path: "src/a.rs".into(),
            created: false,
            added: 3,
            removed: 1,
            edits: 2,
            ..Default::default()
        };
        for e in [
            Event::FileChanged {
                path: "src/a.rs".into(),
                call: "c1".into(),
                created: true,
                added: 4,
                removed: 0,
                hunks: None,
                deleted: false,
                binary: false,
            },
            Event::FileReverted {
                path: "src/a.rs".into(),
            },
            Event::Changes {
                files: vec![row.clone()],
            },
            Event::Diff {
                path: "src/a.rs".into(),
                unified: "--- a/src/a.rs\n+++ b/src/a.rs\n".into(),
                rev: "0123456789abcdef".into(),
            },
            Event::RewindPreview {
                notes: Vec::new(),
                to: ItemId(3),
                files: vec![row.clone()],
            },
        ] {
            let s = serde_json::to_string(&e).unwrap();
            assert_eq!(serde_json::from_str::<Event>(&s).unwrap(), e);
        }
        let op = Op::RevertFile {
            path: "src/a.rs".into(),
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(s, r#"{"type":"revert_file","data":{"path":"src/a.rs"}}"#);
        assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);
        let op = Op::RevertHunks {
            path: "src/a.rs".into(),
            rev: "0123456789abcdef".into(),
            hunks: vec![1],
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(
            s,
            r#"{"type":"revert_hunks","data":{"path":"src/a.rs","rev":"0123456789abcdef","hunks":[1]}}"#
        );
        let op = Op::EditTodos {
            todos: vec![Todo::new("new step", TodoStatus::Pending)],
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(
            s,
            r#"{"type":"edit_todos","data":{"todos":[{"text":"new step","status":"pending"}]}}"#
        );
        // A diff from an older engine has no rev.
        let old: Event =
            serde_json::from_str(r#"{"type":"diff","data":{"path":"a","unified":""}}"#).unwrap();
        assert!(matches!(old, Event::Diff { rev, .. } if rev.is_empty()));
        for op in [
            Op::FileDiff {
                path: "src/a.rs".into(),
            },
            Op::RewindPreview { to: ItemId(3) },
        ] {
            let s = serde_json::to_string(&op).unwrap();
            assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);
        }

        let mut snap = Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: SessionId("s".into()),
                cwd: "/p".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "m"),
            reasoning: None,
            reasoning_control: None,
            stats: SessionStats::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        };
        // Written the way an older version wrote it: no `changes` key at all.
        let old = serde_json::to_string(&snap).unwrap();
        assert!(!old.contains("\"changes\""), "{old}");
        assert!(
            serde_json::from_str::<Snapshot>(&old)
                .unwrap()
                .changes
                .is_empty()
        );
        snap.changes.push(row);
        let s = serde_json::to_string(&snap).unwrap();
        assert_eq!(serde_json::from_str::<Snapshot>(&s).unwrap(), snap);
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            processes: Vec::new(),
            agents_off: None,
            agents: Vec::new(),
            inputs: None,
            profile: None,
            vision: None,
            session: SessionInfo {
                id: SessionId("s".into()),
                cwd: "/p".into(),
                title: None,
                created: "now".into(),
            },
            items: Vec::new(),
            live: None,
            pending: Vec::new(),
            meter: ContextMeter::default(),
            todos: Vec::new(),
            changes: Vec::new(),
            pins: Vec::new(),
            queued: Vec::new(),
            mode: PermissionMode::Ask,
            model: ModelRef::new("local", "m"),
            reasoning: None,
            reasoning_control: None,
            stats: SessionStats::default(),
            server: None,
            busy: false,
            problem: None,
            place: None,
            auto_allowed: None,
            modes: Vec::new(),
            billing: None,
            price: None,
        }
    }

    #[test]
    fn pins_round_trip_and_old_snapshots_load() {
        let mut snap = snapshot();
        // Left out when there are none (as older versions wrote it), read back when there are.
        let s = serde_json::to_string(&snap).unwrap();
        assert!(!s.contains("\"pins\":["), "{s}");
        assert_eq!(serde_json::from_str::<Snapshot>(&s).unwrap(), snap);
        snap.pins.push(Pin {
            id: 1,
            text: "Always run cargo fmt before finishing".into(),
        });
        let s = serde_json::to_string(&snap).unwrap();
        assert!(
            s.contains(r#""pins":[{"id":1,"text":"Always run cargo fmt before finishing"}]"#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<Snapshot>(&s).unwrap(), snap);
        let e = Event::Pins {
            pins: snap.pins.clone(),
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"pins","data":{"pins":[{"id":1,"text":"Always run cargo fmt before finishing"}]}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&s).unwrap(), e);
    }

    #[test]
    fn queued_messages_round_trip_and_old_snapshots_load() {
        let mut snap = snapshot();
        let s = serde_json::to_string(&snap).unwrap();
        assert!(!s.contains("\"queued\""), "{s}");
        let queued = QueuedMessage {
            id: QueueId(3),
            text: "Then update the changelog".into(),
        };
        snap.queued.push(queued.clone());
        let s = serde_json::to_string(&snap).unwrap();
        assert!(
            s.contains(r#""queued":[{"id":3,"text":"Then update the changelog"}]"#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<Snapshot>(&s).unwrap(), snap);
        let e = Event::Queued {
            messages: vec![queued],
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"queued","data":{"messages":[{"id":3,"text":"Then update the changelog"}]}}"#
        );
        assert_eq!(serde_json::from_str::<Event>(&s).unwrap(), e);
        let op = Op::Unqueue { id: QueueId(3) };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(s, r#"{"type":"unqueue","data":{"id":3}}"#);
        assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);
    }

    #[test]
    fn shell_commands_round_trip() {
        let op = Op::Command {
            command: Command::RunShell {
                command: "cargo test".into(),
                add_to_context: true,
            },
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(
            s,
            r#"{"type":"command","data":{"command":{"type":"run_shell","data":{"command":"cargo test","add_to_context":true}}}}"#
        );
        assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);
        // Without the flag (the shape first proposed for the app), nothing reaches the model.
        let bare: Command =
            serde_json::from_str(r#"{"type":"run_shell","data":{"command":"ls"}}"#).unwrap();
        assert_eq!(
            bare,
            Command::RunShell {
                command: "ls".into(),
                add_to_context: false
            }
        );
    }

    #[test]
    fn titles_round_trip() {
        let op = Op::SetTitle {
            title: "Parser fixes".into(),
        };
        let s = serde_json::to_string(&op).unwrap();
        assert_eq!(s, r#"{"type":"set_title","data":{"title":"Parser fixes"}}"#);
        assert_eq!(serde_json::from_str::<Op>(&s).unwrap(), op);
    }

    #[test]
    fn allow_all_reads_and_writes_as_allow_all() {
        for word in ["allow-all", "allow_all", "bypass", "yolo", "Allow-All"] {
            assert_eq!(
                word.parse::<PermissionMode>().unwrap(),
                PermissionMode::AllowAll
            );
        }
        let s = serde_json::to_string(&PermissionMode::AllowAll).unwrap();
        assert_eq!(s, r#""allow-all""#);
        assert_eq!(PermissionMode::AllowAll.to_string(), "allow-all");
        assert_eq!(
            PermissionMode::offered(false),
            [
                PermissionMode::Plan,
                PermissionMode::Ask,
                PermissionMode::AcceptEdits,
                PermissionMode::AllowAll
            ]
        );
        assert_eq!(PermissionMode::offered(true), PermissionMode::LADDER);
    }

    #[test]
    fn approval_scopes_and_allow_tool_round_trip() {
        let d = serde_json::to_string(&Decision::AllowTool).unwrap();
        assert_eq!(d, r#"{"type":"allow_tool"}"#);
        assert_eq!(
            serde_json::from_str::<Decision>(&d).unwrap(),
            Decision::AllowTool
        );
        let s = serde_json::to_string(&[ApprovalScope::Once, ApprovalScope::Tool]).unwrap();
        assert_eq!(s, r#"["once","tool"]"#);
    }

    #[test]
    fn mode_cycle_skips_auto_unless_allowed() {
        assert_eq!(PermissionMode::Plan.next(false), PermissionMode::Ask);
        assert_eq!(PermissionMode::Plan.next(true), PermissionMode::Auto);
        assert_eq!(PermissionMode::Auto.next(true), PermissionMode::Ask);
        // Allow everything is never reached by cycling, and cycling leaves it for ask.
        for auto in [false, true] {
            for m in PermissionMode::LADDER {
                assert_ne!(m.next(auto), PermissionMode::AllowAll);
            }
        }
        assert_eq!(PermissionMode::AllowAll.next(true), PermissionMode::Ask);
        assert_eq!(
            "accept_edits".parse::<PermissionMode>().unwrap(),
            PermissionMode::AcceptEdits
        );
    }

    /// Background commands, as plan-windows-shell 2.3 writes them; the fields added for it
    /// are left out when unset, so older data reads and writes as before.
    #[test]
    fn processes_round_trip_and_new_fields_are_left_out_when_unset() {
        let lines = [
            r#"{"type":"process","data":{"id":"b1","call":"toolu_07","command":"npm run dev","label":"Start the dev server","state":"running","started_ms":1797250000000,"lines":42,"bytes":3120,"log":"/s/spill/b1.txt","pid":48213,"sandboxed":true}}"#,
            r#"{"type":"process","data":{"id":"b1","call":"toolu_07","command":"npm run dev","state":"failed","exit":1,"started_ms":1797250000000,"ended_ms":1797250072000,"lines":310,"bytes":20480,"log":"/s/spill/b1.txt"}}"#,
            r#"{"type":"process","data":{"id":"b2","call":"toolu_09","command":"cargo watch","state":"stopped","why":"rewind","started_ms":1,"lines":0,"bytes":0}}"#,
        ];
        for line in lines {
            let e: Event = serde_json::from_str(line).unwrap();
            assert_eq!(serde_json::to_string(&e).unwrap(), line);
        }
        for (op, line) in [
            (
                Op::StopProcess { id: "b1".into() },
                r#"{"type":"stop_process","data":{"id":"b1"}}"#,
            ),
            (
                Op::BackgroundCall {
                    call: "toolu_09".into(),
                },
                r#"{"type":"background_call","data":{"call":"toolu_09"}}"#,
            ),
        ] {
            assert_eq!(serde_json::to_string(&op).unwrap(), line);
            assert_eq!(serde_json::from_str::<Op>(line).unwrap(), op);
        }
        let old = r#"{"type":"rewind_preview","data":{"to":3,"files":[{"path":"a.rs","created":false,"added":1,"removed":0,"edits":1}]}}"#;
        let e: Event = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&e).unwrap(), old);
        let Event::RewindPreview { notes, files, .. } = e else {
            panic!("a preview");
        };
        assert!(notes.is_empty() && files[0].commands == 0 && files[0].unkept.is_none());
    }
}
