//! What goes into the reducer ([`AppAction`]) and what comes out ([`Effect`]).

use super::onboarding::{CloudProvider, LocalInfo, ModelList, OnboardingAction, ServerModels};
use low_types::{AppEvent, OpenSession, Project, ProjectId, SessionId, SessionMeta};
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
    CloseSession(SessionId),
    /// Ctrl+Tab and Ctrl+Shift+Tab.
    NextSession,
    PrevSession,
    Search(String),
    ToggleProject(ProjectId),
    ToggleSidebar,
    SidebarWidth(f32),
    WindowSize {
        width: f32,
        height: f32,
    },
    DismissToast(u64),
    CopyResumeCommand(SessionId),
    /// From the "no model yet" banner: back to the model step of onboarding.
    SetUpModel,
    Onboarding(OnboardingAction),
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
    /// Where an existing key for the provider comes from (`None` = there is none).
    KeyFound {
        provider: CloudProvider,
        source: Option<String>,
    },
    KeyTested {
        provider: CloudProvider,
        result: Result<ModelList, String>,
    },
    ServerTested {
        url: String,
        result: Result<ServerModels, String>,
    },
    /// A model file was registered under this id.
    LocalAdded(Result<String, String>),
    KeyStored(Result<(), String>),
    ProviderAdded(Result<(), String>),
    /// `default_model` was written to config.toml.
    DefaultModelSet(Result<String, String>),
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
    /// The local models in config.toml and whether llama-server is installed.
    LoadLocal,
    FindKey(CloudProvider),
    /// Check a key and list the provider's models (`None`: use the key already saved).
    TestKey {
        provider: CloudProvider,
        key: Option<ApiKey>,
    },
    TestServer {
        url: String,
        key: Option<ApiKey>,
    },
    StoreKey {
        provider: String,
        key: ApiKey,
    },
    /// Add an OpenAI-compatible server as `[providers.<name>]`.
    AddProvider {
        name: String,
        base_url: String,
    },
    AddLocalModel(PathBuf),
    SetDefaultModel(String),
    /// Write `app.toml` (the frontend limits this to once a second).
    SaveState,
    Notify(Notification),
    Copy(String),
}
