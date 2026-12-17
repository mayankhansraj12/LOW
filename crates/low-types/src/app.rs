//! Types shared by the app shell and the session host. Serialisable, so a terminal `low`
//! can later talk to a running app over IPC with the same messages.

use crate::ids::SessionId;
use crate::ops::Level;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A project: a folder the user works in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectId(pub String);

impl std::fmt::Display for ProjectId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub path: PathBuf,
    pub name: String,
    /// Unix seconds.
    pub last_opened: i64,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub trusted: bool,
    /// The folder is undecided (no answer in `trust.toml`) and has something to trust: a
    /// `.low/settings.toml` or a `.low/commands` folder. The apps ask before its first
    /// session opens. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub trust_pending: bool,
    /// The folder is not there any more (moved, deleted, an unmounted disk): its sessions
    /// cannot run until it is found or the project is removed. Left out when false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub missing: bool,
    /// A scratch folder under `<data>/scratch/` (`projects.scratch`), for a session
    /// without a project: the apps list its sessions under "No project". Left out when
    /// false.
    #[serde(default, skip_serializing_if = "is_false")]
    pub scratch: bool,
    /// A very broad folder (the home folder, `/`, the top-level Desktop, ...; see
    /// `low_core::project::broad`) where the user has not chosen "Work here": a new chat
    /// there asks first, and one started without naming a project goes to a scratch
    /// folder instead. Left out otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub broad: Option<Broad>,
}

/// What kind of very broad folder a [`Project`] is, for the words of the question asked
/// before a chat works there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Broad {
    /// The user's home folder: "This is your home folder."
    Home,
    /// `/`, `/Users`, a drive's root, the top-level Desktop, Documents or Downloads: "This
    /// is a very broad folder."
    Wide,
}

fn is_zero_u32(n: &u32) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Changes to a [`Project`]'s name and flags; fields left out stay as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectFlags {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted: Option<bool>,
    /// The name shown for the project; an empty one goes back to the folder's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A scratch folder under `<data>/scratch/` for a session without a project
    /// (`projects.scratch`): the apps list it under "No project".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch: Option<bool>,
    /// "Work here" in a very broad folder ([`Project::broad`]): remembered in `acks.toml`,
    /// so a new chat there no longer asks. Only `true` is recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work_here: Option<bool>,
}

/// A saved session, as the sidebar lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub id: SessionId,
    pub title: String,
    pub model: String,
    /// Messages the user sent.
    pub turns: u32,
    /// Unix seconds of the last write.
    pub updated: i64,
    #[serde(default)]
    pub cost_usd: f64,
    /// The profile it ran with; left out for `code` and by older logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// The session it was forked from (`sessions.fork`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<SessionId>,
}

/// The longest [`AppEvent::Status`] detail, in characters.
pub const STATUS_DETAIL_MAX: usize = 60;

/// What a session is doing, for the sidebar's status dots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// Not running, or open and waiting for the user's next message.
    #[default]
    Idle,
    /// Resolving the model or starting a local server.
    Starting,
    Running,
    NeedsApproval,
    Asked,
    /// The last turn ended with an error.
    Failed,
    /// A turn finished while the session was not on screen (cleared when viewed).
    Finished,
    /// Waiting for a local model another session's turn holds ([`AppEvent::Queue`]).
    Queued,
}

/// `[app] motion`: how much the apps move (ui-spec.md 3.8; decision D4: `auto`).
/// `low_view::motion::Tier::choose` turns it into the tier in effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MotionSetting {
    /// Full, balanced while this host has a local model loaded, reduced with the system's
    /// "Reduce motion" or in low-memory mode.
    #[default]
    Auto,
    Full,
    Balanced,
    Reduced,
}

impl MotionSetting {
    pub const ALL: [MotionSetting; 4] = [Self::Auto, Self::Full, Self::Balanced, Self::Reduced];
}

/// When the launch animation plays (ui-spec.md 6.14): `[app] intro` (default `always`,
/// every cold launch) and `[ui] intro` (the terminal's, also default `always`).
/// `once` plays it once per LOW minor version, which `<state>/ui.toml` keeps as
/// `intro_seen` (shared by the terminal and the apps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntroSetting {
    #[default]
    Always,
    Once,
    Never,
}

impl IntroSetting {
    pub const ALL: [IntroSetting; 3] = [Self::Always, Self::Once, Self::Never];
}

/// When the terminal rings (`[ui] bell`, plan-windows-shell 2.6): when a turn that took
/// over 5 s ends, or an approval or a question waits. Never frame content: an effect.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BellSetting {
    /// Only while the terminal reports it is not in front.
    #[default]
    Unfocused,
    Always,
    /// A desktop notification through the terminal (OSC 9) instead of BEL.
    Notify,
    Off,
}

impl BellSetting {
    pub const ALL: [BellSetting; 4] = [Self::Unfocused, Self::Always, Self::Notify, Self::Off];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// The shell commands run in on Windows (`[shell] windows`, plan-windows-shell 2.1).
/// macOS and Linux always run `/bin/bash`, else `/bin/sh`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShellChoice {
    /// The first found of Git Bash, PowerShell 7 and Windows PowerShell 5.1.
    #[default]
    Auto,
    GitBash,
    Pwsh,
    Powershell,
    /// Only when chosen.
    Cmd,
}

impl ShellChoice {
    pub const ALL: [ShellChoice; 5] = [
        Self::Auto,
        Self::GitBash,
        Self::Pwsh,
        Self::Powershell,
        Self::Cmd,
    ];
}

/// A shell as resolved for a session: the family its command lines are written in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ShellKind {
    /// `/bin/bash` (macOS, Linux).
    #[default]
    Bash,
    /// `/bin/sh` where there is no bash.
    Sh,
    /// Git for Windows' `bin\bash.exe`.
    GitBash,
    /// PowerShell 7 (`pwsh.exe`).
    Pwsh,
    /// Windows PowerShell 5.1 (`powershell.exe`).
    Powershell,
    Cmd,
}

