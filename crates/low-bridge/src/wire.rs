//! Protocol 1 between the LOW app and `low host --stdio`: every message, exactly as it
//! appears on the wire.
//!
//! `docs/bridge-protocol.md` explains each method and field; the fixtures in
//! `tests/fixtures/bridge/` are the reference conversations, and `tests/wire_fixtures.rs`
//! checks that every line of them decodes into these types and encodes back unchanged.
//!
//! Conventions, so that serde here and `Codable` in Swift write the same JSON:
//!
//! - A field that is not an `Option` is always present, including `false`, `0`, `""` and
//!   `[]`. The exceptions are the style bits `Span::s` and `TermRun::a`, left out when 0.
//! - An `Option` field is left out when it is `None`; these types never write `null`.
//! - Types passed through from the engine unchanged ([`Op`], [`AppEvent`], [`OpenSession`]
//!   and the leaf types of [`Status`]) keep their own serde shapes, which write `null` in a
//!   few places (`OpenSession::New::model`, `Op::SetReasoning::level`).

use low_types::{
    AgentNode, AgentStep, BlobId, FileCard, FilePlan, FileSend, FileTotal, InputLimits,
    ProcessNode, StagePhase, StagedFile,
};
use low_types::{
    AllowAllInfo, AppEvent, ApprovalScope, Attachment, Billing, ConfigProblem, ContextMeter,
    ExternalRequest, ItemId, Level, LoadStage, McpServerInfo, Op, OpenSession, PermissionMode, Pin,
    PreviewKind, PriceList, PricesUpdated, ProfileInfo, Project, ProjectId, QueuedMessage, Rate,
    ReadProgressInfo, ReasoningControl, ReasoningLevel, RequestId, SandboxStatus, ServerStatus,
    SessionId, SessionMeta, SessionProblem, SessionStats, SessionStatus, SkillInfo, Todo, ToolKind,
    ToolSummary, TurnStats, UpdateDone, UpdateInfo, UpdateResult, UsageExportParams, UsageExported,
    UsageImportResult, UsagePage, UsageQuery, UsageRecordsQuery, UsageSummary,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol version. Raised only for a change old clients cannot read.
pub const PROTOCOL: u32 = 1;

fn is_zero(v: &u8) -> bool {
    *v == 0
}

// ---------------------------------------------------------------------------------------
// Envelope and errors
// ---------------------------------------------------------------------------------------

/// One line on the wire, before its params or result are typed.
///
/// A request has `id` and `method`; a response has `id` and one of `result` and `error`;
/// a notification (host to client only) has `method` and no `id`. A `jsonrpc` member is
/// accepted and ignored, and never sent.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl Envelope {
    pub fn request(id: u64, method: &str, params: Value) -> Self {
        Self {
            id: Some(id),
            method: Some(method.to_string()),
            params: Some(params),
            ..Default::default()
        }
    }

    pub fn ok(id: u64, result: Value) -> Self {
        Self {
            id: Some(id),
            result: Some(result),
            ..Default::default()
        }
    }

    pub fn err(id: u64, error: RpcError) -> Self {
        Self {
            id: Some(id),
            error: Some(error),
            ..Default::default()
        }
    }

    pub fn notification(method: &str, params: Value) -> Self {
        Self {
            method: Some(method.to_string()),
            params: Some(params),
            ..Default::default()
        }
    }

    /// The line to write: compact JSON without the trailing newline.
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("an envelope always serialises")
    }
}

/// Why a request failed. Clients switch on `kind`; `code` follows JSON-RPC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i32,
    pub kind: ErrorKind,
    /// For people: shown in the app as it is.
    pub message: String,
    /// Facts for the app's own words, by kind: `locked` names the process that has the
    /// session open. Left out when there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<ErrorData>,
}

/// What an error says besides its message ([`RpcError::data`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorData {
    /// `locked`: the process that has the session open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// `locked`: which program that is, as its lock names it: `app`, `terminal` (older
    /// versions wrote `interactive` or `headless`). Left out when it is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
}

