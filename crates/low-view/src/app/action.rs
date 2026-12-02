//! What goes into the reducer ([`AppAction`]) and what comes out ([`Effect`]).

use super::layout::{InspectorTab, ViewMode};
use super::mcp::{McpAction, McpEffect, McpOutcome};
use super::model::{EngineState, ModelsView, SessionFacts, SettingsSection};
use super::models::ModelsAction;
use super::onboarding::{CloudProvider, JobPurpose, LocalInfo, OnboardingAction};
use super::overlays::{PaletteAction, SwitcherAction};
use super::permissions::{PermissionsAction, PermissionsEffect, PermissionsOutcome};
use super::review::{ReviewAction, ReviewEffect};
use super::settings::{SettingsAction, SettingsEffect, SettingsOutcome};
use super::trust::TrustAction;
use super::usage::{UsageAction, UsageEffect, UsageOutcome};
use crate::keymap::Action;
use low_types::overview::{MemoryPlan, ModelsOverview, RepoFiles};
use low_types::{
    AppEvent, ExternalRequest, ItemId, JobId, JobSpec, ModelRow, OpenSession, Project,
    ProjectFlags, ProjectId, SessionId, SessionMeta, SkillInfo, UnfinishedJob,
};
use std::fmt;
use std::path::PathBuf;

/// An API key on its way to the credentials file. It never prints itself.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    /// Typed text with surrounding whitespace removed (keys are often pasted with a newline).
    pub fn trimmed(&self) -> &str {
        self.0.trim()
    }

    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

/// Everything that can change the model.
#[derive(Debug)]
pub enum AppAction {
    /// From the session host.
    Host(AppEvent),
    /// From the window: a click, a key, a resize.
    Ui(UiAction),
    /// The result of an earlier [`Effect`].
    Done(Outcome),
    /// The clock moved: seconds since the app started. Sent once per frame; it expires
    /// toasts.
    Tick { now: f64 },
    /// The wall clock, for the sidebar's times; sent before a frame is drawn.
    Clock { unix: i64, utc_offset: i32 },
    /// What an open session's own state says changed (its changed files, its to-dos).
    SessionFacts { id: SessionId, facts: SessionFacts },
    /// An open session moved to another model in place (its `ModelChanged`):
    /// `provider/model`.
    SessionModel { id: SessionId, model: String },
    /// An open session's own commands (`<config>/commands`, a trusted folder's
    /// `.low/commands`), as `(name with its slash, description)`, for the palette.
    SessionCommands {
        id: SessionId,
        commands: Vec<(String, String)>,
    },
    /// LOW's engine stopped, is being restarted, or runs again.
    Engine(EngineState),
    /// Another LOW process asked this app to open a folder or a session, or to come to the
    /// front (`low app`, `/app`), through the app's socket.
    External(ExternalRequest),
}

