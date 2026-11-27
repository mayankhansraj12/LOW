//! What goes into the reducer ([`AppAction`]) and what comes out ([`Effect`]).

use super::layout::{InspectorTab, ViewMode};
use super::model::{EngineState, ModelsView, SessionFacts, SettingsSection};
use super::onboarding::{CloudProvider, JobPurpose, LocalInfo, OnboardingAction};
use low_types::{
    AppEvent, JobId, JobSpec, OpenSession, Project, ProjectFlags, ProjectId, SessionId, SessionMeta,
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
    /// LOW's engine stopped, is being restarted, or runs again.
    Engine(EngineState),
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
    /// The changes chip and Mod+Shift+D: the inspector on Changes, or closed when it is
    /// already there.
    ShowChanges,
    InspectorTab(InspectorTab),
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
    Onboarding(OnboardingAction),
}

/// A change made through the host, named for the message when it fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostChange {
    Rename,
    Archive,
    Unarchive,
    Pin,
    Remove,
}

/// Results of effects, fed back into the reducer.
#[derive(Debug)]
pub enum Outcome {
    Projects(Vec<Project>),
    Sessions {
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
    ProjectAdded(Result<Project, String>),
    /// `None`: the dialog was cancelled.
    FolderPicked(Option<PathBuf>),
    ModelFilePicked(Option<PathBuf>),
    Local(LocalInfo),
    /// Where an existing key for the provider comes from (`None` = there is none), and the
    /// model it suggests first.
    KeyFound {
        provider: CloudProvider,
        source: Option<String>,
        suggested: Option<String>,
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
}

/// A message for the operating system's attention mechanism (Dock bounce, taskbar flash).
#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// Work for the frontend: host calls, dialogs, files, the clipboard.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Open(OpenSession),
    Close(SessionId),
    AddProject(PathBuf),
    LoadProjects,
    LoadSessions(ProjectId),
    PickFolder,
    PickModelFile,
    /// The local models in config.toml, whether llama-server is installed, and catalog
    /// models that suit this computer.
    LoadLocal,
    FindKey(CloudProvider),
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
}
