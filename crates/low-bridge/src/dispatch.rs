//! Typed requests to [`low_core::host::Host`] calls (package R1): the match over
//! [`crate::wire::Request`], host errors mapped to error kinds (`locked`, `open_failed`,
//! `unknown_session`, ...), and the rule that operations on one session run in order.
//!
//! # Plugging in a module
//!
//! Methods owned by other packages go, whole, to one function per module, with this
//! signature:
//!
//! ```ignore
//! pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply>
//! ```
//!
//! | Module | Package | Requests it is given |
//! |---|---|---|
//! | `jobs` | R2 | `jobs.start`, `jobs.cancel`, `jobs.list` |
//! | `settings` | R2 | `models.overview`, `settings.get`, `settings.set`, `settings.unset`, `config.reload`, `prefs.set`, `themes.list`, `themes.get`, `keys.status`, `keys.set`, `keys.remove`, `keymap.set`, `rules.check` |
//! | `local_ops` | W1 HUB | `models.list`, `models.run`, `models.stop`, `models.delete`, `models.add_file`, `models.files`, `models.plan`, `server.log` |
//! | `harness` | finish HOST | `profiles.list`, `skills.list`, `projects.scratch`, `sessions.fork`, `complete.refs` |
//! | `term` | R3 | `term.open`, `term.input`, `term.resize`, `term.close` |
//! | `changes` | R4 | `session.diff`, `projects.update`, `sessions.rename`, `sessions.archive` |
//! | `mcp` | W5 MCP | `mcp.list`, `mcp.refresh`, `mcp.set_key`, `mcp.remove_key` |
//! | `sandbox` | W5 SANDBOX | `sandbox.status`, `sandbox.check` |
//! | `permissions` | frontier S1 | `permissions.allow_all_info`, `permissions.ack_allow_all`, `permissions.forget_acks`, `permissions.acks` |
//! | `update` | W5 HOOKS | `app.check_updates` |
//! | `diagnostics` | W5.5 | `app.diagnostics` |
//! | `attach` | attachments BRIDGE | `attach.stage`, `attach.again`, `attach.plan`, `attach.preview`, `attach.text`, `attach.page`, `attach.remove`, `attach.usage`, `attach.sweep` |
//!
//! Returning `None` means "not implemented": the client gets `unsupported`. Otherwise the
//! [`Reply`] carries the result or the error; [`Reply::then`] runs right after the reply
//! is queued, which is where notifications that must follow it start (frames after
//! `term.open`, as updates follow `session.attach`).
//!
//! A module keeps its own state in [`Ctx::state`], and finds everything else on [`Ctx`]:
//! the host, [`Ctx::notify`] for notifications, [`Ctx::events`] for the host's
//! [`AppEvent`]s (job progress included), [`Ctx::visible`] for `ui.visible`, and
//! [`Ctx::views`] to pause a session's updates.
//!
//! # Order and cancellation
//!
//! Every request runs in its own task. Requests that name a session (`session.*` but
//! `session.diff`, `term.*`, and `session.open` of a saved session) run one after another
//! in the order they arrived; the rest run at once. Events a request causes reach the
//! client before its reply. At `shutdown` (or the end of input) the requests read before
//! it get a moment to finish; those still running then are answered `cancelled`, and so is
//! anything that arrives later, before the host stops its sessions and answers `shutdown`.

use crate::mock::Mock;
use crate::session_view::{Feed, Views};
use crate::stdio::{self, Events, Out};
use crate::wire::{
    self, AgentAttach, AgentAttached, AgentDetail, AgentQuery, AttachParams, CellList, CellRef,
    CellText, CellsQuery, CommandInfo, Empty, Envelope, ErrorKind, FileItem, FileList, FilesQuery,
    Hello, HelloParams, HostPaths, KeyBinding, Notification, OpParams, PROCESS_OUTPUT_MAX,
    PROTOCOL, ProcessOutput, ProcessOutputQuery, ProjectList, Request, RpcError, SendAction,
    SendParams, SendResult, SessionList, SessionOpened, SessionRow, SessionVisibleParams,
    SessionsQuery,
};
use crate::{
    BridgeConfig, attach, changes, diagnostics, harness, jobs, local_ops, mcp, permissions,
    sandbox, settings, term, update, usage,
};
use low_core::host::{Host, HostError};
use low_core::models::Machine;
use low_core::secrets::{self, Keys};
use low_types::{
    AppEvent, Decision, Op, OpenSession, Project, ProjectId, SessionId, SessionStatus,
};
use low_view::slash::{self, UiCommand};
use serde::Serialize;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};

/// The answer to one request.
pub(crate) struct Reply {
    /// The result as JSON (written as the types order their fields), or the error.
    pub result: Result<String, RpcError>,
    /// Runs as soon as the reply is queued for the client.
    pub then: Option<Box<dyn FnOnce() + Send>>,
}

impl Reply {
    pub fn ok<T: Serialize>(value: &T) -> Self {
        Self {
            result: Ok(serde_json::to_string(value).expect("results always serialise")),
            then: None,
        }
    }

    pub fn empty() -> Self {
        Self::ok(&Empty {})
    }

    pub fn err(e: RpcError) -> Self {
        Self {
            result: Err(e),
            then: None,
        }
    }

    pub fn error(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self::err(RpcError::new(kind, message))
    }

    /// Run `f` once this reply is queued.
    pub fn then(mut self, f: impl FnOnce() + Send + 'static) -> Self {
        self.then = Some(Box::new(f));
        self
    }
}

impl From<RpcError> for Reply {
    fn from(e: RpcError) -> Self {
        Self::err(e)
    }
}

/// Bytes of a background command's log that end at `before` (its end without it), at most
/// `limit` of them (at most [`PROCESS_OUTPUT_MAX`]): from the first line that begins in
/// that range, unless that leaves nothing. A log not written yet reads as empty. Only a
/// plain file inside `session` (the session's folder) is read ([`open_log`]).
pub(crate) fn read_output(
    path: &Path,
    session: &Path,
    before: Option<u64>,
    limit: u32,
) -> std::io::Result<ProcessOutput> {
    use std::io::{Read, Seek, SeekFrom};
    let Some(mut file) = open_log(path, session)? else {
        return Ok(ProcessOutput {
            text: String::new(),
            start: 0,
            end: 0,
            total: 0,
        });
    };
    let total = file.metadata()?.len();
    let end = before.map_or(total, |b| b.min(total));
    let limit = u64::from(limit.min(PROCESS_OUTPUT_MAX));
    let mut start = end.saturating_sub(limit);
    let mut bytes = Vec::with_capacity((end - start) as usize);
    file.seek(SeekFrom::Start(start))?;
    file.take(end - start).read_to_end(&mut bytes)?;
    // Cut inside a line: begin at the next one, when there is one.
    if start > 0
        && let Some(nl) = bytes.iter().position(|&b| b == b'\n')
        && nl + 1 < bytes.len()
    {
        bytes.drain(..=nl);
        start += nl as u64 + 1;
    }
    Ok(ProcessOutput {
        text: String::from_utf8_lossy(&bytes).into_owned(),
        start,
        end: start + bytes.len() as u64,
        total,
    })
}