/// What the user did.
#[derive(Clone, Debug, PartialEq)]
pub enum UiAction {
    /// Show this session, resuming it first if it is not running.
    SelectSession {
        project: ProjectId,
        id: SessionId,
    },
    /// A new session in a project (`None` = the current project, or ask for a folder).
    NewSession(Option<ProjectId>),
    /// A new session in a new scratch folder (a general session without a project).
    NewScratchSession,
    /// The session's view has scrolled to the block a link named (`AppModel.reveal`), or
    /// found no block by that handle: the reveal is taken.
    Revealed,
    /// "Fork from here": a new session from `id`'s log up to and including the item `at`
    /// (`None`: all of it). The fork opens when the host has made it.
    ForkSession {
        id: SessionId,
        at: Option<ItemId>,
    },
    /// A memory plan for a local model at a context size (the model detail panel's
    /// control, after its pause), answered with `Outcome::ModelPlan`.
    PlanModel {
        model: String,
        ctx: Option<u32>,
    },
    /// Pick a folder, add it as a project and start a session there.
    OpenFolder,
    /// Pick a folder and add it as a project; a toast offers a session there.
    AddProject,
    CloseSession(SessionId),
    /// Ctrl+Tab and Ctrl+Shift+Tab.
    NextSession,
    PrevSession,
    Search(String),
    ToggleProject(ProjectId),
    /// Mod+B: the sidebar, docked or as a drawer (ui-spec.md 4.5).
    ToggleSidebar,
    /// ⌥⌘B, Ctrl+Shift+B.
    ToggleInspector,
    /// The review chip and Mod+Shift+D: the inspector on Review, or closed when it is
    /// already there.
    ShowReview,
    /// The sub-agents chip, Mod+Shift+G, the palette's "Show agents", `/agents`: the
    /// inspector on Agents, or closed when it is already there (the Review chip's rule).
    ShowAgents,
    InspectorTab(InspectorTab),
    /// Show the inspector on a tab (the plan strip, the context meter).
    ShowInspector(InspectorTab),
    /// Esc, or a click on the scrim.
    CloseDrawer,
    SidebarWidth(f32),
    InspectorWidth(f32),
    WindowSize {
        width: f32,
        height: f32,
    },
    /// The view switch: a session in the rich view or the terminal view.
    SetView {
        id: SessionId,
        view: ViewMode,
    },
    /// F2: the other view for the session on screen.
    ToggleView,
    /// A new title, from the header or a row's menu.
    RenameSession {
        id: SessionId,
        title: String,
    },
    /// Archive a session (the frame asks first when it is working); a toast offers Undo.
    ArchiveSession(SessionId),
    UnarchiveSession {
        project: ProjectId,
        id: SessionId,
    },
    PinProject {
        project: ProjectId,
        pinned: bool,
    },
    /// Remove a project from LOW (asked first; its folder is not touched).
    RemoveProject(ProjectId),
    CopyPath(ProjectId),
    /// Show a project's folder in the file manager.
    RevealProject(ProjectId),
    DismissToast(u64),
    /// A toast's button.
    ToastAction(u64),
    /// The pointer is over a toast, which then stays (`None`: over none).
    HoverToast(Option<u64>),
    CopyResumeCommand(SessionId),
    OpenModels(ModelsView),
    OpenSettings(SettingsSection),
    /// Esc on a route other than the workspace, "Back to sessions".
    LeaveRoute,
    /// The engine failure report's buttons.
    RetryEngine,
    CopyEngineLog,
    OpenLogs,
    /// From the "no model yet" banner: back to the model step of onboarding.
    SetUpModel,
    /// Open a web page in the system browser ("Manage usage").
    OpenUrl(String),
    /// "Got it" on "You're using your ChatGPT plan".
    DismissPlanWelcome,
    Onboarding(OnboardingAction),
    /// The command palette (ui-spec.md 6.6).
    Palette(PaletteAction),
    /// The session switcher: Ctrl+Tab held.
    Switcher(SwitcherAction),
    /// An action of the keyboard map (7.1), from a key or the palette.
    Invoke(Action),
    /// LOW's window gained (`true`) or lost focus: notifications go to the operating system
    /// only while it is in the background (6.7).
    WindowFocus(bool),
    /// The model manager and the sidebar foot.
    Models(ModelsAction),
    Settings(SettingsAction),
    /// Settings › MCP servers.
    Mcp(McpAction),
    /// Allow everything: its confirmation, and "Forget confirmations".
    Permissions(PermissionsAction),
    /// The Usage screen.
    Usage(UsageAction),
    /// The inspector's Review tab: kept marks, line comments, opening a file, review mode.
    Review(ReviewAction),
    /// The trust dialog of a folder opened for the first time.
    Trust(TrustAction),
    /// The question before a chat works in a very broad folder (the home folder).
    Broad(super::broad::BroadAction),
    /// "Insert the old message", the button of the toast a rewind shows when the
    /// composer kept a draft (ui-spec.md 6.10): the rewound message goes into the
    /// session's composer beside the draft.
    InsertOldMessage {
        session: SessionId,
        text: String,
    },
    /// The first message, typed while the model the first session waits for downloads: it
    /// is sent once the session opens (ui-spec.md 6.3).
    FirstMessage(String),
    /// "Reload" on the banner of a config.toml that does not read: read it again.
    ReloadConfig,
    /// The sidebar's filter menu changed: with "Show archived", the archived sessions are
    /// read.
    SetSidebarFilter(super::model::SidebarFilter),
    /// "Locate…" for a project whose folder is gone: the folder dialog asks where it is.
    LocateProject(ProjectId),
    /// The project now lives at `path`. Its sessions and settings go with it.
    RelocateProject {
        project: ProjectId,
        path: PathBuf,
    },
    /// A not-enough-memory remedy ("Use 32K", "Use q8_0"): change the local model's own
    /// setting in config.toml (its id there), then start it again.
    ChangeLocalModel {
        model: String,
        change: LocalModelChange,
    },
    /// Put `text` on the clipboard and say so in a toast (`said`): "How to install".
    Copy {
        text: String,
        said: String,
    },
}