impl ShellKind {
    /// The name the environment note gives (`shell bash`, `shell Git Bash`).
    pub fn name(self) -> &'static str {
        match self {
            Self::Bash => "bash",
            Self::Sh => "sh",
            Self::GitBash => "Git Bash",
            Self::Pwsh => "PowerShell 7",
            Self::Powershell => "Windows PowerShell 5.1",
            Self::Cmd => "cmd",
        }
    }
}

/// The shell a session runs commands in, as `low doctor` and Settings show it: `shell: Git
/// Bash 2.47 · C:\Program Files\Git\bin\bash.exe`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellInfo {
    pub kind: ShellKind,
    /// The program, as LOW starts it.
    pub path: String,
    /// Its version, when LOW asked (`2.47`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

impl SessionStatus {
    pub fn needs_user(self) -> bool {
        matches!(self, Self::NeedsApproval | Self::Asked)
    }

    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::NeedsApproval | Self::Asked | Self::Queued
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpenSession {
    /// A new session in a project, with the default model unless one is named.
    New {
        project: ProjectId,
        #[serde(default)]
        model: Option<String>,
        /// The profile to run with; `None` is `[profiles] default` (`code`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    Resume {
        project: ProjectId,
        id: SessionId,
    },
}

impl OpenSession {
    pub fn project(&self) -> &ProjectId {
        match self {
            Self::New { project, .. } | Self::Resume { project, .. } => project,
        }
    }
}

/// A background job, numbered from 1 and never reused while its record is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct JobId(pub u64);

impl std::fmt::Display for JobId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Work the host runs in the background, reported as [`AppEvent::Job`].
///
/// An API key in a spec never leaves memory: `Debug` prints `***` and serialising leaves
/// it out (a deserialised `ValidateKey` has an empty key).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum JobSpec {
    /// Download a GGUF model and add it to config.toml. `spec` is a catalog id,
    /// `owner/repo`, `owner/repo:QUANT` or a huggingface.co link; `file` picks one of the
    /// repo's files (its name, path or quantisation), otherwise the recommended one.
    /// Finishes with [`PulledModel`] as its data.
    Pull {
        spec: String,
        #[serde(default)]
        file: Option<String>,
    },
    /// Ask a provider whether an API key works, without spending tokens. Finishes with
    /// [`KeyCheckResult`].
    ValidateKey {
        provider: String,
        #[serde(skip_serializing, default)]
        key: String,
    },
    /// The models a provider offers: a provider id (`anthropic`, `openai`, `openrouter`,
    /// `ollama`, `local` or one from `[providers]`), or the address of an
    /// OpenAI-compatible server. Finishes with [`ModelList`].
    ListModels { provider: String },
    /// Sign in to an account-based provider (`chatgpt` or a `[providers]` slot of that
    /// type) in the system browser. `consent` asks the provider to show its consent page
    /// again; `fresh` registers LOW again instead of reusing the saved registration.
    /// Reports [`JobEvent::OpenUrl`] once, then finishes with [`SignInResult`].
    SignIn {
        provider: String,
        #[serde(default)]
        consent: bool,
        #[serde(default)]
        fresh: bool,
    },
    /// Sign out of an account-based provider: revoke its tokens, then forget them.
    /// Finishes with [`SignOutResult`].
    SignOut { provider: String },
    /// Measure a local model's prompt-reading and generation speeds (`model` is its id in
    /// config.toml), holding the model like a session's turn, and write them to its
    /// `[[local.models]]` entry. Finishes with [`BenchResult`].
    Bench { model: String },
    /// Read the usage of sessions saved before LOW kept each request into the usage
    /// history, once; reports `Progress` in logs read. Finishes with
    /// [`crate::UsageImportResult`].
    UsageImport,
    /// Download the latest LOW, check it and get it ready beside this installation, which
    /// stays as it is until LOW quits (docs/updates.md). One at a time. Finishes with
    /// [`UpdateDone`].
    Update,
}

impl JobSpec {
    /// A short title for the job list (never includes a key).
    pub fn title(&self) -> String {
        match self {
            Self::Pull { spec, file: None } => format!("Download {spec}"),
            Self::Pull {
                spec,
                file: Some(f),
            } => format!("Download {spec} ({f})"),
            Self::ValidateKey { provider, .. } => format!("Check the {provider} API key"),
            Self::ListModels { provider } => format!("List {provider} models"),
            Self::SignIn { .. } => "Sign in to ChatGPT".into(),
            Self::SignOut { .. } => "Sign out of ChatGPT".into(),
            Self::Bench { model } => format!("Benchmark {model}"),
            Self::UsageImport => "Read older sessions' usage".into(),
            Self::Update => "Update LOW".into(),
        }
    }
}

impl std::fmt::Debug for JobSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pull { spec, file } => f
                .debug_struct("Pull")
                .field("spec", spec)
                .field("file", file)
                .finish(),
            Self::ValidateKey { provider, .. } => f
                .debug_struct("ValidateKey")
                .field("provider", provider)
                .field("key", &"***")
                .finish(),
            Self::ListModels { provider } => f
                .debug_struct("ListModels")
                .field("provider", provider)
                .finish(),
            Self::SignIn {
                provider,
                consent,
                fresh,
            } => f
                .debug_struct("SignIn")
                .field("provider", provider)
                .field("consent", consent)
                .field("fresh", fresh)
                .finish(),
            Self::SignOut { provider } => f
                .debug_struct("SignOut")
                .field("provider", provider)
                .finish(),
            Self::Bench { model } => f.debug_struct("Bench").field("model", model).finish(),
            Self::UsageImport => f.write_str("UsageImport"),
            Self::Update => f.write_str("Update"),
        }
    }
}

/// What a job reports: `Started` first, then any number of `Progress` and `Log`, then
/// exactly one `Finished`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobEvent {
    Started {
        title: String,
    },
    /// `done` of `total` (bytes for downloads; `total` is 0 when unknown). At most about
    /// four a second, and `done` never goes down within a job.
    Progress {
        done: u64,
        total: u64,
        note: String,
        /// The transfer rate in bytes a second, smoothed over the last samples; downloads
        /// only.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rate: Option<u64>,
    },
    Log {
        line: String,
    },
    /// A page for the user to open in the system browser, once per job. It is an address
    /// on this computer that forwards to the provider, and holds no token.
    OpenUrl {
        url: String,
    },
    /// `data` is the job's result: see each [`JobSpec`] kind.
    Finished {
        ok: bool,
        message: String,
        #[serde(default)]
        data: Option<serde_json::Value>,
    },
}