/// The log at `path`, opened only when it is a plain file inside `session` reached through
/// no symbolic link, neither at its path nor a folder on its way: commands can write the
/// session's folder (on Linux, or with the sandbox off), and LOW reads it outside the
/// sandbox. `None`: there is nothing at the path yet.
fn open_log(path: &Path, session: &Path) -> std::io::Result<Option<std::fs::File>> {
    use std::path::Component;
    let refused = || std::io::Error::other("it is not a log in the session's folder");
    let below = path.strip_prefix(session).map_err(|_| refused())?;
    if below.as_os_str().is_empty()
        || !below
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err(refused());
    }
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // Checked once it is open, so what was opened is what was checked: its folder is the
    // session's folder with the same names below it (no folder on the way is a link), and
    // what is at its path is a plain file, the one opened.
    let opened = file.metadata()?;
    let dir = path.parent().ok_or_else(refused)?;
    let real_dir = low_types::fs::canonicalize(dir)?;
    let real_session = low_types::fs::canonicalize(session)?;
    if real_dir.strip_prefix(&real_session).ok() != dir.strip_prefix(session).ok() {
        return Err(refused());
    }
    let there = std::fs::symlink_metadata(path)?;
    if !there.is_file() || !opened.is_file() {
        return Err(refused());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (there.dev(), there.ino()) != (opened.dev(), opened.ino()) {
            return Err(refused());
        }
    }
    Ok(Some(file))
}

pub(crate) fn unknown_session(id: &SessionId) -> Reply {
    Reply::error(ErrorKind::UnknownSession, format!("no open session {id}"))
}

pub(crate) fn not_attached(id: &SessionId) -> Reply {
    Reply::error(
        ErrorKind::NotAttached,
        format!("session {id} is not attached"),
    )
}

pub(crate) fn unknown_project() -> Reply {
    Reply::error(ErrorKind::UnknownProject, "unknown project")
}

fn cancelled() -> Reply {
    Reply::error(ErrorKind::Cancelled, "the host is shutting down")
}

