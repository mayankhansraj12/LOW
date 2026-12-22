//! The host: many sessions at once, for the desktop app.
//!
//! It owns the project list, the session index and one engine per open session, and turns
//! each engine's events into [`AppEvent`]s (status dots, "needs approval", finished, and a
//! few words such as "Reading 4.1K of 8.1K" or "6 files changed") for the app's sidebar and
//! notifications. Frontends still talk to an open session through its [`EngineHandle`];
//! the host only watches. It also runs background jobs (downloads, key checks, model
//! lists; see [`crate::jobs`]) and reports them as [`AppEvent::Job`].
//!
//! Sessions on one local model take turns ([`crate::local_gate`]): a session whose turn
//! waits for the model shows as [`SessionStatus::Queued`], and [`AppEvent::Queue`] says
//! who has each model and who waits. A session nobody views ([`Host::set_viewed`]) that
//! stays idle for [`HostConfig::hibernate_after`] has its engine shut down; its handle
//! stays valid, and the next op, attach or view starts it again from its log
//! ([`ResumeKind::Hibernation`]), with nothing for the model to re-read when the server's
//! cache still holds its prompt.

use crate::config::{self, Config, Paths};
use crate::engine::{self, EngineHandle, Extras, ResumeKind};
use crate::host_models::{HostModels, ModelsEnv};
use crate::jobs::{JobEnv, Jobs};
use crate::local_hub::{HubTimes, LocalHub, LocalState, ManagerStarter, Starter};
use crate::models::{self, Machine, PullPlan};
use crate::project::Projects;
use crate::secrets::{KeyStore, Keys};
use crate::session::archive::Archive;
use crate::session::index::SessionIndex;
use crate::setup::Endpoints;
use crate::wiring::{self, ModelRequest, SessionOptions, Target};
use low_local::hf::Hub;
use low_types::{
    AgentCounts, AgentNode, AppEvent, Event, JobId, JobSpec, Level, Op, OpenSession, Project,
    ProjectFlags, ProjectId, STATUS_DETAIL_MAX, SessionId, SessionMeta, SessionStatus, StopReason,
    UnfinishedJob,
};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// The daily sweep of unused attached files: how often the host looks, how long it must
/// have been idle, how often a sweep runs, and the file whose age says when one last ran.
const SWEEP_CHECK: Duration = Duration::from_secs(30);
const SWEEP_IDLE: Duration = Duration::from_secs(60);
const SWEEP_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
const SWEPT_MARK: &str = "swept";

/// How long a session nobody views stays ready while idle, by default.
pub const HIBERNATE_AFTER: Duration = Duration::from_secs(10 * 60);
/// [`HIBERNATE_AFTER`] in low-memory mode.
pub const HIBERNATE_AFTER_LOW_MEMORY: Duration = Duration::from_secs(3 * 60);
/// `server.log` sends at most this many lines of a server's log.
pub const SERVER_LOG_MAX: usize = 500;

/// Builds the model for a session instead of the normal resolution (tests, self-test).
pub type TargetFactory = Arc<dyn Fn(&ModelRequest) -> anyhow::Result<Target> + Send + Sync>;

pub struct HostConfig {
    pub paths: Paths,
    /// `--dangerously-auto`: `auto` permission mode may be chosen without the OS sandbox.
    pub auto_allowed: bool,
    pub targets: Option<TargetFactory>,
    /// Hugging Face endpoint for downloads; `None` reads `HF_ENDPOINT` and `HF_TOKEN`.
    pub hub: Option<Hub>,
    /// Provider addresses for key checks and model lists.
    pub endpoints: Endpoints,
    /// Where jobs read saved keys; `None` uses the process default
    /// (see [`crate::secrets::use_os_keychain`], called before the host starts).
    pub key_store: Option<Arc<dyn KeyStore>>,
    /// The GPU budget for fit verdicts; `None` probes the machine.
    pub machine: Option<Machine>,
    /// What starts local models' servers; `None` starts llama-server. With `targets`
    /// given, the hub serves only the models this one [manages](Starter::manages).
    pub starter: Option<Arc<dyn Starter>>,
    /// How long the local models hub waits before it stops a server by itself (tests).
    pub hub_times: Option<HubTimes>,
    /// Low-memory mode (seam S2, read by GATE): sessions hibernate sooner and servers stop
    /// after 5 idle minutes.
    pub low_memory: bool,
    /// How long a session nobody views ([`Host::set_viewed`]) may stay idle before its
    /// engine is shut down; `None`: 10 minutes, 3 in low-memory mode (seam S2, read by
    /// GATE).
    pub hibernate_after: Option<Duration>,
    /// The releases API "Check for updates" asks (tests); `None` uses
    /// [`crate::update::RELEASES_API`].
    pub update_api: Option<String>,
    /// Where "Check for latest prices" asks (tests); `None` uses
    /// [`crate::pricing::PRICES_URL`].
    pub prices_url: Option<String>,
    /// The local models hub to use instead of a new one: the terminal `low`'s, so a model
    /// its session runs is the host's too, and Stop stops it once (plan-tui-settings 5.5).
    pub local_hub: Option<Arc<LocalHub>>,
    /// The MCP servers to share instead of new ones (`low`'s session's).
    pub shared: Option<wiring::Shared>,
    /// The store of attached files to share instead of opening another.
    pub files: Option<Arc<crate::attach::Store>>,
    /// What the session lock files say holds the sessions this host opens (`"app"`);
    /// `None` leaves the process's name as it is (`low`'s embedded host: "terminal").
    pub program: Option<&'static str>,
    /// The home folder very broad folders are judged by (`Project::broad`); the user's
    /// own by default, another in tests.
    pub home: Option<PathBuf>,
}