/// How a provider answered an API key check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCheck {
    /// The provider accepted the key.
    Works,
    /// The provider refused it (HTTP 401 or 403).
    Rejected,
    /// It could not be checked: offline, or another answer from the provider.
    Unknown,
}

/// The result of a [`JobSpec::ValidateKey`] job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyCheckResult {
    pub provider: String,
    pub check: KeyCheck,
    /// Models the key can use, when the check listed them.
    #[serde(default)]
    pub models: Vec<String>,
}

/// One model a provider offers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListedModel {
    pub id: String,
    /// A display name, when the provider has one.
    #[serde(default)]
    pub name: Option<String>,
    /// More about it, e.g. prices.
    #[serde(default)]
    pub detail: Option<String>,
}

/// The result of a [`JobSpec::ListModels`] job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelList {
    pub provider: String,
    /// For a server address: the base URL that answered (with `/v1` when that worked).
    #[serde(default)]
    pub base_url: Option<String>,
    pub models: Vec<ListedModel>,
    /// The suggested model, as an index into `models`.
    #[serde(default)]
    pub default: Option<usize>,
}

/// The result of a [`JobSpec::Pull`] job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PulledModel {
    /// `local/<id>`, once the model is in config.toml.
    #[serde(default)]
    pub model: Option<String>,
    /// The model file (the first part of a split model).
    pub path: PathBuf,
    pub bytes: u64,
    /// Bytes fetched by this run (fewer than `bytes` after a resume).
    pub fetched: u64,
    /// The Hugging Face page of the file, at the commit it came from.
    pub source: String,
}

/// Where usage of a ChatGPT plan is reviewed and managed.
pub const CHATGPT_USAGE_URL: &str = "https://chatgpt.com/settings/usage";

/// LOW's documentation, which Settings › About links to.
pub const DOCS_URL: &str = "https://github.com/mayankhansraj12/LOW/blob/main/docs/README.md";
/// LOW's source.
pub const SOURCE_URL: &str = "https://github.com/mayankhansraj12/LOW";
/// Where a problem is reported: the issue forms.
pub const REPORT_URL: &str = "https://github.com/mayankhansraj12/LOW/issues/new/choose";

/// Whether an account-based provider can be used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInState {
    /// Nobody has signed in here.
    #[default]
    None,
    /// Signed out: the registration is kept, the tokens are gone.
    SignedOut,
    /// The sign-in expired or was disconnected; signing in again fixes it.
    Expired,
    SignedIn,
}

/// Who is signed in to an account-based provider. Never holds a token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInfo {
    pub state: SignInState,
    /// What to call the account: its email, with the slot id when that is not the
    /// built-in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// The sign-in allows requests on the user's ChatGPT plan.
    #[serde(default)]
    pub plan_usage: bool,
}

/// The result of a [`JobSpec::SignIn`] job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignInResult {
    pub provider: String,
    pub account: AccountInfo,
    /// The first sign-in that allows plan usage: say so to the user once.
    #[serde(default)]
    pub first_time: bool,
}

/// The result of a [`JobSpec::SignOut`] job.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignOutResult {
    pub provider: String,
    /// The provider confirmed the tokens were revoked.
    pub revoked: bool,
    pub account: AccountInfo,
}

/// The result of a [`JobSpec::Bench`] job: the speeds written to config.toml, in tokens a
/// second.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BenchResult {
    /// The local model id.
    pub model: String,
    pub read_tps: f32,
    pub gen_tps: f32,
}

/// The result of a [`JobSpec::Update`] job: the version that is ready, put in place when
/// LOW quits or restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateDone {
    /// The version ready to run, e.g. `0.3.0`.
    pub version: String,
    /// A command the user runs to finish, when LOW cannot put the update in place itself
    /// (`sudo apt install ./low_0.3.0_amd64.deb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// A download that stopped before it finished (cancelled, failed, or cut off when the
/// app quit). Starting its spec again resumes it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnfinishedJob {
    pub id: JobId,
    pub spec: JobSpec,
    pub title: String,
    /// Bytes on disk so far, and the full size (0 when not known yet).
    pub done: u64,
    pub total: u64,
    /// Why it stopped, when it failed.
    #[serde(default)]
    pub error: Option<String>,
    /// Unix seconds of the last change.
    pub updated: i64,
}

/// From the host to the app.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum AppEvent {
    SessionOpened {
        id: SessionId,
        project: ProjectId,
        model: String,
    },
    OpenFailed {
        project: ProjectId,
        error: String,
    },
    SessionClosed {
        id: SessionId,
    },
    /// A session's status changed, or the words that go with it. Sent only when one of
    /// the two changed.
    Status {
        id: SessionId,
        status: SessionStatus,
        /// A few words for the sidebar and notifications, at most [`STATUS_DETAIL_MAX`]
        /// characters on one line: what a running session does (`Reading 4.1K of 8.1K`,
        /// `Thinking`, `Running cargo test`), what it waits for (the approval's title, such
        /// as `edit tests/parser.rs`, or the question), and how its turn ended (`6 files
        /// changed`, the error's first line). Left out when there is nothing to add.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        /// Live sub-agents of the running turn, for the sidebar's marker. Left out when 0.
        #[serde(default, skip_serializing_if = "is_zero_u32")]
        agents: u32,
    },
    Titled {
        id: SessionId,
        title: String,
    },
    SessionsChanged {
        project: ProjectId,
    },
    ProjectsChanged,
    Notice {
        level: Level,
        text: String,
    },
    /// Progress of a background job.
    Job {
        id: JobId,
        event: JobEvent,
    },
    /// A local model's llama-server changed state: it started loading, its memory
    /// projection was read, it became ready, it failed or it stopped. `model` is the local
    /// id (`granite-4.2-3b`). Loading progress is sent at most twice a second.
    Server {
        model: String,
        state: LocalState,
    },
    /// The models to choose changed beyond config.toml: a ChatGPT plan's list arrived or
    /// went with its sign-in, or a provider's key appeared or went. Ask for them again
    /// (`Host::model_rows`, `models.list`).
    ModelsChanged,
    /// Who has a local model now and who waits for it: `holder` is the session whose turn
    /// holds it, `waiting` the sessions queued behind it, first in line first. Sent when
    /// either changes; `model` is the local id.
    Queue {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        holder: Option<SessionId>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        waiting: Vec<SessionId>,
    },
    /// A request from outside the app: `low app PATH`, `low app --resume ID` or `/app` in a
    /// terminal, arriving on the app's socket.
    External(ExternalRequest),
    /// config.toml does not read, so LOW runs on defaults (an error app banner with "Open
    /// config.toml" and "Reload"), or, with no `problem`, it reads again. Sent at start and
    /// after each reload.
    ConfigProblem {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<crate::ConfigProblem>,
    },
    /// An MCP server's state or tool list changed. No data: ask for the servers again
    /// (`Host::mcp_servers`, `mcp.list`).
    McpChanged,
    /// The OS sandbox's status changed: a check started or ended.
    Sandbox(SandboxStatus),
}