/// A host error as the client sees it.
pub(crate) fn host_error(e: HostError) -> Reply {
    match e {
        HostError::UnknownProject => unknown_project(),
        HostError::UnknownSession => Reply::error(ErrorKind::UnknownSession, "unknown session"),
        // "Open elsewhere": the message names the process, and `data` gives its facts.
        HostError::OpenElsewhere(holder) => {
            let data = wire::ErrorData {
                pid: Some(holder.pid),
                app: holder.app.clone(),
            };
            let message = HostError::OpenElsewhere(holder).to_string();
            Reply::err(RpcError::new(ErrorKind::Locked, message).with_data(data))
        }
        HostError::Invalid(message) => Reply::err(RpcError::bad_params(message)),
        HostError::Open(message) => Reply::error(ErrorKind::OpenFailed, message),
        HostError::Io(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}

type Job = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What every handler gets.
pub(crate) struct Ctx {
    pub host: Host,
    /// API keys, in the keychain the host's jobs read (`HostConfig::key_store`).
    pub keys: Keys,
    /// The GPU budget to judge fits with instead of probing (`HostConfig::machine`).
    pub machine: Option<Machine>,
    /// Where replies and notifications go.
    pub out: Out,
    /// The attached sessions.
    pub views: Arc<Views>,
    events: Events,
    visible: watch::Sender<bool>,
    auto_allowed: bool,
    /// `HostConfig::low_memory`, as the host was started with it.
    low_memory: bool,
    mock: Option<Arc<Mock>>,
    /// The project and model of each session this host opened.
    opened: Mutex<HashMap<SessionId, (ProjectId, String)>>,
    lanes: Mutex<HashMap<SessionId, mpsc::UnboundedSender<Job>>>,
    /// Requests not answered yet.
    inflight: watch::Sender<usize>,
    /// Requests are numbered as they arrive.
    submitted: AtomicU64,
    /// Requests numbered above this arrived after `shutdown` (or the end of input), and
    /// are answered `cancelled`.
    cutoff: AtomicU64,
    /// Set when shutting down: requests still running answer `cancelled`.
    stopping: watch::Sender<bool>,
    /// Set once `shutdown` was answered: the reader stops.
    stopped: watch::Sender<bool>,
    shut_down: AtomicBool,
    states: Mutex<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    files: FileCache,
}

impl Ctx {
    /// Start the host (with the mock model when there is one) and the event forwarder.
    pub fn start(cfg: BridgeConfig, out: Out) -> Arc<Ctx> {
        let BridgeConfig { mut host, mock } = cfg;
        let mock = mock.map(|script| Arc::new(Mock::new(script, host.paths.clone())));
        if let Some(m) = &mock {
            host.targets = Some(m.factory());
            // `local/` models with a `load_ms` load through the hub, as real ones do.
            host.starter.get_or_insert_with(|| m.starter());
        }
        let auto_allowed = host.auto_allowed;
        let low_memory = host.low_memory;
        // The same keychain the host's jobs use; `Host::start` takes the config.
        let store = host.key_store.clone().or_else(secrets::default_store);
        let keys = Keys::with_store(&host.paths, store);
        let machine = host.machine.clone();
        let (host, host_events) = Host::start(host);
        let views = Arc::new(Views::default());
        let events = stdio::forward(host_events, out.clone(), views.clone());
        Arc::new(Ctx {
            host,
            keys,
            machine,
            out,
            views,
            events,
            visible: watch::Sender::new(true),
            auto_allowed,
            low_memory,
            mock,
            opened: Mutex::new(HashMap::new()),
            lanes: Mutex::new(HashMap::new()),
            inflight: watch::Sender::new(0),
            submitted: AtomicU64::new(0),
            cutoff: AtomicU64::new(u64::MAX),
            stopping: watch::Sender::new(false),
            stopped: watch::Sender::new(false),
            shut_down: AtomicBool::new(false),
            states: Mutex::new(HashMap::new()),
            files: FileCache::default(),
        })
    }

    // -----------------------------------------------------------------------------------
    // For modules
    // -----------------------------------------------------------------------------------

    /// The host runs the mock model (`low host --stdio --mock`): no llama-server is run.
    pub fn mocked(&self) -> bool {
        self.mock.is_some()
    }

    /// State a module keeps for the life of the host, made on first use.
    #[allow(dead_code)]
    pub fn state<T: Default + Send + Sync + 'static>(&self) -> Arc<T> {
        let mut m = self.states.lock().unwrap();
        let any = m
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Arc::new(T::default()))
            .clone();
        any.downcast::<T>().expect("one value per type")
    }

    /// Send a notification. False when the client is gone.
    #[allow(dead_code)]
    pub async fn notify(&self, n: Notification) -> bool {
        self.out.send(n.to_line()).await
    }

    /// The host's events, from now on (`job` events included; `app.event` never carries
    /// those).
    #[allow(dead_code)]
    pub fn events(&self) -> tokio::sync::broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    /// Send an `app.event` (in order with the host's own).
    #[allow(dead_code)]
    pub fn raise(&self, e: AppEvent) {
        self.events.raise(e);
    }

    /// Whether the app's window is on screen (`ui.visible`).
    #[allow(dead_code)]
    pub fn visible(&self) -> watch::Receiver<bool> {
        self.visible.subscribe()
    }

    /// The `auto` permission mode may be chosen (`Hello.auto_allowed`).
    pub fn auto_allowed(&self) -> bool {
        self.auto_allowed
    }

    /// Low-memory mode, as the host runs in it: `HostConfig::low_memory` (which `low host`
    /// sets from `[app] low_memory` and this computer's memory) or `low_memory = "on"`.
    /// `Hello.low_memory` says only whether the computer has 8 GB or less.
    pub(crate) fn low_memory(&self) -> bool {
        self.low_memory || self.host.config().app.low_memory == low_core::config::LowMemory::On
    }

    /// The engine of an open session, or the `unknown_session` reply.
    #[allow(dead_code)]
    pub fn engine(&self, id: &SessionId) -> Result<low_core::engine::EngineHandle, Reply> {
        self.host.engine(id).ok_or_else(|| unknown_session(id))
    }

    /// The project of a session this host opened.
    /// The folder a session works in: its project's.
    fn session_cwd(&self, id: &SessionId) -> Option<std::path::PathBuf> {
        self.project_of(id).map(|p| p.path)
    }

    pub fn project_of(&self, id: &SessionId) -> Option<Project> {
        let project = self.opened.lock().unwrap().get(id)?.0.clone();
        self.host.project(&project)
    }

    // -----------------------------------------------------------------------------------
    // Requests
    // -----------------------------------------------------------------------------------

    /// Take one line from the client: run it in its own task (in its session's lane when
    /// it names one). The receiver resolves once the reply is queued. A line that is not a
    /// request with an id is logged and dropped: there is no id to answer.
    pub fn submit(self: &Arc<Self>, line: &str) -> Option<oneshot::Receiver<()>> {
        let env: Envelope = match serde_json::from_str(line) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("ignoring a line that is not a message: {e}");
                return None;
            }
        };
        let (Some(id), Some(method)) = (env.id, env.method.as_deref()) else {
            tracing::warn!("ignoring a message without both an id and a method");
            return None;
        };
        let parsed = Request::parse(method, env.params);
        let lane = parsed.as_ref().ok().and_then(lane_of);
        let (done, wait) = oneshot::channel();
        self.inflight.send_modify(|n| *n += 1);
        let number = self.submitted.fetch_add(1, Ordering::SeqCst) + 1;
        let ctx = self.clone();
        let job: Job = Box::pin(async move {
            ctx.run(id, number, parsed).await;
            ctx.inflight.send_modify(|n| *n -= 1);
            let _ = done.send(());
        });
        match lane {
            Some(key) => self.enqueue(key, job),
            None => {
                tokio::spawn(job);
            }
        }
        Some(wait)
    }

    fn enqueue(&self, key: SessionId, job: Job) {
        let mut lanes = self.lanes.lock().unwrap();
        let tx = lanes.entry(key).or_insert_with(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Job>();
            tokio::spawn(async move {
                while let Some(job) = rx.recv().await {
                    job.await;
                }
            });
            tx
        });
        if let Err(e) = tx.send(job) {
            tokio::spawn(e.0);
        }
    }

    async fn run(self: &Arc<Self>, id: u64, number: u64, parsed: Result<Request, RpcError>) {
        let reply = match parsed {
            Err(e) => Reply::err(e),
            Ok(Request::Shutdown(_)) => self.shutdown_request(number).await,
            Ok(_) if number > self.cutoff.load(Ordering::SeqCst) || *self.stopping.borrow() => {
                cancelled()
            }
            Ok(req) => {
                let mut stopping = self.stopping.subscribe();
                tokio::select! {
                    biased;
                    _ = stopping.wait_for(|s| *s) => cancelled(),
                    r = dispatch(self, req) => r,
                }
            }
        };
        self.events.barrier().await;
        let line = match reply.result {
            Ok(json) => format!("{{\"id\":{id},\"result\":{json}}}"),
            Err(e) => Envelope::err(id, e).to_line(),
        };
        self.out.send(line).await;
        if let Some(then) = reply.then {
            then();
        }
    }

    /// Let the requests that arrived up to `last` finish for up to `grace`, answer the
    /// rest `cancelled`, and wait until only `keep` are left.
    async fn wind_down(&self, last: u64, grace: Duration, keep: usize) {
        self.cutoff.fetch_min(last, Ordering::SeqCst);
        let mut n = self.inflight.subscribe();
        let _ = tokio::time::timeout(grace, n.wait_for(|n| *n <= keep)).await;
        self.stopping.send_replace(true);
        let _ = n.wait_for(|n| *n <= keep).await;
    }

    /// The end of input: what `shutdown` does, without the reply. Requests read before it
    /// may still finish (a script piped in gets its answers).
    pub async fn stop(&self) {
        let last = self.submitted.load(Ordering::SeqCst);
        self.wind_down(last, EOF_GRACE, 0).await;
        self.views.detach_all();
        self.host.shutdown().await;
    }

    async fn shutdown_request(self: &Arc<Self>, number: u64) -> Reply {
        // Every other request is answered first; those still running after a moment get
        // `cancelled`.
        self.wind_down(number, SHUTDOWN_GRACE, 1).await;
        self.views.detach_all();
        self.host.shutdown().await;
        let ctx = self.clone();
        Reply::empty().then(move || {
            ctx.shut_down.store(true, Ordering::SeqCst);
            ctx.stopped.send_replace(true);
        })
    }

    pub fn is_shut_down(&self) -> bool {
        self.shut_down.load(Ordering::SeqCst)
    }

    pub fn stopped(&self) -> watch::Receiver<bool> {
        self.stopped.subscribe()
    }

    // -----------------------------------------------------------------------------------
    // R1's methods
    // -----------------------------------------------------------------------------------

    fn hello(&self, p: &HelloParams) -> Reply {
        if p.protocol != PROTOCOL {
            return Reply::error(
                ErrorKind::Unsupported,
                format!(
                    "this host speaks protocol {PROTOCOL}, not {}; update LOW",
                    p.protocol
                ),
            );
        }
        let cfg = self.host.config();
        let paths = self.host.paths();
        let prefs_file = paths.state.join("ui.toml");
        let prefs = low_view::UiPrefs::load(&prefs_file);
        let name = prefs.theme.clone().unwrap_or_else(|| cfg.ui.theme.clone());
        let theme = low_view::theme::load(&paths.themes_dir(), &name)
            .unwrap_or_else(|_| low_view::theme::low_dark());
        let total_ram_mb = total_ram_mb();
        let show = |p: &Path| p.display().to_string();
        Reply::ok(&Hello {
            protocol: PROTOCOL,
            version: env!("CARGO_PKG_VERSION").to_string(),
            has_config: paths.config_file().exists(),
            default_model: cfg.default_model.clone(),
            auto_allowed: self.auto_allowed,
            low_memory: total_ram_mb > 0 && total_ram_mb <= LOW_MEMORY_MB,
            total_ram_mb,
            paths: HostPaths {
                config: show(&paths.config),
                data: show(&paths.data),
                state: show(&paths.state),
                cache: show(&paths.cache),
            },
            theme: wire_theme(&theme),
            show_thinking: if low_view::UiPrefs::sets_thinking(&prefs_file) {
                prefs.show_thinking
            } else {
                cfg.ui.show_thinking
            },
            commands: slash::COMMANDS
                .iter()
                .map(|(name, args, about)| CommandInfo {
                    name: name.to_string(),
                    args: args.to_string(),
                    about: about.to_string(),
                })
                .collect(),
            keymap: keymap(&cfg.keys),
            config_problem: self.host.config_problem(),
            sandbox: Some(self.host.sandbox_status()),
            has_releases: self.host.has_releases(),
            update: self.host.take_update_result(),
        })
    }

    /// The user's own commands for a session in `cwd` (`<config>/commands`, and the
    /// folder's `.low/commands` when it is trusted), without those a built-in name hides.
    fn user_commands(&self, cwd: &Path) -> Vec<low_core::commands::UserCommand> {
        let mut cmds = low_core::commands::for_folder(self.host.paths(), cwd);
        cmds.retain(|c| !slash::is_builtin(&c.name));
        cmds
    }

    fn add_project(&self, path: &str) -> Reply {
        let p = Path::new(path);
        match std::fs::metadata(p) {
            Err(e) => return Reply::error(ErrorKind::Io, format!("{path}: {e}")),
            Ok(m) if !m.is_dir() => {
                return Reply::error(ErrorKind::Io, format!("{path} is not a folder"));
            }
            Ok(_) => {}
        }
        match self.host.add_project(p) {
            Ok(project) => Reply::ok(&project),
            Err(e) => Reply::error(ErrorKind::Io, format!("{path}: {e}")),
        }
    }

    fn sessions(&self, q: &SessionsQuery) -> Reply {
        if self.host.project(&q.project).is_none() {
            return unknown_project();
        }
        let saved = if q.archived == Some(true) {
            self.host.sessions_archived(&q.project)
        } else {
            self.host.sessions(&q.project)
        };
        let sessions = saved
            .into_iter()
            .map(|meta| SessionRow {
                status: self.host.status(&meta.id),
                detail: self.host.detail(&meta.id),
                meta,
            })
            .collect();
        Reply::ok(&SessionList { sessions })
    }

    async fn open(&self, req: &OpenSession) -> Reply {
        let Some(project) = self.host.project(req.project()) else {
            return unknown_project();
        };
        let resume = match req {
            OpenSession::Resume { id, .. } => Some(id.clone()),
            OpenSession::New { .. } => None,
        };
        if let Some(id) = &resume
            && self.host.engine(id).is_some()
        {
            let model = self.model_of(id).await;
            return Reply::ok(&SessionOpened {
                id: id.clone(),
                project: project.id.clone(),
                model,
            });
        }
        let opening = async {
            if let Some(mock) = &self.mock {
                let model = match req {
                    OpenSession::New { model, .. } => model.clone(),
                    OpenSession::Resume { id, .. } => self
                        .host
                        .sessions(&project.id)
                        .into_iter()
                        .find(|m| m.id == *id)
                        .map(|m| m.model),
                };
                tokio::time::sleep(mock.open_delay(model.as_deref())).await;
            }
            self.host.open(req.clone()).await
        };
        tokio::pin!(opening);
        // A saved session that takes a while to open (asking a provider or server about its
        // model, reading a long log) shows as starting; no local model loads here.
        let mut starting = None;
        let opened = match &resume {
            Some(id) => tokio::select! {
                r = &mut opening => r,
                _ = tokio::time::sleep(STARTING_AFTER) => {
                    self.events.raise(AppEvent::Status { agents: 0,
                        id: id.clone(),
                        status: SessionStatus::Starting,
                        detail: Some("Opening".into()),
                    });
                    starting = Some(id);
                    opening.await
                }
            },
            None => opening.await,
        };
        if let Some(id) = starting {
            // After the host's own events (`session_opened`).
            self.events.barrier().await;
            let (status, detail) = match &opened {
                Ok(h) => (self.host.status(&h.id), self.host.detail(&h.id)),
                Err(_) => (SessionStatus::Idle, None),
            };
            self.events.raise(AppEvent::Status {
                agents: 0,
                id: id.clone(),
                status,
                detail,
            });
        }
        match opened {
            Ok(h) => {
                let model = if h.model.is_empty() {
                    self.model_of(&h.id).await
                } else {
                    h.model.clone()
                };
                self.opened
                    .lock()
                    .unwrap()
                    .insert(h.id.clone(), (h.project.clone(), model.clone()));
                Reply::ok(&SessionOpened {
                    id: h.id,
                    project: h.project,
                    model,
                })
            }
            Err(HostError::Io(e)) => {
                Reply::error(ErrorKind::Io, format!("cannot read the session log: {e}"))
            }
            Err(HostError::Open(message)) => {
                self.events.raise(AppEvent::OpenFailed {
                    project: project.id.clone(),
                    error: message.clone(),
                });
                Reply::error(ErrorKind::OpenFailed, message)
            }
            Err(e) => host_error(e),
        }
    }

    /// `provider/model` of an open session.
    async fn model_of(&self, id: &SessionId) -> String {
        if let Some((_, m)) = self.opened.lock().unwrap().get(id) {
            return m.clone();
        }
        match self.host.engine(id) {
            Some(e) => e
                .attach()
                .await
                .map(|(snap, _)| snap.model.to_string())
                .unwrap_or_default(),
            None => String::new(),
        }
    }

    /// `unknown_session` for a sub-agent's view: of the session methods only
    /// `session.update`, `session.cells`, `session.cell_text` and `session.detach` are for
    /// it.
    fn guest(&self, id: &SessionId) -> Option<Reply> {
        self.views.is_guest(id).then(|| unknown_session(id))
    }

    fn close(&self, id: &SessionId) -> Reply {
        if let Some(r) = self.guest(id) {
            return r;
        }
        // Its sub-agent's view goes with it.
        self.views.detach(id);
        self.host.close(id);
        self.opened.lock().unwrap().remove(id);
        Reply::empty()
    }

    async fn attach(&self, p: &AttachParams) -> Reply {
        let Some(engine) = self.host.engine(&p.id) else {
            return unknown_session(&p.id);
        };
        let visible = self.visible.subscribe();
        match self
            .views
            .attach(
                &engine,
                p.window,
                self.out.clone(),
                visible,
                self.host.files(),
                self.host.hibernate_after(),
            )
            .await
        {
            Some((mut state, start)) => {
                // The user's own commands, for help and `/` completion.
                state.commands = self
                    .user_commands(Path::new(&state.cwd))
                    .into_iter()
                    .map(|c| CommandInfo {
                        name: c.name,
                        args: c.argument_hint.unwrap_or_default(),
                        about: c.description.unwrap_or_default(),
                    })
                    .collect();
                // The terminal view shows the session: hold back cell patches (package R3).
                if term::is_open(self, &p.id) {
                    self.views.set_paused(&p.id, true);
                }
                // Someone looks at it now: no hibernation, and its model may pre-warm.
                self.host.set_viewed(&p.id, true);
                self.host.focus(&p.id);
                Reply::ok(&state).then(start)
            }
            None => unknown_session(&p.id),
        }
    }

    /// `session.visible`: park a session the app keeps, or show it again.
    async fn set_visible(&self, p: &SessionVisibleParams) -> Reply {
        if let Some(r) = self.guest(&p.id) {
            return r;
        }
        let Some(queued) = self.views.set_shown(&p.id, p.visible).await else {
            return not_attached(&p.id);
        };
        // Parked, nobody looks at it: it may hibernate once idle. Shown, someone does, and
        // its model may pre-warm.
        self.host.set_viewed(&p.id, p.visible);
        if p.visible {
            self.host.focus(&p.id);
        }
        Reply::empty().then(move || drop(queued))
    }

    async fn cells(&self, q: &CellsQuery) -> Reply {
        if !(1..=MAX_PAGE).contains(&q.limit) {
            return Reply::err(RpcError::bad_params(format!(
                "session.cells: limit must be 1 to {MAX_PAGE}"
            )));
        }
        match self.views.cells(&q.id, q.before, q.limit).await {
            Some((cells, queued)) => Reply::ok(&CellList { cells }).then(move || drop(queued)),
            None => not_attached(&q.id),
        }
    }

    async fn cell_text(&self, r: &CellRef) -> Reply {
        match self.views.cell_text(&r.id, r.index).await {
            Some(Some(text)) => Reply::ok(&CellText { text }),
            Some(None) => Reply::err(RpcError::bad_params(format!(
                "session.cell_text: there is no cell {}",
                r.index
            ))),
            None => not_attached(&r.id),
        }
    }

    fn send(&self, p: &SendParams) -> Reply {
        let Some(engine) = self.host.engine(&p.id) else {
            return unknown_session(&p.id);
        };
        if p.text.trim().is_empty() && p.images.is_empty() && p.files.is_empty() {
            return Reply::err(RpcError::bad_params("session.send: nothing to send"));
        }
        // Images come as files on this computer; a bad one refuses the whole message, with
        // the words for the status line.
        let mut images = Vec::with_capacity(p.images.len());
        for img in &p.images {
            match low_core::images::read(&img.path) {
                Ok(data) => images.push(data),
                Err(why) => return Reply::err(RpcError::bad_params(why)),
            }
        }
        // Files are staged already: the engine plans them again with authority and refuses
        // the message with a notice when one cannot go.
        if !images.is_empty() || !p.files.is_empty() {
            engine.send(Op::UserMessage {
                files: p.files.clone(),
                text: p.text.clone(),
                images,
            });
            return Reply::ok(&SendResult {
                action: SendAction::Sent,
                arg: None,
            });
        }
        // A user command sends its text; a built-in of the same name wins.
        if slash::command_name(&p.text).is_some() && !slash::is_builtin(&p.text) {
            let cwd = self.session_cwd(&p.id);
            let cmds = cwd.map(|cwd| self.user_commands(&cwd)).unwrap_or_default();
            if let Some(text) = low_core::commands::expand(&cmds, &p.text) {
                engine.send(Op::user(text));
                return Reply::ok(&SendResult {
                    action: SendAction::Sent,
                    arg: None,
                });
            }
        }
        let (action, arg) = match slash::parse(&p.text) {
            None => {
                engine.send(Op::user(p.text.clone()));
                (SendAction::Sent, None)
            }
            Some(UiCommand::Op(op)) => {
                engine.send(op);
                (SendAction::Sent, None)
            }
            Some(UiCommand::Help) => (SendAction::Help, None),
            Some(UiCommand::Quit) => (SendAction::Quit, None),
            Some(UiCommand::Theme(name)) => (SendAction::Theme, name),
            Some(UiCommand::ToggleThinking) => (SendAction::ToggleThinking, None),
            Some(UiCommand::SwitchUi) => (SendAction::SwitchUi, None),
            Some(UiCommand::Rewind(n)) => (SendAction::Rewind, Some(n.to_string())),
            Some(UiCommand::Note(text)) => (SendAction::Note, Some(text)),
            Some(UiCommand::Usage(range)) => (SendAction::Usage, Some(range)),
            Some(UiCommand::Skills) => (SendAction::Skills, None),
            Some(UiCommand::Fork) => (SendAction::Fork, None),
            Some(UiCommand::Settings(words)) => {
                (SendAction::Settings, (!words.is_empty()).then_some(words))
            }
            Some(UiCommand::Models(view)) => {
                (SendAction::Models, (!view.is_empty()).then_some(view))
            }
            // The apps show their Agents tab.
            Some(UiCommand::Agents) => (SendAction::Agents, None),
            // The apps attach from the add menu, a drop or a paste (plan-attachments 7.2).
            Some(UiCommand::Attach(_) | UiCommand::Detach(_) | UiCommand::Files) => (
                SendAction::Note,
                Some("Attach files from the add menu (⇧⌘I), or drop or paste them.".into()),
            ),
        };
        Reply::ok(&SendResult { action, arg })
    }

    fn op(&self, p: &OpParams) -> Reply {
        let Some(engine) = self.host.engine(&p.id) else {
            return unknown_session(&p.id);
        };
        match &p.op {
            Op::Suspend | Op::Shutdown => {
                return Reply::err(RpcError::bad_params(
                    "session.op: use session.close to stop a session",
                ));
            }
            Op::Prewarm => {
                return Reply::err(RpcError::bad_params(
                    "session.op: the host pre-warms a session's model by itself",
                ));
            }
            Op::Approval { request, decision } => {
                let allowed = !matches!(decision, Decision::Deny { .. });
                self.views.decided(&p.id, *request, allowed);
            }
            Op::AskAnswer { request, .. } => self.views.answered(&p.id, *request),
            _ => {}
        }
        engine.send(p.op.clone());
        Reply::empty()
    }

    /// `session.agent`: one sub-agent in full. Its steps as this process saw them while it
    /// ran; for one that ran before (a resumed session), its own log read off the reader's
    /// thread; `missing` when that log is gone.
    async fn agent(&self, q: &AgentQuery) -> Reply {
        if self.host.engine(&q.id).is_none() {
            return unknown_session(&q.id);
        }
        let found = match self.views.agent(&q.id, &q.call).await {
            None => return not_attached(&q.id),
            Some(None) => {
                return Reply::err(RpcError::bad_params(format!(
                    "session.agent: {} is no sub-agent of this session",
                    q.call
                )));
            }
            Some(Some(found)) => found,
        };
        let mut detail = AgentDetail {
            call: q.call.clone(),
            prompt: found.prompt,
            steps: Vec::new(),
            earlier: 0,
            missing: false,
        };
        match (found.steps, found.node.log) {
            (Some(steps), _) => detail.steps = steps,
            (None, None) => detail.missing = true,
            (None, Some(log)) => {
                let read = tokio::task::spawn_blocking(move || {
                    low_core::subagent::read_trace(std::path::Path::new(&log))
                })
                .await;
                match read {
                    Ok(Ok(trace)) => {
                        detail.steps = trace.steps;
                        detail.earlier = trace.earlier;
                    }
                    // Gone, or not readable: no steps can be shown.
                    Ok(Err(_)) | Err(_) => detail.missing = true,
                }
            }
        }
        Reply::ok(&detail)
    }

    /// `session.process_output`: some of what a background command printed, read from its
    /// log off the reactor's threads (plan-windows-shell 2.3). The app asks again only
    /// when an update changed the command's counters.
    async fn process_output(&self, q: &ProcessOutputQuery) -> Reply {
        if self.host.engine(&q.id).is_none() {
            return unknown_session(&q.id);
        }
        let node = match self.views.process(&q.id, &q.proc).await {
            None => return not_attached(&q.id),
            Some(None) => {
                return Reply::err(RpcError::bad_params(format!(
                    "session.process_output: {} is no background command of this session",
                    q.proc
                )));
            }
            Some(Some(node)) => node,
        };
        let Some(log) = node.log else {
            return Reply::ok(&ProcessOutput {
                text: String::new(),
                start: 0,
                end: 0,
                total: 0,
            });
        };
        // The session's folder: `<sessions>/<project>/<id>`, where its logs are.
        let log = PathBuf::from(log);
        let sessions = self.host.paths().sessions_dir();
        let session = log
            .strip_prefix(&sessions)
            .ok()
            .and_then(|rest| rest.components().next())
            .map(|project| sessions.join(project).join(&q.id.0))
            .unwrap_or(sessions);
        let (before, limit) = (q.before, q.limit);
        let read = tokio::task::spawn_blocking(move || {
            read_output(&log, &session, before, limit.unwrap_or(PROCESS_OUTPUT_MAX))
        })
        .await;
        match read {
            Ok(Ok(out)) => Reply::ok(&out),
            Ok(Err(e)) => Reply::error(
                ErrorKind::Io,
                format!("could not read the output of {}: {e}", q.proc),
            ),
            Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
        }
    }

    /// `session.agent_attach`: a sub-agent's transcript, served as a view of its own by its
    /// own session id, from its engine while it runs (one more subscriber of the child, as
    /// the parent is) and from its log once it ended. It replaces the parent's earlier
    /// sub-agent view. A hibernating parent is not woken: its sub-agents ended.
    async fn agent_attach(&self, p: &AgentAttach) -> Reply {
        let Some(engine) = self.host.engine(&p.id) else {
            return unknown_session(&p.id);
        };
        let node = match self.views.agent(&p.id, &p.call).await {
            None => return not_attached(&p.id),
            Some(None) => {
                return Reply::err(RpcError::bad_params(format!(
                    "session.agent_attach: {} is no sub-agent of this session",
                    p.call
                )));
            }
            Some(Some(found)) => found.node,
        };
        // One sheet is open at a time: the view of the sub-agent it showed goes.
        self.views.detach_guests(&p.id);
        let mut reply = AgentAttached {
            call: p.call.clone(),
            session: node.session.clone(),
            live: false,
            missing: false,
            state: None,
        };
        use low_core::subagent::Watch;
        let (snap, feed) = match low_core::subagent::watch(&engine, &node).await {
            Watch::Live(snap, events) => (snap, Feed::Agent(events)),
            Watch::Saved(snap) => (snap, Feed::Saved),
            Watch::NotStarted => {
                reply.session = None;
                return Reply::ok(&reply);
            }
            Watch::Missing => {
                reply.missing = true;
                return Reply::ok(&reply);
            }
        };
        reply.live = matches!(feed, Feed::Agent(_));
        let attached = self
            .views
            .attach_agent(
                &p.id,
                *snap,
                feed,
                p.window,
                self.out.clone(),
                self.visible.subscribe(),
                self.host.files(),
            )
            .await;
        match attached {
            Some((state, start)) => {
                reply.session = Some(state.id.clone());
                reply.state = Some(state);
                Reply::ok(&reply).then(start)
            }
            None => unknown_session(&p.id),
        }
    }

    fn seen(&self, id: &SessionId) -> Reply {
        if let Some(r) = self.guest(id) {
            return r;
        }
        // A `finished` session goes back to `idle`; the host sends the status. Seen also
        // means on screen: a ready local model may pre-warm it (the Mac returns to a kept
        // session without `session.attach`).
        self.host.mark_seen(id);
        self.host.focus(id);
        Reply::empty()
    }

    async fn complete(&self, q: &FilesQuery) -> Reply {
        if self.host.engine(&q.id).is_none() {
            return unknown_session(&q.id);
        }
        let Some(project) = self.project_of(&q.id) else {
            return unknown_session(&q.id);
        };
        let files = self.files.list(&project.path).await;
        Reply::ok(&FileList {
            items: complete(&files, &q.query, q.limit),
        })
    }
}