impl HostConfig {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            auto_allowed: false,
            targets: None,
            hub: None,
            endpoints: Endpoints::default(),
            key_store: None,
            machine: None,
            starter: None,
            hub_times: None,
            low_memory: false,
            hibernate_after: None,
            update_api: None,
            prices_url: None,
            local_hub: None,
            shared: None,
            files: None,
            program: Some("app"),
            home: std::env::home_dir(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HostError {
    #[error("unknown project")]
    UnknownProject,
    /// No such saved session in the project.
    #[error("unknown session")]
    UnknownSession,
    /// Another LOW process has the session open (its lock file names it): the app says
    /// where, and offers nothing that would write to the session.
    #[error("this session is open in another LOW process ({0}); close it there first")]
    OpenElsewhere(Holder),
    /// The request cannot be carried out as given, e.g. an empty title.
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Open(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// The longest session title kept, in characters.
const MAX_TITLE: usize = 200;

/// A title as lists show it: on one line, at most [`MAX_TITLE`] characters.
fn clean_title(title: &str) -> String {
    let one_line = title.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_TITLE).collect()
}

/// The other LOW process that has a session open ([`HostError::OpenElsewhere`]).
pub use low_types::Holder;

fn held_by(h: &crate::session::lock::LockInfo) -> HostError {
    let app = h.owner.trim();
    HostError::OpenElsewhere(Holder {
        pid: h.pid,
        app: (!app.is_empty()).then(|| app.to_string()),
    })
}

/// Read a session's log on a blocking thread: a long one takes tens of milliseconds to
/// parse, which would hold up every other task on the reactor's thread.
async fn load_log(log: PathBuf) -> Result<crate::session::LoadedSession, HostError> {
    match tokio::task::spawn_blocking(move || crate::session::load(&log)).await {
        Ok(loaded) => Ok(loaded?),
        Err(e) if e.is_panic() => std::panic::resume_unwind(e.into_panic()),
        // The runtime shuts down.
        Err(e) => Err(HostError::Io(std::io::Error::other(e))),
    }
}

/// The default model a trusted project's own settings name, when they name one other than
/// config.toml's.
fn project_default_model(cfg: &Config, project: &Project) -> Option<String> {
    if !project.trusted {
        return None;
    }
    let layered = config::project::layered(cfg, &project.path, true).ok()?;
    layered
        .default_model
        .filter(|m| cfg.default_model.as_ref() != Some(m))
}

/// Why a project cannot move to `path`, as [`HostError::Invalid`].
fn relocate_error(path: &Path, e: std::io::Error) -> HostError {
    match e.kind() {
        std::io::ErrorKind::NotFound => HostError::Invalid(format!("{}: {e}", path.display())),
        _ => HostError::Invalid(e.to_string()),
    }
}

/// Move a project's saved sessions from `from` to `to` (both under `<state>/sessions`):
/// the folder is renamed, or, when `to` has sessions already, each log and folder that
/// `to` does not have moves into it. Refused, with nothing moved, while another process
/// has one of them open.
fn move_sessions(from: &Path, to: &Path) -> Result<(), HostError> {
    let Ok(entries) = std::fs::read_dir(from) else {
        return Ok(());
    };
    let entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    for log in entries
        .iter()
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
    {
        if let Some(h) = crate::session::lock::holder(log) {
            return Err(held_by(&h));
        }
    }
    if !to.exists() {
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(from, to)?;
        return Ok(());
    }
    for e in entries {
        if let Some(name) = e.file_name() {
            let target = to.join(name);
            if !target.exists() {
                std::fs::rename(&e, &target)?;
            }
        }
    }
    // What is left had a twin in `to`; it stays where it was.
    let _ = std::fs::remove_dir(from);
    Ok(())
}

/// Name a session that is not open here, in its log. A rename is not new work, so the log
/// keeps its time and the session its place in the list.
fn append_title(log: &Path, title: &str) -> Result<(), HostError> {
    if !log.is_file() {
        return Err(HostError::UnknownSession);
    }
    if let Some(h) = crate::session::lock::holder(log) {
        return Err(held_by(&h));
    }
    let modified = std::fs::metadata(log)?.modified().ok();
    crate::session::SessionLog::open(log)?.append(&crate::session::Record::Title {
        title: title.to_string(),
    })?;
    // Best effort: the title is saved either way.
    if let Some(t) = modified
        && let Ok(f) = std::fs::File::options().append(true).open(log)
    {
        let _ = f.set_modified(t);
    }
    Ok(())
}

/// An open session.
#[derive(Clone)]
pub struct SessionHandle {
    pub id: SessionId,
    pub project: ProjectId,
    /// `provider/model`.
    pub model: String,
    pub engine: EngineHandle,
}

struct Slot {
    project: ProjectId,
    /// The handle frontends hold: it stays valid while the engine behind it hibernates. It
    /// keeps the registry of the session's live sub-agents, which each engine that wakes
    /// behind it shares ([`EngineHandle::attach_agent`]).
    engine: EngineHandle,
    status: SessionStatus,
    /// The words that go with `status` (see [`AppEvent::Status`]).
    detail: Option<String>,
    /// Its running turn's sub-agents that have not ended (see [`AppEvent::Status`]).
    agents: u32,
    /// Its model, as the local models hub sees it.
    models: Arc<HostModels>,
    /// Someone looks at it ([`Host::set_viewed`]).
    viewed: bool,
    /// Its turn waits in line for its local model.
    queued: bool,
    /// Bumped by every change that restarts the wait before hibernation.
    idle_generation: u64,
    /// Tells the engine's front to stop or start the engine.
    front: mpsc::UnboundedSender<FrontCtl>,
}

/// What the host asks of a session's front.
enum FrontCtl {
    /// Shut the engine down if it is idle; the answer says whether it did.
    Hibernate(oneshot::Sender<bool>),
    /// Start the engine again if it hibernates.
    Wake,
}

struct Inner {
    paths: Paths,
    auto_allowed: bool,
    targets: Option<TargetFactory>,
    config: Arc<Mutex<Config>>,
    projects: Mutex<Projects>,
    index: Mutex<SessionIndex>,
    archive: Mutex<Archive>,
    slots: Mutex<HashMap<SessionId, Slot>>,
    /// Starts, stops and tracks the local models' servers.
    hub: Arc<LocalHub>,
    /// What each session's [`HostModels`] shares.
    models_env: Arc<ModelsEnv>,
    /// The hub's events are forwarded as [`AppEvent::Server`].
    forwarding: AtomicBool,
    /// The ChatGPT plans' model lists, for the models to choose.
    models: Mutex<crate::host_models::ModelCache>,
    jobs: Arc<Jobs>,
    tx: mpsc::UnboundedSender<AppEvent>,
    /// How long a session nobody views stays ready while idle.
    hibernate_after: Duration,
    /// The open sessions whose engine is shut down while nobody views them.
    hibernating: Mutex<BTreeSet<SessionId>>,
    /// The gates' changes are forwarded as [`AppEvent::Queue`].
    gating: AtomicBool,
    /// Why config.toml did not read when it was last read, so LOW runs on defaults (at
    /// start) or on what it read before (after a reload).
    config_problem: Mutex<Option<low_types::ConfigProblem>>,
    /// What every session shares: the MCP servers.
    shared: wiring::Shared,
    /// The releases API "Check for updates" asks.
    update_api: Option<String>,
    /// The usage history's reader (`usage.*`).
    pub(crate) usage: Arc<crate::usage::Store>,
    /// The attached files' store, shared by every session.
    files: Arc<crate::attach::Store>,
    /// Where "Check for latest prices" asks.
    pub(crate) prices_url: Option<String>,
    /// Whether Allow everything is confirmed, by project folder: one flag each, shared
    /// with every engine of the project (`EngineConfig::allow_all_acked`).
    allow_all: Mutex<HashMap<PathBuf, crate::acks::Acked>>,
    /// Told the configuration each time [`Host::reload_config`] reads it
    /// ([`Host::on_reload`]).
    on_reload: Mutex<Vec<ReloadHook>>,
}

/// What [`Host::on_reload`] keeps.
type ReloadHook = Arc<dyn Fn(&Config) + Send + Sync>;

/// What a banner says of a config.toml that does not read: the file as the user writes
/// it, the line the parser points at, and the parser's words without the excerpt.
fn config_problem_of(paths: &Paths, e: &config::ConfigError) -> low_types::ConfigProblem {
    let file = paths.config_file();
    let (line, message) = match e {
        config::ConfigError::Io { source, .. } => (None, source.to_string()),
        config::ConfigError::Parse { message, .. } => {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            match toml::from_str::<Config>(&text) {
                Err(te) => {
                    let line = te.span().map(|span| {
                        let upto = span.start.min(text.len());
                        let n = text.as_bytes()[..upto].iter().filter(|b| **b == b'\n');
                        u32::try_from(n.count() + 1).unwrap_or(u32::MAX)
                    });
                    (line, te.message().trim().to_string())
                }
                // Changed since: the first error stands.
                Ok(_) => (None, message.clone()),
            }
        }
    };
    low_types::ConfigProblem {
        file: Paths::pretty(&file),
        line,
        message,
    }
}

#[derive(Clone)]
pub struct Host {
    inner: Arc<Inner>,
}

/// How an engine event changes a session's status.
pub fn next_status(event: &Event, current: SessionStatus) -> Option<SessionStatus> {
    use SessionStatus::*;
    match event {
        Event::TurnStarted { .. } => Some(Running),
        Event::ApprovalRequested(_) => Some(NeedsApproval),
        Event::AskRequested(_) => Some(Asked),
        Event::ToolStarted { .. }
        | Event::ApprovalDecided { .. }
        | Event::TextDelta { .. }
        | Event::ThinkingDelta { .. }
        | Event::ReadProgress(_)
        | Event::ToolOutput { .. }
        | Event::ToolFinished { .. }
            if current.needs_user() =>
        {
            Some(Running)
        }
        Event::TurnFinished { reason, .. } => Some(match reason {
            StopReason::Interrupted => Idle,
            StopReason::Other { .. } | StopReason::ContextOverflow => Failed,
            _ => Finished,
        }),
        _ => None,
    }
}

/// [`next_status`], knowing whether a turn is running. Outside a turn the only tool calls
/// are the user's own `!` commands: running while they run, idle when they end.
fn status_after(event: &Event, current: SessionStatus, in_turn: bool) -> Option<SessionStatus> {
    match event {
        Event::ToolStarted { .. } if !in_turn => Some(SessionStatus::Running),
        Event::ToolFinished { .. } if !in_turn => Some(SessionStatus::Idle),
        _ => next_status(event, current),
    }
}

/// A token count as the design writes it: `812`, `4.1K`, `64K`, `128K` (as
/// `low_view::format::tokens` does).
fn tokens(n: u32) -> String {
    match n {
        0..1_000 => n.to_string(),
        _ if n < 99_950 => match (n + 50) / 100 {
            tenths if tenths % 10 == 0 => format!("{}K", tenths / 10),
            tenths => format!("{}.{}K", tenths / 10, tenths % 10),
        },
        _ => format!("{}K", (n + 500) / 1_000),
    }
}

/// `text` as status words: its first line, on one line, cut to [`STATUS_DETAIL_MAX`]
/// characters with an ellipsis.
fn clip(text: &str) -> Option<String> {
    let line = text.lines().find(|l| !l.trim().is_empty())?;
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= STATUS_DETAIL_MAX {
        return Some(line);
    }
    let mut cut: String = line.chars().take(STATUS_DETAIL_MAX - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}

/// What a running tool call is doing, from its title, in the status line's words: a
/// command by itself (`bash cargo test` runs `cargo test`), other tools by their title.
fn tool_words(title: &str) -> Option<String> {
    let what = title.strip_prefix("bash ").unwrap_or(title);
    clip(&format!("Running {}", what.trim()))
}

/// Follows one open session's events for its row in the sidebar: the status, and the few
/// words that go with it ([`AppEvent::Status`]).
#[derive(Debug, Default)]
struct Row {
    in_turn: bool,
    /// The title of the tool call that runs, to say so again after its approval.
    tool: Option<String>,
    /// Files the running turn changed.
    files: BTreeSet<String>,
    /// A compaction runs; `true` when inside a turn, which goes on after it.
    compaction: Option<bool>,
    /// The running turn's sub-agents, by their newest node.
    agents: Vec<AgentNode>,
    /// The sub-agents' approvals that wait, oldest first: the request, the sub-agent's
    /// `task` call and the title. While one waits the row needs approval, whatever the
    /// other sub-agents do meanwhile.
    asking: Vec<(low_types::RequestId, String, String)>,
    /// The words of the engine's step-limit notice in this turn ([`step_limit_words`]), for
    /// the turn's end.
    step_limit: Option<String>,
}

/// The words a turn stopped at its step limit ends with, from the engine's notice
/// ([`crate::engine::step_limit_notice`]): its first part, "stopped after 200 steps, the
/// limit for one message". `None` for any other text.
fn step_limit_words(text: &str) -> Option<String> {
    let n: u32 = text
        .strip_prefix("stopped after ")?
        .split_once(' ')?
        .0
        .parse()
        .ok()?;
    if text != crate::engine::step_limit_notice(n) {
        return None;
    }
    clip(text.split_once(';').map_or(text, |(first, _)| first))
}

/// The words of a turn stopped at its step limit when the notice was not seen.
const STEP_LIMIT_WORDS: &str = "stopped at the step limit for one message";

impl Row {
    /// The running turn's sub-agents that have not ended: [`AppEvent::Status`]'s `agents`.
    fn live_agents(&self) -> u32 {
        self.counts().live()
    }

    fn counts(&self) -> AgentCounts {
        AgentCounts::of(self.agents.iter())
    }

    /// While the model works on the prompt and has not said how far it read (a cloud model
    /// never does).
    fn waiting(&self) -> Option<String> {
        Some("Waiting for the model".into())
    }

    /// The status and its words after `event`, from the current ones.
    fn next(
        &mut self,
        event: &Event,
        status: SessionStatus,
        said: Option<&str>,
    ) -> (SessionStatus, Option<String>) {
        use SessionStatus::*;
        let new = match event {
            // Busy while it runs, like a turn; idle after, unless a turn goes on.
            Event::CompactionStarted(_) => Running,
            Event::CompactionFinished { .. } if self.compaction == Some(false) => Idle,
            _ => status_after(event, status, self.in_turn).unwrap_or(status),
        };
        // Words for a running session, from what it does now; `None`: no news.
        let doing = match event {
            Event::CompactionStarted(c) => {
                self.compaction = Some(c.in_turn);
                Some("Compacting the conversation".into())
            }
            Event::CompactionFinished { .. } => {
                self.compaction = None;
                self.waiting()
            }
            // The summary's progress: the words stay.
            Event::ReadProgress(_) | Event::BlockStart { .. } if self.compaction.is_some() => None,
            Event::TurnStarted { .. } => {
                self.in_turn = true;
                self.tool = None;
                self.files.clear();
                self.waiting()
            }
            Event::ReadProgress(p) if p.total > 0 => Some(format!(
                "Reading {} of {}",
                tokens(p.processed.min(p.total)),
                tokens(p.total)
            )),
            Event::ReadProgress(_) => self.waiting(),
            Event::BlockStart {
                kind: low_types::BlockKind::Thinking,
                ..
            }
            | Event::ThinkingDelta { .. } => Some("Thinking".into()),
            Event::BlockStart { .. } | Event::TextDelta { .. } | Event::ToolInputDelta { .. } => {
                Some("Writing".into())
            }
            Event::ToolStarted { title, .. } => {
                self.tool = Some(title.clone());
                tool_words(title)
            }
            Event::ToolOutput { .. } | Event::ApprovalDecided { allowed: true, .. } => {
                self.tool.as_deref().and_then(tool_words)
            }
            Event::ToolFinished { .. } => {
                self.tool = None;
                self.waiting()
            }
            Event::FileChanged { path, .. } => {
                if self.in_turn {
                    self.files.insert(path.clone());
                }
                None
            }
            Event::Notice { text, .. } => {
                if let Some(words) = step_limit_words(text) {
                    self.step_limit = Some(words);
                }
                None
            }
            _ => None,
        };
        let detail = match (new, event) {
            (Idle | Starting, _) => None,
            (NeedsApproval, Event::ApprovalRequested(r)) => clip(&r.title),
            (Asked, Event::AskRequested(a)) => clip(&a.question),
            (Failed | Finished, Event::TurnFinished { reason, .. }) => match reason {
                StopReason::Other { detail } if detail == "max_steps" => Some(
                    self.step_limit
                        .take()
                        .unwrap_or_else(|| STEP_LIMIT_WORDS.into()),
                ),
                StopReason::Other { detail } => clip(detail),
                StopReason::ContextOverflow => Some("the context window is full".into()),
                StopReason::Refusal { .. } => Some("the model declined".into()),
                _ => match self.files.len() {
                    0 => None,
                    1 => Some("1 file changed".into()),
                    n => Some(format!("{n} files changed")),
                },
            },
            (Running, _) if doing.is_some() => doing,
            // A session that just started running without saying what it does.
            (Running, _) if status != Running => self.waiting(),
            _ => said.map(str::to_string),
        };
        if let Event::TurnFinished { .. } = event {
            self.in_turn = false;
            self.tool = None;
            self.step_limit = None;
        }
        self.with_agents(event, new, detail)
    }

    /// The status and words once the sub-agents and the waiting approvals are counted: a
    /// request that waits keeps the row on it (another sub-agent's news does not hide it),
    /// and while sub-agents work the words say how many ("3 sub-agents working"), so the
    /// first of them to end does not say "Waiting for the model".
    fn with_agents(
        &mut self,
        event: &Event,
        new: SessionStatus,
        detail: Option<String>,
    ) -> (SessionStatus, Option<String>) {
        use SessionStatus::*;
        let was_live = self.live_agents();
        let was_asking = !self.asking.is_empty();
        match event {
            Event::TurnStarted { .. } | Event::TurnFinished { .. } => {
                self.agents.clear();
                self.asking.clear();
            }
            Event::Agent(node) => {
                if !node.status.is_live() {
                    // An ended sub-agent asks nothing any more.
                    self.asking.retain(|(_, call, _)| *call != node.call);
                }
                match self.agents.iter_mut().find(|n| n.call == node.call) {
                    Some(n) => *n = node.clone(),
                    None => self.agents.push(node.clone()),
                }
            }
            Event::ApprovalRequested(r) if r.agent.is_some() => {
                self.asking.push((r.id, r.call.id.clone(), r.title.clone()));
            }
            Event::ApprovalDecided { request, .. } => {
                self.asking.retain(|(id, _, _)| id != request);
            }
            _ => {}
        }
        if let Some((_, _, title)) = self.asking.first()
            && matches!(new, Running | NeedsApproval)
        {
            return (NeedsApproval, clip(title));
        }
        // The last sub-agent that asked ended without an answer: the others go on.
        let unasked =
            new == NeedsApproval && was_asking && !matches!(event, Event::ApprovalRequested(_));
        let new = if unasked { Running } else { new };
        if new != Running {
            return (new, detail);
        }
        let counts = self.counts();
        if counts.live() > 0 {
            return (new, counts.working_words().or(detail));
        }
        if unasked || (was_live > 0 && matches!(event, Event::Agent(_))) {
            // The last of them ended: the parent's model goes on.
            return (new, self.waiting());
        }
        (new, detail)
    }
}

/// Copy an engine's events to a frontend's receiver until either goes away.
fn pipe(mut from: mpsc::UnboundedReceiver<Event>, to: mpsc::UnboundedSender<Event>) {
    tokio::spawn(async move {
        while let Some(e) = from.recv().await {
            if to.send(e).is_err() {
                return;
            }
        }
    });
}

/// What stands between a session's handle and its engine: ops and attaches go through to
/// the engine, which may be shut down while nobody views the session (hibernation) and is
/// started again from its log when it is used. Frontends' event receivers stay open
/// across it and follow the new engine.
struct Front {
    host: std::sync::Weak<Inner>,
    id: SessionId,
    /// The engine, while it runs.
    real: Option<EngineHandle>,
    /// What each attach receives; they follow every engine of the session.
    subscribers: Vec<mpsc::UnboundedSender<Event>>,
    /// The mode and effort the session had when it hibernated, which its log does not keep.
    kept: Option<(low_types::PermissionMode, Option<low_types::ReasoningLevel>)>,
    /// The problem it had when it hibernated: when the engine that wakes has another (its
    /// folder is back), the frontends hear it.
    problem: Option<low_types::SessionProblem>,
}

impl Front {
    async fn run(
        mut self,
        mut ops: mpsc::UnboundedReceiver<Op>,
        mut attaches: mpsc::UnboundedReceiver<engine::AttachReply>,
        mut ctl: mpsc::UnboundedReceiver<FrontCtl>,
    ) {
        loop {
            tokio::select! {
                op = ops.recv() => match op {
                    None | Some(Op::Shutdown) => break,
                    // A hibernating engine reads the configuration when it wakes.
                    Some(Op::Reconfigure) if self.real.is_none() => {}
                    Some(op) => {
                        if self.wake().await
                            && let Some(real) = &self.real
                        {
                            real.send(op);
                        }
                    }
                },
                Some(reply) = attaches.recv() => {
                    if self.wake().await {
                        self.attach(reply).await;
                    }
                }
                c = ctl.recv() => match c {
                    Some(FrontCtl::Hibernate(done)) => {
                        let r = self.hibernate().await;
                        let _ = done.send(r);
                    }
                    Some(FrontCtl::Wake) => {
                        self.wake().await;
                    }
                    None => break,
                },
            }
        }
        if let Some(real) = self.real.take() {
            real.send(Op::Shutdown);
        }
        if let Some(inner) = self.host.upgrade() {
            inner.hibernating.lock().unwrap().remove(&self.id);
        }
    }

    async fn attach(&mut self, reply: engine::AttachReply) {
        let Some(real) = self.real.clone() else {
            return;
        };
        let Some((snapshot, rx)) = real.attach().await else {
            return;
        };
        let (tx, frx) = mpsc::unbounded_channel();
        pipe(rx, tx.clone());
        self.subscribers.retain(|s| !s.is_closed());
        self.subscribers.push(tx);
        let _ = reply.send((snapshot, frx));
    }

    /// Shut the engine down if the session is idle and its log can start it again; whether
    /// it hibernates now.
    async fn hibernate(&mut self) -> bool {
        let Some(real) = self.real.clone() else {
            return true;
        };
        let Some(inner) = self.host.upgrade() else {
            return false;
        };
        let host = Host { inner };
        let Some(log) = host.rebuildable_log(&self.id) else {
            return false;
        };
        let Some((snapshot, _rx)) = real.attach().await else {
            return false;
        };
        // A background command would die with the engine: a session with one running
        // stays awake until it ends.
        if snapshot.busy
            || !snapshot.pending.is_empty()
            || !snapshot.queued.is_empty()
            || snapshot
                .processes
                .iter()
                .any(low_types::ProcessNode::running)
        {
            return false;
        }
        self.kept = Some((snapshot.mode, snapshot.reasoning));
        self.problem = snapshot.problem.clone();
        real.send(Op::Shutdown);
        real.closed().await;
        // The engine's lock goes with it; the next engine takes its own.
        let lock = crate::session::lock::lock_path(&log);
        for _ in 0..100 {
            if !lock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.real = None;
        host.inner
            .hibernating
            .lock()
            .unwrap()
            .insert(self.id.clone());
        true
    }

    /// Start the engine again if it hibernates; whether it runs.
    async fn wake(&mut self) -> bool {
        if self.real.is_some() {
            return true;
        }
        let Some(inner) = self.host.upgrade() else {
            return false;
        };
        let host = Host { inner };
        let real = match host.wake_engine(&self.id).await {
            Ok(r) => r,
            Err(e) => {
                host.emit(AppEvent::Notice {
                    level: Level::Error,
                    text: format!("The session could not be resumed: {e}"),
                });
                return false;
            }
        };
        tracing::debug!("session {} wakes", self.id);
        let snapshot = real.attach().await.map(|(s, _)| s);
        let now = snapshot.as_ref().map(|s| (s.mode, s.reasoning));
        let problem = snapshot.and_then(|s| s.problem);
        let changed = problem != self.problem.take();
        self.subscribers.retain(|s| !s.is_closed());
        for s in &self.subscribers {
            if changed {
                let _ = s.send(Event::Problem(problem.clone()));
            }
            if let Some((_, rx)) = real.attach().await {
                pipe(rx, s.clone());
            }
        }
        if let (Some((mode, reasoning)), Some((now_mode, now_reasoning))) = (self.kept.take(), now)
        {
            if mode != now_mode {
                real.send(Op::SetMode { mode });
            }
            if reasoning != now_reasoning {
                real.send(Op::SetReasoning { level: reasoning });
            }
        }
        self.real = Some(real);
        host.inner.hibernating.lock().unwrap().remove(&self.id);
        true
    }
}

impl Host {
    pub fn start(cfg: HostConfig) -> (Host, mpsc::UnboundedReceiver<AppEvent>) {
        // The sessions it opens are open in the app, as another process sees it (an
        // embedded host leaves the process's own name).
        if let Some(program) = cfg.program {
            crate::session::lock::set_program(program);
        }
        let (tx, rx) = mpsc::unbounded_channel();
        let mut config_problem = None;
        let config = match config::load_user(&cfg.paths) {
            Ok(c) => c,
            Err(e) => {
                // The apps' error banner says so (`ConfigProblem`); clients that have
                // none still hear it as a notice. LOW runs on its defaults.
                let _ = tx.send(AppEvent::Notice {
                    level: Level::Error,
                    text: format!("{e}; using the default settings"),
                });
                let problem = config_problem_of(&cfg.paths, &e);
                let _ = tx.send(AppEvent::ConfigProblem {
                    problem: Some(problem.clone()),
                });
                config_problem = Some(problem);
                Config::default()
            }
        };
        let mut index = SessionIndex::open(&cfg.paths);
        let archive = Archive::load(&cfg.paths);
        let mut projects = Projects::load(&cfg.paths);
        projects.set_home(cfg.home.clone());
        if projects.discover(&cfg.paths, &mut index) > 0 {
            let _ = projects.save();
        }
        let _ = index.save();
        let keys = match cfg.key_store {
            Some(store) => Keys::with_store(&cfg.paths, Some(store)),
            None => Keys::new(&cfg.paths),
        };
        let low_memory = cfg.low_memory || config.app.low_memory == config::LowMemory::On;
        let hibernate_after = cfg.hibernate_after.unwrap_or(if low_memory {
            HIBERNATE_AFTER_LOW_MEMORY
        } else {
            HIBERNATE_AFTER
        });
        let shared = cfg
            .shared
            .unwrap_or_else(|| wiring::Shared::new(&cfg.paths, keys.clone()));
        let mut env = JobEnv {
            hub: cfg.hub,
            endpoints: cfg.endpoints,
            keys,
            machine: cfg.machine,
            local: None,
        };
        let config = Arc::new(Mutex::new(config));
        let source = config.clone();
        let read: crate::local_hub::ConfigSource = Arc::new(move || source.lock().unwrap().clone());
        let starter = cfg
            .starter
            .unwrap_or_else(|| Arc::new(ManagerStarter::new(cfg.paths.clone())));
        // An adopted hub reads its owner's configuration, which the owner keeps current
        // (`Standalone::reload`).
        let hub = cfg.local_hub.unwrap_or_else(|| {
            LocalHub::with_times(
                cfg.paths.clone(),
                read.clone(),
                starter,
                cfg.hub_times.unwrap_or_default(),
            )
        });
        hub.set_low_memory(low_memory);
        env.local = Some(hub.clone());
        // A server the process that re-executed this one started is ours to stop.
        if let Ok(id) = std::env::var("LOW_OWNED_SERVER")
            && !id.is_empty()
        {
            hub.adopt(&id);
        }
        let models_env = Arc::new(ModelsEnv {
            hub: hub.clone(),
            config: read,
            paths: cfg.paths.clone(),
            keys: env.keys.clone(),
            chatgpt: env.endpoints.chatgpt.clone(),
            targets: cfg.targets.clone(),
            free_mib: env.machine.as_ref().map(|m| m.free_mib),
            stopped: Mutex::new(BTreeSet::new()),
        });
        let jobs = Jobs::new(cfg.paths.clone(), env, tx.clone());
        let usage = Arc::new(crate::usage::Store::open(&cfg.paths));
        let files = cfg.files.unwrap_or_else(|| {
            crate::attach::Store::open(&cfg.paths, &config.lock().unwrap().attachments)
        });
        let host = Host {
            inner: Arc::new(Inner {
                paths: cfg.paths,
                auto_allowed: cfg.auto_allowed,
                targets: cfg.targets,
                config,
                projects: Mutex::new(projects),
                index: Mutex::new(index),
                archive: Mutex::new(archive),
                slots: Mutex::new(HashMap::new()),
                hub,
                models_env,
                forwarding: AtomicBool::new(false),
                models: Mutex::new(Default::default()),
                jobs,
                tx,
                hibernate_after,
                hibernating: Mutex::new(BTreeSet::new()),
                gating: AtomicBool::new(false),
                config_problem: Mutex::new(config_problem),
                shared,
                update_api: cfg.update_api,
                usage,
                files,
                prices_url: cfg.prices_url,
                allow_all: Mutex::new(HashMap::new()),
                on_reload: Mutex::new(Vec::new()),
            }),
        };
        host.forward_servers();
        host.forward_gates();
        host.forward_mcp();
        host.warm_sandbox();
        host.sweep_files_daily();
        (host, rx)
    }

    /// With `[sandbox]` on and no cached answer, run its check in the background, so the
    /// first session already knows whether auto mode is offered. Runs nothing otherwise.
    fn warm_sandbox(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let host = self.clone();
        rt.spawn(async move {
            let cfg = host.config();
            if !cfg.sandbox.enabled {
                return;
            }
            let before = crate::sandbox::status(&cfg, &host.inner.paths);
            crate::sandbox::ensure(&cfg, &host.inner.paths).await;
            let after = crate::sandbox::status(&cfg, &host.inner.paths);
            if after != before {
                host.emit(AppEvent::Sandbox(after));
            }
        });
    }

    /// Forward the MCP servers' changes as [`AppEvent::McpChanged`], from inside a tokio
    /// runtime.
    fn forward_mcp(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut events = self.inner.shared.mcp.subscribe();
        let tx = self.inner.tx.clone();
        rt.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match events.recv().await {
                    Ok(crate::mcp::McpEvent::Changed) | Err(RecvError::Lagged(_)) => {
                        if tx.send(AppEvent::McpChanged).is_err() {
                            return;
                        }
                    }
                    Err(RecvError::Closed) => return,
                }
            }
        });
    }

    /// A project's folder and whether it is trusted, for the MCP servers it adds.
    fn mcp_project(
        &self,
        project: Option<&ProjectId>,
    ) -> Result<Option<(PathBuf, bool)>, HostError> {
        match project {
            None => Ok(None),
            Some(id) => {
                let p = self.project(id).ok_or(HostError::UnknownProject)?;
                Ok(Some((p.path, p.trusted)))
            }
        }
    }

    /// The MCP servers config.toml names, and `project`'s when given, as Settings › MCP
    /// servers lists them. Starts nothing.
    pub fn mcp_servers(
        &self,
        project: Option<&ProjectId>,
    ) -> Result<Vec<low_types::McpServerInfo>, HostError> {
        let project = self.mcp_project(project)?;
        let project = project.as_ref().map(|(p, t)| (p.as_path(), *t));
        Ok(self.inner.shared.mcp.servers(&self.config(), project))
    }

    /// Start an MCP server if needed and list its tools again.
    pub async fn mcp_refresh(
        &self,
        name: &str,
        project: Option<&ProjectId>,
    ) -> Result<low_types::McpServerInfo, HostError> {
        let project = self.mcp_project(project)?;
        let project = project.as_ref().map(|(p, t)| (p.as_path(), *t));
        self.inner
            .shared
            .mcp
            .refresh(&self.config(), project, name)
            .await
            .map_err(HostError::Invalid)
    }

    /// Save an MCP server's key (`Some`) or remove it (`None`).
    pub fn mcp_set_key(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        key: Option<&str>,
    ) -> Result<(), HostError> {
        let project = self.mcp_project(project)?;
        let project = project.as_ref().map(|(p, t)| (p.as_path(), *t));
        self.inner
            .shared
            .mcp
            .set_key(&self.config(), project, name, key)?;
        Ok(())
    }

    /// Settings › MCP servers' Enabled toggle: config.toml for a server it names (read
    /// again here), the project's `.low/settings.local.toml` for one of `project`'s, so no
    /// config.toml entry shadows it ([`crate::mcp::Manager::set_enabled`]).
    pub fn mcp_set_enabled(
        &self,
        name: &str,
        project: Option<&ProjectId>,
        on: bool,
    ) -> Result<(), HostError> {
        let project = self.mcp_project(project)?;
        let wrote_config = self
            .inner
            .shared
            .mcp
            .set_enabled(
                &self.config(),
                project.as_ref().map(|(p, _)| p.as_path()),
                name,
                on,
            )
            .map_err(HostError::Invalid)?;
        if wrote_config {
            self.reload_config()
                .map_err(|e| HostError::Invalid(e.to_string()))?;
        }
        Ok(())
    }

    /// The flag that says whether Allow everything is confirmed in the project at `folder`,
    /// shared with its engines; read from `acks.toml` the first time.
    fn allow_all_flag(&self, folder: &Path) -> crate::acks::Acked {
        let mut flags = self.inner.allow_all.lock().unwrap();
        flags
            .entry(folder.to_path_buf())
            .or_insert_with(|| crate::acks::Acked::of(&self.inner.paths, folder))
            .clone()
    }

    /// What the "Allow everything in <project>?" dialog says (`permissions.allow_all_info`,
    /// ui-spec 6.15): whether the project has its confirmation already, whether commands
    /// run inside the OS sandbox, and the `ask` and `deny` rules in force there (config.toml's
    /// and, for a trusted project, its own). Runs nothing.
    pub fn allow_all_info(
        &self,
        project: &ProjectId,
    ) -> Result<low_types::AllowAllInfo, HostError> {
        let project = self.project(project).ok_or(HostError::UnknownProject)?;
        let sandbox = self.sandbox_status();
        let (config, _) = wiring::session_config(
            &self.config(),
            &self.inner.paths,
            &project.path,
            Some(project.trusted),
        )
        .map_err(|e| HostError::Invalid(format!("{e:#}")))?;
        Ok(low_types::AllowAllInfo {
            acked: self.allow_all_flag(&project.path).get(),
            sandbox: sandbox.enabled && sandbox.state == low_types::SandboxState::Verified,
            network: sandbox.network,
            ask_rules: config.permissions.ask,
            deny_rules: config.permissions.deny,
        })
    }

    /// The user confirmed "Allow everything" in `project` (`permissions.ack_allow_all`):
    /// keep it in `acks.toml`, and let its sessions, open ones included, choose the mode.
    /// It chooses nothing by itself.
    pub fn ack_allow_all(&self, project: &ProjectId) -> Result<(), HostError> {
        let project = self.project(project).ok_or(HostError::UnknownProject)?;
        crate::acks::Acks::load(&self.inner.paths).ack(&project.path)?;
        self.allow_all_flag(&project.path).set(true);
        Ok(())
    }

    /// "Forget confirmations" (Settings › Permissions, `permissions.forget_acks`): every
    /// project asks again before Allow everything. A session in the mode now stays in it.
    pub fn forget_acks(&self) -> Result<(), HostError> {
        crate::acks::Acks::load(&self.inner.paths).forget_all()?;
        for flag in self.inner.allow_all.lock().unwrap().values() {
            flag.set(false);
        }
        Ok(())
    }

    /// How many projects have their Allow everything confirmation, for "Forget
    /// confirmations" (`permissions.acks`). Runs nothing.
    pub fn acks_count(&self) -> u32 {
        crate::acks::Acks::load(&self.inner.paths).folders().count() as u32
    }

    /// How the open session `id` runs its commands: with the sandbox it was opened with,
    /// which a change in Settings does not alter ([`crate::sandbox::session_report`]).
    /// `None` for a session this process does not run. Runs nothing.
    pub fn session_sandbox(&self, id: &SessionId) -> Option<low_types::SessionSandbox> {
        crate::sandbox::session_report(&id.0)
    }

    /// The OS sandbox's status as last checked. Runs nothing.
    pub fn sandbox_status(&self) -> low_types::SandboxStatus {
        crate::sandbox::status(&self.config(), &self.inner.paths)
    }

    /// Check the OS sandbox again; [`AppEvent::Sandbox`] tells every window.
    pub async fn sandbox_check(&self) -> low_types::SandboxStatus {
        let status = crate::sandbox::check(&self.config(), &self.inner.paths).await;
        self.emit(AppEvent::Sandbox(status.clone()));
        status
    }

    /// Whether there is a releases address to check ([`HostConfig::update_api`] or
    /// [`crate::update::RELEASES_API`]). Without one, "Check for updates" stays disabled.
    pub fn has_releases(&self) -> bool {
        self.inner.update_api.is_some() || crate::update::RELEASES_API.is_some()
    }

    /// Ask LOW's releases page for the latest version: one request, only when called.
    /// Without a releases address, only the current version. A newer release is
    /// remembered for [`JobSpec::Update`], and `install` says whether LOW can update
    /// this installation itself ([`crate::update::how`]).
    ///
    /// `LOW_API_BASE` and `LOW_RELEASES_BASE` point it at another releases page (https,
    /// or http to this computer), and `LOW_UPDATE_AS=<version>` makes the check answer as
    /// if this LOW were that version, so the apps offer Update (to try updating by hand);
    /// `hello` still says the real version.
    pub async fn check_updates(&self) -> Result<low_types::UpdateInfo, HostError> {
        use crate::update;
        let mut source = update::Source::from_process();
        if let Some(api) = &self.inner.update_api {
            source.api = api.clone();
        }
        let current = update::current();
        let compare_as = std::env::var("LOW_UPDATE_AS")
            .ok()
            .map(|v| v.trim().trim_start_matches(['v', 'V']).to_string())
            .filter(|v| update::is_version(v))
            .unwrap_or_else(|| current.to_string());
        // No version and no OS in what it sends.
        let client =
            update::fetch::check_client().map_err(|e| HostError::Io(std::io::Error::other(e)))?;
        let api = Some(source.api.as_str()).filter(|a| !a.is_empty());
        match update::latest(&client, api, &compare_as).await {
            Ok(checked) => {
                let mut info = checked.info;
                // As the check compared: the apps then say "LOW X is available".
                info.current = compare_as.clone();
                let latest = info.latest.clone().unwrap_or_default();
                if update::newer(&latest, &compare_as) {
                    info.install = Some(update::how());
                    update::State::global().set_found(Some(update::Release {
                        version: latest,
                        tag: checked.tag,
                        source,
                    }));
                } else {
                    info.latest = Some(compare_as.clone());
                    update::State::global().set_found(None);
                }
                Ok(info)
            }
            Err(update::UpdateError::NoAddress) => Ok(low_types::UpdateInfo {
                current: current.to_string(),
                ..Default::default()
            }),
            Err(e) => Err(HostError::Io(std::io::Error::other(e.to_string()))),
        }
    }

    /// The version a finished [`JobSpec::Update`] got ready, to run once LOW restarts.
    /// `None` while no update is ready.
    pub fn update_ready(&self) -> Option<String> {
        crate::update::State::global().ready()
    }

    /// "Restart now": the app quits next, and the update is put in place on the way out
    /// before LOW opens again. Fails when no update is ready.
    pub fn restart_after_update(&self) -> Result<(), HostError> {
        if crate::update::State::global().ask_restart() {
            Ok(())
        } else {
            Err(HostError::Invalid("no update is ready".into()))
        }
    }

    /// How the update put in place before this LOW started went, once: the first caller
    /// gets it, later ones `None`. A note older than a day is dropped.
    pub fn take_update_result(&self) -> Option<low_types::UpdateResult> {
        crate::update::take_result(&self.inner.paths.state)
    }

    /// Forward the gates' changes, once, from inside a tokio runtime: each change of who
    /// has a local model or waits for it as [`AppEvent::Queue`], and the sessions that
    /// wait as [`SessionStatus::Queued`].
    fn forward_gates(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.inner.gating.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut changes = self.inner.hub.subscribe_gates();
        let host = Arc::downgrade(&self.inner);
        rt.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            // Per model: what was last said of it.
            let mut sent: HashMap<String, (Option<SessionId>, Vec<SessionId>)> = HashMap::new();
            loop {
                let model = match changes.recv().await {
                    Ok(m) => m,
                    Err(RecvError::Lagged(_)) => continue,
                    Err(RecvError::Closed) => return,
                };
                let Some(inner) = host.upgrade() else { return };
                Host { inner }.gate_changed(&model, &mut sent);
            }
        });
    }