/// Something the user asked for that the frontend does, because the model does not hold
/// what it changes: the session on screen's own commands, focus and panes, the look,
/// Settings. A frontend that cannot do one yet leaves it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// An action of the keyboard map the model does not carry out itself.
    Action(Action),
    /// Run a slash command line in a session, as if sent from its composer: `/compact`,
    /// `/mode plan`, `/effort high`.
    Slash {
        session: SessionId,
        line: String,
    },
    /// Put text in a session's composer: a command that needs an argument (`/pin `).
    Draft {
        session: SessionId,
        text: String,
    },
    /// Use this theme (and keep it in `ui.toml`).
    Theme(String),
    /// Text size in percent, a step of `[text_scale]` (`[app] text_scale`).
    TextSize(u16),
    /// Comfortable and compact density in turn (`[app] density`).
    ToggleDensity,
    /// The rewind dialog (6.10) on the session's last turn.
    Rewind(SessionId),
    Rename(SessionId),
    Archive(SessionId),
    CheckForUpdates,
}

/// A change to one `[[local.models]]` entry's own settings
/// (`low_core::settings::set_local_model`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalModelChange {
    /// `ctx`, in tokens.
    Context(u32),
    /// `kv`: a llama.cpp cache type, e.g. `q8_0`.
    KvCache(String),
}

/// A change made through the host, named for the message when it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostChange {
    Rename,
    Archive,
    Unarchive,
    Pin,
    Remove,
    /// "Locate…": the project's folder moved.
    Relocate,
}