/// The largest page `session.cells` returns.
const MAX_PAGE: u32 = 500;

/// How long `shutdown` lets the requests still running finish before answering them
/// `cancelled`.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);
/// A saved session still opening after this long shows as `starting`.
const STARTING_AFTER: Duration = Duration::from_millis(300);
/// The same at the end of input.
const EOF_GRACE: Duration = Duration::from_secs(2);

/// 8 GB or less: smaller windows, no highlighting, no animations.
const LOW_MEMORY_MB: u64 = 8 * 1024;

/// The keyboard map in effect (`Hello.keymap`): every action of ui-spec.md 7.1 with its
/// macOS chords, the protocol's one client being the Mac app, and the user's `[keys]` of
/// config.toml over them (entries that do not read are left out, the defaults kept).
fn keymap(keys: &std::collections::BTreeMap<String, low_types::KeyChords>) -> Vec<KeyBinding> {
    use low_view::keymap::{Keymap, Platform};
    let (map, _) = Keymap::from_config(Platform::Mac, keys);
    low_view::keymap::Action::ALL
        .iter()
        .map(|&a| {
            let chords: Vec<String> = map.chords(a).iter().map(ToString::to_string).collect();
            KeyBinding {
                action: a.name().to_string(),
                chord: chords.first().cloned().unwrap_or_default(),
                chords: (chords.len() > 1).then_some(chords),
            }
        })
        .collect()
}