impl RpcError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            code: kind.code(),
            kind,
            message: message.into(),
            data: None,
        }
    }

    pub fn with_data(mut self, data: ErrorData) -> Self {
        self.data = Some(data);
        self
    }

    pub fn bad_params(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::BadParams, message)
    }

    pub fn unsupported(method: &str) -> Self {
        Self::new(
            ErrorKind::Unsupported,
            format!("`{method}` is not supported by this host yet"),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The params do not match the method (missing field, wrong type, unknown variant).
    BadParams,
    UnknownMethod,
    UnknownProject,
    /// No open session has this id (open it first, or it was closed).
    UnknownSession,
    /// The method needs `session.attach` first.
    NotAttached,
    /// The session is open in another LOW process ("open elsewhere"): `data` names it.
    Locked,
    /// The session could not start: no model, a server that failed to load, a bad log.
    OpenFailed,
    /// Reading or writing a file failed.
    Io,
    /// The request was cancelled, e.g. by `shutdown`.
    Cancelled,
    /// This host does not implement the method or the option yet.
    Unsupported,
    /// A request LOW made for the user (`usage.update_prices`) did not get through: no
    /// network, a timeout, a server error.
    Offline,
    /// The build lacks what the method needs (`usage.update_prices`: a prices address).
    NotConfigured,
    /// What came back could not be used (`usage.update_prices`: not a valid price table);
    /// nothing was changed.
    Invalid,
}

impl ErrorKind {
    /// The JSON-RPC code sent with this kind.
    pub fn code(self) -> i32 {
        match self {
            ErrorKind::UnknownMethod => -32601,
            ErrorKind::BadParams => -32602,
            _ => -32000,
        }
    }
}

// ---------------------------------------------------------------------------------------
// Methods
// ---------------------------------------------------------------------------------------

/// A method of the protocol: its name, params and result.
pub trait Method {
    const NAME: &'static str;
    type Params: Serialize + DeserializeOwned;
    type Result: Serialize + DeserializeOwned;
}

/// Serialise to a string and parse it again, so floats keep the digits a line carries
/// (`serde_json::to_value` widens `f32` to `f64` and prints the noise).
pub fn to_exact_value<T: Serialize>(value: &T) -> Value {
    let text = serde_json::to_string(value).expect("wire types always serialise");
    serde_json::from_str(&text).expect("serde_json reads what it writes")
}

macro_rules! methods {
    ($( $(#[doc = $doc:literal])* $name:literal => $marker:ident($params:ident) -> $result:ident; )*) => {
        /// One marker type per method, named after it, for typed calls and dispatch.
        pub mod methods {
            use super::Method;
            $(
                $(#[doc = $doc])*
                #[derive(Clone, Copy, Debug)]
                pub struct $marker;
                impl Method for $marker {
                    const NAME: &'static str = $name;
                    type Params = super::$params;
                    type Result = super::$result;
                }
            )*
        }

        /// Every method of protocol 1, in the order of the protocol document.
        pub const METHODS: &[&str] = &[$($name),*];

        /// A request with its params typed by method.
        #[derive(Clone, Debug, PartialEq)]
        pub enum Request {
            $( $marker($params), )*
        }

        impl Request {
            pub fn method(&self) -> &'static str {
                match self {
                    $( Request::$marker(_) => $name, )*
                }
            }

            /// Type the params of `method`. A missing `params` member counts as `{}`.
            pub fn parse(method: &str, params: Option<Value>) -> Result<Request, RpcError> {
                let params = params.unwrap_or_else(|| Value::Object(Default::default()));
                match method {
                    $(
                        $name => serde_json::from_value(params)
                            .map(Request::$marker)
                            .map_err(|e| RpcError::bad_params(format!("{method}: {e}"))),
                    )*
                    other => Err(RpcError::new(
                        ErrorKind::UnknownMethod,
                        format!("unknown method `{other}`"),
                    )),
                }
            }

            /// The params as they go on the wire.
            pub fn params(&self) -> Value {
                match self {
                    $( Request::$marker(p) => to_exact_value(p), )*
                }
            }
        }

        /// Decode `result` as the result type of `method` and encode it again: the value a
        /// conforming peer would have written. Fixture tests compare it with the original.
        pub fn retype_result(method: &str, result: Value) -> Result<Value, String> {
            match method {
                $(
                    $name => serde_json::from_value::<$result>(result)
                        .map(|r| to_exact_value(&r))
                        .map_err(|e| format!("{method} result: {e}")),
                )*
                other => Err(format!("unknown method `{other}`")),
            }
        }
    };
}

methods! {
    /// The first request. Says which protocol the client speaks; returns what the app
    /// needs before it draws anything.
    "hello" => Hello(HelloParams) -> Hello;
    /// Close every session, stop local servers this host started, reply, then exit.
    "shutdown" => Shutdown(Empty) -> Empty;
    /// The app window became hidden or visible. While hidden the host sends no
    /// `session.update` and no `term.frame`.
    "ui.visible" => UiVisible(VisibleParams) -> Empty;

    "projects.list" => ProjectsList(Empty) -> ProjectList;
    /// Add a folder (or find it, when it is already listed).
    "projects.add" => ProjectsAdd(PathParams) -> Project;
    "projects.remove" => ProjectsRemove(ProjectRef) -> Empty;
    /// Rename, pin or trust a project, or move it to another folder ("Locate…"). Fields
    /// left out stay as they are.
    "projects.update" => ProjectsUpdate(ProjectUpdate) -> Project;
    /// A new scratch folder under `<data>/scratch/`, added as a project flagged `scratch`,
    /// for a session without a project (General, Research).
    "projects.scratch" => ProjectsScratch(Empty) -> Project;

    /// Saved sessions of a project, newest first, with what each is doing now.
    "sessions.list" => SessionsList(SessionsQuery) -> SessionList;
    "sessions.rename" => SessionsRename(SessionRename) -> Empty;
    "sessions.archive" => SessionsArchive(SessionArchive) -> Empty;
    /// Copy a saved session's log up to an item (the whole of it without `at`) into a new
    /// session with the same model and bytes, so its first request reads the parent's
    /// cache. Answers the new session (`idle`); open it with `session.open`.
    "sessions.fork" => SessionsFork(ForkParams) -> SessionRow;

    /// Start a new session or resume a saved one; resuming an open session returns it.
    "session.open" => SessionOpen(OpenSession) -> SessionOpened;
    "session.close" => SessionClose(SessionRef) -> Empty;
    /// Start watching a session: its state now, then `session.update` notifications.
    "session.attach" => SessionAttach(AttachParams) -> SessionState;
    /// Stop the updates. The session keeps running.
    "session.detach" => SessionDetach(SessionRef) -> Empty;
    /// Park a session the app keeps while another is on screen (`visible: false`), or show
    /// it again: parked, it stays attached and the host sends it no `session.update`;
    /// shown, one update with what changed while it was parked follows. `not_attached`
    /// when it is not attached.
    "session.visible" => SessionVisible(SessionVisibleParams) -> Empty;
    /// Older cells: those with an index below `before`, at most `limit`, ascending.
    "session.cells" => SessionCells(CellsQuery) -> CellList;
    /// The full text of one cell (tool output up to the 64 KB cap, assistant markdown).
    "session.cell_text" => SessionCellText(CellRef) -> CellText;
    /// Send what the user typed: a message, or a slash command.
    "session.send" => SessionSend(SendParams) -> SendResult;
    /// Pass an engine operation through unchanged (approval, interrupt, mode, ...).
    "session.op" => SessionOp(OpParams) -> Empty;
    /// The user has seen the session: a `finished` status goes back to `idle`.
    "session.seen" => SessionSeen(SessionRef) -> Empty;
    /// The diff of one changed file, from before the session first changed it to now.
    "session.diff" => SessionDiff(DiffQuery) -> Diff;
    /// One sub-agent in full, now: for a live one the steps the host has, for a finished
    /// one its own log read; `missing` when that log is gone. `bad_params` for a call that
    /// is no sub-agent of the session.
    "session.agent" => SessionAgent(AgentQuery) -> AgentDetail;
    /// A sub-agent's transcript, as a view of its own addressed by its own session id: its
    /// state with the last `window` cells; `session.update`, `session.cells`,
    /// `session.cell_text` and `session.detach` then work for that id as for a session,
    /// read-only. Attaching again replaces the view. `bad_params` for a call that is no
    /// sub-agent of the session.
    "session.agent_attach" => SessionAgentAttach(AgentAttach) -> AgentAttached;
    /// Some of what a background command printed, read from its log: at most 64 KB that
    /// end at `before` (the end of the log without it). `bad_params` for an id that is no
    /// background command of the session.
    "session.process_output" => SessionProcessOutput(ProcessOutputQuery) -> ProcessOutput;

    /// Files and folders of the session's project for `@` completion.
    "complete.files" => CompleteFiles(FilesQuery) -> FileList;
    /// Turns and tool results of an attached session for `#` completion, by handle.
    "complete.refs" => CompleteRefs(RefsQuery) -> RefList;

    /// The profiles a session can run with, built-in ones first, and the default.
    "profiles.list" => ProfilesList(Empty) -> ProfileList;
    /// The skills a session in the project would offer (the user's, and a trusted
    /// project's `.low/skills`), sorted by name.
    "skills.list" => SkillsList(SkillsQuery) -> SkillList;

    /// Show the session as the terminal interface draws it. Returns a full frame; changed
    /// rows follow as `term.frame`.
    "term.open" => TermOpen(TermSize) -> TermFrame;
    "term.input" => TermInput(TermInputParams) -> Empty;
    /// A full frame follows as `term.frame`.
    "term.resize" => TermResize(TermSize) -> Empty;
    "term.close" => TermClose(SessionRef) -> Empty;

    "jobs.start" => JobsStart(JobStart) -> JobStarted;
    "jobs.cancel" => JobsCancel(JobRef) -> Empty;
    /// Running jobs, then unfinished downloads that can be resumed.
    "jobs.list" => JobsList(Empty) -> JobList;
    /// Forget a download that stopped before it finished, and delete what it fetched.
    "jobs.discard" => JobsDiscard(JobRef) -> Empty;

    /// This machine, the local models, the running servers and the catalog with fit hints.
    "models.overview" => ModelsOverview(Empty) -> ModelsOverview;
    /// Every model the user can choose, grouped by source. Cheap: no program runs, no model
    /// file is read, nothing waits on the network.
    "models.list" => ModelsList(Empty) -> ModelRowList;
    /// Start a local model's llama-server; answers once the load has started.
    "models.run" => ModelsRun(ModelParams) -> Empty;
    /// Stop a local model's llama-server, or the load under way.
    "models.stop" => ModelsStop(ModelParams) -> Empty;
    /// Remove a local model from config.toml, and its file when asked.
    "models.delete" => ModelsDelete(ModelDeleteParams) -> Empty;
    /// Add a `.gguf` file on this computer to config.toml's `[[local.models]]`, keeping its
    /// comments ("Add a .gguf file…").
    "models.add_file" => ModelsAddFile(PathParams) -> ModelAdded;
    /// The files a Hugging Face repository offers and how each would run here, for the
    /// file table of the catalog and of "Add from Hugging Face…". Reads the network.
    "models.files" => ModelsFiles(FilesSpec) -> RepoFiles;
    /// How a local model would fit at a context size and KV cache type, from its header
    /// only, for the detail panel's context control.
    "models.plan" => ModelsPlan(PlanParams) -> MemoryPlan;
    /// The last lines of a local model's server log.
    "server.log" => ServerLog(ServerLogQuery) -> ServerLog;

    "settings.get" => SettingsGet(Empty) -> Settings;
    /// Set one key of config.toml in place, keeping comments and layout.
    "settings.set" => SettingsSet(SettingSet) -> Empty;
    /// Take one key of config.toml out, or a whole table, keeping comments and layout.
    "settings.unset" => SettingsUnset(KeyParams) -> Empty;
    /// Read config.toml again (the config banner's Reload): the host uses it from now on
    /// when it reads, and says what is wrong when it does not.
    "config.reload" => ConfigReload(Empty) -> ConfigReloaded;
    /// UI preferences shared with the terminal interface (`<state>/ui.toml`).
    "prefs.set" => PrefsSet(PrefsParams) -> Empty;
    "themes.list" => ThemesList(Empty) -> ThemeList;
    /// A theme's colours, built-in or from `<config>/themes/<name>.toml`.
    "themes.get" => ThemesGet(NameParams) -> Theme;

    /// Which providers have an API key, and where it comes from. Never the key itself.
    "keys.status" => KeysStatus(Empty) -> KeyList;
    /// Store a key in the keychain (or `credentials.toml`). Never logged or echoed.
    "keys.set" => KeysSet(KeySet) -> Empty;
    "keys.remove" => KeysRemove(ProviderRef) -> Empty;
    /// Give an action of the keyboard map its chords in `[keys]`, or its default back.
    "keymap.set" => KeymapSet(KeymapSetParams) -> Empty;

    /// Check a permission rule such as `bash(cargo test*)` without saving it.
    "rules.check" => RulesCheck(RuleParams) -> RuleCheck;

    /// The MCP servers config.toml names, and the project's when one is given. Cheap: no
    /// server starts.
    "mcp.list" => McpList(McpListParams) -> McpServerList;
    /// Start a server if needed and list its tools again (up to 60 s).
    "mcp.refresh" => McpRefresh(McpServerRef) -> McpServerInfo;
    /// Save a server's key in the keychain (or `credentials.toml`), bound to the server's
    /// address or command as it is now. Never logged or echoed.
    "mcp.set_key" => McpSetKey(McpKeySet) -> Empty;
    "mcp.remove_key" => McpRemoveKey(McpServerRef) -> Empty;

    /// The OS sandbox's status as last checked. Runs nothing.
    "sandbox.status" => SandboxStatus(Empty) -> SandboxStatus;
    /// Run the sandbox's probes again (up to 60 s); `app.event` `sandbox` follows.
    "sandbox.check" => SandboxCheck(Empty) -> SandboxStatus;

    /// What the "Allow everything in <project>?" dialog says: whether the project has its
    /// confirmation already, the sandbox, and the `ask` and `deny` rules that still apply.
    /// Runs nothing.
    "permissions.allow_all_info" => PermissionsAllowAllInfo(ProjectParam) -> AllowAllInfo;
    /// The user confirmed Allow everything in the project: kept in `<state>/acks.toml`, so
    /// its sessions (open ones included) may choose the mode. It chooses nothing itself.
    "permissions.ack_allow_all" => PermissionsAckAllowAll(ProjectParam) -> Empty;
    /// "Forget confirmations" (Settings › Permissions): every project asks again.
    "permissions.forget_acks" => PermissionsForgetAcks(Empty) -> Empty;
    /// How many projects have their confirmation, for "Forget confirmations" (disabled at
    /// 0). Runs nothing.
    "permissions.acks" => PermissionsAcks(Empty) -> AcksCount;

    /// Ask LOW's releases page for the latest version: one request, only when asked.
    /// `latest` and `url` are left out while LOW has no releases address.
    "app.check_updates" => AppCheckUpdates(Empty) -> UpdateInfo;
    /// "Restart now": the client quits next (without asking again), and the update a
    /// finished `update` job got ready is put in place on the way out before LOW opens
    /// again. `bad_params` while no update is ready.
    "app.update_restart" => AppUpdateRestart(Empty) -> Empty;
    /// What `low doctor` prints, for Settings › Advanced's "Copy diagnostics" (up to 90 s:
    /// it may run llama-server and ask each configured server for its models).
    "app.diagnostics" => AppDiagnostics(Empty) -> Diagnostics;

    /// Totals, rows and the chart's series of the usage history for a range.
    "usage.summary" => UsageSummary(UsageQuery) -> UsageSummary;
    /// A page of usage records, newest first: one session's requests for its drill-down.
    "usage.records" => UsageRecords(UsageRecordsQuery) -> UsagePage;
    /// Write a summary's rows or its records to a file as CSV or JSON (up to 60 s).
    "usage.export" => UsageExport(UsageExportParams) -> UsageExported;
    /// Every price row in lookup order, with what is wrong with the user's rows.
    "usage.prices" => UsagePrices(Empty) -> PriceList;
    /// Fetch LOW's latest price table: one request, only when asked. `not_configured`
    /// while LOW has no prices address.
    "usage.update_prices" => UsageUpdatePrices(Empty) -> PricesUpdated;

    /// Copy files into the attached-files store and read them (up to 120 s), each with
    /// either its `file` or why it was `refused`. Not tied to a session.
    "attach.stage" => AttachStage(StageParams) -> Staged;
    /// A stored file again ("Attach again"); `bad_params` when the store no longer has it.
    "attach.again" => AttachAgain(BlobParams) -> StagedFile;
    /// How each file would go to a session's model, and what the tray costs. Reads
    /// nothing.
    "attach.plan" => AttachPlan(AttachPlanParams) -> AttachPlanned;
    /// A path to a stored file under its own name, for Quick Look and "Open".
    "attach.preview" => AttachPreview(PreviewParams) -> PathResult;
    /// Some of a stored file's text, at most 64 KB.
    "attach.text" => AttachText(TextParams) -> AttachTextPart;
    /// A PDF page drawn within `edge` px; `unsupported` without the renderer.
    "attach.page" => AttachPage(PageParams) -> PathResult;
    /// Delete a stored file ("Remove from LOW…"); the cards that show it become `removed`.
    "attach.remove" => AttachRemove(BlobParams) -> Empty;
    /// What the store holds, and how much of it no chat uses.
    "attach.usage" => AttachUsage(Empty) -> AttachUsage;
    /// Remove the stored files no chat uses.
    "attach.sweep" => AttachSweep(Empty) -> AttachSwept;
}

/// `permissions.acks`: how many projects have their Allow everything confirmation.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcksCount {
    pub count: u32,
}

/// `{}`: a method without params, or with nothing to return.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Empty {}

// ---------------------------------------------------------------------------------------
// Notifications
// ---------------------------------------------------------------------------------------

/// Host to client, without an `id`.
// Built and serialised at once, never stored in bulk, so the size spread does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params")]
pub enum Notification {
    /// Sidebar-level events: sessions opened and closed, status dots, titles, notices.
    #[serde(rename = "app.event")]
    AppEvent(AppEvent),
    /// What changed in an attached session since the last update.
    #[serde(rename = "session.update")]
    SessionUpdate(SessionUpdate),
    /// Changed rows of an open terminal view.
    #[serde(rename = "term.frame")]
    TermFrame(TermFrame),
    /// The whole job, each time it changes.
    #[serde(rename = "job.event")]
    JobEvent(Job),
    /// Another LOW process asked the app to open something or come to the front
    /// (`low app`, `/app`), through the app's socket.
    #[serde(rename = "host.external")]
    HostExternal(ExternalRequest),
    /// How far `attach.stage` has got with one file: at most four a second a file, none
    /// for a file done within 300 ms.
    #[serde(rename = "attach.progress")]
    AttachProgress(AttachProgress),
}

/// Every notification method of protocol 1.
pub const NOTIFICATIONS: &[&str] = &[
    "app.event",
    "session.update",
    "term.frame",
    "job.event",
    "host.external",
    "attach.progress",
];

impl Notification {
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("notifications always serialise")
    }
}

// ---------------------------------------------------------------------------------------
// hello
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelloParams {
    /// The protocol the client speaks. The host answers `unsupported` when it differs.
    pub protocol: u32,
    pub client: ClientInfo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientInfo {
    pub name: String,
    pub version: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// The host's LOW version.
    pub version: String,
    /// config.toml exists. When false the app starts onboarding.
    pub has_config: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// `auto` permission mode may be chosen.
    pub auto_allowed: bool,
    /// 8 GB of memory or less: smaller windows, no highlighting, no animations.
    pub low_memory: bool,
    pub total_ram_mb: u64,
    pub paths: HostPaths,
    /// The theme in effect (`ui.toml`, then config.toml, then `low-dark`).
    pub theme: Theme,
    pub show_thinking: bool,
    /// Slash commands for help and `/` completion.
    pub commands: Vec<CommandInfo>,
    pub keymap: Vec<KeyBinding>,
    /// config.toml does not read, so the host runs on defaults: the error app banner
    /// (`app.event` `config_problem` says when it changes). Left out when it reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_problem: Option<ConfigProblem>,
    /// The OS sandbox's status as last checked (`app.event` `sandbox` says when it
    /// changes). Left out by older hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxStatus>,
    /// LOW has a releases address, so "Check for updates" (`host.check_updates`) can run.
    /// Left out when it has none, which is how older hosts read too.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_releases: bool,
    /// How the update put in place before this host started went: sent once, to the
    /// first client, for the "Updated to LOW X." toast. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<UpdateResult>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HostPaths {
    pub config: String,
    pub data: String,
    pub state: String,
    pub cache: String,
}

/// A theme's colours as `#rrggbb`, the same fields as `low_view::Theme`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    pub dark: bool,
    /// Use the system's own text and background colours (the `mono` theme).
    pub terminal_default: bool,
    pub colors: ThemeColors,
    /// Proposed (protocol section 16, UI spec D3): every colour the app draws with, the
    /// base roles, the derived roles and the layers, resolved by the host the way
    /// `low_view::Palette::resolve` does, so custom themes look the same in every app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<low_view::Palette>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeColors {
    pub background: String,
    pub surface: String,
    pub border: String,
    pub text: String,
    pub text_muted: String,
    pub accent: String,
    pub user: String,
    pub assistant: String,
    pub thinking: String,
    pub tool: String,
    pub success: String,
    pub warning: String,
    pub error: String,
    pub selection: String,
    pub code: String,
    pub diff_add: String,
    pub diff_del: String,
    pub meter_ok: String,
    pub meter_warn: String,
    pub meter_crit: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommandInfo {
    /// e.g. `/mode`, or `# <note>`.
    pub name: String,
    /// e.g. `plan|ask|accept-edits|auto|allow-all`; empty when the command takes none.
    pub args: String,
    pub about: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyBinding {
    /// An action of the keyboard map, e.g. `app.palette`, `turn.stop`, `view.terminal`.
    pub action: String,
    /// The chord keycaps show, e.g. `cmd+k`, `shift+tab`, `f2`; `""` when the action has
    /// none.
    pub chord: String,
    /// Every chord of the action, first `chord`, when it has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chords: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VisibleParams {
    pub visible: bool,
}

// ---------------------------------------------------------------------------------------
// Projects and saved sessions
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectList {
    pub projects: Vec<Project>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PathParams {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectRef {
    pub id: ProjectId,
}

/// `{project}`: the project a request is about.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectParam {
    pub project: ProjectId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectUpdate {
    pub id: ProjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted: Option<bool>,
    /// The folder the project lives in now: its folder moved, or is gone and the user
    /// found it. Its id, sessions (archived ones too), pin and trust answer stay. Refused
    /// while one of its sessions is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// "Work here" in a very broad folder (`Project.broad`): remembered, so a new chat
    /// there no longer asks and the project is listed without `broad`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_here: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionsQuery {
    pub project: ProjectId,
    /// List archived sessions instead of the others. Left out: false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionList {
    pub sessions: Vec<SessionRow>,
}

/// A saved session as the sidebar lists it: [`SessionMeta`] plus what it is doing now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRow {
    #[serde(flatten)]
    pub meta: SessionMeta,
    pub status: SessionStatus,
    /// An open session's words for its status, as `app.event` `status` last sent them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// `sessions.fork`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ForkParams {
    pub project: ProjectId,
    pub id: SessionId,
    /// The last item the fork keeps; left out keeps everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<ItemId>,
}

/// `profiles.list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProfileList {
    pub profiles: Vec<ProfileInfo>,
    /// `[profiles] default`.
    pub default: String,
}

/// `skills.list`: without a project, only the user's skills.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillsQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkillList {
    pub skills: Vec<SkillInfo>,
}

/// `complete.refs`: `query` is what follows the `#` (`6`, `6.`, `parser`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RefsQuery {
    pub id: SessionId,
    pub query: String,
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RefList {
    pub refs: Vec<RefItem>,
}

/// A turn or a tool call to cite.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RefItem {
    /// `#6` or `#6.3`.
    pub handle: String,
    pub kind: RefKind,
    /// The turn's message or the call's title, on one line.
    pub title: String,
    /// The cell it is, for scrolling to it.
    pub cell: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    Turn,
    Call,
    /// An attached file, `#6.f1`; `title` is its name.
    File,
}

/// `models.plan`: `ctx` and `kv` left out are the model's configured ones.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlanParams {
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<u32>,
    /// The KV cache type, `f16`, `q8_0` or `q4_0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kv: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRename {
    pub project: ProjectId,
    pub id: SessionId,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionArchive {
    pub project: ProjectId,
    pub id: SessionId,
    pub archived: bool,
}

// ---------------------------------------------------------------------------------------
// Open sessions
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionOpened {
    pub id: SessionId,
    pub project: ProjectId,
    /// `provider/model`.
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRef {
    pub id: SessionId,
}

/// `session.visible`: the session, and whether it is on screen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionVisibleParams {
    pub id: SessionId,
    pub visible: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachParams {
    pub id: SessionId,
    /// How many of the latest cells to return (200; 100 in low-memory mode).
    pub window: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellsQuery {
    pub id: SessionId,
    pub before: u32,
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellList {
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellRef {
    pub id: SessionId,
    pub index: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellText {
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendParams {
    pub id: SessionId,
    pub text: String,
    /// Images to send with the message, as files on this computer: the host reads each,
    /// checks that it is a PNG or JPEG of at most 5 MB, and sends it to the model. Left out
    /// when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRef>,
    /// Files staged with `attach.stage`, in the tray's order, each in the form the user
    /// chose. The engine plans them again with authority: if one can no longer go as
    /// planned, nothing is sent and a notice says why. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<FileSend>,
}

/// An image file for `session.send`. A pasted image is written to `<cache>/paste/` first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageRef {
    pub path: std::path::PathBuf,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SendResult {
    pub action: SendAction,
    /// `theme`: the name (left out: open the picker). `rewind`: the number of turns.
    /// `note`: the text to show.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arg: Option<String>,
}

/// What `session.send` did. Everything but `sent` is for the app to carry out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SendAction {
    /// Sent to the engine: a message (queued while a turn runs) or a command it runs.
    Sent,
    Help,
    Theme,
    ToggleThinking,
    Rewind,
    Note,
    Quit,
    /// `/tui` or `/gui`: switch between the rich and the terminal view.
    SwitchUi,
    /// `/usage`: open the Usage screen; `arg` is the range (`day`, `week`, `month`,
    /// `all`) or `session` (this session's drill-down).
    Usage,
    /// `/skills`: show the skills the session offers (Settings › Skills, `skills.list`).
    Skills,
    /// `/fork`: fork the session from its last message (`sessions.fork`) and open it.
    Fork,
    /// `/settings` or `/config`: open the app's Settings; `arg` is what was typed after it
    /// (a section's name, or words to search for).
    Settings,
    /// `/models`: open the model manager; `arg` is the view (`discover`, `activity`).
    Models,
    /// `/agents`: show the session's sub-agents (the inspector's Agents tab).
    Agents,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpParams {
    pub id: SessionId,
    /// The engine's own `Op`, e.g. `{"type":"interrupt"}`. `suspend` and `shutdown` are
    /// refused with `bad_params` (use `session.close`).
    pub op: Op,
}

/// `session.agent`: a sub-agent of the session, by the parent's `task` call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentQuery {
    pub id: SessionId,
    pub call: String,
}

/// `session.agent_attach`: a sub-agent of the session, by the parent's `task` call, and how
/// many of its latest cells to return.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentAttach {
    /// The parent session.
    pub id: SessionId,
    pub call: String,
    /// As `session.attach`'s (200; 100 in low-memory mode).
    pub window: u32,
}

/// A sub-agent's transcript (`session.agent_attach`): its own session's state, live or read
/// from its log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentAttached {
    pub call: String,
    /// The sub-agent's own session id, which the view is addressed by; left out when it has
    /// not started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionId>,
    /// Its engine runs: `session.update` notifications follow for `state.id`. A finished
    /// one's view sends none.
    pub live: bool,
    /// Its log is gone; left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub missing: bool,
    /// Its state with its last `window` cells: its task is the first user cell, then its
    /// reasoning, text and tool cells. Left out when it has not started, or when `missing`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<SessionState>,
}

/// `session.process_output`: some of a background command's output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessOutputQuery {
    pub id: SessionId,
    /// The command's id (`b1`).
    pub proc: String,
    /// Read the bytes before this offset of its log; left out: up to the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// At most this many bytes, up to [`PROCESS_OUTPUT_MAX`] (also when left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The most `session.process_output` answers at once.
pub const PROCESS_OUTPUT_MAX: u32 = 64 * 1024;

/// Bytes `start..end` of a background command's log, of `total`. `start` is at a line's
/// beginning unless that would leave nothing; `text` is those bytes as UTF-8 (a broken
/// sequence becomes U+FFFD).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessOutput {
    pub text: String,
    pub start: u64,
    pub end: u64,
    pub total: u64,
}

/// A background command of the session (plan-windows-shell 2.3): the engine's
/// `ProcessNode`, flat, and the index of the `bash` cell that started it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProcessView {
    #[serde(flatten)]
    pub node: ProcessNode,
    /// The `bash` cell that started it: "Show in chat" goes there. Left out when the host
    /// has no cell for it (a `truncate` past it, or an older session).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<u32>,
}

/// One sub-agent in full (`session.agent`). The client applies `agent_steps` on top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentDetail {
    pub call: String,
    /// The task's prompt, from the parent's `task` call; left out when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
    /// Its steps, oldest first: the newest of them when `earlier` is above 0.
    pub steps: Vec<AgentStep>,
    /// Steps before the first of `steps` that are not given.
    #[serde(default)]
    pub earlier: u32,
    /// Its log is gone: no steps can be read.
    #[serde(default)]
    pub missing: bool,
}

/// A sub-agent of the session (plan-parallel-agents 3.5): the engine's node, flat, and the
/// index of its `task` cell.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentView {
    #[serde(flatten)]
    pub node: AgentNode,
    /// Its `task` cell: "Show in chat" goes there, and a `truncate` at or before it drops
    /// the node. Left out when the host has no cell for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell: Option<u32>,
}