/// Results of effects, fed back into the reducer.
#[derive(Debug)]
pub enum Outcome {
    Projects(Vec<Project>),
    Sessions {
        project: ProjectId,
        list: Vec<SessionMeta>,
    },
    /// A project's archived sessions, newest first.
    Archived {
        project: ProjectId,
        list: Vec<SessionMeta>,
    },
    Opened {
        request: OpenSession,
        id: SessionId,
        project: ProjectId,
        model: String,
    },
    OpenFailed {
        request: OpenSession,
        error: String,
    },
    /// The session is open in another LOW process (`HostError::OpenElsewhere`): the chat
    /// area says where, with Try again (ui-spec.md 6.12).
    OpenElsewhere {
        request: OpenSession,
        holder: low_types::Holder,
    },
    ProjectAdded(Result<Project, String>),
    /// `None`: the dialog was cancelled.
    FolderPicked(Option<PathBuf>),
    /// Where the project is now ("Locate…"); `None`: the dialog was cancelled.
    ProjectFolderPicked {
        project: ProjectId,
        path: Option<PathBuf>,
    },
    /// A local model's own setting was written to config.toml, or why not.
    LocalModelChanged {
        model: String,
        result: Result<(), String>,
    },
    ModelFilePicked(Option<PathBuf>),
    Local(LocalInfo),
    /// Where an existing key for the provider comes from (`None` = there is none), and the
    /// model it suggests first.
    KeyFound {
        provider: CloudProvider,
        source: Option<String>,
        suggested: Option<String>,
    },
    /// Who is signed in to a provider that signs in (`None`: nobody has yet). Never a
    /// token.
    AccountFound {
        provider: CloudProvider,
        account: Option<low_types::AccountInfo>,
    },
    /// The host started a job; its progress arrives as `AppEvent::Job`.
    JobStarted {
        id: JobId,
        purpose: JobPurpose,
    },
    /// A job could not be started (e.g. there is no key to check).
    JobFailed {
        purpose: JobPurpose,
        error: String,
    },
    /// A model file was registered under this id.
    LocalAdded(Result<String, String>),
    /// The llama-server program chosen with "Locate…" (`None`: the dialog was cancelled).
    ServerBinaryPicked(Option<PathBuf>),
    /// `local.server_binary` was written to config.toml.
    ServerBinarySet(Result<(), String>),
    /// `permissions.default_mode` was written to config.toml.
    DefaultModeSet(Result<(), String>),
    KeyStored(Result<(), String>),
    ProviderAdded(Result<(), String>),
    /// `default_model` was written to config.toml.
    DefaultModelSet(Result<String, String>),
    /// A rename, archive, pin or removal in a project: the host's lists follow by their
    /// own events, so only a failure needs saying.
    Changed {
        what: HostChange,
        project: ProjectId,
        result: Result<(), String>,
    },
    /// The model overview, with `default_model` and where model files are kept.
    Models {
        overview: Result<Box<ModelsOverview>, String>,
        default_model: Option<String>,
        models_dir: String,
    },
    /// The models to choose (`Host::model_rows`), for the pickers and the sidebar foot.
    ModelRows(Vec<ModelRow>),
    /// Downloads that stopped before they finished, from this run or an earlier one.
    Unfinished(Vec<UnfinishedJob>),
    /// A local model's server was started (`started`) or stopped.
    Server {
        model: String,
        started: bool,
        result: Result<(), String>,
    },
    /// The files of a repository, for the list kept under `key`.
    Files {
        key: String,
        result: Result<RepoFiles, String>,
    },
    Settings(SettingsOutcome),
    Mcp(McpOutcome),
    Permissions(PermissionsOutcome),
    Usage(UsageOutcome),
    /// The fork of `from` the host made, or why it could not.
    Forked {
        from: SessionId,
        result: Result<SessionMeta, String>,
    },
    /// The skills of a project (`None`: the user's own only), for Settings › Skills.
    Skills {
        project: Option<ProjectId>,
        skills: Vec<SkillInfo>,
    },
    /// The memory plan of a local model at a context size, or why there is none.
    ModelPlan {
        model: String,
        ctx: Option<u32>,
        plan: Result<MemoryPlan, String>,
    },
    /// The scratch project the host made for a new general session, or why it could not.
    Scratch(Result<Project, String>),
    /// The terminal's settings area's own reads.
    Terminal(TerminalOutcome),
}

/// What the operating system is told about a session (ui-spec.md 6.7): a notification to
/// post, replacing one about the same session, and notifications to take back. Posting
/// while the window is in the background also asks the taskbar for attention once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notification {
    /// "Approval needed"; empty when nothing is posted.
    pub title: String,
    /// "Fix flaky parser test (api-server): edit tests/parser.rs".
    pub body: String,
    /// The session it is about: a later notification about it replaces this one, and a
    /// click on it opens it.
    pub session: Option<SessionId>,
    /// Post it with the operating system's notifications.
    pub post: bool,
    /// Take back what was posted about these sessions.
    pub withdraw: Vec<SessionId>,
    /// Play the notification sound (`[app.notify] sound`).
    pub sound: bool,
}