    /// `model`'s gate changed: say who has it now and who waits (when that is news), and
    /// mark the sessions that wait for it as queued, and those that no longer do as
    /// running again. Reads the gate as it is now, so a late change says nothing stale.
    fn gate_changed(
        &self,
        model: &str,
        sent: &mut HashMap<String, (Option<SessionId>, Vec<SessionId>)>,
    ) {
        let view = self.inner.hub.gate_view(model);
        // A bench holds the model too; only sessions are named.
        let session = |u: &SessionId| !u.0.starts_with("bench:");
        let holder = view.holder.clone().filter(session);
        let waiting: Vec<SessionId> = view
            .waiting
            .iter()
            .filter(|u| session(u))
            .cloned()
            .collect();
        let now = (holder.clone(), waiting.clone());
        if sent.get(model) != Some(&now) {
            sent.insert(model.to_string(), now);
            self.emit(AppEvent::Queue {
                model: model.to_string(),
                holder,
                waiting: waiting.clone(),
            });
        }
        let mut changed = Vec::new();
        {
            let mut slots = self.inner.slots.lock().unwrap();
            for (id, slot) in slots.iter_mut() {
                if slot.models.local().as_deref() != Some(model) {
                    continue;
                }
                let queued = waiting.contains(id);
                if queued == slot.queued {
                    continue;
                }
                slot.queued = queued;
                let next = if queued && slot.status.is_active() {
                    Some((SessionStatus::Queued, Some(format!("Queued for {model}"))))
                } else if !queued && slot.status == SessionStatus::Queued {
                    Some((SessionStatus::Running, Some("Waiting for the model".into())))
                } else {
                    None
                };
                if let Some((status, detail)) = next {
                    slot.status = status;
                    slot.detail = detail.clone();
                    changed.push((id.clone(), status, detail, slot.agents));
                }
            }
        }
        for (id, status, detail, agents) in changed {
            self.emit(AppEvent::Status {
                agents,
                id,
                status,
                detail,
            });
        }
    }

    /// The local models hub: what starts, stops and tracks the local models' servers.
    pub fn local_hub(&self) -> &Arc<LocalHub> {
        &self.inner.hub
    }