/// Steps of one sub-agent of the running turn that started or changed (`agent_steps`):
/// each is put by its `id`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgentSteps {
    pub call: String,
    pub steps: Vec<AgentStep>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiffQuery {
    pub id: SessionId,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Diff {
    pub path: String,
    pub lines: Vec<DiffLine>,
    /// The file's content the lines were made from (`Event::Diff::rev`): what a hunk revert
    /// names (`revert_hunks`). Left out by older hosts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rev: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilesQuery {
    pub id: SessionId,
    /// What follows the `@`; matched as a path prefix, then as a subsequence.
    pub query: String,
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileList {
    pub items: Vec<FileItem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileItem {
    /// Relative to the project, with `/` separators.
    pub path: String,
    pub dir: bool,
}

// ---------------------------------------------------------------------------------------
// Session view: state, updates and cells
// ---------------------------------------------------------------------------------------

/// A session as `session.attach` returns it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionState {
    pub id: SessionId,
    /// The `seq` of the last update folded into this state. The next update has `seq + 1`.
    pub seq: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub cwd: String,
    /// Cells in the whole session; their indices are `0..total_cells`.
    pub total_cells: u32,
    /// The last `window` cells, ascending by index.
    pub cells: Vec<Cell>,
    pub status: Status,
    pub pending: Vec<PendingView>,
    pub todos: Vec<Todo>,
    pub changes: Vec<ChangedFile>,
    /// The notes pinned with `/pin`, numbered from 1 (D7). Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pins: Vec<Pin>,
    /// Messages sent while a turn runs, oldest first, until the engine takes them (D9).
    /// Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<QueuedMessage>,
    /// The user's own commands this session can run (`<config>/commands`, and the
    /// folder's `.low/commands` when it is trusted), for help and `/` completion beside
    /// `Hello.commands`. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CommandInfo>,
    /// Every sub-agent of the session, in order. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<AgentView>,
    /// The session's background commands, running or ended, in the order they started.
    /// Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub processes: Vec<ProcessView>,
}

/// What changed in an attached session. Apply `truncate`, then `cells` in order, then
/// replace whichever of `status`, `pending`, `todos`, `changes`, `pins` and `queued` are
/// present, then put `agents`, `agent_steps` and `processes`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionUpdate {
    pub id: SessionId,
    /// One more than the previous update of this session.
    pub seq: u64,
    /// Drop every cell whose index is `truncate` or more (a rewind).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub truncate: Option<u32>,
    pub cells: Vec<CellPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending: Option<Vec<PendingView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todos: Option<Vec<Todo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<Vec<ChangedFile>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<Vec<Pin>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued: Option<Vec<QueuedMessage>>,
    /// The answer to `Op` `rewind_preview`, once per answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rewind_preview: Option<RewindPreview>,
    /// The sub-agents' nodes that changed (not the whole list): each replaces the node with
    /// the same `call`, or is added at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<AgentView>>,
    /// Steps of the running turn's sub-agents that started or changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_steps: Option<Vec<AgentSteps>>,
    /// The background commands that started or changed (not the whole list): each
    /// replaces the one with the same `id`, or is added at the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub processes: Option<Vec<ProcessView>>,
}

/// One entry of the transcript.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Position in the session, from 0. Stable: only `truncate` removes cells.
    pub index: u32,
    /// Changes with every change of the cell; renderers cache by it.
    pub version: u64,
    pub kind: CellKind,
    /// Notice cells only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    /// Tool title (`read src/lib.rs`) or report title; empty for other cells.
    pub title: String,
    /// User, thinking, notice, report and divider cells: the text. Tool cells: the last
    /// 4096 bytes of output. Assistant cells: empty (see `blocks`).
    pub text: String,
    /// Length in bytes of the cell's full text on the host (assistant: the markdown).
    pub text_len: u32,
    /// Assistant cells: the parsed markdown. Empty for other kinds.
    pub blocks: Vec<Block>,
    pub streaming: bool,
    /// User cells: the transcript item, for rewinding to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<ItemId>,
    /// Tool cells, once the call finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ToolSummary>,
    /// How long the cell streamed ("thought for 4 s"), once it stopped. Left out when not
    /// known, e.g. for cells replayed from a session log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    /// User cells: the files and lines the message's `@` mentions attached, for its file
    /// chips; `text` is the message as typed, without them. Left out when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
    /// Tool cells: how many lines the whole output has, for "212 lines · last 60 shown"
    /// when `text` holds only its tail. Left out when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// Tool cells: what the call does in the model's words (`bash`'s `description`, 5 to
    /// 10 words): the row's label and the approval's question, with `title` as the line
    /// under it. Left out when the call has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The cell's handle (`#6` for a turn's user and assistant cells, `#6.3` for its third
    /// tool call): the gutter's label and what "Copy reference" copies. Left out when it
    /// has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handle: Option<String>,
    /// User cells: how many images the message carried, for its image chips. Left out
    /// when 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub images: u32,
    /// User cells: the user steered the running turn with this message ("Send now"): it
    /// sits after the step's tool results, has no handle, and cannot be rewound to on its
    /// own. Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steered: bool,
    /// Tool cells: a web search the provider ran (`title` is `web_search <query>`): its
    /// `id`, `query`, `results` (`url` and `title` each; left out when the provider did not
    /// list them) and `error` (why it failed, maybe empty; left out when it worked). For
    /// display only: the answer's own blocks are what goes back to the provider. Left out
    /// for other cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<Box<low_types::WebSearch>>,
    /// Assistant cells: the pages the answer cited (`url`, and `title` when known), once
    /// per URL, for its "Sources" row. Left out when there are none.
    /// (A boxed slice, not a `Vec`: it keeps `CellPatch::Put` small.)
    #[serde(default, skip_serializing_if = "<[_]>::is_empty")]
    pub sources: Box<[low_types::WebSource]>,
    /// User cells: the files attached to the message, in order, for the group above its
    /// bubble (`images` counts only old inline images). Left out when there are none.
    #[serde(default, skip_serializing_if = "<[_]>::is_empty")]
    pub files: Box<[FileCard]>,
    /// Tool cells: the background command this `bash` call started (`b1`), for "Started in
    /// the background · b1" and Show output. Left out for other cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process: Option<String>,
    /// Tool cells: the tool call's id (`toolu_07`), for the ops that name a call (Keep
    /// running in the background's `background_call`). Left out for other cells.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<String>,
    /// Tool cells: a `bash` call that ran outside the OS sandbox (`outside_sandbox`, not
    /// denied). Its row says "outside the sandbox" when the session's commands start
    /// inside it (`Status.sandbox`). Left out when false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside_sandbox: bool,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellKind {
    User,
    Assistant,
    Thinking,
    /// A progress note the model wrote between tool calls: narration, which titles the
    /// step of the calls after it. `text` is the note; it streams like a thinking cell.
    Note,
    Tool,
    Notice,
    Report,
    Divider,
}