/// Work for the frontend: host calls, dialogs, files, the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Open(OpenSession),
    Close(SessionId),
    AddProject(PathBuf),
    LoadProjects,
    LoadSessions(ProjectId),
    /// Read a project's archived sessions (`Host::sessions_archived`), answered with
    /// `Outcome::Archived`.
    LoadArchived(ProjectId),
    /// `Host::relocate_project`: the project's folder moved to `path`. Answered with
    /// `Outcome::Changed` when it fails; the host's events say the rest.
    RelocateProject {
        project: ProjectId,
        path: PathBuf,
    },
    PickFolder,
    /// The folder dialog for where a project is now ("Locate…"), answered with
    /// `Outcome::ProjectFolderPicked`.
    PickProjectFolder(ProjectId),
    /// Change one local model's own setting in config.toml and read it again, answered with
    /// `Outcome::LocalModelChanged`.
    ChangeLocalModel {
        model: String,
        change: LocalModelChange,
    },
    PickModelFile,
    /// The local models in config.toml, whether llama-server is installed, and catalog
    /// models that suit this computer.
    LoadLocal,
    FindKey(CloudProvider),
    /// Read who is signed in to a provider that signs in, answered with
    /// `Outcome::AccountFound`.
    FindAccount(CloudProvider),
    /// Open a page in the system browser: a sign-in's page (an address on this computer
    /// that holds no token), or "Manage usage".
    OpenUrl(String),
    /// Start a host job that checks a key (`None`: the key already saved), answered with
    /// `Outcome::JobStarted` or `Outcome::JobFailed`.
    CheckKey {
        provider: CloudProvider,
        key: Option<ApiKey>,
    },
    /// Start a host job, answered with `Outcome::JobStarted`.
    StartJob {
        spec: JobSpec,
        purpose: JobPurpose,
    },
    CancelJob(JobId),
    StoreKey {
        provider: String,
        key: ApiKey,
    },
    /// Add an OpenAI-compatible server as `[providers.<name>]`, with its key if it needs one.
    AddProvider {
        name: String,
        base_url: String,
        key: Option<ApiKey>,
    },
    AddLocalModel(PathBuf),
    SetDefaultModel(String),
    /// Forget a download that stopped before it finished, and delete what it fetched.
    DiscardJob(JobId),
    /// The file dialog for the llama-server program ("Locate…"), answered with
    /// `Outcome::ServerBinaryPicked`.
    PickServerBinary,
    /// Use this llama-server program for local models (`local.server_binary`).
    SetServerBinary(PathBuf),
    /// The permission mode new sessions start in (`permissions.default_mode`).
    SetDefaultMode(low_types::PermissionMode),
    /// The context window of a server's model, for when the server does not report it
    /// (`[[providers.<provider>.models]]`), answered with `Outcome::ProviderAdded`.
    SetModelWindow {
        provider: String,
        model: String,
        tokens: u32,
    },
    /// Read the model overview, answered with `Outcome::Models`.
    LoadModels,
    /// Read the models to choose (cheap: no program runs, no model file is read),
    /// answered with `Outcome::ModelRows`.
    LoadModelRows,
    /// Read the unfinished downloads, answered with `Outcome::Unfinished`.
    LoadDownloads,
    /// Start a local model's llama-server, or stop it; answered with `Outcome::Server`.
    RunModel(String),
    StopModel(String),
    /// Remove a local model and delete its file (`Host::delete_model`); the overview is
    /// read again after, and a refusal is said in a toast.
    DeleteModel(String),
    /// Read a repository's files and how each would run here, answered with
    /// `Outcome::Files` under `key`.
    ListFiles {
        key: String,
        spec: String,
    },
    /// Read config.toml again (`Host::reload_config`); the host says whether it reads
    /// with `AppEvent::ConfigProblem`.
    ReloadConfig,
    /// Write `app.toml` (the frontend limits this to once a second).
    SaveState,
    Notify(Notification),
    Copy(String),
    /// `Host::rename_session`, answered with `Outcome::Changed` when it fails.
    RenameSession {
        project: ProjectId,
        id: SessionId,
        title: String,
    },
    /// `Host::archive_session`: archive it, or bring it back.
    ArchiveSession {
        project: ProjectId,
        id: SessionId,
        archived: bool,
    },
    /// `Host::set_project_flags`.
    SetProjectFlags {
        project: ProjectId,
        flags: ProjectFlags,
    },
    /// `Host::remove_project`.
    RemoveProject(ProjectId),
    /// Show a folder in the operating system's file manager.
    Reveal(PathBuf),
    /// Start LOW's engine again after it kept stopping.
    RestartEngine,
    /// Show the folder of LOW's logs.
    OpenLogs,
    /// What the frontend does for the model (see [`Request`]).
    Request(Request),
    Settings(SettingsEffect),
    /// Settings › MCP servers' work.
    Mcp(McpEffect),
    /// Allow everything's host calls.
    Permissions(PermissionsEffect),
    /// The Usage screen's work.
    Usage(UsageEffect),
    /// The Review tab's work: send the comments, open a file.
    Review(ReviewEffect),
    /// `Host::fork`: a new session from `id`'s log up to `at`, answered with
    /// `Outcome::Forked`.
    Fork {
        project: ProjectId,
        id: SessionId,
        at: Option<ItemId>,
    },
    /// Read the skills of a project, answered with `Outcome::Skills`.
    LoadSkills(Option<ProjectId>),
    /// `Host::plan_local`: a local model's memory at a context size and KV cache type,
    /// answered with `Outcome::ModelPlan`.
    PlanModel {
        model: String,
        ctx: Option<u32>,
        kv: Option<String>,
    },
    /// `Host::scratch_project`: a new scratch folder, trusted, answered with
    /// `Outcome::Scratch`.
    Scratch,
    /// The terminal's settings area's own reads (plan-tui-settings 5.4); the apps never
    /// raise them.
    Terminal(TerminalEffect),
}