/// What another LOW process asks a running app to do (`low app`, `/app`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ExternalRequest {
    /// Open a folder (adding it as a project), a saved session, or both, and bring the
    /// window to the front. `owned_server`: the local model id of a llama-server the
    /// sender started and hands over, so the app adopts it instead of starting another.
    Open {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        project: Option<PathBuf>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<SessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owned_server: Option<String>,
        /// A handle in the session to scroll to and open (`#6.3`, [`crate::refs::Handle`]),
        /// from a `low://session/{id}#6.3` link.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<String>,
    },
    /// Bring the window to the front.
    Focus,
}

/// `[keys]` in config.toml: an action's chords, as one (`"cmd+shift+p"`), several
/// (`["cmd+k", "cmd+shift+p"]`) or none (`[]`, unbound).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum KeyChords {
    One(String),
    Many(Vec<String>),
}

impl KeyChords {
    /// The chords as written, first the one keycaps show.
    pub fn chords(&self) -> Vec<String> {
        match self {
            Self::One(c) => vec![c.clone()],
            Self::Many(cs) => cs.clone(),
        }
    }
}

/// What a local model's llama-server is doing, as the host's local models hub knows it.
/// Reading it never starts a server.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum LocalState {
    /// Not running: it starts when a session needs it, or on Run.
    #[default]
    Stopped,
    /// Starting. The memory it needs and the budget, in MiB, once the server's own
    /// projection has been read.
    Loading {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        needed_mib: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget_mib: Option<u64>,
        /// The stage the load has reached, from the server's log.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stage: Option<LoadStage>,
        /// The share of the load done, 0 to 1, against the last recorded load of this
        /// model; never past 0.9 before Ready. Absent without a record.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        progress: Option<f32>,
        /// The time left, against the same record.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eta_ms: Option<u64>,
        /// The memory breakdown, once the server has printed it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parts: Option<LoadParts>,
    },
    /// Answering on `port` with a context of `ctx` tokens. `owned`: this host started it,
    /// so it stops it (at shutdown, after the idle timeout, or to make room).
    Ready { port: u16, ctx: u32, owned: bool },
    /// The last start failed, for this reason. The next turn or Run tries again.
    Failed { message: String },
}

impl LocalState {
    /// A load that has started and reported nothing yet.
    pub fn loading() -> LocalState {
        LocalState::Loading {
            needed_mib: None,
            budget_mib: None,
            stage: None,
            progress: None,
            eta_ms: None,
            parts: None,
        }
    }
}

/// The stages of a local model's load, as llama-server's log marks them (research R2).
/// The apps draw four: `Weights` and `Setup` are both "Load".
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadStage {
    /// The process is starting.
    #[default]
    Start,
    /// The header is read (`loaded meta data with`); the projection is known.
    Read,
    /// Weights load (`loading model tensors`).
    Weights,
    /// Device setup and graph reserve (`offloaded N/N layers`), with no marker inside.
    Setup,
    /// The prompt pre-warm (`warming up the model`).
    Warm,
}

impl LoadStage {
    pub const ALL: [LoadStage; 5] = [
        Self::Start,
        Self::Read,
        Self::Weights,
        Self::Setup,
        Self::Warm,
    ];
}

/// What a loading model takes, in MiB, from the server's memory breakdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadParts {
    pub weights_mib: u64,
    pub kv_mib: u64,
    pub compute_mib: u64,
}

/// A profile a session can run with (`profiles.list`): a built-in one (`code`,
/// `general`, `research`) or the user's own from `<config>/profiles/<id>.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    /// One line about it, for the picker's second line.
    pub about: String,
    pub builtin: bool,
    /// The mode a session starts in; `None` is the configured default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_mode: Option<crate::PermissionMode>,
    /// The tools it offers by name; empty is all of them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

/// Where a skill was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillSource {
    /// `<config>/skills`.
    User,
    /// A trusted project's `.low/skills`.
    Project,
}

/// A skill (`skills.list`): a folder with a `SKILL.md` whose front matter names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillInfo {
    pub name: String,
    pub description: String,
    pub source: SkillSource,
    /// The skill's folder.
    pub path: PathBuf,
}

/// A model to choose, as the model pickers and the sidebar foot list it (`models.list`):
/// every model the user can choose, grouped by where it comes from. Cheap to build: it
/// runs no program, reads no model file and never waits on the network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelRow {
    /// The model to choose, `provider/model`: `local/granite-4.2-3b`,
    /// `chatgpt/gpt-6.2-sol`, `anthropic/claude-opus-5-5`.
    pub id: String,
    /// What to call it: a display name when one is known, otherwise the model's id.
    pub name: String,
    /// The provider id: `local`, `chatgpt` (or another ChatGPT slot), `anthropic`, or one
    /// from `[providers]`.
    pub provider: String,
    /// The heading it is listed under, e.g. `Local models`, `ChatGPT plan ·
    /// ada@example.com`, `Anthropic`, `work-proxy`. Rows of a group are next to each other.
    pub group: String,
    pub source: ModelRowSource,
    /// A local model's server, as the hub knows it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<LocalState>,
    /// A local model: whether it fits this computer, as last planned from its header.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<crate::overview::Fit>,
    /// Measured or configured prompt-reading speed, in tokens a second, for the price of
    /// switching to it ("re-reads 18K tokens · about 2.5 min").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_tps: Option<f32>,
    /// A short hint for the picker's row: "$4 / $20", "Plan", "Local · 118 tok/s".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// Where a [`ModelRow`] comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelRowSource {
    /// A local model in config.toml, served by a llama-server on this computer.
    Local,
    /// A signed-in ChatGPT account's plan.
    ChatgptPlan,
    /// A cloud provider with an API key.
    ApiKey,
    /// A server config.toml names: OpenAI-compatible, llama-server or Ollama.
    Server,
}