fn total_ram_mb() -> u64 {
    static TOTAL: OnceLock<u64> = OnceLock::new();
    *TOTAL.get_or_init(|| {
        use sysinfo::{MemoryRefreshKind, RefreshKind, System};
        System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .map_or(0, |sys| sys.total_memory() / (1024 * 1024))
    })
}

/// A `low_view` theme as the wire carries it, with its resolved palette (proposed, D3).
pub(crate) fn wire_theme(t: &low_view::Theme) -> wire::Theme {
    let c = &t.colors;
    wire::Theme {
        name: t.name.clone(),
        dark: t.dark,
        terminal_default: t.terminal_default,
        colors: wire::ThemeColors {
            background: c.background.hex(),
            surface: c.surface.hex(),
            border: c.border.hex(),
            text: c.text.hex(),
            text_muted: c.text_muted.hex(),
            accent: c.accent.hex(),
            user: c.user.hex(),
            assistant: c.assistant.hex(),
            thinking: c.thinking.hex(),
            tool: c.tool.hex(),
            success: c.success.hex(),
            warning: c.warning.hex(),
            error: c.error.hex(),
            selection: c.selection.hex(),
            code: c.code.hex(),
            diff_add: c.diff_add.hex(),
            diff_del: c.diff_del.hex(),
            meter_ok: c.meter_ok.hex(),
            meter_warn: c.meter_warn.hex(),
            meter_crit: c.meter_crit.hex(),
        },
        palette: Some(low_view::Palette::resolve(t)),
    }
}