    /// Forward the hub's events as [`AppEvent::Server`], once, from inside a tokio runtime:
    /// each state change of a model's server, `loading` at most twice a second.
    fn forward_servers(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.inner.forwarding.swap(true, Ordering::SeqCst) {
            return;
        }
        let mut events = self.inner.hub.subscribe();
        let hub = Arc::downgrade(&self.inner.hub);
        let tx = self.inner.tx.clone();
        rt.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            use tokio::time::Instant;
            const EVERY: Duration = Duration::from_millis(500);
            // Per model: the state last sent and when, and whether a newer one waits.
            let mut sent: HashMap<String, (LocalState, Instant)> = HashMap::new();
            let mut waiting: BTreeSet<String> = BTreeSet::new();
            loop {
                let due = waiting
                    .iter()
                    .filter_map(|m| sent.get(m).map(|(_, at)| *at + EVERY))
                    .min();
                let model = tokio::select! {
                    ev = events.recv() => match ev {
                        Ok(ev) => ev.model,
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => return,
                    },
                    _ = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                        match waiting.iter().find(|m| sent.get(*m).is_some_and(|(_, at)| *at + EVERY <= Instant::now())) {
                            Some(m) => m.clone(),
                            None => continue,
                        }
                    }
                };
                let Some(hub) = hub.upgrade() else { return };
                let state = hub.state(&model);
                drop(hub);
                let now = Instant::now();
                match sent.get(&model) {
                    Some((last, _)) if *last == state => {
                        waiting.remove(&model);
                        continue;
                    }
                    Some((LocalState::Loading { .. }, at))
                        if matches!(state, LocalState::Loading { .. }) && now < *at + EVERY =>
                    {
                        waiting.insert(model);
                        continue;
                    }
                    _ => {}
                }
                waiting.remove(&model);
                sent.insert(model.clone(), (state.clone(), now));
                if tx.send(AppEvent::Server { model, state }).is_err() {
                    return;
                }
            }
        });
    }

    fn emit(&self, e: AppEvent) {
        let _ = self.inner.tx.send(e);
    }

    /// The usage history's reader (`host_usage.rs`).
    pub fn usage_store(&self) -> Arc<crate::usage::Store> {
        self.inner.usage.clone()
    }

    /// The attached files' store (plan-attachments 4.3), shared by every session.
    pub fn files(&self) -> Arc<crate::attach::Store> {
        self.inner.files.clone()
    }

    /// What the store holds, and how much of it no session log names (`attach.usage`).
    pub fn files_usage(&self) -> crate::attach::StoreUsage {
        let live = crate::attach::live_blobs(&self.inner.paths);
        self.inner.files.usage(&live)
    }

    /// Remove the stored files no session log names that are older than `keep_days`
    /// (`attach.sweep`, and once a day by itself).
    pub fn sweep_files(&self) -> crate::attach::Swept {
        let live = crate::attach::live_blobs(&self.inner.paths);
        let swept = self.inner.files.sweep(&live);
        let _ = std::fs::write(self.inner.paths.files_dir().join(SWEPT_MARK), b"");
        swept
    }

    /// What `model` (`provider/model`) takes of attached files, and its window when LOW
    /// knows it, for `attach.plan` before a session is open: from the configuration and
    /// what LOW knows of each provider, with no network and no server started. The session
    /// learns more once it opens (the provider's model list), and plans again at send.
    pub fn model_inputs(&self, model: &str) -> (low_types::InputLimits, Option<u32>) {
        use crate::config::ProviderType;
        use low_providers::openai_chat::{self, Dialect};
        use low_providers::responses::{BODY_LIMIT, PLAN_IMAGE_MAX_BYTES, TEXT_ROOM};
        // Tests and the mock model: their own providers.
        if let Some(f) = &self.inner.targets {
            let req = ModelRequest {
                model: Some(model.to_string()),
                ..Default::default()
            };
            if let Ok(t) = f(&req) {
                return (t.provider.input_limits(&t.model, None), Some(t.window));
            }
        }
        let Ok(r) = model.parse::<low_types::ModelRef>() else {
            return (low_types::InputLimits::text_only(), None);
        };
        let cfg = self.config();
        let entry = cfg
            .providers
            .get(&r.provider)
            .and_then(|p| p.models.iter().find(|m| m.id == r.model));
        // What the configuration says of the model, as the engine applies it.
        let caps = entry
            .filter(|e| e.vision.is_some() || e.pdf.is_some())
            .map(|e| {
                let vision = e.vision.unwrap_or(false);
                low_types::Capabilities {
                    vision,
                    pdf: e.pdf.unwrap_or(vision),
                    ..Default::default()
                }
            });
        let mut window = entry.and_then(|e| e.context_window);
        let limits = match crate::settings::provider_kind(&cfg, &r.provider) {
            _ if r.provider == "local" => {
                let local = cfg.local_model(&r.model);
                let caps = low_types::Capabilities {
                    vision: local.is_some_and(|m| m.mmproj.is_some()),
                    ..Default::default()
                };
                openai_chat::input_limits(Dialect::LlamaServer, &r.model, Some(&caps))
            }
            ProviderType::Anthropic => {
                let known = low_providers::anthropic::models()
                    .into_iter()
                    .find(|m| m.id == r.model);
                window = window.or(known.as_ref().map(|m| m.context_window));
                low_providers::anthropic::input_limits(&r.model, caps.as_ref())
            }
            ProviderType::Chatgpt => {
                // The plan route (plan-attachments 4.2): images at 1,568 px and 250 KB,
                // and a request's body within its limit.
                let mut l = openai_chat::input_limits(Dialect::OpenAi, &r.model, caps.as_ref());
                l.route = low_types::Route::ChatgptPlan;
                l.vision = caps.as_ref().is_none_or(|c| c.vision);
                l.pdf = l.vision;
                l.image_edge = 1_568;
                l.image_max_bytes = PLAN_IMAGE_MAX_BYTES;
                l.image_tokens = low_types::ImageTokens::Patch {
                    px: 32,
                    max_tokens: 3_000,
                    times_1000: 1_200,
                };
                l.pdf_detail = true;
                l.files_room = Some(BODY_LIMIT.saturating_sub(TEXT_ROOM));
                l
            }
            ProviderType::Openai => {
                openai_chat::input_limits(Dialect::OpenAi, &r.model, caps.as_ref())
            }
            ProviderType::LlamaServer => {
                openai_chat::input_limits(Dialect::LlamaServer, &r.model, caps.as_ref())
            }
            ProviderType::Openrouter => {
                openai_chat::input_limits(Dialect::OpenRouter, &r.model, caps.as_ref())
            }
            ProviderType::Venice => {
                openai_chat::input_limits(Dialect::Venice, &r.model, caps.as_ref())
            }
            ProviderType::Ollama => {
                openai_chat::input_limits(Dialect::Ollama, &r.model, caps.as_ref())
            }
            ProviderType::OpenaiCompatible => {
                openai_chat::input_limits(Dialect::Generic, &r.model, caps.as_ref())
            }
        };
        (limits, window)
    }

    /// Whether no session is working now.
    fn sessions_idle(&self) -> bool {
        !self
            .inner
            .slots
            .lock()
            .unwrap()
            .values()
            .any(|s| s.status.is_active())
    }

    /// The daily sweep of unused files (plan-attachments 4.4): at most once a day, off the
    /// request path, after the host has been idle for a minute; never with `keep_days = 0`.
    fn sweep_files_daily(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.inner.files.config().keep_days == 0 {
            return;
        }
        let host = Arc::downgrade(&self.inner);
        rt.spawn(async move {
            let mut idle_since: Option<std::time::Instant> = None;
            loop {
                tokio::time::sleep(SWEEP_CHECK).await;
                let Some(inner) = host.upgrade() else { return };
                let h = Host { inner };
                if !h.sessions_idle() {
                    idle_since = None;
                    continue;
                }
                let since = *idle_since.get_or_insert_with(std::time::Instant::now);
                if since.elapsed() < SWEEP_IDLE {
                    continue;
                }
                let mark = h.inner.paths.files_dir().join(SWEPT_MARK);
                let due = std::fs::metadata(&mark)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .is_none_or(|age| age >= SWEEP_EVERY);
                if due && h.inner.files.root().is_dir() {
                    let swept = tokio::task::spawn_blocking(move || h.sweep_files()).await;
                    if let Ok(s) = swept
                        && s.removed > 0
                    {
                        tracing::debug!("swept {} unused files ({} bytes)", s.removed, s.bytes);
                    }
                }
            }
        });
    }

    /// The prices address a test gave ([`HostConfig::prices_url`]).
    pub(crate) fn prices_url(&self) -> Option<String> {
        self.inner.prices_url.clone()
    }

    pub fn paths(&self) -> &Paths {
        &self.inner.paths
    }

    pub fn config(&self) -> Config {
        self.inner.config.lock().unwrap().clone()
    }

    /// Re-read config.toml (after setup or settings changed it). When it does not read,
    /// the config read before stays, and [`AppEvent::ConfigProblem`] says why (after every
    /// such reload); once it reads again, an `AppEvent::ConfigProblem` without a problem
    /// says that.
    pub fn reload_config(&self) -> Result<(), config::ConfigError> {
        let read = config::load_user(&self.inner.paths);
        let problem = read
            .as_ref()
            .err()
            .map(|e| config_problem_of(&self.inner.paths, e));
        let tell = {
            let mut held = self.inner.config_problem.lock().unwrap();
            let tell = problem.is_some() || held.is_some();
            *held = problem.clone();
            tell
        };
        let read = read.inspect(|c| *self.inner.config.lock().unwrap() = c.clone());
        if tell {
            self.emit(AppEvent::ConfigProblem { problem });
        }
        let config = read?;
        // Open sessions read it too, each key as its class says (plan-tui-settings 2.8);
        // a hibernating one reads it when it wakes.
        let engines: Vec<EngineHandle> = {
            let hibernating = self.inner.hibernating.lock().unwrap();
            let slots = self.inner.slots.lock().unwrap();
            slots
                .iter()
                .filter(|(id, _)| !hibernating.contains(*id))
                .map(|(_, s)| s.engine.clone())
                .collect()
        };
        for engine in engines {
            engine.send(Op::Reconfigure);
        }
        let hooks = self.inner.on_reload.lock().unwrap().clone();
        for hook in hooks {
            hook(&config);
        }
        Ok(())
    }

    /// Call `hook` with the configuration each time [`Host::reload_config`] reads it: an
    /// embedder's own sessions and model source follow it (`low`'s, [`Embedded`]).
    pub fn on_reload(&self, hook: impl Fn(&Config) + Send + Sync + 'static) {
        self.inner.on_reload.lock().unwrap().push(Arc::new(hook));
    }

    /// The projects, pinned first, then the most recently opened. `trust.toml` is read
    /// again when it changed (an answer given in a terminal `low`), and each folder is
    /// looked at for being there.
    pub fn projects(&self) -> Vec<Project> {
        let mut ps = self.inner.projects.lock().unwrap();
        ps.refresh();
        ps.list()
    }

    pub fn project(&self, id: &ProjectId) -> Option<Project> {
        let mut ps = self.inner.projects.lock().unwrap();
        ps.refresh();
        ps.get(id).cloned()
    }

    pub fn add_project(&self, path: &Path) -> std::io::Result<Project> {
        let p = {
            let mut ps = self.inner.projects.lock().unwrap();
            let p = ps.add(path)?;
            ps.save()?;
            p
        };
        self.emit(AppEvent::ProjectsChanged);
        Ok(p)
    }

    /// The kind of very broad folder `path` is (the home folder, `/`, the top-level
    /// Desktop, ...), unless the user chose "Work here" in it: a new chat there asks first.
    pub fn broad(&self, path: &Path) -> Option<low_types::Broad> {
        let mut ps = self.inner.projects.lock().unwrap();
        ps.refresh();
        ps.broad(path)
    }

    pub fn remove_project(&self, id: &ProjectId) {
        let removed = {
            let mut ps = self.inner.projects.lock().unwrap();
            let r = ps.remove(id);
            let _ = ps.save();
            r
        };
        if removed {
            self.emit(AppEvent::ProjectsChanged);
        }
    }

    /// Rename, pin or trust a project (fields left out stay as they are) and return it as it
    /// is now. Sends [`AppEvent::ProjectsChanged`] when anything changed.
    pub fn set_project_flags(
        &self,
        id: &ProjectId,
        flags: ProjectFlags,
    ) -> Result<Project, HostError> {
        let (project, changed) = {
            let mut ps = self.inner.projects.lock().unwrap();
            let (p, changed) = ps.update(id, &flags).ok_or(HostError::UnknownProject)?;
            if changed {
                ps.save()?;
            }
            (p, changed)
        };
        if changed {
            self.emit(AppEvent::ProjectsChanged);
        }
        Ok(project)
    }

    /// "Locate…": the project's folder moved (or is gone and the user found it) to `path`.
    /// The project keeps its id, pin, name and trust answer, and its saved sessions move
    /// with it, archived ones still archived. Refused while one of its sessions is open
    /// here or in another process. Sends [`AppEvent::ProjectsChanged`] and
    /// [`AppEvent::SessionsChanged`].
    pub async fn relocate_project(
        &self,
        id: &ProjectId,
        path: &Path,
    ) -> Result<Project, HostError> {
        {
            let ps = self.inner.projects.lock().unwrap();
            match ps.check_relocate(id, path) {
                Ok(Some(_)) => {}
                Ok(None) => return ps.get(id).cloned().ok_or(HostError::UnknownProject),
                Err(_) if ps.get(id).is_none() => return Err(HostError::UnknownProject),
                Err(e) => return Err(relocate_error(path, e)),
            }
        }
        // Its open sessions stop their engines, as when they hibernate, so their logs can
        // move; they start again in the new folder.
        let fronts: Vec<mpsc::UnboundedSender<FrontCtl>> = self
            .inner
            .slots
            .lock()
            .unwrap()
            .values()
            .filter(|s| &s.project == id)
            .map(|s| s.front.clone())
            .collect();
        let mut stopped = Vec::new();
        let mut busy = false;
        for front in fronts {
            let (tx, rx) = oneshot::channel();
            if front.send(FrontCtl::Hibernate(tx)).is_ok() {
                if rx.await == Ok(true) {
                    stopped.push(front);
                } else {
                    busy = true;
                }
            }
        }
        let moved = if busy {
            Err(HostError::Invalid(
                "a session of the project is working; move it once the session is idle".into(),
            ))
        } else {
            self.move_project(id, path)
        };
        for front in stopped {
            let _ = front.send(FrontCtl::Wake);
        }
        let project = moved?;
        self.emit(AppEvent::ProjectsChanged);
        self.emit(AppEvent::SessionsChanged {
            project: id.clone(),
        });
        Ok(project)
    }

    /// [`Host::relocate_project`] once no engine of the project runs.
    fn move_project(&self, id: &ProjectId, path: &Path) -> Result<Project, HostError> {
        let mut ps = self.inner.projects.lock().unwrap();
        let before = ps.get(id).cloned().ok_or(HostError::UnknownProject)?;
        let to = match ps.check_relocate(id, path) {
            Ok(Some(to)) => to,
            Ok(None) => return Ok(before),
            Err(e) => return Err(relocate_error(path, e)),
        };
        let (old_key, new_key) = (engine::project_key(&before.path), engine::project_key(&to));
        let sessions = self.inner.paths.sessions_dir();
        move_sessions(&sessions.join(&old_key), &sessions.join(&new_key))?;
        let (project, _) = ps.relocate(id, to).ok_or(HostError::UnknownProject)?;
        ps.save()?;
        let mut archive = self.inner.archive.lock().unwrap();
        if archive.rekey(&old_key, &new_key) {
            archive.save()?;
        }
        let mut idx = self.inner.index.lock().unwrap();
        // The old folder's entries go; the new one's are read.
        idx.project(&sessions.join(&old_key));
        idx.project(&sessions.join(&new_key));
        let _ = idx.save();
        Ok(project)
    }

    fn sessions_dir_of(&self, project: &Project) -> PathBuf {
        self.inner
            .paths
            .sessions_dir()
            .join(engine::project_key(&project.path))
    }

    fn log_path(&self, project: &Project, id: &SessionId) -> PathBuf {
        self.sessions_dir_of(project)
            .join(format!("{}.jsonl", id.0))
    }

    /// Saved sessions of a project, newest first, without the archived ones.
    pub fn sessions(&self, project: &ProjectId) -> Vec<SessionMeta> {
        self.list_sessions(project, false)
    }

    /// The archived sessions of a project, newest first.
    pub fn sessions_archived(&self, project: &ProjectId) -> Vec<SessionMeta> {
        self.list_sessions(project, true)
    }

    fn list_sessions(&self, project: &ProjectId, archived: bool) -> Vec<SessionMeta> {
        let Some(p) = self.project(project) else {
            return Vec::new();
        };
        let dir = self.sessions_dir_of(&p);
        let list = {
            let mut idx = self.inner.index.lock().unwrap();
            let list = idx.project(&dir);
            let _ = idx.save();
            list
        };
        let key = engine::project_key(&p.path);
        let archive = self.inner.archive.lock().unwrap();
        list.into_iter()
            .filter(|m| archive.contains(&key, &m.id) == archived)
            .collect()
    }

    /// Archive a saved session (it leaves [`Host::sessions`] for
    /// [`Host::sessions_archived`]; its log stays as it is) or bring it back. Sends
    /// [`AppEvent::SessionsChanged`] when that changed anything.
    pub fn archive_session(
        &self,
        project: &ProjectId,
        id: &SessionId,
        archived: bool,
    ) -> Result<(), HostError> {
        let p = self.project(project).ok_or(HostError::UnknownProject)?;
        if !self.log_path(&p, id).is_file() {
            return Err(HostError::UnknownSession);
        }
        let changed = {
            let mut archive = self.inner.archive.lock().unwrap();
            let changed = archive.set(&engine::project_key(&p.path), id, archived);
            if changed {
                archive.save()?;
            }
            changed
        };
        if changed {
            self.emit(AppEvent::SessionsChanged {
                project: project.clone(),
            });
        }
        Ok(())
    }

    /// Rename a saved session, open or not; the title is kept on one line. An open
    /// session's engine writes it to the log (its first message then no longer names it);
    /// a closed one's log gets it here. Lists show it at once. Sends [`AppEvent::Titled`]
    /// and [`AppEvent::SessionsChanged`].
    pub fn rename_session(
        &self,
        project: &ProjectId,
        id: &SessionId,
        title: &str,
    ) -> Result<(), HostError> {
        let title = clean_title(title);
        if title.is_empty() {
            return Err(HostError::Invalid("a session title cannot be empty".into()));
        }
        let p = self.project(project).ok_or(HostError::UnknownProject)?;
        let log = self.log_path(&p, id);
        let open = self
            .inner
            .slots
            .lock()
            .unwrap()
            .get(id)
            .filter(|s| &s.project == project)
            .map(|s| s.engine.clone());
        match open {
            Some(engine) => engine.send(low_types::Op::SetTitle {
                title: title.clone(),
            }),
            None => append_title(&log, &title)?,
        }
        self.inner.index.lock().unwrap().set_title(&log, &title);
        self.emit(AppEvent::Titled {
            id: id.clone(),
            title,
        });
        self.emit(AppEvent::SessionsChanged {
            project: project.clone(),
        });
        Ok(())
    }

    pub fn status(&self, id: &SessionId) -> SessionStatus {
        self.inner
            .slots
            .lock()
            .unwrap()
            .get(id)
            .map(|s| s.status)
            .unwrap_or_default()
    }

    /// The words that go with an open session's status, as last sent in
    /// [`AppEvent::Status`].
    pub fn detail(&self, id: &SessionId) -> Option<String> {
        self.inner
            .slots
            .lock()
            .unwrap()
            .get(id)
            .and_then(|s| s.detail.clone())
    }

    /// The user has seen the session: [`SessionStatus::Finished`] goes back to `Idle`, sent
    /// as [`AppEvent::Status`]. Other statuses, and sessions that are not open, stay.
    pub fn mark_seen(&self, id: &SessionId) {
        let cleared = match self.inner.slots.lock().unwrap().get_mut(id) {
            Some(slot) if slot.status == SessionStatus::Finished => {
                slot.status = SessionStatus::Idle;
                slot.detail = None;
                true
            }
            _ => false,
        };
        if cleared {
            self.emit(AppEvent::Status {
                agents: 0,
                id: id.clone(),
                status: SessionStatus::Idle,
                detail: None,
            });
        }
    }

    /// Whether anyone looks at a session now: the app shows it, or a client is attached.
    /// A session nobody views that stays idle for [`HostConfig::hibernate_after`] has its
    /// engine shut down, and resumes when it is viewed again (or sent anything).
    pub fn set_viewed(&self, id: &SessionId, viewed: bool) {
        let wake = {
            let mut slots = self.inner.slots.lock().unwrap();
            let Some(slot) = slots.get_mut(id) else {
                return;
            };
            slot.viewed = viewed;
            slot.idle_generation += 1;
            viewed.then(|| slot.front.clone())
        };
        match wake {
            Some(front) => {
                let _ = front.send(FrontCtl::Wake);
            }
            None => self.arm_hibernation(id),
        }
    }

    /// How long a session nobody views stays ready while idle ([`HostConfig::hibernate_after`]).
    pub fn hibernate_after(&self) -> Duration {
        self.inner.hibernate_after
    }

    /// Whether a session's engine is shut down while nobody views it.
    pub fn is_hibernating(&self, id: &SessionId) -> bool {
        self.inner.hibernating.lock().unwrap().contains(id)
    }

    /// The profiles a session can run with: the one built-in, then the user's
    /// (`profiles.list`).
    pub fn profiles(&self) -> Vec<low_types::ProfileInfo> {
        crate::profiles::load(&self.inner.paths)
            .into_iter()
            .map(|p| p.info)
            .collect()
    }

    /// `[profiles] default`: the profile a new session starts with unless one is chosen;
    /// an earlier version's built-in id is the built-in's.
    pub fn default_profile(&self) -> String {
        crate::profiles::canonical(&self.config().profiles.default).to_string()
    }

    /// The skills a session in `project` would offer, sorted by name, without those
    /// `[skills] disabled` names: the user's, and a trusted project's `.low/skills`.
    /// Without a project, the user's only (`skills.list`).
    pub fn skills(&self, project: Option<&ProjectId>) -> Vec<low_types::SkillInfo> {
        let (cwd, trusted) = match project.and_then(|id| self.project(id)) {
            Some(p) => (p.path, p.trusted),
            None => (PathBuf::new(), false),
        };
        let found = crate::skills::discover(&self.inner.paths, &cwd, trusted);
        crate::skills::enabled(found, &self.config().skills.disabled)
            .into_iter()
            .map(|s| s.info)
            .collect()
    }

    /// Fork saved session `id` of `project` after item `at` (all of it when `None`): the
    /// new session's listing (`sessions.fork`). HOST builds [`crate::fork::fork`]; until
    /// then it fails as unsupported.
    pub fn fork(
        &self,
        project: &ProjectId,
        id: &SessionId,
        at: Option<low_types::ItemId>,
    ) -> Result<SessionMeta, HostError> {
        self.project(project).ok_or(HostError::UnknownProject)?;
        let meta = crate::fork::fork(&self.inner.paths, project, id, at)?;
        self.emit(AppEvent::SessionsChanged {
            project: project.clone(),
        });
        Ok(meta)
    }

    /// A new scratch folder under `<data>/scratch/`, added as a trusted project flagged
    /// `scratch` (`projects.scratch`). HOST builds [`crate::scratch::create`]; until then
    /// it fails as unsupported.
    pub fn scratch_project(&self) -> Result<Project, HostError> {
        let dir = crate::scratch::create(&self.inner.paths)?;
        let p = self.add_project(&dir)?;
        self.set_project_flags(
            &p.id,
            ProjectFlags {
                trusted: Some(true),
                scratch: Some(true),
                ..Default::default()
            },
        )
    }

    /// How local model `model` would fit at `ctx` tokens of context and KV cache type
    /// `kv` (both its configured ones when `None`), from its header only (`models.plan`).
    /// LOCAL builds it; until then it fails as unsupported.
    pub async fn plan_local(
        &self,
        model: &str,
        ctx: Option<u32>,
        kv: Option<&str>,
    ) -> Result<low_types::overview::MemoryPlan, HostError> {
        models::plan_for(
            &self.config(),
            &self.inner.paths,
            self.machine().as_ref(),
            None,
            model,
            ctx,
            kv,
        )
        .await
        .map_err(|e| match e {
            models::PlanError::Invalid(w) => HostError::Invalid(w),
            e => HostError::Io(std::io::Error::other(e.to_string())),
        })
    }

    /// A session came on screen: when its local model is ready, no session has it or waits
    /// for it, and the server's cache does not hold this session's prompt, read the
    /// session's system prompt and tools into the cache ([`low_types::Op::Prewarm`]; the
    /// engine does it once per context epoch). Never starts a server.
    pub fn focus(&self, id: &SessionId) {
        let (engine, model) = {
            let slots = self.inner.slots.lock().unwrap();
            let Some(slot) = slots.get(id) else {
                return;
            };
            if slot.status.is_active() {
                return;
            }
            let Some(model) = slot.models.local() else {
                return;
            };
            (slot.engine.clone(), model)
        };
        let hub = &self.inner.hub;
        if !matches!(hub.state(&model), LocalState::Ready { .. }) {
            return;
        }
        let gate = hub.gate_view(&model);
        if !gate.is_free() || gate.last_holder.as_ref() == Some(id) {
            return;
        }
        engine.send(low_types::Op::Prewarm);
    }

    /// Start the wait before a session hibernates, when nobody views it and it is idle.
    fn arm_hibernation(&self, id: &SessionId) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let generation = {
            let mut slots = self.inner.slots.lock().unwrap();
            let Some(slot) = slots.get_mut(id) else {
                return;
            };
            if slot.viewed || slot.status.is_active() {
                return;
            }
            slot.idle_generation += 1;
            slot.idle_generation
        };
        let host = Arc::downgrade(&self.inner);
        let after = self.inner.hibernate_after;
        let id = id.clone();
        rt.spawn(async move {
            tokio::time::sleep(after).await;
            let Some(inner) = host.upgrade() else { return };
            let front = {
                let slots = inner.slots.lock().unwrap();
                match slots.get(&id) {
                    Some(s)
                        if s.idle_generation == generation
                            && !s.viewed
                            && !s.status.is_active() =>
                    {
                        s.front.clone()
                    }
                    _ => return,
                }
            };
            let (tx, rx) = oneshot::channel();
            if front.send(FrontCtl::Hibernate(tx)).is_ok() && rx.await == Ok(true) {
                tracing::debug!("session {id} hibernates");
            }
        });
    }

    pub fn engine(&self, id: &SessionId) -> Option<EngineHandle> {
        self.inner
            .slots
            .lock()
            .unwrap()
            .get(id)
            .map(|s| s.engine.clone())
    }

    pub fn open_sessions(&self) -> Vec<SessionId> {
        self.inner.slots.lock().unwrap().keys().cloned().collect()
    }

    async fn target(&self, req: &ModelRequest, cfg: &Config) -> anyhow::Result<Target> {
        match &self.inner.targets {
            Some(f) => f(req),
            None => {
                // The host's own keychain and endpoints, as its jobs use.
                let env = self.inner.jobs.env();
                wiring::resolve_in(
                    req,
                    cfg,
                    &self.inner.paths,
                    &|_| {},
                    &env.keys,
                    &env.endpoints.chatgpt,
                )
                .await
            }
        }
    }

    /// Start a new session or resume a saved one. Resuming an open session returns it.
    pub async fn open(&self, req: OpenSession) -> Result<SessionHandle, HostError> {
        let project = self
            .project(req.project())
            .ok_or(HostError::UnknownProject)?;
        let cfg = self.config();
        // A resumed session keeps the profile its log names.
        let profile = match &req {
            OpenSession::New { profile, .. } => profile.clone(),
            OpenSession::Resume { .. } => None,
        };
        let (model, resume) = match &req {
            // A trusted folder may name its own default model.
            OpenSession::New { model, .. } => (
                model
                    .clone()
                    .or_else(|| project_default_model(&cfg, &project)),
                None,
            ),
            OpenSession::Resume { id, .. } => {
                if let Some(slot) = self.inner.slots.lock().unwrap().get(id) {
                    return Ok(SessionHandle {
                        id: id.clone(),
                        project: slot.project.clone(),
                        model: String::new(),
                        engine: slot.engine.clone(),
                    });
                }
                let log = self.log_path(&project, id);
                if let Some(h) = crate::session::lock::holder(&log) {
                    return Err(held_by(&h));
                }
                let loaded = load_log(log).await?;
                let model = loaded.model.contains('/').then(|| loaded.model.clone());
                (model, Some(loaded))
            }
        };
        self.forward_servers();
        self.forward_gates();
        let (real, label, models) = self
            .spawn_engine(
                &project,
                &cfg,
                model,
                profile,
                resume,
                None,
                None,
                ResumeKind::Restart,
            )
            .await?;
        let (snapshot, rx) = real
            .attach()
            .await
            .ok_or_else(|| HostError::Open("the session stopped while starting".into()))?;
        let id = snapshot.session.id.clone();
        models.attach(id.clone());
        let status = if snapshot.busy {
            SessionStatus::Running
        } else {
            SessionStatus::Idle
        };
        let (engine, front, rx) = self.front(id.clone(), real, rx);
        self.inner.slots.lock().unwrap().insert(
            id.clone(),
            Slot {
                project: project.id.clone(),
                engine: engine.clone(),
                status,
                detail: None,
                agents: 0,
                models: models.clone(),
                viewed: false,
                queued: false,
                idle_generation: 0,
                front,
            },
        );
        let row = Row {
            in_turn: snapshot.busy,
            agents: snapshot.agents.iter().map(|a| a.node.clone()).collect(),
            ..Row::default()
        };
        self.watch(id.clone(), project.id.clone(), row, rx);
        {
            let mut ps = self.inner.projects.lock().unwrap();
            ps.touch(&project.id);
            let _ = ps.save();
        }
        self.emit(AppEvent::SessionOpened {
            id: id.clone(),
            project: project.id.clone(),
            model: label.clone(),
        });
        self.arm_hibernation(&id);
        Ok(SessionHandle {
            id,
            project: project.id,
            model: label,
            engine,
        })
    }

    /// Start the engine of a session in `project` on `model` (or the default), from a saved
    /// log when `resume` is given. `models`: the session's [`HostModels`] when it has one
    /// already (waking from hibernation); else a new one. `children`: the registry of the
    /// session's live sub-agents when it has one already (waking: its front's); else the
    /// engine makes one. Returns the engine, its model's label and its `HostModels`.
    #[allow(clippy::too_many_arguments)]
    async fn spawn_engine(
        &self,
        project: &Project,
        cfg: &Config,
        model: Option<String>,
        profile: Option<String>,
        resume: Option<crate::session::LoadedSession>,
        models: Option<Arc<HostModels>>,
        children: Option<Arc<crate::subagent::Children>>,
        resume_kind: ResumeKind,
    ) -> Result<(EngineHandle, String, Arc<HostModels>), HostError> {
        // A saved session opens even when its local model is not configured any more.
        let stand_in = match (&self.inner.targets, &resume, &model) {
            (None, Some(_), Some(m)) => crate::host_models::stand_in(cfg, m),
            _ => None,
        };
        let (model, opening_note) = match stand_in {
            Some(s) => (Some(s.model), Some(s.note)),
            None => (model, None),
        };
        // Never the network for a ChatGPT plan model's window: it is settled before the
        // session's first request, so a slow network does not hold up showing the session.
        let req_model = ModelRequest {
            model,
            window_later: true,
            ..Default::default()
        };
        let hub = &self.inner.hub;
        let wanted = crate::host_models::requested(cfg, &req_model)
            .filter(|m| crate::host_models::lazy_local(cfg, m));
        // A local model's session opens without its server: it starts on the first turn.
        let (target, local) = match (&self.inner.targets, &wanted) {
            (None, Some(m)) => {
                let (key, t) =
                    crate::host_models::local_target(cfg, &self.inner.paths, hub, &m.model)
                        .map_err(|e| HostError::Open(format!("cannot open local model: {e}")))?;
                (t, Some(key))
            }
            _ => {
                let t = self
                    .target(&req_model, cfg)
                    .await
                    .map_err(|e| HostError::Open(format!("{e:#}")))?;
                let key = wanted
                    .filter(|m| self.inner.targets.is_some() && hub.manages(&m.model))
                    .map(|m| m.model);
                (t, key)
            }
        };
        let models = match models {
            Some(m) => {
                if opening_note.is_some() {
                    m.restart_on(local);
                }
                m
            }
            None => Arc::new(HostModels::new(self.inner.models_env.clone(), local)),
        };
        models.engine_started();
        let label = target.label.clone();
        let mut opts = SessionOptions::new(project.path.clone());
        opts.auto_allowed = self.inner.auto_allowed;
        opts.allow_all_acked = Some(self.allow_all_flag(&project.path));
        opts.trusted = Some(project.trusted);
        opts.profile = profile;
        let ec = wiring::engine_config(&opts, cfg, &self.inner.paths, &target, resume)
            .map_err(|e| HostError::Open(format!("{e:#}")))?;
        let extras = Extras {
            models: Some(models.clone()),
            local_events: Some(hub.subscribe()),
            resume_kind,
            files: Some(self.inner.files.clone()),
            children,
            opening_note,
            ..wiring::extras(&ec, &self.inner.shared)
        };
        Ok((engine::spawn_with(ec, extras), label, models))
    }

    /// Put a front before a session's engine: the handle frontends hold, which stays valid
    /// while the engine hibernates and starts it again when it is used. `first` is the
    /// host's own attach, which the returned receiver follows across hibernations.
    fn front(
        &self,
        id: SessionId,
        real: EngineHandle,
        first: mpsc::UnboundedReceiver<Event>,
    ) -> (
        EngineHandle,
        mpsc::UnboundedSender<FrontCtl>,
        mpsc::UnboundedReceiver<Event>,
    ) {
        let (ops_tx, ops) = mpsc::unbounded_channel();
        let (att_tx, attaches) = mpsc::unbounded_channel();
        let (ctl_tx, ctl) = mpsc::unbounded_channel();
        let (tx, rx) = mpsc::unbounded_channel();
        pipe(first, tx.clone());
        // Its sub-agents are the engine's, and every engine that wakes behind this front
        // shares the same registry (`wake_engine`), which the slot's handle keeps.
        let children = real.children();
        let front = Front {
            host: Arc::downgrade(&self.inner),
            id,
            real: Some(real),
            subscribers: vec![tx],
            kept: None,
            problem: None,
        };
        tokio::spawn(front.run(ops, attaches, ctl));
        (
            EngineHandle::from_channels(ops_tx, att_tx, children),
            ctl_tx,
            rx,
        )
    }

    /// The log of an open session, when it can be started again from it: it exists and no
    /// other process holds it.
    fn rebuildable_log(&self, id: &SessionId) -> Option<PathBuf> {
        let project = {
            let slots = self.inner.slots.lock().unwrap();
            slots.get(id)?.project.clone()
        };
        let p = self.project(&project)?;
        let log = self.log_path(&p, id);
        (log.is_file() && crate::session::lock::holder(&log).is_none()).then_some(log)
    }

    /// Start a hibernating session's engine again from its log, keeping its
    /// [`HostModels`] (its place among the users of its model) and the registry of its
    /// sub-agents that its front's handle reaches.
    async fn wake_engine(&self, id: &SessionId) -> Result<EngineHandle, HostError> {
        let (project, models, children) = {
            let slots = self.inner.slots.lock().unwrap();
            let slot = slots.get(id).ok_or(HostError::UnknownSession)?;
            (
                slot.project.clone(),
                slot.models.clone(),
                slot.engine.children(),
            )
        };
        let project = self.project(&project).ok_or(HostError::UnknownProject)?;
        let log = self.log_path(&project, id);
        if let Some(h) = crate::session::lock::holder(&log) {
            return Err(held_by(&h));
        }
        let loaded = load_log(log).await?;
        let model = loaded.model.contains('/').then(|| loaded.model.clone());
        let cfg = self.config();
        let (engine, _, _) = self
            .spawn_engine(
                &project,
                &cfg,
                model,
                None,
                Some(loaded),
                Some(models),
                Some(children),
                ResumeKind::Hibernation,
            )
            .await?;
        Ok(engine)
    }

    /// Follow a session's events from its attach, reporting its status and the words that
    /// go with it whenever either changes.
    fn watch(
        &self,
        id: SessionId,
        project: ProjectId,
        mut row: Row,
        mut rx: mpsc::UnboundedReceiver<Event>,
    ) {
        let host = self.clone();
        tokio::spawn(async move {
            // The local model a turn (or a compaction outside one) holds, while it runs.
            let mut holding: Option<String> = None;
            while let Some(ev) = rx.recv().await {
                let finished = matches!(ev, Event::TurnFinished { .. });
                let begins = matches!(&ev, Event::TurnStarted { .. })
                    || matches!(&ev, Event::CompactionStarted(c) if !c.in_turn);
                let ends =
                    finished || (matches!(ev, Event::CompactionFinished { .. }) && !row.in_turn);
                let changed = {
                    let mut slots = host.inner.slots.lock().unwrap();
                    let Some(slot) = slots.get_mut(&id) else {
                        break;
                    };
                    if begins
                        && holding.is_none()
                        && let Some(m) = slot.models.local()
                    {
                        host.inner.hub.turn_began(&m, id.clone());
                        holding = Some(m);
                    }
                    if ends && let Some(m) = holding.take() {
                        host.inner.hub.turn_ended(&m, id.clone());
                    }
                    if ends {
                        // The next session in line gets the model.
                        slot.models.release_lease();
                    }
                    // While its turn waits in line it is queued, whatever else it hears.
                    let current = match slot.status {
                        SessionStatus::Queued if !slot.queued => SessionStatus::Running,
                        s => s,
                    };
                    let (mut status, mut detail) = row.next(&ev, current, slot.detail.as_deref());
                    let agents = row.live_agents();
                    if slot.queued && status == SessionStatus::Running {
                        status = SessionStatus::Queued;
                        detail = slot.models.local().map(|m| format!("Queued for {m}"));
                    }
                    if status.needs_user() != slot.status.needs_user() {
                        // After a while waiting on its user, its model may be lent.
                        slot.models.waiting_on_user(status.needs_user());
                    }
                    if status != slot.status || detail != slot.detail || agents != slot.agents {
                        slot.status = status;
                        slot.detail = detail.clone();
                        slot.agents = agents;
                        Some((status, detail, agents))
                    } else {
                        None
                    }
                };
                if let Some((status, detail, agents)) = changed {
                    host.emit(AppEvent::Status {
                        agents,
                        id: id.clone(),
                        status,
                        detail,
                    });
                    if !status.is_active() {
                        host.arm_hibernation(&id);
                    }
                }
                // A background command's end lets an idle session hibernate again.
                if matches!(&ev, Event::Process(p) if !p.running()) {
                    host.arm_hibernation(&id);
                }
                if finished || matches!(ev, Event::ModelChanged { .. }) {
                    // Title and turn count changed on disk, or the model its row shows.
                    host.emit(AppEvent::SessionsChanged {
                        project: project.clone(),
                    });
                }
            }
            if let Some(m) = holding {
                host.inner.hub.turn_ended(&m, id.clone());
            }
        });
    }

    pub fn close(&self, id: &SessionId) {
        let slot = self.inner.slots.lock().unwrap().remove(id);
        self.inner.hibernating.lock().unwrap().remove(id);
        if let Some(slot) = slot {
            slot.models.detach();
            slot.engine.send(low_types::Op::Shutdown);
            self.emit(AppEvent::SessionClosed { id: id.clone() });
            self.emit(AppEvent::SessionsChanged {
                project: slot.project,
            });
        }
    }

    /// Start a background job and return its id at once; it reports as
    /// [`AppEvent::Job`]. Starting a download that is already running returns that job.
    /// A finished download is added to config.toml and the host's config reloaded.
    pub fn start_job(&self, spec: JobSpec) -> JobId {
        let host = self.clone();
        // A sign-in or a sign-out changes which plan models can be chosen.
        let account = matches!(spec, JobSpec::SignIn { .. } | JobSpec::SignOut { .. });
        // A bench writes a model's speeds, which the model list carries.
        let bench = matches!(spec, JobSpec::Bench { .. });
        self.forward_gates();
        self.inner.jobs.start(spec, self.config(), move |changed| {
            if changed {
                let _ = host.reload_config();
            }
            if account {
                host.refresh_models();
            }
            if bench && changed {
                host.emit(AppEvent::ModelsChanged);
            }
        })
    }

    /// Stop a job. A download keeps what it fetched (`.part` files) and is listed in
    /// [`Host::unfinished_jobs`]; starting its spec again resumes it.
    pub fn cancel_job(&self, id: JobId) {
        self.inner.jobs.cancel(id);
    }

    /// Jobs running now, oldest first.
    pub fn running_jobs(&self) -> Vec<(JobId, JobSpec)> {
        self.inner.jobs.running()
    }

    /// Downloads that stopped before they were done (cancelled, failed, or cut off when
    /// the app last quit), kept in `<state>/jobs.json`.
    pub fn unfinished_jobs(&self) -> Vec<UnfinishedJob> {
        self.inner.jobs.unfinished()
    }

    /// Forget an unfinished download and delete its partial files.
    pub fn discard_job(&self, id: JobId) -> bool {
        self.inner.jobs.discard(id)
    }

    /// Remove a local model (`models.delete`): its entry leaves config.toml, and its file
    /// is deleted too when `delete_file` (every part of a split one). Refused while an
    /// open session uses it or its server runs, and for a model config.toml does not have
    /// ([`HostError::Invalid`], with words that say why). A file that cannot be deleted is
    /// [`HostError::Io`]; its entry is gone by then. [`AppEvent::ModelsChanged`] follows.
    pub async fn delete_model(&self, id: &str, delete_file: bool) -> anyhow::Result<()> {
        let Some(model) = self.config().local_model(id).cloned() else {
            return Err(HostError::Invalid(format!("config.toml has no local model {id}")).into());
        };
        let mut users: BTreeSet<SessionId> = self.inner.hub.users(id).into_iter().collect();
        users.extend(
            self.inner
                .slots
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, s)| s.models.local().as_deref() == Some(id))
                .map(|(k, _)| k.clone()),
        );
        match users.len() {
            0 => {}
            1 => {
                let words =
                    format!("{id} is in use by 1 session; close it or switch its model first");
                return Err(HostError::Invalid(words).into());
            }
            n => {
                let words = format!(
                    "{id} is in use by {n} sessions; close them or switch their model first"
                );
                return Err(HostError::Invalid(words).into());
            }
        }
        if matches!(
            self.inner.hub.state(id),
            LocalState::Ready { .. } | LocalState::Loading { .. }
        ) {
            return Err(HostError::Invalid(format!("{id} is running; stop it first")).into());
        }
        crate::models::remove_local_model(&self.inner.paths, id).map_err(|e| match e {
            config::ConfigError::Io { source, .. } => HostError::Io(source),
            e => HostError::Invalid(e.to_string()),
        })?;
        let _ = self.reload_config();
        self.emit(AppEvent::ModelsChanged);
        if delete_file {
            crate::models::delete_model_file(&model.path).map_err(|e| {
                HostError::Io(std::io::Error::new(
                    e.kind(),
                    format!("cannot delete {}: {e}", model.path.display()),
                ))
            })?;
            // Its projector goes with it when LOW downloaded it (it is in the models
            // folder); one the user keeps elsewhere is theirs.
            if let Some(p) = model
                .mmproj
                .as_ref()
                .filter(|p| p.starts_with(self.inner.paths.models_dir()))
            {
                let _ = std::fs::remove_file(p);
            }
        }
        Ok(())
    }

    /// Add a `.gguf` file on this computer to `[[local.models]]` (`models.add_file`),
    /// keeping config.toml's comments, and return its id: the file's name, made unique. A
    /// file configured before keeps its id. [`HostError::Invalid`] for a relative path or a
    /// file whose GGUF header does not read.
    pub fn add_local_file(&self, file: &Path) -> anyhow::Result<String> {
        if !file.is_absolute() {
            let words = format!("{} is not an absolute path", file.display());
            return Err(HostError::Invalid(words).into());
        }
        if let Err(e) = low_local::gguf::read_meta(file) {
            let words = format!("{} is not a readable GGUF file: {e}", file.display());
            return Err(HostError::Invalid(words).into());
        }
        let id = crate::setup::add_local_file(&self.inner.paths, file)?;
        let _ = self.reload_config();
        self.emit(AppEvent::ModelsChanged);
        Ok(id)
    }

    /// The last `lines` lines of a local model's server log (`server.log`), at most
    /// [`SERVER_LOG_MAX`], oldest first: its running server's, else the latest it wrote.
    /// Empty when it has none.
    pub fn server_log(&self, model: &str, lines: usize) -> Vec<String> {
        let running = self.inner.hub.record(model).map(|r| r.log);
        crate::models::server_log(
            &self.inner.paths,
            model,
            running.as_deref(),
            lines.min(SERVER_LOG_MAX),
        )
    }

    /// Why config.toml did not read, when it did not, so LOW runs on defaults; what the
    /// last [`AppEvent::ConfigProblem`] said.
    pub fn config_problem(&self) -> Option<low_types::ConfigProblem> {
        self.inner.config_problem.lock().unwrap().clone()
    }

    /// Start a configured local model's llama-server (Run), or adopt the one already
    /// running, and return once the load has started: its progress follows as
    /// [`AppEvent::Server`]. A server this starts is the hub's, stopped as the sessions'
    /// are.
    pub async fn run_local(&self, id: &str) -> Result<(), crate::local::LocalSetupError> {
        let cfg = self.config();
        let model = crate::local::resolve_model(&cfg, id)?;
        let key = if model.config.is_some() {
            model.id
        } else {
            id.to_string()
        };
        self.forward_servers();
        self.inner.hub.run(&key);
        Ok(())
    }

    /// Stop a local model's llama-server, or its load under way (Stop); `false` when it
    /// was not running. A session answering then ends its turn ("The model was stopped.");
    /// the others start it again on their next turn.
    pub async fn stop_local(&self, id: &str) -> anyhow::Result<bool> {
        self.forward_servers();
        // A session answering then is told it was stopped, not that it crashed.
        self.inner.models_env.stopping(id);
        Ok(self.inner.hub.stop(id).await?)
    }

    /// The model overview (`models.overview`; see [`models::overview`]), with what the
    /// hub knows of each running server: whether this host owns it, what it was started
    /// with, the sessions that use it, the one whose turn has it and those waiting.
    pub async fn models_overview(
        &self,
        machine: Option<&Machine>,
        devices: &models::Devices,
    ) -> Result<low_types::overview::ModelsOverview, models::OverviewError> {
        let mut o = models::overview(&self.config(), &self.inner.paths, machine, devices).await?;
        for r in &mut o.running {
            let u = self.inner.hub.usage(&r.model);
            r.owned |= u.owned;
            r.memory = u.memory;
            r.sessions = u.sessions;
            r.holder = u.holder;
            r.queued = u.queued;
        }
        Ok(o)
    }

    /// The models to choose, for the model pickers and the sidebar foot (`models.list`),
    /// grouped by source (see [`crate::host_models::rows`]): local models, each signed-in
    /// ChatGPT plan's models, cloud providers with a key, servers in config.toml. It runs
    /// no program, reads no model file and never waits on the network: the plans' lists
    /// are cached, and the first call starts [`Host::refresh_models`], as does any call
    /// while a signed-in plan's list could not be read (Settings' Retry). When that changes
    /// the list, [`AppEvent::ModelsChanged`] follows. It reads which providers have a key
    /// as `keys.status` does, so call it off the UI thread.
    pub fn model_rows(&self) -> Vec<low_types::ModelRow> {
        let cache = self.inner.models.lock().unwrap().clone();
        let cfg = self.config();
        let keyed = crate::host_models::keyed(&cfg, &self.inner.jobs.env().keys);
        if cache.wants_refresh(&cfg, &keyed) {
            self.refresh_models();
        }
        crate::host_models::rows_with(
            &cfg,
            &self.inner.paths,
            &self.inner.hub,
            &cache.plans,
            &cache.listed,
            &keyed,
        )
    }

    /// Read the ChatGPT plans' model lists again, in the background: the models of each
    /// signed-in slot whose sign-in allows plan use, and the lists of the providers with a
    /// key that are read online (Venice). Done after every sign-in and
    /// sign-out, and by [`Host::model_rows`] (see [`crate::host_models::ModelCache::wants_refresh`]). Emits [`AppEvent::ModelsChanged`]
    /// when a list changed. Does nothing outside a tokio runtime.
    pub fn refresh_models(&self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (generation, old) = {
            let mut cache = self.inner.models.lock().unwrap();
            cache.refreshed = true;
            cache.pending = true;
            cache.generation += 1;
            (cache.generation, cache.clone())
        };
        let host = self.clone();
        rt.spawn(async move {
            let env = host.inner.jobs.env();
            let (keys, ep) = (env.keys.clone(), env.endpoints.clone());
            let new = crate::host_models::gather(host.config(), keys, ep, &old).await;
            let changed = {
                let mut cache = host.inner.models.lock().unwrap();
                // A later refresh (after another sign-in or sign-out) has the last word.
                if cache.generation != generation {
                    return;
                }
                let changed = cache.plans != new.plans || cache.listed != new.listed;
                cache.plans = new.plans;
                cache.listed = new.listed;
                cache.unread = new.unread;
                cache.pending = false;
                changed
            };
            if changed {
                host.emit(AppEvent::ModelsChanged);
            }
        });
    }

    /// The GPU budget fits are judged with (`HostConfig::machine`); `None` when this
    /// machine is probed.
    pub fn machine(&self) -> Option<Machine> {
        self.inner.jobs.env().machine.clone()
    }

    /// What a model repo offers and how each file would run here, to choose from before
    /// starting a [`JobSpec::Pull`] with that file.
    pub async fn plan_pull(&self, spec: &str) -> anyhow::Result<PullPlan> {
        let env = self.inner.jobs.env();
        let hub = env.hub.clone().unwrap_or_else(Hub::from_env);
        models::plan(&self.config(), &hub, spec, None, env.machine.clone()).await
    }

    /// Close every session, stop running jobs (downloads stay resumable), the MCP servers
    /// and the local servers this process started.
    pub async fn shutdown(&self) {
        self.inner.jobs.stop_all(Duration::from_secs(3)).await;
        for id in self.open_sessions() {
            self.close(&id);
        }
        self.inner.shared.mcp.shutdown().await;
        self.inner.hub.shutdown().await;
    }
}