/// Where an MCP server is configured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpScope {
    /// config.toml.
    #[default]
    User,
    /// The project's `.low/settings.toml` or `.low/settings.local.toml`.
    Project,
}

/// How LOW talks to an MCP server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    /// A child process, JSON-RPC lines on its stdin and stdout.
    #[default]
    Stdio,
    /// Streamable HTTP.
    Http,
}

/// What an MCP server is doing, as the host knows it. Reading it never starts a server.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpState {
    /// No tool list cached yet: it is listed at the first turn that needs it, or on
    /// Refresh.
    #[default]
    NeverListed,
    /// A tool list is cached; no process or connection now.
    Listed,
    Starting,
    Running,
    /// The last start or call failed (`error` says why).
    Failed,
    NeedsKey,
    /// The server asks for an OAuth sign-in, which LOW does not do.
    NeedsOauth,
    /// `enabled = false`.
    Disabled,
    /// A project server with the name of one of the user's: the user's is used.
    Shadowed,
    /// A project server in a folder not trusted, or whose commands changed since it was.
    NeedsTrust,
}

/// Where an MCP server's key comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpKeySource {
    /// The server takes no key.
    #[default]
    None,
    /// `key_env` in LOW's environment.
    Env,
    Keychain,
    /// `credentials.toml`, where there is no keychain.
    File,
    /// A key is expected (`key_var`, `key_header` or `key_env`) and none is saved.
    Missing,
}

/// The two tool-description profiles: `full` for cloud models, `lean` for local ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpProfile {
    Full,
    Lean,
}

/// A number for each profile: tools offered, or the tokens their specs cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpCounts {
    pub full: u32,
    pub lean: u32,
}

/// The name and version an MCP server reports for itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpPeer {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub version: String,
}

/// An MCP server, as Settings › MCP servers lists it (`mcp.list`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct McpServerInfo {
    /// The name in `[mcp.servers.<name>]`.
    pub name: String,
    pub scope: McpScope,
    pub transport: McpTransport,
    /// The command line (stdio) or the URL (http).
    pub target: String,
    pub enabled: bool,
    pub state: McpState,
    /// The protocol version last agreed, e.g. `2026-07-28`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protocol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<McpPeer>,
    pub key: McpKeySource,
    /// When the tool list was last fetched, local time (`2026-11-28 21:40`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<String>,
    pub tools_total: u32,
    pub offered: McpCounts,
    pub spec_tokens: McpCounts,
    #[serde(default)]
    pub tools: Vec<McpToolInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The server's last stderr lines, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
}

/// One tool of an MCP server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolInfo {
    /// The server's own name for it.
    pub name: String,
    /// The name the model sees: `mcp__<server>__<tool>`.
    pub exposed: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The profiles it is offered to; empty when a cap left it out or it was rejected.
    #[serde(default)]
    pub offered: Vec<McpProfile>,
    /// Why it can never be offered, e.g. `input schema is not an object`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected: Option<String>,
    /// What the server says of it (`read_only`, `destructive`, `idempotent`,
    /// `open_world`). Shown as "says …", never used for a decision.
    #[serde(default)]
    pub hints: Vec<String>,
}

/// The OS sandbox mechanism.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxKind {
    /// macOS `sandbox-exec`.
    Seatbelt,
    /// Linux bubblewrap.
    Bwrap,
    /// Linux Landlock.
    Landlock,
    /// Windows: a write-restricted token, per-folder SIDs and a Job object
    /// (plan-windows-shell 2.2; lane A3).
    Restricted,
    #[default]
    None,
}

/// What sandboxed commands may do on the network (`[sandbox] network`, plan-windows-shell
/// 2.5): `false` or `"off"`, `true` or `"on"`, or `"allowlist"` (through LOW's proxy, to
/// the domains allowed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetMode {
    #[default]
    Off,
    On,
    Allowlist,
}

impl NetMode {
    pub const ALL: [NetMode; 3] = [Self::Off, Self::On, Self::Allowlist];

    /// `network = true` or `false`, as config.toml wrote it before the allowlist.
    pub fn from_bool(on: bool) -> NetMode {
        if on { Self::On } else { Self::Off }
    }

    /// Commands reach the network directly.
    pub fn direct(self) -> bool {
        self == Self::On
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::On => "on",
            Self::Allowlist => "allowlist",
        }
    }
}

/// Whether the OS sandbox can be relied on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxState {
    /// `[sandbox] enabled = false`: commands run as in v0.1.
    #[default]
    Off,
    /// The probe battery is running; commands wait.
    Checking,
    /// Every probe passed: commands run wrapped.
    Verified,
    /// A probe disagreed: commands are refused.
    Failed,
    /// No mechanism on this system: commands run unsandboxed and the status says so.
    Unavailable,
}

/// One probe of the sandbox check.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProbeResult {
    /// e.g. `write_outside_refused`.
    pub name: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The OS sandbox's status (`sandbox.status`, Settings › Permissions, `low doctor`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxStatus {
    pub kind: SandboxKind,
    pub state: SandboxState,
    /// `[sandbox] enabled`.
    pub enabled: bool,
    /// `[sandbox] network`: true only when it is on (not off, not the allowlist), for
    /// older clients; `net` says which.
    pub network: bool,
    /// `[sandbox] network` as a mode. Left out by an engine that does not say (read
    /// `network`). Set by lane K2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<NetMode>,
    /// Auto mode is offered on the sandbox's strength (it is verified).
    pub auto: bool,
    /// Why it is not verified, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// What the user can do about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remedy: Option<String>,
    /// e.g. `macOS 26.1 · /usr/bin/sandbox-exec`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// When it was last checked, local time (`2026-11-28 22:10`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked: Option<String>,
    #[serde(default)]
    pub probes: Vec<ProbeResult>,
    /// How the attached-file readers are held (`appcontainer + job`, `landlock ABI 5 +
    /// seccomp`, `no sandbox (the process boundary only): <why>`). Left out when not
    /// known. Set by lane A7.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readers: Option<String>,
}