/// The session whose lane a request runs in, if any.
fn lane_of(req: &Request) -> Option<SessionId> {
    use Request as R;
    let id = match req {
        R::SessionOpen(OpenSession::Resume { id, .. }) => id,
        R::SessionClose(p) | R::SessionDetach(p) | R::SessionSeen(p) | R::TermClose(p) => &p.id,
        R::SessionAttach(p) => &p.id,
        R::SessionVisible(p) => &p.id,
        R::SessionCells(p) => &p.id,
        R::SessionCellText(p) => &p.id,
        R::SessionSend(p) => &p.id,
        R::SessionOp(p) => &p.id,
        // In the parent's lane, so it keeps its order with the parent's detach and close.
        R::SessionAgentAttach(p) => &p.id,
        R::TermOpen(p) | R::TermResize(p) => &p.id,
        R::TermInput(p) => &p.id,
        _ => return None,
    };
    Some(id.clone())
}

/// A module's answer, or `unsupported` when it has none.
fn routed(reply: Option<Reply>, req: &Request) -> Reply {
    reply.unwrap_or_else(|| Reply::err(RpcError::unsupported(req.method())))
}

/// Run one request.
pub(crate) async fn dispatch(ctx: &Arc<Ctx>, req: Request) -> Reply {
    use Request as R;
    match &req {
        R::Hello(p) => ctx.hello(p),
        // Answered in `Ctx::run`, which waits for the other requests first.
        R::Shutdown(_) => Reply::empty(),
        R::UiVisible(p) => {
            ctx.visible.send_replace(p.visible);
            Reply::empty()
        }
        R::ProjectsList(_) => Reply::ok(&ProjectList {
            projects: ctx.host.projects(),
        }),
        R::ProjectsAdd(p) => ctx.add_project(&p.path),
        R::ProjectsRemove(p) => {
            ctx.host.remove_project(&p.id);
            Reply::empty()
        }
        R::SessionsList(q) => ctx.sessions(q),
        R::SessionOpen(p) => ctx.open(p).await,
        R::SessionClose(p) => ctx.close(&p.id),
        R::SessionAttach(p) => ctx.attach(p).await,
        R::SessionDetach(p) => {
            // A session's sub-agent view goes with it; a sub-agent's view goes alone.
            ctx.views.detach(&p.id);
            ctx.host.set_viewed(&p.id, false);
            Reply::empty()
        }
        R::SessionVisible(p) => ctx.set_visible(p).await,
        R::SessionCells(q) => ctx.cells(q).await,
        R::SessionCellText(r) => ctx.cell_text(r).await,
        R::SessionSend(p) => ctx.send(p),
        R::SessionOp(p) => ctx.op(p),
        R::SessionSeen(p) => ctx.seen(&p.id),
        R::SessionAgent(q) => ctx.agent(q).await,
        R::SessionAgentAttach(p) => ctx.agent_attach(p).await,
        R::SessionProcessOutput(q) => ctx.process_output(q).await,
        R::CompleteFiles(q) => ctx.complete(q).await,

        R::JobsStart(_) | R::JobsCancel(_) | R::JobsList(_) | R::JobsDiscard(_) => {
            routed(jobs::handle(ctx, &req).await, &req)
        }
        R::ModelsOverview(_)
        | R::SettingsGet(_)
        | R::SettingsSet(_)
        | R::SettingsUnset(_)
        | R::ConfigReload(_)
        | R::PrefsSet(_)
        | R::ThemesList(_)
        | R::ThemesGet(_)
        | R::KeysStatus(_)
        | R::KeysSet(_)
        | R::KeysRemove(_)
        | R::KeymapSet(_)
        | R::RulesCheck(_) => routed(settings::handle(ctx, &req).await, &req),
        R::ModelsList(_)
        | R::ModelsRun(_)
        | R::ModelsStop(_)
        | R::ModelsDelete(_)
        | R::ModelsAddFile(_)
        | R::ModelsFiles(_)
        | R::ModelsPlan(_)
        | R::ServerLog(_) => routed(local_ops::handle(ctx, &req).await, &req),
        R::ProfilesList(_)
        | R::SkillsList(_)
        | R::ProjectsScratch(_)
        | R::SessionsFork(_)
        | R::CompleteRefs(_) => routed(harness::handle(ctx, &req).await, &req),
        R::TermOpen(_) | R::TermInput(_) | R::TermResize(_) | R::TermClose(_) => {
            routed(term::handle(ctx, &req).await, &req)
        }
        R::SessionDiff(_) | R::ProjectsUpdate(_) | R::SessionsRename(_) | R::SessionsArchive(_) => {
            routed(changes::handle(ctx, &req).await, &req)
        }
        R::McpList(_) | R::McpRefresh(_) | R::McpSetKey(_) | R::McpRemoveKey(_) => {
            routed(mcp::handle(ctx, &req).await, &req)
        }
        R::SandboxStatus(_) | R::SandboxCheck(_) => routed(sandbox::handle(ctx, &req).await, &req),
        R::PermissionsAllowAllInfo(_)
        | R::PermissionsAckAllowAll(_)
        | R::PermissionsForgetAcks(_)
        | R::PermissionsAcks(_) => routed(permissions::handle(ctx, &req).await, &req),
        R::AppCheckUpdates(_) | R::AppUpdateRestart(_) => {
            routed(update::handle(ctx, &req).await, &req)
        }
        R::AppDiagnostics(_) => routed(diagnostics::handle(ctx, &req).await, &req),
        R::UsageSummary(_)
        | R::UsageRecords(_)
        | R::UsageExport(_)
        | R::UsagePrices(_)
        | R::UsageUpdatePrices(_) => routed(usage::handle(ctx, &req).await, &req),
        R::AttachStage(_)
        | R::AttachAgain(_)
        | R::AttachPlan(_)
        | R::AttachPreview(_)
        | R::AttachText(_)
        | R::AttachPage(_)
        | R::AttachRemove(_)
        | R::AttachUsage(_)
        | R::AttachSweep(_) => routed(attach::handle(ctx, &req).await, &req),
    }
}