/// Tool cells keep only this many bytes of output on the client (`Cell::text`).
pub const TOOL_TEXT_TAIL: usize = 4096;

/// A change to one cell. Every patch carries the cell's new `version`.
// A patch is built and sent at once, never stored in bulk; a user cell's `files` put `Put`
// just over the lint's line.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CellPatch {
    /// A new cell (index = the current count) or a replacement of an existing one.
    Put { cell: Cell },
    /// Append to `text`: thinking text and tool output. Tool cells then drop bytes from
    /// the front until `text` is at most [`TOOL_TEXT_TAIL`] bytes, and to the next
    /// character boundary. `text_len` grows by the length of `text`.
    Append {
        index: u32,
        version: u64,
        text: String,
    },
    /// Replace `blocks[from..]` with `blocks` (streaming markdown re-parses only the tail).
    Blocks {
        index: u32,
        version: u64,
        from: u32,
        blocks: Vec<Block>,
        text_len: u32,
        streaming: bool,
    },
    /// The cell stopped streaming, or a tool call finished. `summary`, `elapsed_ms` and
    /// `lines` replace the cell's when present and leave them as they are when left out.
    Meta {
        index: u32,
        version: u64,
        streaming: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<ToolSummary>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elapsed_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<u32>,
    },
}

/// A block of markdown: `{"kind":"p","spans":[...]}`, `{"kind":"code","lang":"rust",...}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Block {
    #[serde(flatten)]
    pub kind: BlockKind,
    /// Inline text. Code blocks: the code, lines separated by `\n`, no trailing newline.
    /// Rules and table rows: empty.
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BlockKind {
    #[serde(rename = "p")]
    Paragraph,
    #[serde(rename = "h")]
    Heading {
        /// 1 to 6.
        level: u8,
    },
    Code {
        /// The fence's language, or empty.
        lang: String,
    },
    /// A list item; nested lists have a higher `depth`.
    Item {
        depth: u8,
        /// `•` or `3.`.
        marker: String,
    },
    Quote,
    Rule,
    /// A table row: one list of spans per column.
    Row {
        header: bool,
        cells: Vec<Vec<Span>>,
    },
}