/// `low`'s own host (plan-tui-settings 5.6): what the settings area runs on in the
/// terminal. It starts the first time it is needed ([`Embedded::host`]), so a run that
/// never opens Settings never pays for it, and then shares the session's local models
/// hub, MCP servers and file store, so the process has one of each, and keeps the
/// process's session lock name ("terminal"). A configuration it reads again reaches the
/// terminal's own session (`Op::Reconfigure`) and its model source, so a model added
/// meanwhile can be chosen with `/model`.
pub struct Embedded {
    /// What starts it, until it starts.
    start: Mutex<Option<EmbeddedStart>>,
    host: std::sync::OnceLock<Host>,
    /// The host's events, until the caller takes them.
    events: Mutex<Option<mpsc::UnboundedReceiver<AppEvent>>>,
}

struct EmbeddedStart {
    cfg: HostConfig,
    models: Arc<crate::host_models::Standalone>,
    session: EngineHandle,
}

impl Embedded {
    /// The host `low` starts when it is first needed: on `paths`, with the session's model
    /// source `models` and its `hub` (`host_models::standalone`), its MCP servers
    /// `shared`, its `files`, and the terminal's `session`.
    pub fn new(
        paths: Paths,
        models: Arc<crate::host_models::Standalone>,
        hub: Arc<LocalHub>,
        shared: wiring::Shared,
        files: Arc<crate::attach::Store>,
        session: EngineHandle,
    ) -> Self {
        let mut cfg = HostConfig::new(paths);
        cfg.local_hub = Some(hub);
        cfg.shared = Some(shared);
        cfg.files = Some(files);
        cfg.program = None;
        Self::with(cfg, models, session)
    }

    /// [`Embedded::new`] from a whole `cfg` (tests: a fake model catalogue, a machine).
    pub fn with(
        cfg: HostConfig,
        models: Arc<crate::host_models::Standalone>,
        session: EngineHandle,
    ) -> Self {
        Self {
            start: Mutex::new(Some(EmbeddedStart {
                cfg,
                models,
                session,
            })),
            host: std::sync::OnceLock::new(),
            events: Mutex::new(None),
        }
    }

    /// The host, started now when it has not been. Call it inside a tokio runtime.
    pub fn host(&self) -> Host {
        self.host
            .get_or_init(|| {
                let EmbeddedStart {
                    cfg,
                    models,
                    session,
                } = self.start.lock().unwrap().take().expect("started once");
                let (host, events) = Host::start(cfg);
                *self.events.lock().unwrap() = Some(events);
                host.on_reload(move |cfg| {
                    models.reload(cfg.clone());
                    session.send(Op::Reconfigure);
                });
                host
            })
            .clone()
    }

    /// The host, when it has started.
    pub fn started(&self) -> Option<Host> {
        self.host.get().cloned()
    }

    /// The host's events (once; `None` before it starts and after they were taken).
    pub fn take_events(&self) -> Option<mpsc::UnboundedReceiver<AppEvent>> {
        self.events.lock().unwrap().take()
    }