// ---------------------------------------------------------------------------------------
// `@` completion
// ---------------------------------------------------------------------------------------

/// A project's files are walked again after this long.
const FILES_TTL: Duration = Duration::from_secs(10);
/// At most this many paths are kept per project.
const MAX_FILES: usize = low_core::files::MAX_FILES;

/// A project's paths (folders end in `/`) and whether each is a folder, sorted.
type Files = Arc<Vec<(String, bool)>>;

#[derive(Default)]
struct FileCache {
    map: Mutex<HashMap<PathBuf, (std::time::Instant, Files)>>,
}

impl FileCache {
    async fn list(&self, root: &Path) -> Files {
        if let Some((at, files)) = self.map.lock().unwrap().get(root)
            && at.elapsed() < FILES_TTL
        {
            return files.clone();
        }
        let dir = root.to_path_buf();
        let files = Arc::new(
            tokio::task::spawn_blocking(move || walk(&dir))
                .await
                .unwrap_or_default(),
        );
        self.map.lock().unwrap().insert(
            root.to_path_buf(),
            (std::time::Instant::now(), files.clone()),
        );
        files
    }
}

/// The project's files and folders, relative, with `/` and a trailing `/` on folders,
/// sorted; ignored and hidden files left out, as the agent's own tools see the project.
fn walk(root: &Path) -> Vec<(String, bool)> {
    low_core::files::project_files(root, MAX_FILES)
        .into_iter()
        .map(|f| (f.path, f.dir))
        .collect()
}