/// A run of text with one style. Short keys: there are many of these.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub t: String,
    /// Style bits, see [`style`]. Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub s: u8,
    /// Syntax class in highlighted code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Tok>,
    /// Link target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
}

/// Bits of [`Span::s`].
pub mod style {
    pub const BOLD: u8 = 1;
    pub const ITALIC: u8 = 2;
    pub const CODE: u8 = 4;
    pub const LINK: u8 = 8;
    pub const STRIKE: u8 = 16;
    /// A reference in prose (`path:line`, `#6.3`): drawn as a chip; `href` is `low:#6.3`
    /// or `low:file:src/x.rs:40`.
    pub const REF: u8 = 32;
}

/// Syntax classes of highlighted code; the app maps them to theme colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tok {
    Keyword,
    String,
    Comment,
    Number,
    Type,
    Func,
    Punct,
}

/// The status bar, the context meter and the model, sent whole when any of it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Status {
    /// A turn is running. Messages sent now wait for it.
    pub busy: bool,
    pub phase: Phase,
    /// `tool`: the tool's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_label: Option<String>,
    /// Unix milliseconds when the phase began. The app counts the elapsed time itself.
    pub phase_since_ms: i64,
    /// A local model reading the prompt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<ReadProgressInfo>,
    pub mode: PermissionMode,
    /// `provider/model`.
    pub model: String,
    /// Left out: the provider's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<ReasoningLevel>,
    /// The levels the model accepts, for the effort picker (D6). Left out when unknown:
    /// offer every level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_control: Option<ReasoningControl>,
    pub meter: ContextMeter,
    pub stats: SessionStats,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_turn: Option<TurnStats>,
    /// The local server behind this session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerStatus>,
    /// The session's local model is loading: what it needs of the memory LOW may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading: Option<LoadingInfo>,
    /// The model sums up the conversation for a new epoch: the status line says
    /// "Compacting", whatever `phase` says of the summary. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub compacting: bool,
    /// What keeps the session from going on as it is, for its banner (section 13). Left
    /// out when there is nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<SessionProblem>,
    /// Whether this session offers `auto` mode (the OS sandbox is verified, or the host
    /// runs with `--dangerously-auto`). Left out when not known: `Hello.auto_allowed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_allowed: Option<bool>,
    /// The modes this session offers, in ladder order (`plan`, `ask`, `accept-edits`,
    /// `auto` when allowed, `allow-all`). Left out by older hosts: offer the first three,
    /// and `auto` by `auto_allowed`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<PermissionMode>,
    /// Who pays for the session's model: `metered`, `plan` or `local`. Left out by an
    /// engine that does not say: show cost as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub billing: Option<Billing>,
    /// The price its requests are costed at, when one applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub price: Option<Rate>,
    /// The session's profile; left out by an engine that does not say (`code`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Whether the model reads images; left out when not known (offer none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vision: Option<bool>,
    /// Whether the model reads a PDF itself; left out when not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf: Option<bool>,
    /// What the model takes of attached files (section 13), for planning a tray without
    /// asking; left out by a host that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Box<InputLimits>>,
    /// Why the session's model is not offered sub-agents, for the Agents tab's empty
    /// state: `model` (a model on this computer, with `[agents] local` off) or `off`
    /// (`[agents] enabled` is off). Left out when it is offered, or not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents_off: Option<low_types::AgentsOff>,
    /// The session's background commands that run now, for the status line ("1
    /// background command running"). Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub processes: u32,
    /// How the session runs its commands: the sandbox it was opened with (`state`: `off`,
    /// `checking`, `verified`, `failed`, `unavailable`; `kind`; `net`: `off`, `on`,
    /// `allowlist`; `reason`; `always_ask_to_leave`), never the one Settings has now. For
    /// the chip beside the mode, the Allow everything dialog and the command rows. Left out
    /// when the host does not run the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<low_types::SessionSandbox>,
}