    /// Stop what the host started (its jobs and sessions), when it started. The hub and
    /// the MCP servers are the caller's, who stops them as before.
    pub async fn shutdown(&self) {
        if let Some(host) = self.started() {
            host.inner.jobs.stop_all(Duration::from_secs(3)).await;
            for id in host.open_sessions() {
                host.close(&id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_providers::mock::{MockProvider, MockReply};
    use low_types::{Op, ProviderKind};
    use std::time::Duration;

    fn mock_target(reply: &str) -> Target {
        Target {
            provider: Arc::new(MockProvider::new([MockReply::text(reply)])),
            model: "demo".into(),
            kind: ProviderKind::Mock,
            label: "mock/demo".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        }
    }

    /// A host whose sessions answer "done", with everything under `home`.
    fn start(home: &Path) -> (Host, mpsc::UnboundedReceiver<AppEvent>) {
        let h = home.to_path_buf();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = HostConfig::new(paths);
        cfg.targets = Some(Arc::new(|_req: &ModelRequest| Ok(mock_target("done"))));
        Host::start(cfg)
    }

    fn host(tag: &str) -> (PathBuf, Host, mpsc::UnboundedReceiver<AppEvent>) {
        let home = std::env::temp_dir().join(format!("low-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let (host, rx) = start(&home);
        (home, host, rx)
    }

    #[tokio::test]
    async fn an_embedded_host_uses_the_hub_servers_and_files_it_is_given() {
        let home = std::env::temp_dir().join(format!("low-host-embedded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let (models, hub) = crate::host_models::standalone(Config::default(), paths.clone());
        let shared = wiring::Shared::new(&paths, Keys::new(&paths));
        let files = crate::attach::Store::open(&paths, &Default::default());
        let mut cfg = HostConfig::new(paths);
        cfg.local_hub = Some(hub.clone());
        cfg.shared = Some(shared.clone());
        cfg.files = Some(files.clone());
        cfg.program = None;
        let (host, _rx) = Host::start(cfg);
        assert!(Arc::ptr_eq(host.local_hub(), &hub));
        assert!(Arc::ptr_eq(&host.files(), &files));
        assert!(Arc::ptr_eq(&host.inner.shared.mcp, &shared.mcp));
        // The terminal's model source reads a new configuration when told.
        let mut cfg = Config::default();
        cfg.context.warn_pct = 55;
        models.reload(cfg);
        assert_eq!(models.config().context.warn_pct, 55);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn the_wave_five_seams_answer_as_v0_1_did() {
        let (home, host, mut rx) = host("seams");
        assert!(host.mcp_servers(None).unwrap().is_empty());
        assert!(matches!(
            host.mcp_servers(Some(&ProjectId("nope".into()))),
            Err(HostError::UnknownProject)
        ));
        assert!(host.mcp_refresh("files", None).await.is_err());
        assert!(host.mcp_set_key("files", None, Some("k")).is_err());
        assert_eq!(host.sandbox_status().state, low_types::SandboxState::Off);
        // With `[sandbox]` off, "Check again" runs nothing and says it is off.
        let status = host.sandbox_check().await;
        assert_eq!(status.state, low_types::SandboxState::Off);
        assert!(!status.auto);
        assert_eq!(host.sandbox_status(), status, "the check is cached");
        assert_eq!(
            wait_for(&mut rx, |e| matches!(e, AppEvent::Sandbox(_))).await,
            AppEvent::Sandbox(status)
        );
        // LOW's releases address is built in; asking it is tests/updates.rs's, on 127.0.0.1.
        assert!(host.has_releases());
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    async fn wait_for(
        rx: &mut mpsc::UnboundedReceiver<AppEvent>,
        mut f: impl FnMut(&AppEvent) -> bool,
    ) -> AppEvent {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let e = rx.recv().await.expect("host stopped");
                if f(&e) {
                    return e;
                }
            }
        })
        .await
        .expect("timed out")
    }

    #[test]
    fn status_follows_the_turn() {
        use SessionStatus::*;
        let started = Event::TurnStarted { turn: 1 };
        assert_eq!(next_status(&started, Idle), Some(Running));
        let fin = Event::TurnFinished {
            reason: StopReason::EndTurn,
            stats: Default::default(),
        };
        assert_eq!(next_status(&fin, Running), Some(Finished));
        let stopped = Event::TurnFinished {
            reason: StopReason::Interrupted,
            stats: Default::default(),
        };
        assert_eq!(next_status(&stopped, Running), Some(Idle));
        let delta = Event::TextDelta {
            index: 0,
            text: "x".into(),
        };
        assert_eq!(next_status(&delta, NeedsApproval), Some(Running));
        assert_eq!(next_status(&delta, Running), None);
        let output = Event::ToolOutput {
            call: "c1".into(),
            chunk: "x".into(),
        };
        assert_eq!(
            next_status(&output, NeedsApproval),
            Some(Running),
            "approved"
        );

        // The user's own commands, outside a turn.
        let started = Event::ToolStarted {
            call: "user-shell-1".into(),
            name: "bash".into(),
            title: "bash ls".into(),
            label: None,
        };
        let done = Event::ToolFinished {
            call: "user-shell-1".into(),
            summary: Default::default(),
        };
        assert_eq!(status_after(&started, Idle, false), Some(Running));
        assert_eq!(status_after(&done, NeedsApproval, false), Some(Idle));
        assert_eq!(status_after(&started, Running, true), None, "in a turn");
        assert_eq!(status_after(&done, Running, true), None);
    }

    /// The next `n` statuses the host reports (for the unix-only shell test).
    #[cfg(unix)]
    async fn statuses(rx: &mut mpsc::UnboundedReceiver<AppEvent>, n: usize) -> Vec<SessionStatus> {
        let mut out = Vec::new();
        while out.len() < n {
            if let AppEvent::Status { status, .. } =
                wait_for(rx, |e| matches!(e, AppEvent::Status { .. })).await
                // Only its words changed.
                && out.last() != Some(&status)
            {
                out.push(status);
            }
        }
        out
    }

    /// Statuses and their words as the host reports them, up to and including `last`.
    async fn worded(
        rx: &mut mpsc::UnboundedReceiver<AppEvent>,
        last: SessionStatus,
    ) -> Vec<(SessionStatus, Option<String>)> {
        let mut out = Vec::new();
        loop {
            if let AppEvent::Status { status, detail, .. } =
                wait_for(rx, |e| matches!(e, AppEvent::Status { .. })).await
            {
                out.push((status, detail));
                if status == last {
                    return out;
                }
            }
        }
    }

    /// Answers every approval with "allow once" and every question with "All tests".
    fn answer_everything(engine: EngineHandle, mut events: mpsc::UnboundedReceiver<Event>) {
        tokio::spawn(async move {
            while let Some(e) = events.recv().await {
                match e {
                    Event::ApprovalRequested(r) => engine.send(Op::Approval {
                        request: r.id,
                        decision: low_types::Decision::AllowOnce,
                    }),
                    Event::AskRequested(a) => engine.send(Op::AskAnswer {
                        request: a.id,
                        answer: "All tests".into(),
                    }),
                    _ => {}
                }
            }
        });
    }

    /// A host whose sessions get `target()`, with everything under a new `home`.
    fn host_with(
        tag: &str,
        target: impl Fn() -> Target + Send + Sync + 'static,
    ) -> (PathBuf, Host, mpsc::UnboundedReceiver<AppEvent>) {
        let home = std::env::temp_dir().join(format!("low-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = HostConfig::new(paths);
        cfg.targets = Some(Arc::new(move |_req: &ModelRequest| Ok(target())));
        let (host, rx) = Host::start(cfg);
        (home, host, rx)
    }

    /// Feed `events` to `row` from `now`, returning each change of status or words.
    fn changes(
        row: &mut Row,
        now: &mut (SessionStatus, Option<String>),
        events: impl IntoIterator<Item = Event>,
    ) -> Vec<(SessionStatus, Option<String>)> {
        let mut out = Vec::new();
        for e in events {
            let next = row.next(&e, now.0, now.1.as_deref());
            if next != *now {
                out.push(next.clone());
                *now = next;
            }
        }
        out
    }

    fn said(status: SessionStatus, words: &str) -> (SessionStatus, Option<String>) {
        (status, Some(words.to_string()))
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_bench_job_writes_both_speeds_and_the_model_list_follows() {
        use crate::bench::tests::{OnPort, fake_server};
        use std::sync::atomic::AtomicUsize;
        let home = std::env::temp_dir().join(format!("low-host-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("config")).unwrap();
        std::fs::write(
            home.join("config/config.toml"),
            "[[local.models]]\nid = \"tiny\"\npath = \"/models/tiny.gguf\"\n",
        )
        .unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let hits = Arc::new(AtomicUsize::new(0));
        let port = fake_server(hits.clone()).await;
        let mut cfg = HostConfig::new(paths);
        cfg.key_store = Some(Arc::new(crate::secrets::MemoryKeyStore::new()));
        cfg.starter = Some(Arc::new(OnPort {
            port,
            starts: AtomicUsize::new(0),
        }));
        let (host, mut rx) = Host::start(cfg);
        let job = host.start_job(JobSpec::Bench {
            model: "tiny".into(),
        });
        let mut listed = false;
        let e = wait_for(&mut rx, |e| {
            listed |= matches!(e, AppEvent::ModelsChanged);
            matches!(e, AppEvent::Job { id, event: low_types::JobEvent::Finished { .. } } if *id == job)
        })
        .await;
        let AppEvent::Job {
            event: low_types::JobEvent::Finished { ok, message, data },
            ..
        } = e
        else {
            unreachable!()
        };
        assert!(ok, "{message}");
        assert_eq!(message, "Input 400.0 tokens a second, output 40.0");
        let r: low_types::BenchResult = serde_json::from_value(data.unwrap()).unwrap();
        assert_eq!((r.read_tps, r.gen_tps), (400.0, 40.0));
        assert!(listed, "the model list is read again");
        let m = host.config().local_model("tiny").cloned().unwrap();
        assert_eq!((m.read_tps, m.gen_tps), (Some(400.0), Some(40.0)));
        let row = host
            .model_rows()
            .into_iter()
            .find(|r| r.id == "local/tiny")
            .unwrap();
        assert_eq!(row.read_tps, Some(400.0));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn low_memory_mode_hibernates_sooner() {
        let home = std::env::temp_dir().join(format!("low-host-lowmem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let (host, _rx) = Host::start(HostConfig::new(paths.clone()));
        assert_eq!(host.hibernate_after(), HIBERNATE_AFTER);
        let mut cfg = HostConfig::new(paths.clone());
        cfg.low_memory = true;
        let (host, _rx) = Host::start(cfg);
        assert_eq!(host.hibernate_after(), HIBERNATE_AFTER_LOW_MEMORY);
        let mut cfg = HostConfig::new(paths);
        cfg.low_memory = true;
        cfg.hibernate_after = Some(Duration::from_secs(7));
        let (host, _rx) = Host::start(cfg);
        assert_eq!(host.hibernate_after(), Duration::from_secs(7));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn sub_agents_say_how_many_work_and_a_request_of_theirs_keeps_the_row_waiting() {
        use SessionStatus::*;
        use low_types::AgentStatus;
        let node = |call: &str, status: AgentStatus| {
            let mut n = low_types::AgentNode::queued(call, 1, format!("Task {call}"));
            n.status = status;
            Event::Agent(n)
        };
        let task = |call: &str| Event::ToolStarted {
            call: call.into(),
            name: "task".into(),
            title: format!("task {call}"),
            label: None,
        };
        let ended = |call: &str| Event::ToolFinished {
            call: call.into(),
            summary: Default::default(),
        };
        let output = |call: &str| Event::ToolOutput {
            call: call.into(),
            chunk: "grep parse src\n".into(),
        };
        let relayed = |id: u64, call: &str, title: &str| {
            Event::ApprovalRequested(low_types::ApprovalRequest {
                id: low_types::RequestId(id),
                call: low_types::ToolCall {
                    id: call.into(),
                    name: "bash".into(),
                    input: serde_json::json!({}),
                },
                kind: low_types::ToolKind::Execute,
                title: title.into(),
                label: None,
                preview: None,
                preview_kind: low_types::PreviewKind::Command,
                risk: Vec::new(),
                suggested_rule: None,
                scopes: Vec::new(),
                rules: Vec::new(),
                why: None,
                agent: Some(format!("Task {call}")),
            })
        };
        let decided = |id: u64, call: &str| Event::ApprovalDecided {
            request: low_types::RequestId(id),
            call: call.into(),
            allowed: true,
        };
        let mut row = Row::default();
        let mut now = (Idle, None);
        let mut counts = Vec::new();
        let mut got = Vec::new();
        for e in [
            Event::TurnStarted { turn: 1 },
            task("t1"),
            task("t2"),
            task("t3"),
            node("t1", AgentStatus::Running),
            node("t2", AgentStatus::Running),
            node("t3", AgentStatus::Queued),
            output("t1"),
            relayed(7, "t2", "bash cargo test lexer"),
            // Another sub-agent's news does not hide the request that waits.
            output("t1"),
            node("t1", AgentStatus::Done),
            ended("t1"),
            node("t3", AgentStatus::Running),
            decided(7, "t2"),
            relayed(8, "t3", "bash rm -rf target"),
            // It ends (stopped) while it asks: nothing waits any more.
            node("t3", AgentStatus::Stopped),
            ended("t3"),
            node("t2", AgentStatus::Done),
            ended("t2"),
            Event::TurnFinished {
                reason: StopReason::EndTurn,
                stats: Default::default(),
            },
        ] {
            got.extend(changes(&mut row, &mut now, [e]));
            counts.push(row.live_agents());
        }
        assert_eq!(
            got,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Running task t1"),
                said(Running, "Running task t2"),
                said(Running, "Running task t3"),
                said(Running, "1 sub-agent working"),
                said(Running, "2 sub-agents working"),
                said(NeedsApproval, "bash cargo test lexer"),
                said(Running, "2 sub-agents working"),
                said(NeedsApproval, "bash rm -rf target"),
                said(Running, "1 sub-agent working"),
                said(Running, "Waiting for the model"),
                (Finished, None),
            ]
        );
        assert_eq!(
            counts,
            [0, 0, 0, 0, 1, 2, 3, 3, 3, 3, 2, 2, 2, 2, 2, 1, 1, 0, 0, 0]
        );
    }

    #[test]
    fn token_counts_read_as_the_design_writes_them() {
        let shown: Vec<String> = [
            0, 999, 1_000, 4_100, 8_000, 18_240, 64_000, 99_949, 99_950, 128_000,
        ]
        .into_iter()
        .map(tokens)
        .collect();
        assert_eq!(
            shown,
            [
                "0", "999", "1K", "4.1K", "8K", "18.2K", "64K", "99.9K", "100K", "128K"
            ]
        );
    }

    #[test]
    fn the_words_follow_each_phase_and_change_only_when_they_read_differently() {
        use SessionStatus::*;
        let fin = |reason| Event::TurnFinished {
            reason,
            stats: Default::default(),
        };
        let read = |processed, total| {
            Event::ReadProgress(low_types::ReadProgressInfo {
                processed,
                total,
                cached: 0,
                tok_per_s: 120.0,
            })
        };
        let started = |title: &str| Event::ToolStarted {
            call: "c1".into(),
            name: "x".into(),
            title: title.into(),
            label: None,
        };
        let done = Event::ToolFinished {
            call: "c1".into(),
            summary: Default::default(),
        };
        let changed = |path: &str| Event::FileChanged {
            path: path.into(),
            call: "c1".into(),
            created: false,
            added: 1,
            removed: 0,
            hunks: None,
            deleted: false,
            binary: false,
        };
        let approval = |title: &str| {
            Event::ApprovalRequested(low_types::ApprovalRequest {
                id: low_types::RequestId(1),
                call: low_types::ToolCall {
                    id: "c1".into(),
                    name: "edit".into(),
                    input: serde_json::json!({}),
                },
                kind: low_types::ToolKind::Edit,
                title: title.into(),
                label: None,
                preview: None,
                preview_kind: low_types::PreviewKind::Diff,
                risk: Vec::new(),
                suggested_rule: None,
                scopes: Vec::new(),
                rules: Vec::new(),
                why: None,
                agent: None,
            })
        };

        // How far the model read, in the design's numbers.
        let mut row = Row::default();
        let mut now = (Idle, None);
        let got = changes(
            &mut row,
            &mut now,
            [
                Event::TurnStarted { turn: 1 },
                read(4_100, 8_100),
                read(4_120, 8_100),
                read(8_100, 8_100),
                Event::ThinkingDelta {
                    index: 0,
                    text: "hmm".into(),
                },
                Event::TextDelta {
                    index: 1,
                    text: "x".into(),
                },
                Event::TextDelta {
                    index: 1,
                    text: "y".into(),
                },
                started("bash cargo test parser"),
                Event::ToolOutput {
                    call: "c1".into(),
                    chunk: "ok\n".into(),
                },
                done.clone(),
                started("edit tests/parser.rs"),
                approval("edit tests/parser.rs"),
                done.clone(),
                changed("tests/parser.rs"),
                changed("src/lexer.rs"),
                changed("tests/parser.rs"),
                fin(StopReason::EndTurn),
            ],
        );
        assert_eq!(
            got,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Reading 4.1K of 8.1K"),
                said(Running, "Reading 8.1K of 8.1K"),
                said(Running, "Thinking"),
                said(Running, "Writing"),
                said(Running, "Running cargo test parser"),
                said(Running, "Waiting for the model"),
                said(Running, "Running edit tests/parser.rs"),
                said(NeedsApproval, "edit tests/parser.rs"),
                said(Running, "Waiting for the model"),
                said(Finished, "2 files changed"),
            ]
        );

        // A cloud model is waited for; a question shows its first line; an approved tool says
        // it runs again; errors show their first line, cut to fit.
        let mut row = Row::default();
        let mut now = (Idle, None);
        let long = format!("HTTP 500: {}\nmore", "overloaded ".repeat(10));
        let got = changes(
            &mut row,
            &mut now,
            [
                Event::TurnStarted { turn: 1 },
                started("bash cargo build"),
                approval("bash cargo build"),
                Event::ToolOutput {
                    call: "c1".into(),
                    chunk: "Compiling\n".into(),
                },
                done.clone(),
                Event::AskRequested(low_types::AskRequest {
                    id: low_types::RequestId(2),
                    question: "Run the whole   suite,\nor only the parser tests?".into(),
                    options: Vec::new(),
                }),
                Event::TextDelta {
                    index: 0,
                    text: "ok".into(),
                },
                fin(StopReason::Other {
                    detail: long.clone(),
                }),
            ],
        );
        let cut = got.last().unwrap().1.clone().unwrap();
        assert!(cut.chars().count() <= STATUS_DETAIL_MAX, "{cut}");
        assert!(
            cut.starts_with("HTTP 500: overloaded") && cut.ends_with('…'),
            "{cut}"
        );
        assert_eq!(
            got,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Running cargo build"),
                said(NeedsApproval, "bash cargo build"),
                said(Running, "Running cargo build"),
                said(Running, "Waiting for the model"),
                said(Asked, "Run the whole suite,"),
                said(Running, "Writing"),
                (Failed, Some(cut.clone())),
            ]
        );

        // Other endings; a turn without changes says nothing more; the user's own commands.
        for (reason, status, words) in [
            (
                StopReason::Other {
                    detail: "max_steps".into(),
                },
                Failed,
                Some("stopped at the step limit for one message"),
            ),
            (
                StopReason::ContextOverflow,
                Failed,
                Some("the context window is full"),
            ),
            (
                StopReason::Refusal { category: None },
                Finished,
                Some("the model declined"),
            ),
            (StopReason::EndTurn, Finished, None),
            (StopReason::Interrupted, Idle, None),
        ] {
            let mut now = (Idle, None);
            let got = changes(
                &mut row,
                &mut now,
                [Event::TurnStarted { turn: 2 }, fin(reason)],
            );
            assert_eq!(
                got.last().unwrap(),
                &(status, words.map(str::to_string)),
                "{status:?}"
            );
        }
        // The step limit, with the engine's notice before the end: its words.
        let mut now = (Idle, None);
        let got = changes(
            &mut row,
            &mut now,
            [
                Event::TurnStarted { turn: 3 },
                Event::Notice {
                    level: Level::Warn,
                    text: crate::engine::step_limit_notice(200),
                },
                fin(StopReason::Other {
                    detail: "max_steps".into(),
                }),
            ],
        );
        assert_eq!(
            got.last().unwrap(),
            &(
                Failed,
                Some("stopped after 200 steps, the limit for one message".into())
            )
        );
        let mut now = (Finished, Some("2 files changed".into()));
        let got = changes(&mut row, &mut now, [started("bash ls"), done]);
        assert_eq!(got, [said(Running, "Running ls"), (Idle, None)]);
    }

    #[test]
    fn an_allowed_call_runs_again_at_once_and_a_denied_one_waits_for_the_model() {
        use SessionStatus::*;
        let started = |call: &str, title: &str| Event::ToolStarted {
            call: call.into(),
            name: "bash".into(),
            title: title.into(),
            label: None,
        };
        let approval = |id, call: &str, title: &str| {
            Event::ApprovalRequested(low_types::ApprovalRequest {
                id: low_types::RequestId(id),
                call: low_types::ToolCall {
                    id: call.into(),
                    name: "bash".into(),
                    input: serde_json::json!({}),
                },
                kind: low_types::ToolKind::Execute,
                title: title.into(),
                label: None,
                preview: None,
                preview_kind: low_types::PreviewKind::Command,
                risk: Vec::new(),
                suggested_rule: None,
                scopes: Vec::new(),
                rules: Vec::new(),
                why: None,
                agent: None,
            })
        };
        let decided = |id, call: &str, allowed| Event::ApprovalDecided {
            request: low_types::RequestId(id),
            call: call.into(),
            allowed,
        };
        let done = |call: &str| Event::ToolFinished {
            call: call.into(),
            summary: Default::default(),
        };
        let mut row = Row::default();
        let mut now = (Idle, None);
        let got = changes(
            &mut row,
            &mut now,
            [
                Event::TurnStarted { turn: 1 },
                started("c1", "bash cargo test"),
                approval(1, "c1", "bash cargo test"),
                decided(1, "c1", true),
                Event::ToolOutput {
                    call: "c1".into(),
                    chunk: "ok\n".into(),
                },
                done("c1"),
                started("c2", "bash git push --force"),
                approval(2, "c2", "bash git push --force"),
                decided(2, "c2", false),
                done("c2"),
            ],
        );
        assert_eq!(
            got,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Running cargo test"),
                said(NeedsApproval, "bash cargo test"),
                // Before its first output.
                said(Running, "Running cargo test"),
                said(Running, "Waiting for the model"),
                said(Running, "Running git push --force"),
                said(NeedsApproval, "bash git push --force"),
                said(Running, "Waiting for the model"),
            ]
        );
    }

    #[test]
    fn a_compaction_runs_like_a_turn_and_ends_idle_unless_a_turn_goes_on() {
        use SessionStatus::*;
        let compaction = |in_turn| {
            Event::CompactionStarted(low_types::Compaction {
                tokens: 1940,
                in_turn,
            })
        };
        let progress = [
            Event::ReadProgress(low_types::ReadProgressInfo {
                processed: 100,
                total: 200,
                cached: 0,
                tok_per_s: 120.0,
            }),
            Event::BlockStart {
                index: 0,
                kind: low_types::BlockKind::Text,
                note: false,
            },
        ];
        let finished = Event::CompactionFinished {
            ok: true,
            stats: None,
        };
        // `/compact`: running while the summary is written, idle after.
        let mut row = Row::default();
        let mut now = (Finished, Some("1 file changed".into()));
        let events = std::iter::once(compaction(false))
            .chain(progress.clone())
            .chain([finished.clone()]);
        assert_eq!(
            changes(&mut row, &mut now, events),
            [said(Running, "Compacting the conversation"), (Idle, None)]
        );
        // Before a message: the turn goes on after it.
        let events = std::iter::once(compaction(true))
            .chain(progress)
            .chain([finished, Event::TurnStarted { turn: 2 }]);
        assert_eq!(
            changes(&mut row, &mut now, events),
            [
                said(Running, "Compacting the conversation"),
                said(Running, "Waiting for the model"),
            ]
        );
    }

    #[tokio::test]
    async fn the_host_says_what_a_session_is_doing() {
        use SessionStatus::*;
        let (home, host, mut rx) = host_with("worded", || {
            let mut t = mock_target("");
            t.provider = Arc::new(MockProvider::new([
                MockReply::tool("r1", "read", serde_json::json!({"path": "a.txt"}))
                    .with_thinking("Look first."),
                MockReply::tool(
                    "e1",
                    "edit",
                    serde_json::json!({"path": "a.txt", "old": "one", "new": "two"}),
                ),
                MockReply::tool(
                    "q1",
                    "ask",
                    serde_json::json!({"question": "Run the whole suite, or only the parser tests?"}),
                ),
                MockReply::text("done"),
            ]));
            t
        });
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let (_snap, events) = s.engine.attach().await.unwrap();
        answer_everything(s.engine.clone(), events);
        s.engine.send(Op::user("fix a.txt"));
        assert_eq!(
            worded(&mut rx, Finished).await,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Thinking"),
                said(Running, "Writing"),
                said(Running, "Running read a.txt"),
                said(Running, "Waiting for the model"),
                said(Running, "Writing"),
                said(Running, "Running edit a.txt"),
                said(NeedsApproval, "edit a.txt"),
                // Allowed: it runs again at once, before it ends.
                said(Running, "Running edit a.txt"),
                said(Running, "Waiting for the model"),
                said(Running, "Writing"),
                said(
                    Running,
                    "Running ask Run the whole suite, or only the parser tests?"
                ),
                said(Asked, "Run the whole suite, or only the parser tests?"),
                said(Running, "Waiting for the model"),
                said(Running, "Writing"),
                said(Finished, "1 file changed"),
            ]
        );
        assert_eq!(host.detail(&s.id).as_deref(), Some("1 file changed"));

        // Seeing it clears the words with the status.
        host.mark_seen(&s.id);
        assert_eq!(worded(&mut rx, Idle).await, [(Idle, None)]);
        assert_eq!(host.detail(&s.id), None);

        // The script has no more replies, so the next turn fails with the provider's error.
        s.engine.send(Op::user("again"));
        assert_eq!(
            worded(&mut rx, Failed).await,
            [
                said(Running, "Waiting for the model"),
                said(Failed, "mock script exhausted"),
            ]
        );
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A host whose sessions each get the next of `scripts`, in the order they open.
    fn scripted(
        tag: &str,
        scripts: Vec<Vec<MockReply>>,
    ) -> (PathBuf, Host, mpsc::UnboundedReceiver<AppEvent>) {
        let scripts = Arc::new(Mutex::new(std::collections::VecDeque::from(scripts)));
        host_with(tag, move || {
            let mut t = mock_target("");
            let next = scripts.lock().unwrap().pop_front().unwrap_or_default();
            t.provider = Arc::new(MockProvider::new(next));
            t
        })
    }

    /// One turn of an open session, answering every approval with `decision`: its events.
    async fn turn(s: &SessionHandle, text: &str, decision: low_types::Decision) -> Vec<Event> {
        let (_snap, mut events) = s.engine.attach().await.unwrap();
        s.engine.send(Op::user(text));
        let mut seen = Vec::new();
        loop {
            let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
                .await
                .expect("timed out")
                .expect("the engine stopped");
            if let Event::ApprovalRequested(r) = &e {
                s.engine.send(Op::Approval {
                    request: r.id,
                    decision: decision.clone(),
                });
            }
            let done = matches!(e, Event::TurnFinished { .. });
            seen.push(e);
            if done {
                return seen;
            }
        }
    }

    #[tokio::test]
    async fn allowing_for_the_project_saves_the_rule_which_only_a_trusted_project_reads() {
        use low_types::Decision;
        use serde_json::json;
        let read = |id: &str, file: &str| MockReply::tool(id, "read", json!({ "path": file }));
        let edit = |id: &str, file: &str, old: &str, new: &str| {
            MockReply::tool(id, "edit", json!({ "path": file, "old": old, "new": new }))
        };
        // A first session edits a.txt, approved "for this project", then b.txt; a second
        // session edits c.txt.
        let first = || {
            vec![
                read("r1", "a.txt"),
                edit("e1", "a.txt", "a0", "a1"),
                read("r2", "b.txt"),
                edit("e2", "b.txt", "b0", "b1"),
                MockReply::text("done"),
            ]
        };
        let second = || {
            vec![
                read("r3", "c.txt"),
                edit("e3", "c.txt", "c0", "c1"),
                MockReply::text("done"),
            ]
        };
        let (home, host, _rx) =
            scripted("project-rules", vec![first(), second(), first(), second()]);
        let asked = |events: &[Event]| {
            events
                .iter()
                .filter(|e| matches!(e, Event::ApprovalRequested(_)))
                .count()
        };
        let said = |events: &[Event], words: &str| {
            events.iter().any(
                |e| matches!(e, Event::Notice { level: Level::Info, text } if text.contains(words)),
            )
        };
        let theirs = "# Rules for this repository.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # the tests are safe\n]\n";
        for trusted in [true, false] {
            let dir = home.join(if trusted { "trusted" } else { "untrusted" });
            std::fs::create_dir_all(dir.join(".low")).unwrap();
            for n in ["a", "b", "c"] {
                std::fs::write(dir.join(format!("{n}.txt")), format!("{n}0\n")).unwrap();
            }
            let file = dir.join(".low").join("settings.toml");
            std::fs::write(&file, theirs).unwrap();
            let p = host.add_project(&dir).unwrap();
            let flags = ProjectFlags {
                trusted: Some(trusted),
                ..Default::default()
            };
            host.set_project_flags(&p.id, flags).unwrap();
            let open = || {
                host.open(OpenSession::New {
                    profile: None,
                    project: p.id.clone(),
                    model: None,
                })
            };

            // The rule goes into the file, next to the project's own, comments and all; it
            // is allowed at once, so b.txt is not asked about.
            let s = open().await.unwrap();
            let events = turn(&s, "change a and b", Decision::AllowProject).await;
            assert_eq!(asked(&events), 1, "trusted: {trusted}");
            assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b1\n");
            assert_eq!(
                std::fs::read_to_string(&file).unwrap(),
                "# Rules for this repository.\n[permissions]\nallow = [\n  \"bash(cargo test*)\", # the tests are safe\n  \"edit(*)\",\n]\n"
            );
            assert!(said(&events, "saved `edit(*)` to .low/settings.toml"));
            assert_eq!(said(&events, "once you trust this project"), !trusted);
            host.close(&s.id);

            // The next session reads it only in the trusted project; elsewhere it asks again
            // (and is told no here).
            let s = open().await.unwrap();
            let events = turn(&s, "change c", Decision::Deny { feedback: None }).await;
            let c = std::fs::read_to_string(dir.join("c.txt")).unwrap();
            if trusted {
                assert_eq!((asked(&events), c.as_str()), (0, "c1\n"));
            } else {
                assert_eq!((asked(&events), c.as_str()), (1, "c0\n"));
            }
            host.close(&s.id);
        }
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A local model that says how far it read before each reply.
    struct Reads {
        inner: MockProvider,
        progress: Vec<(u32, u32)>,
    }

    #[async_trait::async_trait]
    impl low_providers::Provider for Reads {
        fn id(&self) -> &str {
            "local"
        }
        fn kind(&self) -> ProviderKind {
            ProviderKind::LlamaServer
        }
        async fn list_models(
            &self,
        ) -> Result<Vec<low_types::ModelInfo>, low_providers::ProviderError> {
            self.inner.list_models().await
        }
        async fn stream(
            &self,
            req: low_providers::ChatRequest,
            cancel: low_providers::CancellationToken,
        ) -> Result<low_providers::EventStream, low_providers::ProviderError> {
            use futures_util::StreamExt;
            let rest = self.inner.stream(req, cancel).await?;
            let read: Vec<_> = self
                .progress
                .iter()
                .map(|&(processed, total)| {
                    Ok(low_types::StreamEvent::ReadProgress {
                        processed,
                        total,
                        cached: 0,
                        ms: 100.0,
                    })
                })
                .collect();
            Ok(Box::pin(futures_util::stream::iter(read).chain(rest)))
        }
        fn cache_profile(&self) -> low_providers::CacheProfile {
            self.inner.cache_profile()
        }
    }

    #[tokio::test]
    async fn a_local_model_says_how_far_it_has_read() {
        use SessionStatus::*;
        let (home, host, mut rx) = host_with("reading", || {
            let mut t = mock_target("");
            t.provider = Arc::new(Reads {
                inner: MockProvider::new([MockReply::text("done")]),
                progress: vec![(4_100, 8_100), (4_120, 8_100), (8_100, 8_100)],
            });
            t.kind = ProviderKind::LlamaServer;
            t.label = "local/demo".into();
            t
        });
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        s.engine.send(Op::user("hi"));
        assert_eq!(
            worded(&mut rx, Finished).await,
            [
                said(Running, "Waiting for the model"),
                said(Running, "Reading 4.1K of 8.1K"),
                said(Running, "Reading 8.1K of 8.1K"),
                said(Running, "Writing"),
                (Finished, None),
            ]
        );
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_users_shell_commands_run_then_go_idle() {
        use SessionStatus::*;
        let (home, host, mut rx) = host("shell");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let (_snap, mut events) = s.engine.attach().await.unwrap();
        let shell = |command: &str| Op::Command {
            command: low_types::Command::RunShell {
                command: command.into(),
                add_to_context: false,
            },
        };

        s.engine.send(shell("echo hi"));
        assert_eq!(statuses(&mut rx, 2).await, [Running, Idle]);

        // `ask` mode: the sidebar shows the approval, then the command running.
        s.engine.send(shell("touch made.txt && echo made"));
        assert_eq!(statuses(&mut rx, 2).await, [Running, NeedsApproval]);
        let request = loop {
            if let Some(Event::ApprovalRequested(r)) = events.recv().await {
                break r.id;
            }
        };
        s.engine.send(Op::Approval {
            request,
            decision: low_types::Decision::AllowOnce,
        });
        assert_eq!(statuses(&mut rx, 2).await, [Running, Idle]);
        assert!(dir.join("made.txt").exists());

        // A turn still ends as finished.
        s.engine.send(Op::user("hi"));
        assert_eq!(statuses(&mut rx, 2).await, [Running, Finished]);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn runs_sessions_in_two_projects_at_once_and_resumes_them() {
        let (home, host, mut rx) = host("two");
        let a = home.join("alpha");
        let b = home.join("beta");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let pa = host.add_project(&a).unwrap();
        let pb = host.add_project(&b).unwrap();

        let sa = host
            .open(OpenSession::New {
                profile: None,
                project: pa.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let sb = host
            .open(OpenSession::New {
                profile: None,
                project: pb.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        assert_ne!(sa.id, sb.id);
        assert_eq!(host.open_sessions().len(), 2);

        sa.engine.send(Op::user("first in alpha"));
        sb.engine.send(Op::user("first in beta"));
        let mut finished = BTreeSet::new();
        while finished.len() < 2 {
            if let AppEvent::Status {
                id,
                status: SessionStatus::Finished,
                ..
            } = wait_for(&mut rx, |e| matches!(e, AppEvent::Status { .. })).await
            {
                finished.insert(id);
            }
        }
        assert!(finished.contains(&sa.id) && finished.contains(&sb.id));
        assert_eq!(host.status(&sa.id), SessionStatus::Finished);

        // Closed sessions are listed from disk and can be resumed with their history.
        host.close(&sa.id);
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionClosed { .. })).await;
        let listed = host.sessions(&pa.id);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].title, "first in alpha");
        // Give the engine a moment to release its lock.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let again = host
            .open(OpenSession::Resume {
                project: pa.id.clone(),
                id: sa.id.clone(),
            })
            .await
            .unwrap();
        let (snap, _rx) = again.engine.attach().await.unwrap();
        assert_eq!(snap.session.id, sa.id);
        assert!(!snap.items.is_empty(), "history restored");
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn seeing_a_session_clears_finished_only() {
        let (home, host, mut rx) = host("seen");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        s.engine.send(Op::user("hi"));
        wait_for(&mut rx, |e| {
            matches!(
                e,
                AppEvent::Status {
                    status: SessionStatus::Finished,
                    ..
                }
            )
        })
        .await;
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;

        host.mark_seen(&s.id);
        assert_eq!(host.status(&s.id), SessionStatus::Idle);
        assert_eq!(
            rx.try_recv().ok(),
            Some(AppEvent::Status {
                agents: 0,
                id: s.id.clone(),
                status: SessionStatus::Idle,
                detail: None,
            })
        );
        host.mark_seen(&s.id);
        assert!(rx.try_recv().is_err(), "nothing to clear");

        // The mock has no second reply, so this turn fails; seeing it keeps the failure.
        s.engine.send(Op::user("again"));
        wait_for(&mut rx, |e| {
            matches!(
                e,
                AppEvent::Status {
                    status: SessionStatus::Failed,
                    ..
                }
            )
        })
        .await;
        host.mark_seen(&s.id);
        assert_eq!(host.status(&s.id), SessionStatus::Failed);
        host.mark_seen(&SessionId("not-open".into()));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn renames_open_and_closed_sessions_and_keeps_them_after_reopening() {
        let (home, host, mut rx) = host("rename");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        s.engine.send(Op::user("fix the parser"));
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;
        assert_eq!(host.sessions(&p.id)[0].title, "fix the parser");

        // Open: the engine writes it, and the list shows it at once.
        host.rename_session(&p.id, &s.id, "  Parser\n fixes ")
            .unwrap();
        assert_eq!(
            wait_for(&mut rx, |e| matches!(e, AppEvent::Titled { .. })).await,
            AppEvent::Titled {
                id: s.id.clone(),
                title: "Parser fixes".into()
            }
        );
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;
        assert_eq!(host.sessions(&p.id)[0].title, "Parser fixes");
        host.close(&s.id);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let listed = host.sessions(&p.id);
        assert_eq!(listed[0].title, "Parser fixes", "in the log now");

        // Closed: appended to the log, which keeps its time.
        let log = host.log_path(&p, &s.id);
        let old = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        std::fs::File::options()
            .append(true)
            .open(&log)
            .unwrap()
            .set_modified(old)
            .unwrap();
        host.rename_session(&p.id, &s.id, "Parser and lexer")
            .unwrap();
        let listed = host.sessions(&p.id);
        assert_eq!(listed[0].title, "Parser and lexer");
        assert_eq!(listed[0].updated, 1_700_000_000);

        let again = host
            .open(OpenSession::Resume {
                project: p.id.clone(),
                id: s.id.clone(),
            })
            .await
            .unwrap();
        let (snap, _rx) = again.engine.attach().await.unwrap();
        assert_eq!(snap.session.title.as_deref(), Some("Parser and lexer"));

        assert!(matches!(
            host.rename_session(&p.id, &s.id, " \n "),
            Err(HostError::Invalid(_))
        ));
        assert!(matches!(
            host.rename_session(&ProjectId("000000000000".into()), &s.id, "x"),
            Err(HostError::UnknownProject)
        ));
        assert!(matches!(
            host.rename_session(&p.id, &SessionId("20250101-0000-zzzzzz".into()), "x"),
            Err(HostError::UnknownSession)
        ));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_configuration_read_again_reaches_the_open_sessions() {
        let (home, host, mut rx) = host("reconfigure");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let (_snap, mut events) = s.engine.attach().await.unwrap();
        let told = Arc::new(Mutex::new(None));
        let t = told.clone();
        host.on_reload(move |c| *t.lock().unwrap() = Some(c.context.warn_pct));
        let file = host.paths().config_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "[context]\nwarn_pct = 35\n").unwrap();
        host.reload_config().unwrap();
        assert_eq!(*told.lock().unwrap(), Some(35));
        let m = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(Event::Context(m)) = events.recv().await {
                    break m;
                }
            }
        })
        .await
        .expect("the open session reads it at once");
        assert_eq!(m.warn_at, (m.window - m.reserved_output) * 35 / 100);
        // A file that does not read reaches nobody.
        std::fs::write(&file, "[context\n").unwrap();
        assert!(host.reload_config().is_err());
        assert_eq!(*told.lock().unwrap(), Some(35));
        while rx.try_recv().is_ok() {}
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_new_session_is_a_draft_until_something_is_said() {
        let (home, host, mut rx) = host("draft");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let new = || OpenSession::New {
            profile: None,
            project: p.id.clone(),
            model: None,
        };
        let files = || {
            let key = host.sessions_dir_of(&p);
            std::fs::read_dir(key)
                .map(|rd| {
                    rd.flatten()
                        .filter(|e| e.path().extension().is_some_and(|x| x == "jsonl"))
                        .count()
                })
                .unwrap_or(0)
        };

        // Opened, a mode chosen, a title given, and left: nothing on disk, nothing listed.
        let s = host.open(new()).await.unwrap();
        s.engine.send(Op::SetMode {
            mode: low_types::PermissionMode::Plan,
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(files(), 0);
        assert!(host.sessions(&p.id).is_empty());
        host.close(&s.id);
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(files(), 0);
        assert!(host.sessions(&p.id).is_empty());
        assert!(!host.log_path(&p, &s.id).exists());
        while rx.try_recv().is_ok() {}

        // The first message makes it a session: written, then listed with its title.
        let s = host.open(new()).await.unwrap();
        s.engine.send(Op::user("fix the parser"));
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;
        let listed = host.sessions(&p.id);
        assert_eq!(listed.len(), 1);
        assert_eq!(
            (listed[0].id.clone(), listed[0].title.as_str()),
            (s.id.clone(), "fix the parser")
        );
        assert!(host.log_path(&p, &s.id).is_file());
        host.close(&s.id);
        tokio::time::sleep(Duration::from_millis(50)).await;
        while rx.try_recv().is_ok() {}

        // So does a command the user runs.
        let s = host.open(new()).await.unwrap();
        s.engine.send(Op::Command {
            command: low_types::Command::RunShell {
                command: "echo hi".into(),
                add_to_context: false,
            },
        });
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(host.log_path(&p, &s.id).is_file());
        assert_eq!(host.sessions(&p.id).len(), 2);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn archiving_hides_a_session_and_unarchiving_brings_it_back() {
        let (home, host, mut rx) = host("archive");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let mut ids = Vec::new();
        for text in ["first", "second"] {
            let s = host
                .open(OpenSession::New {
                    profile: None,
                    project: p.id.clone(),
                    model: None,
                })
                .await
                .unwrap();
            s.engine.send(Op::user(text));
            wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;
            host.close(&s.id);
            ids.push(s.id);
            // The close's own SessionsChanged is not the next session's turn.
            tokio::time::sleep(Duration::from_millis(50)).await;
            while rx.try_recv().is_ok() {}
        }
        assert_eq!(host.sessions(&p.id).len(), 2);
        assert!(host.sessions_archived(&p.id).is_empty());

        host.archive_session(&p.id, &ids[0], true).unwrap();
        assert_eq!(
            rx.try_recv().ok(),
            Some(AppEvent::SessionsChanged {
                project: p.id.clone()
            })
        );
        let listed: Vec<SessionId> = host.sessions(&p.id).into_iter().map(|m| m.id).collect();
        assert_eq!(listed, vec![ids[1].clone()]);
        let archived = host.sessions_archived(&p.id);
        assert_eq!(archived.len(), 1);
        assert_eq!(
            (archived[0].id.clone(), archived[0].title.as_str()),
            (ids[0].clone(), "first")
        );
        assert!(host.log_path(&p, &ids[0]).is_file(), "the log stays");
        host.archive_session(&p.id, &ids[0], true).unwrap();
        assert!(rx.try_recv().is_err(), "already archived");
        assert!(matches!(
            host.archive_session(&p.id, &SessionId("20250101-0000-zzzzzz".into()), true),
            Err(HostError::UnknownSession)
        ));
        assert!(matches!(
            host.archive_session(&ProjectId("000000000000".into()), &ids[0], false),
            Err(HostError::UnknownProject)
        ));

        // Kept across restarts, and undone.
        host.shutdown().await;
        drop(host);
        let (again, mut rx) = start(&home);
        assert_eq!(again.sessions(&p.id).len(), 1);
        again.archive_session(&p.id, &ids[0], false).unwrap();
        wait_for(&mut rx, |e| matches!(e, AppEvent::SessionsChanged { .. })).await;
        assert_eq!(again.sessions(&p.id).len(), 2);
        assert!(again.sessions_archived(&p.id).is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn allow_everything_is_chosen_only_after_the_projects_confirmation() {
        use low_types::PermissionMode;
        let (home, host, _rx) = host("allow-all");
        std::fs::create_dir_all(home.join("config")).unwrap();
        std::fs::write(
            home.join("config/config.toml"),
            "[permissions]\nask = [\"bash(git push*)\"]\ndeny = [\"bash(rm -rf*)\"]\n",
        )
        .unwrap();
        host.reload_config().unwrap();
        let dir = home.join("api-server");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let info = host.allow_all_info(&p.id).unwrap();
        assert!(!info.acked && !info.sandbox);
        assert_eq!(info.ask_rules, ["bash(git push*)"]);
        assert_eq!(info.deny_rules, ["bash(rm -rf*)"]);
        assert!(matches!(
            host.allow_all_info(&ProjectId("000000000000".into())),
            Err(HostError::UnknownProject)
        ));

        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let (snap, mut events) = s.engine.attach().await.unwrap();
        assert_eq!(snap.modes.last(), Some(&PermissionMode::AllowAll));
        // Not confirmed: a notice, and no change.
        s.engine.send(Op::SetMode {
            mode: PermissionMode::AllowAll,
        });
        let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&e, Event::Notice { text, .. } if text.contains("confirmation")),
            "{e:?}"
        );
        // Confirmed while the session is open: it applies at once, and is kept.
        host.ack_allow_all(&p.id).unwrap();
        assert!(host.allow_all_info(&p.id).unwrap().acked);
        assert!(crate::acks::Acks::load(host.paths()).acked(&dir));
        s.engine.send(Op::SetMode {
            mode: PermissionMode::AllowAll,
        });
        let e = tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            e,
            Event::ModeChanged {
                mode: PermissionMode::AllowAll
            }
        );
        assert_eq!(host.acks_count(), 1);
        // Forgotten: asked again next time.
        host.forget_acks().unwrap();
        assert_eq!(host.acks_count(), 0);
        assert!(!host.allow_all_info(&p.id).unwrap().acked);
        assert!(!crate::acks::Acks::load(host.paths()).acked(&dir));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn project_flags_change_persist_and_are_announced() {
        let (home, host, mut rx) = host("flags");
        let dir = home.join("parsekit");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        wait_for(&mut rx, |e| matches!(e, AppEvent::ProjectsChanged)).await;
        assert!(!p.pinned && !p.trusted);

        let flags = ProjectFlags {
            scratch: None,
            work_here: None,
            pinned: Some(true),
            trusted: Some(true),
            name: Some("Parser kit".into()),
        };
        let now = host.set_project_flags(&p.id, flags.clone()).unwrap();
        assert!(now.pinned && now.trusted);
        assert_eq!(now.name, "Parser kit");
        wait_for(&mut rx, |e| matches!(e, AppEvent::ProjectsChanged)).await;
        assert_eq!(host.projects(), vec![now.clone()]);
        // Only the name changes; the flags stay.
        let renamed = host
            .set_project_flags(
                &p.id,
                ProjectFlags {
                    name: Some(String::new()),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(renamed.name, "parsekit", "back to the folder's name");
        assert!(renamed.pinned && renamed.trusted);
        assert!(matches!(
            host.set_project_flags(&ProjectId("000000000000".into()), flags),
            Err(HostError::UnknownProject)
        ));

        // Saved: a host started later reads them back.
        host.shutdown().await;
        drop(host);
        let (again, _rx) = start(&home);
        assert_eq!(again.project(&p.id), Some(renamed));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The owner's case: a terminal `low` run in the home folder left a session there, so
    /// the home folder became a project. It is listed as broad (a new chat asks, and one
    /// started without naming a project goes to a scratch folder), until "Work here".
    #[tokio::test]
    async fn a_home_folder_project_is_broad_until_work_here() {
        let home = std::env::temp_dir().join(format!("low-host-broad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let me = home.join("me");
        std::fs::create_dir_all(&me).unwrap();
        let me = low_types::fs::canonicalize(&me).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let dir = paths.sessions_dir().join(engine::project_key(&me));
        std::fs::create_dir_all(&dir).unwrap();
        let mut log = crate::session::SessionLog::open(&dir.join("s1.jsonl")).unwrap();
        log.write(&crate::session::Record::Session {
            shell: None,
            forked_from: None,
            profile: None,
            v: 1,
            id: SessionId("s1".into()),
            cwd: me.display().to_string(),
            created: "2026-11-30 10:00".into(),
            model: "mock/m".into(),
            low: "0.1.0".into(),
        });
        log.write(&crate::session::Record::Shell {
            command: "ls".into(),
        });
        drop(log);
        let start_in = |me: &Path| {
            let mut cfg = HostConfig::new(paths.clone());
            cfg.targets = Some(Arc::new(|_req: &ModelRequest| Ok(mock_target("done"))));
            cfg.home = Some(me.to_path_buf());
            Host::start(cfg)
        };
        let (host, _rx) = start_in(&me);
        let listed = host.projects();
        let mine = listed.iter().find(|p| p.path == me).expect("discovered");
        assert_eq!(mine.broad, Some(low_types::Broad::Home));
        assert_eq!(host.broad(&me), Some(low_types::Broad::Home));
        assert_eq!(
            host.broad(&me.join("Downloads")),
            Some(low_types::Broad::Wide)
        );
        // What a new chat goes to instead: a scratch folder, never broad.
        let scratch = host.scratch_project().unwrap();
        assert!(scratch.scratch && scratch.trusted && scratch.broad.is_none());
        // The project is kept; "Work here" remembers the folder.
        let now = host
            .set_project_flags(
                &mine.id,
                ProjectFlags {
                    work_here: Some(true),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(now.broad, None);
        assert_eq!(host.broad(&me), None);
        assert!(crate::acks::Acks::load(&paths).works_here(&me));
        host.shutdown().await;
        drop(host);
        let (again, _rx) = start_in(&me);
        assert_eq!(again.project(&mine.id).unwrap().broad, None, "remembered");
        again.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn refuses_a_session_open_in_another_process() {
        let (home, host, mut rx) = host("locked");
        let p = home.join("proj");
        std::fs::create_dir_all(&p).unwrap();
        let proj = host.add_project(&p).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: proj.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        s.engine.send(Op::user("hi"));
        wait_for(&mut rx, |e| {
            matches!(
                e,
                AppEvent::Status {
                    status: SessionStatus::Finished,
                    ..
                }
            )
        })
        .await;
        host.close(&s.id);
        tokio::time::sleep(Duration::from_millis(50)).await;
        let log = host
            .sessions_dir_of(&host.project(&proj.id).unwrap())
            .join(format!("{}.jsonl", s.id.0));
        std::fs::write(
            crate::session::lock::lock_path(&log),
            r#"{"pid":1,"owner":"terminal"}"#,
        )
        .unwrap();
        let err = host
            .open(OpenSession::Resume {
                project: proj.id.clone(),
                id: s.id.clone(),
            })
            .await
            .err()
            .expect("refused");
        assert_eq!(
            err.to_string(),
            "this session is open in another LOW process (terminal, pid 1); close it there first"
        );
        let HostError::OpenElsewhere(holder) = err else {
            panic!("{err:?}")
        };
        assert_eq!(
            holder,
            Holder {
                pid: 1,
                app: Some("terminal".into())
            }
        );
        // Its log is not written to by a rename either.
        let before = std::fs::read_to_string(&log).unwrap();
        let err = host
            .rename_session(&proj.id, &s.id, "Mine now")
            .unwrap_err();
        assert!(matches!(err, HostError::OpenElsewhere(_)), "{err:?}");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), before);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_moved_project_keeps_its_sessions_trust_and_archive() {
        let (home, host, mut rx) = host("relocate");
        let old = home.join("api-server");
        std::fs::create_dir_all(&old).unwrap();
        let proj = host.add_project(&old).unwrap();
        host.set_project_flags(
            &proj.id,
            ProjectFlags {
                trusted: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let s = host
                .open(OpenSession::New {
                    profile: None,
                    project: proj.id.clone(),
                    model: None,
                })
                .await
                .unwrap();
            s.engine.send(Op::user("hi"));
            wait_for(&mut rx, |e| {
                matches!(e, AppEvent::Status { id, status: SessionStatus::Finished, .. } if *id == s.id)
            })
            .await;
            ids.push(s.id.clone());
        }
        // The first is closed and archived; the second stays open.
        host.close(&ids[0]);
        tokio::time::sleep(Duration::from_millis(50)).await;
        host.archive_session(&proj.id, &ids[0], true).unwrap();
        let open = host.engine(&ids[1]).unwrap();
        let (_, mut events) = open.attach().await.unwrap();

        // The folder moves; the project shows it missing until it is located.
        let new = home.join("moved/api");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::rename(&old, &new).unwrap();
        assert!(host.project(&proj.id).unwrap().missing);
        // The open session hears its folder is gone at its next turn.
        open.send(Op::user("still there?"));
        let gone = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(Event::Problem(Some(p))) = events.recv().await {
                    return p;
                }
            }
        })
        .await
        .unwrap();
        assert!(matches!(
            gone,
            low_types::SessionProblem::FolderMissing { .. }
        ));
        while rx.try_recv().is_ok() {}
        let moved = host.relocate_project(&proj.id, &new).await.unwrap();
        assert_eq!(moved.id, proj.id, "the id stays");
        assert_eq!(moved.path, low_types::fs::canonicalize(&new).unwrap());
        assert_eq!(
            moved.name, "api",
            "the old folder's name becomes the new one's"
        );
        assert!(moved.trusted && !moved.missing, "{moved:?}");
        let mut said = Vec::new();
        while let Ok(e) = rx.try_recv() {
            said.push(e);
        }
        assert!(said.contains(&AppEvent::ProjectsChanged), "{said:?}");
        assert!(said.contains(&AppEvent::SessionsChanged {
            project: proj.id.clone()
        }));
        let listed: Vec<SessionId> = host.sessions(&proj.id).into_iter().map(|m| m.id).collect();
        assert_eq!(listed, [ids[1].clone()]);
        let archived: Vec<SessionId> = host
            .sessions_archived(&proj.id)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(archived, [ids[0].clone()], "still archived");
        // The open session started again in the new folder, and its banner went.
        let cleared = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Some(Event::Problem(p)) = events.recv().await {
                    return p;
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(cleared, None);
        let (snap, _) = open.attach().await.unwrap();
        assert_eq!(snap.session.cwd, moved.path.display().to_string());
        assert_eq!(snap.problem, None);
        host.close(&ids[1]);
        // A saved session opens from where it is now, in the new folder.
        let s = host
            .open(OpenSession::Resume {
                project: proj.id.clone(),
                id: ids[0].clone(),
            })
            .await
            .unwrap();
        let (snap, _) = s.engine.attach().await.unwrap();
        assert_eq!(snap.session.cwd, moved.path.display().to_string());
        host.close(&s.id);
        // Adding the new folder finds the project, not a second one.
        assert_eq!(host.add_project(&new).unwrap().id, proj.id);
        assert_eq!(host.projects().len(), 1);
        // Another project's folder is refused, and so is one that is not there.
        let other = home.join("other");
        std::fs::create_dir_all(&other).unwrap();
        host.add_project(&other).unwrap();
        let err = host.relocate_project(&proj.id, &other).await.unwrap_err();
        assert!(
            err.to_string().contains("is already the project other"),
            "{err}"
        );
        let err = host
            .relocate_project(&proj.id, &home.join("nowhere"))
            .await
            .unwrap_err();
        assert!(matches!(err, HostError::Invalid(_)), "{err:?}");
        let err = host
            .relocate_project(&ProjectId("nope".into()), &new)
            .await
            .unwrap_err();
        assert!(matches!(err, HostError::UnknownProject), "{err:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn listing_models_reads_an_unread_plan_list_again() {
        use crate::auth::chatgpt::{LoginOptions, LoginProgress, login};
        use crate::auth::fake::{FAKE_MODELS, FakeOpenAi};
        let fake = FakeOpenAi::start().await;
        let home = std::env::temp_dir().join(format!("low-host-retry-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = HostConfig::new(paths.clone());
        cfg.endpoints = crate::setup::Endpoints::all_at(&fake.url);
        cfg.key_store = Some(Arc::new(crate::secrets::MemoryKeyStore::new()));
        let (host, mut rx) = Host::start(cfg);

        // Signed in, but the plan's list cannot be read.
        let keys = host.inner.jobs.env().keys.clone();
        let (tx, mut urls) = mpsc::unbounded_channel();
        let on = move |p: LoginProgress| {
            if let LoginProgress::OpenUrl(u) = p {
                let _ = tx.send(u);
            }
        };
        let browser = async {
            if let Some(url) = urls.recv().await {
                fake.browse(&url).await.unwrap();
            }
        };
        let opts = LoginOptions {
            slot: "chatgpt".into(),
            timeout: Duration::from_secs(10),
            ..LoginOptions::default()
        };
        let ep = fake.endpoints();
        let (r, ()) = tokio::join!(
            login(
                &keys,
                &paths,
                &ep,
                opts,
                &on,
                low_providers::CancellationToken::new()
            ),
            browser
        );
        assert!(r.unwrap().account.plan_usage);
        fake.set_models("not a list");
        host.refresh_models();
        tokio::time::timeout(Duration::from_secs(10), async {
            while host.inner.models.lock().unwrap().pending {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("the read ends");
        assert!(host.inner.models.lock().unwrap().unread);
        let plan = |rows: &[low_types::ModelRow]| {
            rows.iter()
                .filter(|r| r.source == low_types::ModelRowSource::ChatgptPlan)
                .count()
        };

        // Retry: listing the models again reads the plan's list, in the background.
        fake.set_models(FAKE_MODELS);
        assert_eq!(plan(&host.model_rows()), 0, "what is cached, at once");
        wait_for(&mut rx, |e| *e == AppEvent::ModelsChanged).await;
        assert!(plan(&host.model_rows()) > 0);
        assert!(!host.inner.models.lock().unwrap().unread);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Sign `host` in to the fake's ChatGPT plan, on the slot `chatgpt`.
    async fn sign_in_to(host: &Host, paths: &Paths, fake: &crate::auth::fake::FakeOpenAi) {
        use crate::auth::chatgpt::{LoginOptions, LoginProgress, login};
        let keys = host.inner.jobs.env().keys.clone();
        let (tx, mut urls) = mpsc::unbounded_channel();
        let on = move |p: LoginProgress| {
            if let LoginProgress::OpenUrl(u) = p {
                let _ = tx.send(u);
            }
        };
        let browser = async {
            if let Some(url) = urls.recv().await {
                fake.browse(&url).await.unwrap();
            }
        };
        let opts = LoginOptions {
            slot: "chatgpt".into(),
            timeout: Duration::from_secs(10),
            ..LoginOptions::default()
        };
        let ep = fake.endpoints();
        let cancel = low_providers::CancellationToken::new();
        let (r, ()) = tokio::join!(login(&keys, paths, &ep, opts, &on, cancel), browser);
        assert!(r.unwrap().account.plan_usage);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chatgpt_session_opens_without_waiting_for_the_plans_model_list() {
        use crate::auth::fake::FakeOpenAi;
        let fake = FakeOpenAi::start().await;
        let (home, paths) = home_with("plan-open", "");
        std::fs::create_dir_all(home.join("proj")).unwrap();
        let mut cfg = HostConfig::new(paths.clone());
        cfg.endpoints = crate::setup::Endpoints::all_at(&fake.url);
        cfg.key_store = Some(Arc::new(crate::secrets::MemoryKeyStore::new()));
        let (host, _rx) = Host::start(cfg);
        sign_in_to(&host, &paths, &fake).await;
        let project = host.add_project(&home.join("proj")).unwrap();
        // The plan's model list takes far longer to come than opening may.
        let slow = Duration::from_secs(4);
        fake.set_delay("/v1/models", slow);
        let open = async |req: OpenSession| {
            let t = std::time::Instant::now();
            let s = tokio::time::timeout(slow, host.open(req))
                .await
                .expect("opening waited for the plan's model list")
                .unwrap();
            assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
            let (snap, _) = s.engine.attach().await.unwrap();
            (s, snap)
        };

        // Never read before: a provisional window, and no request at all.
        let (s, snap) = open(OpenSession::New {
            profile: None,
            project: project.id.clone(),
            model: Some("chatgpt/gpt-6.1-sol".into()),
        })
        .await;
        assert_eq!(snap.meter.window, 128_000);
        assert!(fake.requests_to("/v1/models").is_empty());
        // The first turn settles it from the plan's list before its request.
        fake.set_delay("/v1/models", Duration::ZERO);
        turn(&s, "Hi", low_types::Decision::AllowOnce).await;
        let (snap, _) = s.engine.attach().await.unwrap();
        assert_eq!(snap.meter.window, 200_000, "the plan's window");
        assert_eq!(fake.requests_to("/v1/models").len(), 1);
        host.close(&s.id);

        // Resumed, with the list as it was read: its window at once, still no request.
        fake.set_delay("/v1/models", slow);
        let (s, snap) = open(OpenSession::Resume {
            project: project.id.clone(),
            id: s.id.clone(),
        })
        .await;
        assert_eq!(snap.meter.window, 200_000);
        turn(&s, "Again", low_types::Decision::AllowOnce).await;
        assert_eq!(
            fake.requests_to("/v1/models").len(),
            1,
            "nothing to ask again"
        );
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    fn home_with(tag: &str, config: &str) -> (PathBuf, Paths) {
        let home = std::env::temp_dir().join(format!("low-host-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join("config")).unwrap();
        std::fs::write(home.join("config/config.toml"), config).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        (home, paths)
    }

    #[tokio::test]
    async fn a_config_that_does_not_read_is_a_problem_until_it_reads_again() {
        let (home, paths) = home_with("config-problem", "# mine\ndefault_model = 3\n");
        let mut cfg = HostConfig::new(paths.clone());
        cfg.targets = Some(Arc::new(|_req: &ModelRequest| Ok(mock_target("done"))));
        let (host, mut rx) = Host::start(cfg);
        let AppEvent::ConfigProblem { problem: Some(p) } =
            wait_for(&mut rx, |e| matches!(e, AppEvent::ConfigProblem { .. })).await
        else {
            panic!("no problem");
        };
        assert_eq!(p.file, Paths::pretty(&paths.config_file()));
        assert_eq!(p.line, Some(2));
        assert!(
            !p.message.contains('\n') && !p.message.is_empty(),
            "{}",
            p.message
        );
        assert_eq!(host.config_problem(), Some(p));
        assert_eq!(host.config(), Config::default(), "defaults");

        std::fs::write(paths.config_file(), "default_model = \"mock/demo\"\n").unwrap();
        host.reload_config().unwrap();
        let e = wait_for(&mut rx, |e| matches!(e, AppEvent::ConfigProblem { .. })).await;
        assert_eq!(e, AppEvent::ConfigProblem { problem: None });
        assert_eq!(host.config_problem(), None);
        assert_eq!(host.config().default_model.as_deref(), Some("mock/demo"));

        // Broken again: said at each reload, and the config read before stays.
        std::fs::write(paths.config_file(), "[ui\n").unwrap();
        assert!(host.reload_config().is_err());
        let AppEvent::ConfigProblem { problem: Some(p) } =
            wait_for(&mut rx, |e| matches!(e, AppEvent::ConfigProblem { .. })).await
        else {
            panic!("no problem");
        };
        assert_eq!(p.line, Some(1));
        assert_eq!(host.config().default_model.as_deref(), Some("mock/demo"));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// "Starts" `tiny` and `other` at once; manages both, so sessions on them go through
    /// the hub.
    struct Fake;

    #[async_trait::async_trait]
    impl Starter for Fake {
        async fn ensure(
            &self,
            cfg: &Config,
            model: &str,
            _progress: &dyn crate::local_hub::LoadProgress,
            _cancel: &low_providers::CancellationToken,
        ) -> Result<crate::local::LocalTarget, crate::local::LocalSetupError> {
            let rec = low_local::server::ServerRecord {
                model_id: model.into(),
                pid: std::process::id(),
                port: 9,
                api_key: "key".into(),
                base_url: "http://127.0.0.1:9/v1".into(),
                model_path: "/models/x.gguf".into(),
                spec_hash: "fake".into(),
                log: "/dev/null".into(),
                started_unix: 1,
                n_ctx: Some(32_768),
            };
            Ok(crate::local::target_of(cfg, rec, true, None))
        }
        async fn stop(&self, _model: &str) -> Result<bool, crate::local::LocalSetupError> {
            Ok(true)
        }
        fn list(&self) -> Vec<low_local::server::ServerRecord> {
            Vec::new()
        }
        fn alive(&self, _record: &low_local::server::ServerRecord) -> bool {
            true
        }
        fn manages(&self, _model: &str) -> bool {
            true
        }
    }

    #[tokio::test]
    async fn a_local_model_is_removed_unless_a_session_uses_it_or_it_runs() {
        let dir = std::env::temp_dir().join(format!("low-host-rm-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let tiny = dir.join("tiny.gguf");
        let other = dir.join("other.gguf");
        std::fs::write(&tiny, "gguf").unwrap();
        std::fs::write(&other, "gguf").unwrap();
        let config = format!(
            "# my models\n[[local.models]]\nid = \"tiny\"\npath = {}\n\n[local.models.sampling.plain]\ntemperature = 0.2\n\n[[local.models]]\nid = \"other\" # keep\npath = {}\n",
            toml::Value::String(tiny.display().to_string()),
            toml::Value::String(other.display().to_string())
        );
        let (home, paths) = home_with("rm", &config);
        let mut cfg = HostConfig::new(paths.clone());
        cfg.targets = Some(Arc::new(|_req: &ModelRequest| Ok(mock_target("done"))));
        cfg.starter = Some(Arc::new(Fake));
        let (host, mut rx) = Host::start(cfg);
        let project = host.add_project(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: project.id.clone(),
                model: Some("local/tiny".into()),
            })
            .await
            .unwrap();
        let refused = |r: anyhow::Result<()>| match r {
            Err(e) => match e.downcast::<HostError>() {
                Ok(HostError::Invalid(words)) => words,
                other => panic!("{other:?}"),
            },
            Ok(()) => panic!("removed"),
        };
        assert_eq!(
            refused(host.delete_model("tiny", true).await),
            "tiny is in use by 1 session; close it or switch its model first"
        );
        assert_eq!(
            refused(host.delete_model("ghost", false).await),
            "config.toml has no local model ghost"
        );
        host.run_local("other").await.unwrap();
        for _ in 0..100 {
            if matches!(host.local_hub().state("other"), LocalState::Ready { .. }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            refused(host.delete_model("other", false).await),
            "other is running; stop it first"
        );

        host.close(&s.id);
        host.delete_model("tiny", true).await.unwrap();
        wait_for(&mut rx, |e| matches!(e, AppEvent::ModelsChanged)).await;
        assert!(!tiny.exists(), "the file went too");
        assert!(other.exists());
        let left = std::fs::read_to_string(paths.config_file()).unwrap();
        assert!(left.starts_with("# my models\n"), "{left}");
        assert!(left.contains("id = \"other\" # keep"), "{left}");
        assert!(
            !left.contains("tiny") && !left.contains("temperature"),
            "{left}"
        );
        let ids: Vec<String> = host
            .config()
            .local
            .models
            .iter()
            .map(|m| m.id.clone())
            .collect();
        assert_eq!(ids, ["other"]);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_servers_log_is_its_latest_tail_and_at_most_five_hundred_lines() {
        let (home, paths) = home_with("server-log", "");
        let (host, _rx) = start(&home);
        assert!(host.server_log("tiny", 10).is_empty(), "no log yet");
        let logs = paths.logs_dir();
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("server-tiny-100.log"), "old\n").unwrap();
        let lines: String = (1..=600).map(|i| format!("line {i}\n")).collect();
        std::fs::write(logs.join("server-tiny-200.log"), lines).unwrap();
        std::fs::write(logs.join("server-tiny-x-300.log"), "another model\n").unwrap();
        assert_eq!(host.server_log("tiny", 2), ["line 599", "line 600"]);
        let all = host.server_log("tiny", 10_000);
        assert_eq!(all.len(), SERVER_LOG_MAX);
        assert_eq!(all.last().map(String::as_str), Some("line 600"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_trusted_project_opens_new_sessions_on_its_own_default_model() {
        let (home, paths) = home_with("project-model", "default_model = \"mock/a\"\n");
        let asked = Arc::new(Mutex::new(Vec::new()));
        let a = asked.clone();
        let mut cfg = HostConfig::new(paths);
        cfg.targets = Some(Arc::new(move |req: &ModelRequest| {
            a.lock().unwrap().push(req.model.clone());
            Ok(mock_target("done"))
        }));
        let (host, _rx) = Host::start(cfg);
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(
            dir.join(".low/settings.toml"),
            "default_model = \"mock/b\"\n",
        )
        .unwrap();
        let project = host.add_project(&dir).unwrap();
        let new = || OpenSession::New {
            profile: None,
            project: project.id.clone(),
            model: None,
        };
        let s = host.open(new()).await.unwrap();
        host.close(&s.id);
        let flags = ProjectFlags {
            trusted: Some(true),
            ..Default::default()
        };
        host.set_project_flags(&project.id, flags).unwrap();
        let s = host.open(new()).await.unwrap();
        host.close(&s.id);
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: project.id.clone(),
                model: Some("mock/c".into()),
            })
            .await
            .unwrap();
        host.close(&s.id);
        assert_eq!(
            *asked.lock().unwrap(),
            [None, Some("mock/b".into()), Some("mock/c".into())],
            "untrusted: config.toml's; trusted: the project's; asked for: that one"
        );
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_trust_answer_given_elsewhere_and_a_missing_folder_show_in_the_list() {
        let (home, paths) = home_with("trust-elsewhere", "");
        let (host, _rx) = start(&home);
        let dir = home.join("proj");
        std::fs::create_dir_all(dir.join(".low")).unwrap();
        std::fs::write(dir.join(".low/settings.toml"), "").unwrap();
        let p = host.add_project(&dir).unwrap();
        assert!(!host.project(&p.id).unwrap().trusted);
        // A terminal `low` is told "Trust".
        std::thread::sleep(Duration::from_millis(20));
        crate::trust::Trust::load(&paths).set(&dir, true).unwrap();
        assert!(
            host.project(&p.id).unwrap().trusted,
            "seen without a restart"
        );
        assert!(host.projects()[0].trusted);
        assert!(!host.projects()[0].missing);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(host.projects()[0].missing);
        assert!(host.project(&p.id).unwrap().missing);
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A saved session's log is read on a blocking thread: on a runtime of one thread, the
    /// other tasks keep running while a long log opens. Not on Windows: there the engine's
    /// own opening of the 64 MB log for appending can be held by the virus scanner for longer
    /// than the read takes (CI's runner stood still 225 ms against a 160 ms read).
    #[tokio::test]
    #[cfg_attr(
        windows,
        ignore = "Windows' scanner can hold the engine's open of a large log for appending"
    )]
    async fn a_saved_session_opens_without_stopping_the_reactor() {
        use std::io::Write;
        let (home, host, _rx) = host("open-blocking");
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        let id = SessionId("20261203-1000-block0".into());
        let log = host.log_path(&p, &id);
        let mut w = crate::session::SessionLog::open(&log).unwrap();
        w.write(&crate::session::Record::Session {
            shell: None,
            forked_from: None,
            profile: None,
            v: 1,
            id: id.clone(),
            cwd: p.path.display().to_string(),
            created: "2026-12-03 10:00".into(),
            model: "mock/m".into(),
            low: "0.1.0".into(),
        });
        w.write(&crate::session::Record::Item {
            item: low_types::TranscriptItem {
                id: low_types::ItemId(1),
                epoch: 0,
                turn: 1,
                origin: low_types::Origin::User,
                message: low_types::Message::user_text("hello"),
                tokens: Default::default(),
                shown: Default::default(),
            },
        });
        drop(w);
        // Records of no kind the reader knows: parsed whole and dropped, so the log reads as
        // slowly as a long session's while the engine has nothing more to take in.
        let pad = format!("{{\"pad\":[{}0]}}\n", "0,".repeat(1 << 19));
        let mut f = std::fs::OpenOptions::new().append(true).open(&log).unwrap();
        let mut read_in = Duration::ZERO;
        for _ in 0..32 {
            for _ in 0..4 {
                f.write_all(pad.as_bytes()).unwrap();
            }
            let t = std::time::Instant::now();
            let loaded = crate::session::load(&log).unwrap();
            read_in = t.elapsed();
            assert_eq!(loaded.items.len(), 1);
            if read_in >= Duration::from_millis(150) {
                break;
            }
        }
        drop(f);

        // The longest the reactor's one thread went without running the ticker.
        let longest = Arc::new(Mutex::new(Duration::ZERO));
        let ticker = tokio::spawn({
            let longest = longest.clone();
            async move {
                let mut last = std::time::Instant::now();
                loop {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    let now = std::time::Instant::now();
                    let mut l = longest.lock().unwrap();
                    *l = (*l).max(now - last);
                    last = now;
                }
            }
        });
        tokio::task::yield_now().await;
        let s = host
            .open(OpenSession::Resume {
                project: p.id.clone(),
                id: id.clone(),
            })
            .await
            .unwrap();
        // One more tick, which measures the wait up to now.
        tokio::time::sleep(Duration::from_millis(5)).await;
        ticker.abort();
        let longest = *longest.lock().unwrap();
        eprintln!("the log reads in {read_in:?}; the reactor stood still for at most {longest:?}");
        assert!(
            longest < read_in / 2,
            "the reactor stood still for {longest:?} while a log that reads in {read_in:?} opened"
        );
        let (snap, _) = s.engine.attach().await.unwrap();
        assert_eq!(snap.items.len(), 1, "the session as saved");
        host.close(&s.id);
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn a_session_in_a_folder_that_is_gone_opens_with_its_problem() {
        let (home, _paths) = home_with("folder-gone", "");
        let (host, _rx) = start(&home);
        let dir = home.join("proj");
        std::fs::create_dir_all(&dir).unwrap();
        let p = host.add_project(&dir).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let s = host
            .open(OpenSession::New {
                profile: None,
                project: p.id.clone(),
                model: None,
            })
            .await
            .unwrap();
        let (snap, _) = s.engine.attach().await.unwrap();
        assert_eq!(
            snap.problem,
            Some(low_types::SessionProblem::FolderMissing {
                path: Paths::pretty(&p.path)
            })
        );
        host.close(&s.id);
        let _ = std::fs::remove_dir_all(&home);
    }
}