fn subsequence(needle: &str, hay: &str) -> bool {
    let mut hay = hay.chars();
    needle.chars().all(|c| hay.any(|h| h == c))
}

/// Path-prefix matches first, then subsequence matches, each in path order.
fn complete(files: &[(String, bool)], query: &str, limit: u32) -> Vec<FileItem> {
    let q = query.to_lowercase();
    let limit = limit.min(MAX_PAGE) as usize;
    let (mut prefix, mut other) = (Vec::new(), Vec::new());
    for (path, dir) in files {
        let lower = path.to_lowercase();
        if lower.starts_with(&q) {
            if prefix.len() < limit {
                prefix.push((path, dir));
            }
        } else if other.len() < limit && subsequence(&q, &lower) {
            other.push((path, dir));
        }
    }
    prefix
        .into_iter()
        .chain(other)
        .take(limit)
        .map(|(path, dir)| FileItem {
            path: path.clone(),
            dir: *dir,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `session.process_output` reads the end of a log, at most the limit, from a line's
    /// beginning; earlier pages by `before`; a log not written yet is empty.
    #[test]
    fn process_output_reads_whole_lines_from_the_end() {
        let dir = std::env::temp_dir().join(format!("low-proc-out-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("b1.txt");
        let text = "one\ntwo\nthree é\nfour\n";
        std::fs::write(&log, text).unwrap();
        let total = text.len() as u64;

        let all = read_output(&log, &dir, None, PROCESS_OUTPUT_MAX).unwrap();
        assert_eq!((all.text.as_str(), all.start, all.end), (text, 0, total));
        assert_eq!(all.total, total);

        // 9 bytes from the end cut into "three é": the page starts at "four".
        let tail = read_output(&log, &dir, None, 9).unwrap();
        assert_eq!(tail.text, "four\n");
        assert_eq!((tail.start, tail.end), (total - 5, total));

        // The page before it, by `before`.
        let page = read_output(&log, &dir, Some(tail.start), 12).unwrap();
        assert_eq!(page.text, "three é\n");
        assert_eq!(page.end, tail.start);
        // A limit past the cap is the cap; `before` past the end is the end.
        let capped = read_output(&log, &dir, Some(total + 100), u32::MAX).unwrap();
        assert_eq!(capped.end, total);

        // A cut with no line end in it keeps what it read.
        std::fs::write(&log, "x".repeat(100)).unwrap();
        let one = read_output(&log, &dir, None, 10).unwrap();
        assert_eq!((one.text.len(), one.start, one.end), (10, 90, 100));

        let none = read_output(&dir.join("b2.txt"), &dir, None, 10).unwrap();
        assert_eq!((none.text.as_str(), none.total), ("", 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A log is read only as a plain file inside the session's folder: never through a
    /// link at its path or a folder on its way that is a link, and never outside.
    #[cfg(unix)]
    #[test]
    fn process_output_never_reads_through_a_link() {
        let dir = std::env::temp_dir().join(format!(
            "low-proc-out-link-{}-{}",
            std::process::id(),
            fastrand::u32(..)
        ));
        let session = dir.join("sessions/p/s1");
        std::fs::create_dir_all(session.join("spill")).unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "SECRET\n").unwrap();
        let log = session.join("spill/b1.txt");
        std::fs::write(&log, "mine\n").unwrap();
        assert_eq!(
            read_output(&log, &session, None, 100).unwrap().text,
            "mine\n"
        );

        let refused = |r: std::io::Result<ProcessOutput>| {
            let e = r.unwrap_err();
            assert_eq!(e.to_string(), "it is not a log in the session's folder");
        };
        // A link at the log's path.
        std::fs::remove_file(&log).unwrap();
        std::os::unix::fs::symlink(&secret, &log).unwrap();
        refused(read_output(&log, &session, None, 100));
        // The spill folder swapped for a link to a folder outside.
        std::fs::remove_dir_all(session.join("spill")).unwrap();
        let away = dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        std::fs::write(away.join("b1.txt"), "SECRET\n").unwrap();
        std::os::unix::fs::symlink(&away, session.join("spill")).unwrap();
        refused(read_output(&log, &session, None, 100));
        // A path outside the session's folder, or climbing out of it.
        refused(read_output(&secret, &session, None, 100));
        refused(read_output(
            &session.join("../../../secret.txt"),
            &session,
            None,
            100,
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn completion_puts_prefix_matches_first() {
        let files: Vec<(String, bool)> = [
            ("README.md", false),
            ("src/", true),
            ("src/lib.rs", false),
            ("src/parse.rs", false),
            ("src/parser/", true),
            ("src/parser/number.rs", false),
            ("tests/parse_all.rs", false),
        ]
        .iter()
        .map(|(p, d)| (p.to_string(), *d))
        .collect();
        let paths = |q: &str, n: u32| -> Vec<String> {
            complete(&files, q, n).into_iter().map(|i| i.path).collect()
        };
        assert_eq!(
            paths("src/pa", 20),
            ["src/parse.rs", "src/parser/", "src/parser/number.rs"]
        );
        assert_eq!(
            paths("pars", 20),
            [
                "src/parse.rs",
                "src/parser/",
                "src/parser/number.rs",
                "tests/parse_all.rs"
            ]
        );
        assert_eq!(paths("READ", 1), ["README.md"]);
        assert_eq!(paths("zzz", 5), Vec::<String>::new());
    }

    #[test]
    fn every_method_has_a_route_and_session_methods_have_a_lane() {
        for m in wire::METHODS {
            let params = match *m {
                "session.open" => serde_json::json!({"resume": {"project": "p", "id": "s"}}),
                "models.run" | "models.stop" => serde_json::json!({"model": "granite-4.2-3b"}),
                "models.delete" => serde_json::json!({"id": "granite-4.2-3b"}),
                "server.log" => serde_json::json!({"model": "granite-4.2-3b", "lines": 50}),
                "jobs.discard" => serde_json::json!({"job": 3}),
                _ => serde_json::json!({}),
            };
            // Methods whose params cannot be empty are skipped; the point is the lanes.
            if let Ok(req) = Request::parse(m, Some(params)) {
                let laned = lane_of(&req).is_some();
                assert_eq!(laned, *m == "session.open", "{m}");
            }
        }
        let attach = Request::parse(
            "session.attach",
            Some(serde_json::json!({"id": "s", "window": 1})),
        )
        .unwrap();
        assert_eq!(lane_of(&attach), Some(SessionId("s".into())));
        // Parking and showing a session keep their order with its other requests.
        let visible = Request::parse(
            "session.visible",
            Some(serde_json::json!({"id": "s", "visible": false})),
        )
        .unwrap();
        assert_eq!(lane_of(&visible), Some(SessionId("s".into())));
        // A sub-agent's view is attached in its parent's lane.
        let agent = Request::parse(
            "session.agent_attach",
            Some(serde_json::json!({"id": "s", "call": "toolu_02", "window": 200})),
        )
        .unwrap();
        assert_eq!(lane_of(&agent), Some(SessionId("s".into())));
        let diff = Request::parse(
            "session.diff",
            Some(serde_json::json!({"id": "s", "path": "a"})),
        )
        .unwrap();
        assert_eq!(lane_of(&diff), None);
    }
}