/// A local model loading for a session ("Loading granite-4.2-3b · needs 2.9 of 4.4 GB").
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoadingInfo {
    /// The local model id.
    pub model: String,
    /// What the server projects it needs, in MB, once its log says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needed_mb: Option<u64>,
    /// The memory a local model may use, in MB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_mb: Option<u64>,
    /// The stage the load has reached (`start`, `read`, `weights`, `setup`, `warm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<LoadStage>,
    /// The share of the load done, 0 to 1, against the last recorded load; left out
    /// without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    /// The time left against the same record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eta_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Idle,
    /// The model is reading the prompt (local models report progress in `reading`).
    Reading,
    Thinking,
    Writing,
    /// A tool runs; `phase_label` says which.
    Tool,
    /// Waiting for the user: an approval or a question.
    Waiting,
}

/// An approval or a question waiting for the user, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PendingView {
    Approval {
        /// Answer with `{"type":"approval","data":{"request":id,...}}` in `session.op`.
        id: RequestId,
        /// e.g. `edit src/lib.rs`, `bash cargo test`.
        title: String,
        /// What the call does in the model's words ("Run the parser tests", from `bash`'s
        /// `description`): the card asks "{label}?". Left out when the call has none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        kind: ToolKind,
        preview_kind: PreviewKind,
        /// A diff for edits; the command or text, as `ctx` lines, otherwise.
        preview: Vec<DiffLine>,
        risk: Vec<String>,
        /// The rule "always allow" would add, e.g. `bash(cargo test*)`: the first of
        /// `rules`, for older clients.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggested_rule: Option<String>,
        /// The choices the card offers, in order: `once`, `rule`, `tool`, `project`.
        /// Left out by older hosts (and for plan approvals): once, session and project
        /// as before.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        scopes: Vec<ApprovalScope>,
        /// The rules `rule` and `project` grant, one per part of a compound command.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        rules: Vec<String>,
        /// Why only `once` is offered ("Asked every time: runs as administrator").
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        /// The sub-agent that asks, by its task's description. Left out for the session's
        /// own calls.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        /// The `task` call of the sub-agent that asks, so a client marks that row as
        /// waiting. Left out for the session's own calls.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        call: Option<String>,
    },
    Ask {
        /// Answer with `{"type":"ask_answer","data":{"request":id,"answer":...}}`.
        id: RequestId,
        question: String,
        /// Suggested answers; the user may also type one.
        options: Vec<String>,
    },
}

/// One line of a diff or preview.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiffLine {
    pub k: DiffKind,
    /// The line without its `+`, `-` or ` ` prefix.
    pub t: String,
    /// Line number in the old file (`ctx` and `del` lines of a diff).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub o: Option<u32>,
    /// Line number in the new file (`ctx` and `add` lines of a diff).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u32>,
    /// Syntax classes as a run list over the UTF-8 bytes of `t`: `[[len, class or null],
    /// …]`, covering the whole line. Left out when the language is not known, for `hunk`
    /// and `meta` lines, and in low-memory mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Vec<(u32, Option<Tok>)>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffKind {
    Ctx,
    Add,
    Del,
    /// `@@ -12,7 +12,9 @@` (the text is the whole header).
    Hunk,
    /// File headers and notes such as `\ No newline at end of file`.
    Meta,
}

/// A file the session changed, measured from before its first change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChangedFile {
    /// Relative to the project when inside it, else absolute.
    pub path: String,
    /// The file did not exist before, so reverting it deletes it.
    pub created: bool,
    pub added: u32,
    pub removed: u32,
    /// Tool calls that changed it.
    pub edits: u32,
    /// Its `@@` hunks from before the first change to now (0 for a binary file); absent
    /// from an engine that does not count them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hunks: Option<u32>,
    /// It existed before and is gone now, so reverting it restores it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// It is binary before or now: its diff has no lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// How many `bash` commands changed it (of `edits`), as the command checkpoints found.
    /// Left out when none.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub commands: u32,
    /// A command changed it and its content then was too large to keep: its size in
    /// bytes. It cannot be reverted. Left out when everything was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unkept: Option<u64>,
}

/// The engine's answer to `Op` `rewind_preview`: the files a rewind to `to` with
/// `files: true` would put back (`docs/bridge-protocol.md` section 9.7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RewindPreview {
    pub to: ItemId,
    /// Measured from each file's content at that message to now; `created`: the rewind
    /// deletes the file. Empty when nothing would change.
    pub files: Vec<ChangedFile>,
    /// What else the rewind does or cannot do, in sentences ("Also undoes what 2 commands
    /// changed (5 files).", "Stops 1 background command started after this message.").
    /// Left out when there is nothing to say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