/// How one session runs its shell commands (`bash`, `!`, background commands): what it
/// was opened with, which a later change of `[sandbox]` does not alter, and its check's
/// answer, which may come after it opened. The status chip, the Allow everything dialog and
/// the command rows say this, never the sandbox as Settings now has it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSandbox {
    /// `Verified`: commands run inside the sandbox. `Checking`: they will, once the check
    /// passes; the first waits for it. `Failed`: they are refused. `Off` (`[sandbox]` was
    /// off when the session opened) and `Unavailable` (no mechanism here): they run
    /// unsandboxed.
    pub state: SandboxState,
    /// The mechanism, when there is one.
    #[serde(default)]
    pub kind: SandboxKind,
    /// What sandboxed commands may do on the network; `Off` when they are not sandboxed.
    #[serde(default)]
    pub net: NetMode,
    /// Why commands do not run inside it, in a sentence: the failing probe, or why there is
    /// no mechanism.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// `[sandbox] always_ask_to_leave` as the session has it: a command that leaves the
    /// sandbox asks, Allow everything included.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_ask_to_leave: bool,
}

impl SessionSandbox {
    /// Commands start inside the sandbox (or will, once its check passes).
    pub fn on(&self) -> bool {
        matches!(self.state, SandboxState::Verified | SandboxState::Checking)
    }
}

/// What the "Allow everything in <project>?" dialog says (`permissions.allow_all_info`,
/// plan 3.1.3, ui-spec 6.15). Every field is always written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllowAllInfo {
    /// The user confirmed Allow everything in this project before (`<state>/acks.toml`):
    /// choosing the mode needs no dialog.
    pub acked: bool,
    /// Commands run inside the OS sandbox (it is on and verified): the dialog's shield
    /// line. Off: the warning strip, "Sandbox off: commands can change anything you can".
    pub sandbox: bool,
    /// The sandbox lets commands use the network (`[sandbox] network`).
    pub network: bool,
    /// The user's `ask` rules in force in the project, which still ask ("your 2 "ask
    /// first" rules").
    pub ask_rules: Vec<String>,
    /// The user's `deny` rules in force in the project, which still block.
    pub deny_rules: Vec<String>,
}

/// What a check for updates found (`app.check_updates`). `latest` and `url` are left out
/// when LOW has no releases address.
///
/// These wave-five types follow the protocol's rule (`docs/bridge-protocol.md`): a field
/// that is not an `Option` is always written, empty lists included.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// This LOW's version, e.g. `0.2.0`.
    pub current: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    /// The release page of `latest`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Whether LOW can update this installation itself. Left out when nothing newer was
    /// found, and by older hosts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install: Option<InstallUpdate>,
}

/// How this LOW was installed, as far as updating it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallKind {
    /// LOW.app on macOS.
    MacApp,
    /// `low` unpacked from a release's archive (install.sh, or a .tar.gz or .zip by hand).
    Archive,
    /// The Windows installer's folder.
    WindowsInstaller,
    /// A Linux AppImage.
    AppImage,
    /// A Debian package.
    Deb,
    /// Another system package manager's files (`/usr/bin`).
    System,
    Homebrew,
    /// `cargo install`.
    Cargo,
    /// Built from a checkout of the source.
    Source,
}

/// Whether LOW updates this installation itself, and if not, what to do instead.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub enum InstallUpdate {
    /// LOW downloads the update and puts it in place itself. `asks_password`: the system
    /// asks for an administrator's password on the way.
    Own {
        kind: InstallKind,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        asks_password: bool,
    },
    /// Something else updates it: `why` says what in a sentence, and `command` is what to
    /// run, when there is one (`brew upgrade low`).
    Other {
        kind: InstallKind,
        why: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
    },
}