/// What the terminal's settings area reads besides what the apps' Settings read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalEffect {
    /// Where each value comes from, for the project in this folder (`None`: no project);
    /// answered with `TerminalOutcome::Layers`.
    Layers(Option<PathBuf>),
    /// What the store of attached files holds; answered with `TerminalOutcome::Storage`.
    Storage,
    /// Remove the attached files no chat uses; answered with `TerminalOutcome::CleanedUp`.
    CleanUp,
    /// The memory files LOW would read in this folder; answered with
    /// `TerminalOutcome::MemoryFiles`.
    MemoryFiles(PathBuf),
    /// In how many projects Allow everything was confirmed; answered with
    /// `TerminalOutcome::Acks`.
    Acks,
    /// What `low doctor` prints, to show in the screen (Diagnostics › View); answered
    /// with `TerminalOutcome::Doctor`.
    Doctor,
}

/// What came of a [`TerminalEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalOutcome {
    Layers(Box<super::settings::Layers>),
    Storage(Result<StoreUsage, String>),
    CleanedUp(Result<Swept, String>),
    MemoryFiles(Vec<MemoryFile>),
    Acks(usize),
    /// `low doctor`'s report.
    Doctor(String),
}

/// What the store of attached files holds (`low_core::attach::StoreUsage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreUsage {
    pub files: u32,
    pub bytes: u64,
    /// Files no chat uses.
    pub unused_files: u32,
    pub unused_bytes: u64,
}

/// What a clean-up removed (`low_core::attach::Swept`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    pub removed: u32,
    pub bytes: u64,
}

/// A memory file LOW would read in a folder, in the order it reads them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryFile {
    /// Its path, with `~`.
    pub path: String,
    /// Its tokens; `None` when the file is not there.
    pub tokens: Option<u32>,
}