// ---------------------------------------------------------------------------------------
// Terminal view
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermSize {
    pub id: SessionId,
    pub cols: u16,
    pub rows: u16,
    /// `term.open` only: the client may show the terminal's launch animation in this view
    /// (its reduce motion is off, it is not a scripted run). The host plays it when
    /// `[ui] intro` says it is due, once a host run. Left out: no launch.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub intro: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermInputParams {
    pub id: SessionId,
    #[serde(flatten)]
    pub input: TermInput,
}

/// `{"key":{...}}`, `{"text":"é"}`, `{"paste":"..."}`, `{"scroll":3}` or `{"click":[x,y]}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TermInput {
    Key(TermKey),
    /// Text from the input method (dead keys, IME). One character is typed as a key.
    Text(String),
    Paste(String),
    /// Lines to scroll the transcript: positive up, negative down.
    Scroll(i32),
    /// A click on the cell at column `x`, row `y`: it ends the launch animation while that
    /// plays; otherwise nothing yet.
    Click([u16; 2]),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermKey {
    pub code: KeyCode,
    /// `char`: exactly one Unicode scalar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ch: Option<String>,
    /// `f`: 1 to 35.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<u8>,
    pub mods: Vec<KeyMod>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCode {
    Char,
    Enter,
    Tab,
    BackTab,
    Backspace,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Delete,
    Insert,
    F,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMod {
    Shift,
    Ctrl,
    Alt,
}

/// Rows of the terminal interface that changed since the last frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermFrame {
    pub id: SessionId,
    /// One more than the previous frame of this view.
    pub seq: u64,
    pub cols: u16,
    pub rows: u16,
    /// `[x, y]` of the cursor, in cells from the top left. Left out: hidden.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<[u16; 2]>,
    /// Clear the grid first: rows not listed are blank.
    pub full: bool,
    pub lines: Vec<TermLine>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermLine {
    pub y: u16,
    /// Left to right, not overlapping. Columns no run covers are blank.
    pub runs: Vec<TermRun>,
}

/// Cells with one style. Each grapheme of `t` takes one column, except that a two-column
/// grapheme is always a run of its own, so columns cannot drift.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TermRun {
    pub x: u16,
    pub t: String,
    /// `#rrggbb`; left out: the theme's text colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fg: Option<String>,
    /// `#rrggbb`; left out: the theme's background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<String>,
    /// Attribute bits, see [`attr`]. Left out when 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub a: u8,
}

/// Bits of [`TermRun::a`].
pub mod attr {
    pub const BOLD: u8 = 1;
    pub const DIM: u8 = 2;
    pub const ITALIC: u8 = 4;
    pub const UNDERLINE: u8 = 8;
    pub const REVERSE: u8 = 16;
}

// ---------------------------------------------------------------------------------------
// Jobs
// ---------------------------------------------------------------------------------------

/// A background job, numbered from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(pub u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobStart {
    pub spec: JobSpec,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobStarted {
    pub job: Job,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobRef {
    pub job: JobId,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct JobList {
    pub jobs: Vec<Job>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobSpec {
    /// Download a GGUF model and add it to config.toml. `spec` is a catalog id,
    /// `owner/repo`, `owner/repo:QUANT` or a huggingface.co link; `file` picks one file.
    Pull {
        spec: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
    },
    /// Ask a provider whether an API key works, without spending tokens. The client sends
    /// `key`; the host never sends it back.
    ValidateKey {
        provider: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    /// The models a provider offers, or an OpenAI-compatible server at an address.
    ListModels { provider: String },
    /// Sign in to an account-based provider (`chatgpt`) in the system browser. `consent`
    /// asks for plan use again; `fresh` registers LOW again. No secret travels either way.
    SignIn {
        provider: String,
        #[serde(default, skip_serializing_if = "is_false")]
        consent: bool,
        #[serde(default, skip_serializing_if = "is_false")]
        fresh: bool,
    },
    /// Sign out of an account-based provider: revoke its tokens, then forget them.
    SignOut { provider: String },
    /// Measure a local model's speeds (`model`: its id in config.toml) and write them to
    /// config.toml. It waits for the model like a session's turn.
    Bench { model: String },
    /// Read the usage of sessions saved before LOW kept each request into the usage
    /// history. Progress counts logs read.
    UsageImport,
    /// Download the latest LOW, check it and get it ready; it is put in place when LOW
    /// quits or restarts (`app.update_restart`). One at a time.
    Update,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A job as the app shows it. `job.event` sends the whole job each time it changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Job {
    pub id: JobId,
    pub spec: JobSpec,
    pub title: String,
    pub state: JobState,
    /// Progress: bytes for downloads. Never goes down within a job.
    pub done: u64,
    /// 0 when not known yet.
    pub total: u64,
    /// What it is doing now, e.g. `checking the part downloaded earlier`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Downloads: the transfer rate in bytes a second, smoothed by the host; left out
    /// until the host measures one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate: Option<u64>,
    /// A page the client opens once in the system browser (sign-in jobs): an address on
    /// this computer that forwards to the provider. It never holds a token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_url: Option<String>,
    /// How it ended, for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `done` jobs: what they produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<JobResult>,
    /// Unix seconds.
    pub started: i64,
    pub updated: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Done,
    Failed,
    /// Cancelled; a cancelled download resumes when started again.
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobResult {
    Pull(PulledModel),
    ValidateKey(KeyCheckResult),
    ListModels(ModelList),
    SignIn(SignInResult),
    SignOut(SignOutResult),
    Bench(BenchResult),
    UsageImport(UsageImportResult),
    Update(UpdateDone),
}

/// What a `bench` job measured, in tokens a second, as written to config.toml.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenchResult {
    /// The local model id.
    pub model: String,
    pub read_tps: f32,
    pub gen_tps: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignInResult {
    pub provider: String,
    pub account: Account,
    /// The first sign-in that allows plan use: say so to the user once.
    pub first_time: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SignOutResult {
    pub provider: String,
    /// The provider confirmed the tokens were revoked.
    pub revoked: bool,
    pub account: Account,
}

/// Who is signed in to an account-based provider. Never holds a token.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub state: SignInState,
    /// What to call the account: its email, with the provider id when that is not the
    /// built-in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// The sign-in allows requests on the user's ChatGPT plan.
    pub plan_usage: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    /// Nobody has signed in.
    None,
    /// Signed out: the registration is kept, the tokens are gone.
    SignedOut,
    /// The sign-in expired or was disconnected.
    Expired,
    SignedIn,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PulledModel {
    /// `local/<id>`, once the model is in config.toml.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub path: String,
    pub bytes: u64,
    /// Bytes fetched by this run (fewer than `bytes` after a resume).
    pub fetched: u64,
    /// The Hugging Face page of the file, at the commit it came from.
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyCheckResult {
    pub provider: String,
    pub check: KeyCheck,
    /// Models the key can use, when the check listed them.
    pub models: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCheck {
    Works,
    /// The provider refused it (HTTP 401 or 403).
    Rejected,
    /// Offline, or another answer from the provider.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelList {
    pub provider: String,
    /// For a server address: the base URL that answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub models: Vec<ListedModel>,
    /// The suggested model, as an index into `models`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ListedModel {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// More about it, e.g. prices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

// ---------------------------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------------------------

// `models.overview`, built by `low_core::models::overview` and shared with the desktop app.
// The types write the protocol's JSON (section 12); their in-process fields are skipped.
pub use low_types::overview::{
    CatalogEntry, Fit, Gpu, InstalledModel, Machine, MemoryPlan, ModelsOverview, RepoFile,
    RepoFiles, RunningServer,
};

// `models.list`, built by `low_core::host::Host::model_rows`, and the server states that
// `app.event` `server` carries.
pub use low_types::{LocalState, ModelRow, ModelRowSource};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelRowList {
    pub models: Vec<ModelRow>,
}

/// A local model, by its id in config.toml (`granite-4.2-3b`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelParams {
    pub model: String,
}

/// `models.delete`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelDeleteParams {
    /// The local id in config.toml, e.g. `granite-4.2-3b`.
    pub id: String,
    /// Delete the model file too. Left out: only the entry leaves config.toml.
    #[serde(default, skip_serializing_if = "is_false")]
    pub delete_file: bool,
}

/// `models.files`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilesSpec {
    /// A catalog id, `owner/repo`, `owner/repo:QUANT` or a huggingface.co link, as
    /// `jobs.start` `pull` takes it.
    pub spec: String,
}

/// The answer to `models.add_file`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelAdded {
    /// Its local id in config.toml: the file's name without `.gguf`, in lower case, with
    /// `-2`, `-3` when another model has it. A file configured before keeps its id.
    pub id: String,
}

/// `server.log`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerLogQuery {
    /// The local model id.
    pub model: String,
    /// How many of the last lines; at most 500.
    pub lines: u32,
}

/// The answer to `server.log`: the log's last lines, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerLog {
    pub lines: Vec<String>,
}

// ---------------------------------------------------------------------------------------
// Settings, preferences, themes, keys, rules
// ---------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// The config.toml path.
    pub file: String,
    pub exists: bool,
    /// The whole configuration as JSON, defaults filled in (the same keys as config.toml).
    pub config: Value,
    /// The file does not parse; `config` then holds the defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The local model this host loaded last and how many sub-agents its server runs
    /// beside the conversation: Settings' "On this computer". Left out when the host has
    /// no local model it started or adopted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_agents: Option<LocalAgents>,
}

/// `Settings.local_agents`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalAgents {
    /// The local model id, e.g. `qwen3-8b`.
    pub model: String,
    /// Sub-agents its server runs at once beside the conversation (its slots less one).
    pub agents: u32,
}

/// `settings.unset`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyParams {
    /// Dotted path of a key or a table, e.g. `default_effort`, `local.port`,
    /// `providers.work-proxy`.
    pub key: String,
    /// With `key` `local.models.ctx` or `local.models.kv`: the id of the
    /// `[[local.models]]` entry whose setting goes back to its default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// `keymap.set`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeymapSetParams {
    /// An action of the keyboard map, e.g. `app.palette`.
    pub action: String,
    /// Its chords, first the one keycaps show; `[]` leaves it without a key. Left out:
    /// back to its default (the entry leaves `[keys]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chords: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingSet {
    /// Dotted path, e.g. `default_model`, `ui.theme`, `permissions.default_mode`.
    pub key: String,
    /// A string, number, boolean, or an array of them.
    pub value: Value,
    /// With `key` `local.models.ctx` or `local.models.kv`: the id of the
    /// `[[local.models]]` entry to change (the not-enough-memory remedies).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// With `key` `mcp.servers.<name>.enabled`: the project whose servers Settings shows.
    /// A server of that project (not config.toml's) is turned on or off in the project's
    /// `.low/settings.local.toml`, so no config.toml entry shadows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<low_types::ProjectId>,
}

/// The answer to `app.diagnostics`: `low doctor`'s report. Keys are never in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Diagnostics {
    pub text: String,
}

/// The answer to `config.reload`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfigReloaded {
    /// config.toml still does not read: why, as `app.event` `config_problem` also says.
    /// Left out when it reads (the host uses it from now on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_problem: Option<ConfigProblem>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefsParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_thinking: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThemeList {
    /// Built-in themes first, then custom ones.
    pub names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NameParams {
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyList {
    pub keys: Vec<KeyStatus>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeyStatus {
    pub provider: String,
    pub source: KeySource,
    /// `env`: the variable that holds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<String>,
    /// Sign-in providers: who is signed in. `source` then says where the tokens are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<Account>,
    /// The last key check the user ran ("tested today, 420 ms"); left out when none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<KeyChecked>,
    /// ChatGPT plan accounts: the models that refused the plan's web search, as
    /// `refusals.toml` remembers them (sorted), so the plan's card says so. Left out when
    /// none did.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub search_refused: Vec<String>,
}

/// When a provider's key was last checked, and how it went.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyChecked {
    /// Unix milliseconds.
    pub at_ms: i64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeySource {
    Env,
    Keychain,
    /// `credentials.toml`.
    File,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeySet {
    pub provider: String,
    pub key: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProviderRef {
    pub provider: String,
}

/// `mcp.list`: with `project`, its servers too.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct McpListParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpServerList {
    pub servers: Vec<McpServerInfo>,
}

/// One MCP server: its name in `[mcp.servers.<name>]`, and the project when it is one of
/// the project's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpServerRef {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct McpKeySet {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    pub key: String,
}

impl std::fmt::Debug for McpKeySet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpKeySet")
            .field("name", &self.name)
            .field("project", &self.project)
            .field("key", &"***")
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleParams {
    pub rule: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RuleCheck {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn method_names_are_unique_and_parse() {
        let mut names = METHODS.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), METHODS.len());
        let r = Request::parse("projects.list", None).unwrap();
        assert_eq!(r.method(), "projects.list");
        assert_eq!(r.params(), json!({}));
    }

    #[test]
    fn errors_distinguish_unknown_methods_from_bad_params() {
        let e = Request::parse("session.frobnicate", None).unwrap_err();
        assert_eq!(e.kind, ErrorKind::UnknownMethod);
        assert_eq!(e.code, -32601);
        let e = Request::parse("session.attach", Some(json!({"window": 5}))).unwrap_err();
        assert_eq!(e.kind, ErrorKind::BadParams);
        assert!(e.message.contains("id"), "{}", e.message);
    }

    #[test]
    fn floats_keep_their_digits() {
        #[derive(Serialize)]
        struct F {
            x: f32,
        }
        assert_eq!(to_exact_value(&F { x: 23.7 }), json!({"x": 23.7}));
    }

    #[test]
    fn blocks_flatten_their_kind() {
        let b = Block {
            kind: BlockKind::Heading { level: 2 },
            spans: vec![Span {
                t: "Plan".into(),
                ..Default::default()
            }],
        };
        let v = to_exact_value(&b);
        assert_eq!(
            v,
            json!({"kind": "h", "level": 2, "spans": [{"t": "Plan"}]})
        );
        assert_eq!(serde_json::from_value::<Block>(v).unwrap(), b);
    }

    #[test]
    fn term_input_flattens_into_its_params() {
        let p = TermInputParams {
            id: SessionId("s".into()),
            input: TermInput::Paste("hi".into()),
        };
        let v = to_exact_value(&p);
        assert_eq!(v, json!({"id": "s", "paste": "hi"}));
        assert_eq!(serde_json::from_value::<TermInputParams>(v).unwrap(), p);
    }
}

// ---------------------------------------------------------------------------------------
// Attached files (plan-attachments 8)
// ---------------------------------------------------------------------------------------

/// `attach.stage`: files on this computer to copy into the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageParams {
    pub files: Vec<StageFile>,
}

/// One file to stage. `token` is the client's own number for it, so `attach.progress`
/// can be matched before a hash exists.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageFile {
    pub token: u32,
    pub path: std::path::PathBuf,
    /// The name to show, when not the file's own ("Pasted image").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The app's own temporary copy (a paste in `<cache>/paste/`): the host moves it into
    /// the store and removes it. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub temp: bool,
}