/// How the last update went, told once to the first window after LOW restarts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateResult {
    /// The version that ran before.
    pub from: String,
    /// The version that runs now (`from` again when it failed and was put back).
    pub to: String,
    /// Why the update was not put in place, when it was not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_in_jobs_and_accounts_round_trip() {
        let spec: JobSpec =
            serde_json::from_str(r#"{"kind":"sign_in","provider":"chatgpt"}"#).unwrap();
        assert_eq!(
            spec,
            JobSpec::SignIn {
                provider: "chatgpt".into(),
                consent: false,
                fresh: false
            }
        );
        assert_eq!(spec.title(), "Sign in to ChatGPT");
        let out = JobSpec::SignOut {
            provider: "chatgpt-work".into(),
        };
        assert_eq!(out.title(), "Sign out of ChatGPT");
        let text = serde_json::to_string(&out).unwrap();
        assert_eq!(text, r#"{"kind":"sign_out","provider":"chatgpt-work"}"#);
        let ev = JobEvent::OpenUrl {
            url: "http://127.0.0.1:1/auth/start?a=x".into(),
        };
        let back: JobEvent = serde_json::from_str(&serde_json::to_string(&ev).unwrap()).unwrap();
        assert_eq!(back, ev);
        let r = SignInResult {
            provider: "chatgpt".into(),
            account: AccountInfo {
                state: SignInState::SignedIn,
                label: Some("ada@example.com".into()),
                email: Some("ada@example.com".into()),
                plan_usage: true,
            },
            first_time: true,
        };
        assert_eq!(
            serde_json::to_value(&r).unwrap(),
            serde_json::json!({"provider":"chatgpt","first_time":true,"account":{
                "state":"signed_in","label":"ada@example.com","email":"ada@example.com",
                "plan_usage":true}})
        );
        let none: AccountInfo = serde_json::from_str(r#"{"state":"signed_out"}"#).unwrap();
        assert_eq!(none.state, SignInState::SignedOut);
        assert!(!none.plan_usage && none.label.is_none());
        assert_eq!(
            serde_json::to_string(&AccountInfo::default()).unwrap(),
            r#"{"state":"none","plan_usage":false}"#
        );
        assert_eq!(CHATGPT_USAGE_URL, "https://chatgpt.com/settings/usage");
    }

    #[test]
    fn app_events_round_trip() {
        let e = AppEvent::Status {
            id: SessionId("s1".into()),
            status: SessionStatus::NeedsApproval,
            detail: Some("edit tests/parser.rs".into()),
            agents: 0,
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"status","data":{"id":"s1","status":"needs_approval","detail":"edit tests/parser.rs"}}"#
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);
        assert!(SessionStatus::Asked.needs_user());
        assert!(!SessionStatus::Finished.is_active());

        // Without words the event is written as before, and the old shape still reads.
        let bare = r#"{"type":"status","data":{"id":"s1","status":"idle"}}"#;
        let e = AppEvent::Status {
            id: SessionId("s1".into()),
            status: SessionStatus::Idle,
            detail: None,
            agents: 0,
        };
        assert_eq!(serde_json::to_string(&e).unwrap(), bare);
        assert_eq!(serde_json::from_str::<AppEvent>(bare).unwrap(), e);

        // Live sub-agents ride along for the sidebar's marker.
        let e = AppEvent::Status {
            id: SessionId("s1".into()),
            status: SessionStatus::Running,
            detail: Some("3 sub-agents working".into()),
            agents: 3,
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"status","data":{"id":"s1","status":"running","detail":"3 sub-agents working","agents":3}}"#
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);
    }

    #[test]
    fn server_events_and_model_rows_round_trip() {
        let e = AppEvent::Server {
            model: "granite-4.2-3b".into(),
            state: LocalState::Loading {
                stage: None,
                eta_ms: None,
                parts: None,
                progress: None,
                needed_mib: Some(2900),
                budget_mib: None,
            },
        };
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"server","data":{"model":"granite-4.2-3b","state":{"type":"loading","data":{"needed_mib":2900}}}}"#
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);
        assert_eq!(
            serde_json::to_string(&AppEvent::ModelsChanged).unwrap(),
            r#"{"type":"models_changed"}"#
        );
        let stopped = serde_json::to_string(&LocalState::Stopped).unwrap();
        assert_eq!(stopped, r#"{"type":"stopped"}"#);
        let ready = LocalState::Ready {
            port: 41231,
            ctx: 32768,
            owned: true,
        };
        let back: LocalState =
            serde_json::from_str(&serde_json::to_string(&ready).unwrap()).unwrap();
        assert_eq!(back, ready);

        let row = ModelRow {
            hint: None,
            id: "chatgpt/gpt-6.2-sol".into(),
            name: "GPT-6.2 Sol".into(),
            provider: "chatgpt".into(),
            group: "ChatGPT plan · ada@example.com".into(),
            source: ModelRowSource::ChatgptPlan,
            state: None,
            fit: None,
            read_tps: None,
        };
        assert_eq!(
            serde_json::to_string(&row).unwrap(),
            r#"{"id":"chatgpt/gpt-6.2-sol","name":"GPT-6.2 Sol","provider":"chatgpt","group":"ChatGPT plan · ada@example.com","source":"chatgpt_plan"}"#
        );
        let local: ModelRow = serde_json::from_str(
            r#"{"id":"local/granite-4.2-3b","name":"granite-4.2-3b","provider":"local",
                "group":"Local models","source":"local","state":{"type":"stopped"},
                "fit":"fits","read_tps":412.5}"#,
        )
        .unwrap();
        assert_eq!(local.source, ModelRowSource::Local);
        assert_eq!(local.state, Some(LocalState::Stopped));
        assert_eq!(local.fit, Some(crate::overview::Fit::Fits));
    }

    #[test]
    fn wave_two_types_round_trip() {
        let q = AppEvent::Queue {
            model: "granite-4.2-3b".into(),
            holder: Some(SessionId("s1".into())),
            waiting: vec![SessionId("s2".into())],
        };
        let s = serde_json::to_string(&q).unwrap();
        assert_eq!(
            s,
            r#"{"type":"queue","data":{"model":"granite-4.2-3b","holder":"s1","waiting":["s2"]}}"#
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), q);
        let free: AppEvent =
            serde_json::from_str(r#"{"type":"queue","data":{"model":"m"}}"#).unwrap();
        assert_eq!(
            free,
            AppEvent::Queue {
                model: "m".into(),
                holder: None,
                waiting: vec![]
            }
        );
        assert!(SessionStatus::Queued.is_active());
        assert_eq!(
            serde_json::to_string(&SessionStatus::Queued).unwrap(),
            r#""queued""#
        );

        let open = ExternalRequest::Open {
            at: None,
            project: Some("/work/app".into()),
            session: None,
            owned_server: None,
        };
        assert_eq!(
            serde_json::to_string(&open).unwrap(),
            r#"{"kind":"open","project":"/work/app"}"#
        );
        let e = AppEvent::External(ExternalRequest::Focus);
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(s, r#"{"type":"external","data":{"kind":"focus"}}"#);
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);

        let bench = JobSpec::Bench {
            model: "granite-4.2-3b".into(),
        };
        assert_eq!(bench.title(), "Benchmark granite-4.2-3b");
        let s = serde_json::to_string(&bench).unwrap();
        assert_eq!(s, r#"{"kind":"bench","model":"granite-4.2-3b"}"#);
        assert_eq!(serde_json::from_str::<JobSpec>(&s).unwrap(), bench);

        let p: Project = serde_json::from_str(
            r#"{"id":"p","path":"/p","name":"p","last_opened":0,"trusted":false}"#,
        )
        .unwrap();
        assert!(!p.trust_pending);
        assert!(!serde_json::to_string(&p).unwrap().contains("trust_pending"));

        let keys: std::collections::BTreeMap<String, KeyChords> =
            serde_json::from_str(r#"{"app.palette":"cmd+shift+p","turn.stop":[]}"#).unwrap();
        assert_eq!(keys["app.palette"].chords(), ["cmd+shift+p"]);
        assert!(keys["turn.stop"].chords().is_empty());
    }

    #[test]
    fn wave_five_types_round_trip() {
        assert_eq!(
            serde_json::to_string(&AppEvent::McpChanged).unwrap(),
            r#"{"type":"mcp_changed"}"#
        );
        let status = SandboxStatus {
            kind: SandboxKind::Seatbelt,
            state: SandboxState::Verified,
            enabled: true,
            network: false,
            auto: true,
            detail: Some("macOS 26.1 · /usr/bin/sandbox-exec".into()),
            checked: Some("2026-11-28 22:10".into()),
            probes: vec![ProbeResult {
                name: "write_outside_refused".into(),
                ok: true,
                detail: None,
            }],
            ..Default::default()
        };
        let e = AppEvent::Sandbox(status.clone());
        let s = serde_json::to_string(&e).unwrap();
        assert_eq!(
            s,
            r#"{"type":"sandbox","data":{"kind":"seatbelt","state":"verified","enabled":true,"network":false,"auto":true,"detail":"macOS 26.1 · /usr/bin/sandbox-exec","checked":"2026-11-28 22:10","probes":[{"name":"write_outside_refused","ok":true}]}}"#
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);

        let server: McpServerInfo = serde_json::from_str(
            r#"{"name":"tracker","scope":"user","transport":"http","target":"https://mcp.example.com/mcp","enabled":true,
                "state":"listed","protocol":"2026-07-28","server":{"name":"tracker-mcp","version":"1.4.0"},
                "key":"keychain","listed":"2026-11-28 21:40","tools_total":31,
                "offered":{"full":31,"lean":8},"spec_tokens":{"full":4210,"lean":960},
                "tools":[{"name":"create_issue","exposed":"mcp__tracker__create_issue","title":"Create issue",
                          "description":"…","offered":["full","lean"],"hints":["destructive"]}],
                "error":"…","log":["…"]}"#,
        )
        .unwrap();
        assert_eq!(server.state, McpState::Listed);
        assert_eq!(server.key, McpKeySource::Keychain);
        assert_eq!(server.offered, McpCounts { full: 31, lean: 8 });
        assert_eq!(
            server.tools[0].offered,
            [McpProfile::Full, McpProfile::Lean]
        );
        let back: McpServerInfo =
            serde_json::from_str(&serde_json::to_string(&server).unwrap()).unwrap();
        assert_eq!(back, server);
        for (state, word) in [
            (McpState::NeverListed, "never_listed"),
            (McpState::NeedsOauth, "needs_oauth"),
            (McpState::NeedsTrust, "needs_trust"),
        ] {
            assert_eq!(
                serde_json::to_string(&state).unwrap(),
                format!("\"{word}\"")
            );
        }

        let none = UpdateInfo {
            current: "0.2.0".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&none).unwrap(),
            r#"{"current":"0.2.0"}"#
        );
    }

    #[test]
    fn update_jobs_and_install_ways_round_trip() {
        let spec: JobSpec = serde_json::from_str(r#"{"kind":"update"}"#).unwrap();
        assert_eq!(spec, JobSpec::Update);
        assert_eq!(spec.title(), "Update LOW");
        assert_eq!(
            serde_json::to_string(&spec).unwrap(),
            r#"{"kind":"update"}"#
        );
        let done = UpdateDone {
            version: "0.3.0".into(),
            command: None,
        };
        assert_eq!(
            serde_json::to_string(&done).unwrap(),
            r#"{"version":"0.3.0"}"#
        );
        let own = InstallUpdate::Own {
            kind: InstallKind::MacApp,
            asks_password: false,
        };
        assert_eq!(
            serde_json::to_string(&own).unwrap(),
            r#"{"how":"own","kind":"mac_app"}"#
        );
        let other: InstallUpdate = serde_json::from_str(
            r#"{"how":"other","kind":"homebrew","why":"Homebrew updates LOW.","command":"brew upgrade low"}"#,
        )
        .unwrap();
        assert_eq!(
            other,
            InstallUpdate::Other {
                kind: InstallKind::Homebrew,
                why: "Homebrew updates LOW.".into(),
                command: Some("brew upgrade low".into()),
            }
        );
        let r = UpdateResult {
            from: "0.2.0".into(),
            to: "0.3.0".into(),
            error: None,
        };
        assert_eq!(
            serde_json::to_string(&r).unwrap(),
            r#"{"from":"0.2.0","to":"0.3.0"}"#
        );
    }

    #[test]
    fn job_events_round_trip() {
        let e = AppEvent::Job {
            id: JobId(7),
            event: JobEvent::Progress {
                rate: None,
                done: 10,
                total: 20,
                note: "Model-Q4_K.gguf".into(),
            },
        };
        let s = serde_json::to_string(&e).unwrap();
        assert!(
            s.contains(r#""type":"job""#) && s.contains(r#""type":"progress""#),
            "{s}"
        );
        assert_eq!(serde_json::from_str::<AppEvent>(&s).unwrap(), e);

        let pull = JobSpec::Pull {
            spec: "org/Model-GGUF".into(),
            file: Some("Q4_K".into()),
        };
        let s = serde_json::to_string(&pull).unwrap();
        assert_eq!(serde_json::from_str::<JobSpec>(&s).unwrap(), pull);
        let old: JobSpec = serde_json::from_str(r#"{"kind":"pull","spec":"m"}"#).unwrap();
        assert_eq!(
            old,
            JobSpec::Pull {
                spec: "m".into(),
                file: None
            }
        );
    }

    #[test]
    fn a_key_in_a_job_spec_is_never_printed_or_serialised() {
        let spec = JobSpec::ValidateKey {
            provider: "anthropic".into(),
            key: "sk-secret-123".into(),
        };
        let shown = format!("{spec:?} {}", spec.title());
        assert!(!shown.contains("sk-secret"), "{shown}");
        assert!(
            shown.contains("anthropic") && shown.contains("***"),
            "{shown}"
        );
        let s = serde_json::to_string(&spec).unwrap();
        assert!(!s.contains("sk-secret"), "{s}");
        let back: JobSpec = serde_json::from_str(&s).unwrap();
        assert_eq!(
            back,
            JobSpec::ValidateKey {
                provider: "anthropic".into(),
                key: String::new()
            }
        );
    }
}