/// `attach.stage`'s answer: one entry a file, in the order asked.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Staged {
    pub files: Vec<StageOutcome>,
}

/// A staged file, or the sentence that says why it was not.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StageOutcome {
    pub token: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<StagedFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// A stored file, by its hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobParams {
    pub blob: BlobId,
}

/// `attach.plan`: by an open session (`id`), or by a model (`provider/model`) before one is
/// open.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachPlanParams {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<SessionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub files: Vec<FileSend>,
}

/// `attach.plan`'s answer: each file's plan in the order asked, and the tray's total.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttachPlanned {
    pub plans: Vec<FilePlan>,
    pub total: FileTotal,
}

/// `attach.preview`: the stored file and the name to give its link.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreviewParams {
    pub blob: BlobId,
    pub name: String,
}

/// A file the host made for the client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathResult {
    pub path: std::path::PathBuf,
}

/// `attach.text`: pages or lines, from 1, both ends included; neither is the start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextParams {
    pub blob: BlobId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[u32; 2]>,
}

/// Lines or pages `from` to `to` of `of`, at most 64 KB of text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachTextPart {
    pub text: String,
    pub from: u32,
    pub to: u32,
    pub of: u32,
}

/// `attach.page`: a PDF page, from 1, drawn within `edge` px.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageParams {
    pub blob: BlobId,
    pub page: u32,
    pub edge: u32,
}

/// `attach.usage`'s answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachUsage {
    pub files: u32,
    pub bytes: u64,
    /// Files no chat uses, which a sweep would remove.
    pub unused_files: u32,
    pub unused_bytes: u64,
}

/// `attach.sweep`'s answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachSwept {
    pub removed: u32,
    pub bytes: u64,
}

/// `attach.progress`: `done` and `total` count pages, where there are any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachProgress {
    pub token: u32,
    pub phase: StagePhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}
