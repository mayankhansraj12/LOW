//! The local models hub: the one place that starts, stops and tracks llama-servers, one
//! per [`crate::host::Host`].
//!
//! A server starts only when a turn or a compaction needs it, or on an explicit Run;
//! opening, resuming, listing models and pre-warming never start one. Every caller of a
//! load joins the same task, which the hub owns, so a caller that stops waiting (an engine
//! that re-creates its request future) never restarts it. The hub reports each server's
//! [`ServerEvent`]s as [`LocalEvent`]s and keeps its [`LocalState`].
//!
//! What stops a server the hub started (an *owned* one), under `keep_alive = "session"`:
//! - [`LocalHub::stop`] (Stop in the apps), at any time; a session answering then ends its
//!   turn, the others load the model again on their next turn;
//! - the last session that used it closing, after a grace period ([`HubTimes::grace`])
//!   unless one opens on it again;
//! - no turn in progress for `[local] idle_minutes` (one timer per ready server; nothing
//!   polls);
//! - another model that would not fit beside it, while it has no turn in progress;
//! - [`LocalHub::shutdown`].
//!
//! Under `keep_alive = "always"` only Stop does. A server another process started is
//! used as it is and stopped only by Stop.
//!
//! Each model also has a [`ModelGate`] ([`LocalHub::gate`]): the lease a session's turn
//! holds so that two sessions never interleave their requests on one server. Its changes
//! are broadcast by model id ([`LocalHub::subscribe_gates`]).

use crate::config::{Config, KeepAlive, LowMemory, Paths};
use crate::local::{self, LocalSetupError, LocalTarget};
use crate::local_gate::{GateView, LEND_AFTER, ModelGate};
use low_local::server::ServerRecord;
use low_providers::CancellationToken;
pub use low_types::LocalState;
use low_types::overview::MemoryPlan;
use low_types::{ServerEvent, SessionId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use tokio::task::AbortHandle;

/// One event of a local model's server, as the hub broadcasts it to the host and to the
/// engines of the sessions that use the model.
#[derive(Clone, Debug, PartialEq)]
pub struct LocalEvent {
    /// The local model id, e.g. `granite-4.2-3b`.
    pub model: String,
    pub event: ServerEvent,
}

/// Who uses a model: an open session.
pub type UserKey = SessionId;

/// Where the hub reads the current config.toml.
pub type ConfigSource = Arc<dyn Fn() -> Config + Send + Sync>;

/// What a start reports while it runs.
pub trait LoadProgress: Send + Sync {
    /// The server's own events: loading, its memory projection, its log, its exit.
    fn event(&self, event: ServerEvent);
    /// The memory the start planned, by part, against the budget it planned with.
    fn plan(&self, plan: MemoryPlan);
    /// What the model takes, by part, as the server's memory breakdown says.
    fn parts(&self, parts: low_types::LoadParts) {
        let _ = parts;
    }
}

/// A start's [`LoadProgress`] as `low_local`'s [`low_local::server::LoadWatch`].
struct Watch<'a>(&'a dyn LoadProgress);

impl low_local::server::LoadWatch for Watch<'_> {
    fn event(&self, event: ServerEvent) {
        self.0.event(event)
    }

    fn parts(&self, parts: low_types::LoadParts) {
        self.0.parts(parts)
    }
}

/// What actually starts and stops servers: [`ManagerStarter`] (llama-server, through
/// `low_local::server::ServerManager`), or a fake in tests.
#[async_trait::async_trait]
pub trait Starter: Send + Sync {
    /// Start `model` (an id in `cfg`) or adopt a healthy server already running with the
    /// same configuration, and wait until it is ready. `cancel` gives up and kills a server
    /// still loading ([`LocalSetupError::Cancelled`]).
    async fn ensure(
        &self,
        cfg: &Config,
        model: &str,
        progress: &dyn LoadProgress,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError>;
    /// Stop the recorded server of `model`; `false` when none was running.
    async fn stop(&self, model: &str) -> Result<bool, LocalSetupError>;
    /// The servers running now, whoever started them.
    fn list(&self) -> Vec<ServerRecord>;
    /// Whether a server is still there.
    fn alive(&self, record: &ServerRecord) -> bool {
        low_local::server::pid_alive(record.pid)
    }
    /// Whether this starter serves `model` for sessions a `TargetFactory` made (the
    /// bridge's mock): only those models of theirs go through the hub. Sessions the host
    /// resolves itself always do.
    fn manages(&self, _model: &str) -> bool {
        false
    }
}

/// The real [`Starter`]: plans the model's memory from its header and starts llama-server.
pub struct ManagerStarter {
    paths: Paths,
}

impl ManagerStarter {
    pub fn new(paths: Paths) -> Self {
        Self { paths }
    }
}

#[async_trait::async_trait]
impl Starter for ManagerStarter {
    async fn ensure(
        &self,
        cfg: &Config,
        model: &str,
        progress: &dyn LoadProgress,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let resolved = local::resolve_model(cfg, model)?;
        let prepared = local::prepare(cfg, resolved, &local::FitOverrides::default()).await?;
        progress.plan(crate::models::memory(&prepared.plan));
        let (rec, started) = local::start_watched(
            &self.paths,
            &prepared,
            cfg.local.port,
            &Watch(progress),
            cancel,
        )
        .await?;
        Ok(local::target_of(cfg, rec, started, Some(&prepared.shape)))
    }

    async fn stop(&self, model: &str) -> Result<bool, LocalSetupError> {
        Ok(local::manager(&self.paths).stop(model).await?)
    }

    fn list(&self) -> Vec<ServerRecord> {
        local::manager(&self.paths).list()
    }
}

/// How long the hub waits before it stops a server by itself.
#[derive(Clone, Debug)]
pub struct HubTimes {
    /// After the last session using an owned server closed (30 s).
    pub grace: Duration,
    /// Without a turn in progress; `None` reads `[local] idle_minutes` (0: never).
    pub idle: Option<Duration>,
    /// How long a turn may wait on its user before a queued session gets the model (20 s).
    pub lend_after: Duration,
}

impl Default for HubTimes {
    fn default() -> Self {
        Self {
            grace: Duration::from_secs(30),
            idle: None,
            lend_after: LEND_AFTER,
        }
    }
}

/// Who uses a running model, for the model manager (`RunningServer`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// The open sessions that use it, in the order they opened.
    pub sessions: Vec<UserKey>,
    /// The session whose turn has the model now.
    pub holder: Option<UserKey>,
    /// Sessions whose turn waits for it, first in line first.
    pub queued: Vec<UserKey>,
    /// What it was started with, when this hub started it.
    pub memory: Option<MemoryPlan>,
    /// This hub started it (or was handed it).
    pub owned: bool,
}

type Outcome = Option<Result<LocalTarget, String>>;

/// A start under way: its result, for every caller to join.
struct Load {
    done: watch::Receiver<Outcome>,
    tell: watch::Sender<Outcome>,
    cancel: CancellationToken,
    task: AbortHandle,
}

#[derive(Default)]
struct Entry {
    state: LocalState,
    target: Option<LocalTarget>,
    memory: Option<MemoryPlan>,
    load: Option<Load>,
    users: Vec<UserKey>,
    turns: Vec<UserKey>,
    /// Bumped by every start and stop, so a late load or timer knows it is stale.
    generation: u64,
    /// Handed over by another process of this program (`/app`): ours to stop.
    adopted: bool,
    idle: Option<AbortHandle>,
    grace: Option<AbortHandle>,
}

impl Entry {
    fn owned(&self) -> bool {
        self.adopted || self.target.as_ref().is_some_and(|t| t.owned)
    }

    fn ready(&self) -> bool {
        matches!(self.state, LocalState::Ready { .. })
    }

    fn cancel_idle(&mut self) {
        if let Some(t) = self.idle.take() {
            t.abort();
        }
    }

    fn cancel_grace(&mut self) {
        if let Some(t) = self.grace.take() {
            t.abort();
        }
    }
}

pub struct LocalHub {
    paths: Paths,
    config: ConfigSource,
    starter: Arc<dyn Starter>,
    times: HubTimes,
    tx: broadcast::Sender<LocalEvent>,
    models: Mutex<HashMap<String, Entry>>,
    /// One per model, made when first asked for.
    gates: Mutex<HashMap<String, Arc<ModelGate>>>,
    /// The model ids whose gate changed.
    gate_tx: broadcast::Sender<String>,
    /// Low-memory mode, as the host was started with it: servers stop sooner.
    low_memory: AtomicBool,
    me: Weak<LocalHub>,
}

/// The progress of one start, applied to the hub's entry while it is still current.
struct HubProgress {
    hub: Weak<LocalHub>,
    model: String,
    generation: u64,
    exit: Mutex<Option<i32>>,
}

impl LoadProgress for HubProgress {
    fn event(&self, event: ServerEvent) {
        let Some(hub) = self.hub.upgrade() else {
            return;
        };
        match event {
            ServerEvent::Projection { needed_mib, .. } => {
                let current = hub.update(&self.model, self.generation, |e| {
                    if let LocalState::Loading { needed_mib: n, .. } = &mut e.state {
                        *n = Some(needed_mib);
                    }
                });
                if current {
                    hub.send(&self.model, event);
                }
            }
            ServerEvent::Log { .. } => {
                if hub.update(&self.model, self.generation, |_| {}) {
                    hub.send(&self.model, event);
                }
            }
            ServerEvent::Stage {
                stage,
                progress,
                eta_ms,
            } => {
                let current = hub.update(&self.model, self.generation, |e| {
                    if let LocalState::Loading {
                        stage: s,
                        progress: p,
                        eta_ms: t,
                        ..
                    } = &mut e.state
                    {
                        *s = Some(stage);
                        *p = progress;
                        *t = eta_ms;
                    }
                });
                if current {
                    hub.send(&self.model, event);
                }
            }
            ServerEvent::Exited { code } => *self.exit.lock().unwrap() = code,
            // The hub says these itself, once its state says so.
            ServerEvent::Loading { .. } | ServerEvent::Ready { .. } => {}
        }
    }

    fn parts(&self, parts: low_types::LoadParts) {
        if let Some(hub) = self.hub.upgrade() {
            hub.update(&self.model, self.generation, |e| {
                if let LocalState::Loading { parts: p, .. } = &mut e.state {
                    *p = Some(parts);
                }
            });
        }
    }

    fn plan(&self, plan: MemoryPlan) {
        if let Some(hub) = self.hub.upgrade() {
            hub.update(&self.model, self.generation, |e| {
                if let LocalState::Loading { budget_mib, .. } = &mut e.state {
                    *budget_mib = Some(plan.budget_mib);
                }
                e.memory = Some(plan);
            });
        }
    }
}

impl LocalHub {
    pub fn new(paths: Paths, config: ConfigSource, starter: Arc<dyn Starter>) -> Arc<Self> {
        Self::with_times(paths, config, starter, HubTimes::default())
    }

    pub fn with_times(
        paths: Paths,
        config: ConfigSource,
        starter: Arc<dyn Starter>,
        times: HubTimes,
    ) -> Arc<Self> {
        let (tx, _) = broadcast::channel(256);
        let (gate_tx, _) = broadcast::channel(256);
        Arc::new_cyclic(|me| Self {
            paths,
            config,
            starter,
            times,
            tx,
            models: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
            gate_tx,
            low_memory: AtomicBool::new(false),
            me: me.clone(),
        })
    }

    /// Low-memory mode (`HostConfig::low_memory`): the default idle time of a server is
    /// 5 minutes instead of 15, as with `[app] low_memory = "on"`.
    pub fn set_low_memory(&self, on: bool) {
        self.low_memory.store(on, Ordering::SeqCst);
    }

    /// The gate of `model`'s server: who has it for a turn and who waits.
    pub fn gate(&self, model: &str) -> Arc<ModelGate> {
        let mut gates = self.gates.lock().unwrap();
        if let Some(g) = gates.get(model) {
            return g.clone();
        }
        let tx = self.gate_tx.clone();
        let m = model.to_string();
        let g = Arc::new(ModelGate::with(self.times.lend_after, move || {
            let _ = tx.send(m.clone());
        }));
        gates.insert(model.to_string(), g.clone());
        g
    }

    /// Who has `model` and who waits for it, without making its gate.
    pub fn gate_view(&self, model: &str) -> GateView {
        self.gates
            .lock()
            .unwrap()
            .get(model)
            .map(|g| g.view())
            .unwrap_or_default()
    }

    /// The ids of the models whose gate changed, from now on.
    pub fn subscribe_gates(&self) -> broadcast::Receiver<String> {
        self.gate_tx.subscribe()
    }

    /// Whether the hub serves `model` for a session a `TargetFactory` made (see
    /// [`Starter::manages`]).
    pub fn manages(&self, model: &str) -> bool {
        self.starter.manages(model)
    }

    fn send(&self, model: &str, event: ServerEvent) {
        let _ = self.tx.send(LocalEvent {
            model: model.to_string(),
            event,
        });
    }

    /// Change `model`'s entry when its generation is still `generation`; false when a
    /// later start or a stop made it stale.
    fn update(&self, model: &str, generation: u64, f: impl FnOnce(&mut Entry)) -> bool {
        let mut models = self.models.lock().unwrap();
        match models.get_mut(model) {
            Some(e) if e.generation == generation => {
                f(e);
                true
            }
            _ => false,
        }
    }

    /// Every server event of every model from now on.
    pub fn subscribe(&self) -> broadcast::Receiver<LocalEvent> {
        self.tx.subscribe()
    }

    /// What `model`'s server is doing. Reads memory and the server records (a server
    /// another process started is `Ready`, not owned); never runs a program or reads a
    /// model file.
    pub fn state(&self, model: &str) -> LocalState {
        let known = self
            .models
            .lock()
            .unwrap()
            .get(model)
            .map(|e| (e.state.clone(), e.target.as_ref().map(|t| t.record.clone())));
        match known {
            Some((LocalState::Ready { .. }, Some(rec))) if !self.starter.alive(&rec) => {
                LocalState::Stopped
            }
            Some((LocalState::Stopped, _)) | None => match self.record(model) {
                Some(r) => LocalState::Ready {
                    port: r.port,
                    ctx: r.n_ctx.unwrap_or(0),
                    owned: false,
                },
                None => LocalState::Stopped,
            },
            Some((s, _)) => s,
        }
    }

    /// The running server of `model`, whoever started it.
    pub fn record(&self, model: &str) -> Option<ServerRecord> {
        self.starter
            .list()
            .into_iter()
            .find(|r| r.model_id == model)
    }

    /// Who uses `model` and what it was started with.
    pub fn usage(&self, model: &str) -> Usage {
        let models = self.models.lock().unwrap();
        let Some(e) = models.get(model) else {
            return Usage::default();
        };
        let gate = self.gate_view(model);
        Usage {
            sessions: e.users.clone(),
            holder: gate.holder,
            queued: gate.waiting,
            memory: e.ready().then(|| e.memory.clone()).flatten(),
            owned: e.ready() && e.owned(),
        }
    }

    /// The sessions that use `model`, in the order they opened.
    pub fn users(&self, model: &str) -> Vec<UserKey> {
        self.usage(model).sessions
    }

    /// Make `model` ready to answer and return its server: at once when it is, else by
    /// joining the start under way or starting it. `cancel` stops waiting; the start goes
    /// on for whoever else waits ([`LocalSetupError::Cancelled`]).
    pub async fn ensure(
        &self,
        model: &str,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let mut done = match self.join(model) {
            Ok(t) => return Ok(t),
            Err(rx) => rx,
        };
        let outcome = tokio::select! {
            r = done.wait_for(Option::is_some) => match r {
                Ok(v) => v.clone(),
                Err(_) => Some(Err(local::STOPPED.to_string())),
            },
            _ = cancel.cancelled() => return Err(LocalSetupError::Cancelled),
        };
        match outcome {
            Some(Ok(t)) => Ok(t),
            Some(Err(m)) if m == local::STOPPED => Err(LocalSetupError::Stopped),
            Some(Err(m)) => Err(LocalSetupError::Msg(m)),
            None => Err(LocalSetupError::Stopped),
        }
    }

    /// Start `model` unless it is ready or starting, and return at once: progress is in
    /// [`LocalHub::subscribe`] (Run in the apps).
    pub fn run(&self, model: &str) {
        let _ = self.join(model);
    }

    /// The ready target of `model`, or the result of its start (begun here if needed).
    fn join(&self, model: &str) -> Result<LocalTarget, watch::Receiver<Outcome>> {
        let dead = {
            let models = self.models.lock().unwrap();
            match models.get(model) {
                Some(e) if e.ready() => e.target.as_ref().map(|t| t.record.clone()),
                _ => None,
            }
        }
        .filter(|rec| !self.starter.alive(rec));
        let mut models = self.models.lock().unwrap();
        let e = models.entry(model.to_string()).or_default();
        if dead.is_some() && e.ready() {
            // Gone behind our back (killed, crashed): say so, then start again.
            e.generation += 1;
            e.target = None;
            e.state = LocalState::Stopped;
            e.cancel_idle();
            self.send(model, ServerEvent::Exited { code: None });
        }
        if e.ready()
            && let Some(t) = &e.target
        {
            return Ok(t.clone());
        }
        if let Some(l) = &e.load {
            return Err(l.done.clone());
        }
        Err(self.begin(model, e))
    }

    /// Start a load of `model` in a task the hub owns.
    fn begin(&self, model: &str, e: &mut Entry) -> watch::Receiver<Outcome> {
        e.generation += 1;
        let generation = e.generation;
        e.state = LocalState::Loading {
            stage: None,
            eta_ms: None,
            parts: None,
            progress: None,
            needed_mib: None,
            budget_mib: None,
        };
        e.target = None;
        e.memory = None;
        e.cancel_idle();
        let (tell, done) = watch::channel(None);
        let cancel = CancellationToken::new();
        self.send(
            model,
            ServerEvent::Loading {
                model: model.to_string(),
            },
        );
        let hub = self.me.clone();
        let (m, c, t) = (model.to_string(), cancel.clone(), tell.clone());
        let task = tokio::spawn(async move {
            let Some(me) = hub.upgrade() else { return };
            me.load(m, generation, c, t).await;
        });
        e.load = Some(Load {
            done: done.clone(),
            tell,
            cancel,
            task: task.abort_handle(),
        });
        done
    }

    async fn load(
        &self,
        model: String,
        generation: u64,
        cancel: CancellationToken,
        tell: watch::Sender<Outcome>,
    ) {
        let progress = HubProgress {
            hub: self.me.clone(),
            model: model.clone(),
            generation,
            exit: Mutex::new(None),
        };
        let mut result = self.start_once(&model, &progress, &cancel).await;
        // It does not fit beside the servers loaded now: stop those of ours no turn uses
        // and try once more.
        if matches!(result, Err(LocalSetupError::NoFit(_))) && self.make_room(&model).await {
            result = self.start_once(&model, &progress, &cancel).await;
        }
        let outcome = result.map_err(|e| match e {
            LocalSetupError::Cancelled | LocalSetupError::Stopped => local::STOPPED.to_string(),
            e => e.to_string(),
        });
        let mut idle = false;
        let current = self.update(&model, generation, |e| {
            e.load = None;
            match &outcome {
                Ok(t) => {
                    e.state = LocalState::Ready {
                        port: t.record.port,
                        ctx: t.record.n_ctx.unwrap_or(0),
                        owned: t.owned || e.adopted,
                    };
                    e.target = Some(t.clone());
                    idle = e.turns.is_empty();
                }
                Err(m) => {
                    e.state = LocalState::Failed { message: m.clone() };
                    e.target = None;
                }
            }
        });
        if !current {
            // Stopped meanwhile: the stop told the callers.
            return;
        }
        match &outcome {
            Ok(t) => {
                if let Some(n) = t.record.n_ctx {
                    local::remember_ctx(&self.paths, &model, n);
                }
                self.send(
                    &model,
                    ServerEvent::Ready {
                        ctx: t.record.n_ctx.unwrap_or(0),
                        port: t.record.port,
                    },
                );
                if idle {
                    self.arm_idle(&model);
                }
            }
            Err(_) => {
                let code = *progress.exit.lock().unwrap();
                self.send(&model, ServerEvent::Exited { code });
            }
        }
        let _ = tell.send(Some(outcome));
    }

    async fn start_once(
        &self,
        model: &str,
        progress: &HubProgress,
        cancel: &CancellationToken,
    ) -> Result<LocalTarget, LocalSetupError> {
        let cfg = (self.config)();
        self.starter.ensure(&cfg, model, progress, cancel).await
    }

    /// Stop the ready servers this hub owns that no turn uses, except `model`'s; whether
    /// there were any.
    async fn make_room(&self, model: &str) -> bool {
        if (self.config)().local.keep_alive == KeepAlive::Always {
            return false;
        }
        let idle: Vec<String> = self
            .models
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, e)| *m != model && e.ready() && e.owned() && e.turns.is_empty())
            .map(|(m, _)| m.clone())
            .collect();
        for m in &idle {
            tracing::info!("stopping {m} to make room for {model}");
            let _ = self.stop(m).await;
        }
        !idle.is_empty()
    }

    /// Stop `model`: cancel its start, or stop its server (whoever started it). Every
    /// caller waiting for it gets [`LocalSetupError::Stopped`]; the sessions that use it
    /// start it again on their next turn. `false` when nothing was running.
    pub async fn stop(&self, model: &str) -> Result<bool, LocalSetupError> {
        let load = {
            let mut models = self.models.lock().unwrap();
            match models.get_mut(model) {
                Some(e) => {
                    e.generation += 1;
                    e.cancel_idle();
                    e.cancel_grace();
                    e.target = None;
                    e.memory = None;
                    e.state = LocalState::Stopped;
                    e.load.take()
                }
                None => None,
            }
        };
        let loading = load.is_some();
        if let Some(l) = load {
            let _ = l.tell.send(Some(Err(local::STOPPED.to_string())));
            l.cancel.cancel();
            // The start kills its server when cancelled; give it a moment to, then drop it
            // (which kills it too).
            for _ in 0..30 {
                if l.task.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            l.task.abort();
        }
        let stopped = self.starter.stop(model).await?;
        local::forget_slots(model);
        self.send(model, ServerEvent::Exited { code: None });
        Ok(loading || stopped)
    }

    /// `user` (an open session) uses `model`: a server waiting to stop because its last
    /// session closed stays.
    pub fn retain(&self, model: &str, user: UserKey) {
        let mut models = self.models.lock().unwrap();
        let e = models.entry(model.to_string()).or_default();
        if !e.users.contains(&user) {
            e.users.push(user);
        }
        e.cancel_grace();
    }

    /// `user` no longer uses `model` (it closed, or moved to another model). When nobody
    /// does, an owned server stops after the grace period, unless retained again.
    pub fn release(&self, model: &str, user: UserKey) {
        self.release_after(model, user, self.times.grace);
    }

    /// [`LocalHub::release`], stopping an owned server nobody uses at once: a session
    /// that moves to another model frees the memory before that one loads.
    pub fn release_now(&self, model: &str, user: UserKey) {
        self.release_after(model, user, Duration::ZERO);
    }

    fn release_after(&self, model: &str, user: UserKey, wait: Duration) {
        let keep = (self.config)().local.keep_alive == KeepAlive::Always;
        let mut models = self.models.lock().unwrap();
        let Some(e) = models.get_mut(model) else {
            return;
        };
        e.users.retain(|u| *u != user);
        let had_turn = e.turns.len();
        e.turns.retain(|u| *u != user);
        if e.users.is_empty() && e.owned() && (e.ready() || e.load.is_some()) && !keep {
            e.cancel_grace();
            let generation = e.generation;
            let hub = self.me.clone();
            let m = model.to_string();
            let task = tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                let Some(hub) = hub.upgrade() else { return };
                let still = {
                    let models = hub.models.lock().unwrap();
                    models
                        .get(&m)
                        .is_some_and(|e| e.generation == generation && e.users.is_empty())
                };
                if still {
                    tracing::info!("stopping {m}: no session uses it");
                    let _ = hub.stop(&m).await;
                }
            });
            e.grace = Some(task.abort_handle());
        } else if had_turn != e.turns.len() && e.turns.is_empty() {
            drop(models);
            self.arm_idle(model);
        }
    }

    /// A turn of `user` on `model` began: the model is in use until it ends.
    pub fn turn_began(&self, model: &str, user: UserKey) {
        let mut models = self.models.lock().unwrap();
        let e = models.entry(model.to_string()).or_default();
        if !e.turns.contains(&user) {
            e.turns.push(user);
        }
        e.cancel_idle();
    }

    /// The turn of `user` on `model` ended; with no turn left, the idle timer starts.
    pub fn turn_ended(&self, model: &str, user: UserKey) {
        let empty = {
            let mut models = self.models.lock().unwrap();
            let Some(e) = models.get_mut(model) else {
                return;
            };
            let before = e.turns.len();
            e.turns.retain(|u| *u != user);
            before != e.turns.len() && e.turns.is_empty()
        };
        if empty {
            self.arm_idle(model);
        }
    }

    /// How long an owned server may go without a turn; `None`: for ever.
    fn idle_after(&self) -> Option<Duration> {
        if let Some(d) = self.times.idle {
            return Some(d);
        }
        let cfg = (self.config)();
        if cfg.local.keep_alive == KeepAlive::Always {
            return None;
        }
        let low = cfg.app.low_memory == LowMemory::On || self.low_memory.load(Ordering::SeqCst);
        let minutes = match (cfg.local.idle_minutes, low) {
            (0, _) => return None,
            // The default is shorter in low-memory mode.
            (15, true) => 5,
            (m, _) => m,
        };
        Some(Duration::from_secs(u64::from(minutes) * 60))
    }

    /// Start the idle timer of a ready, owned server with no turn in progress.
    fn arm_idle(&self, model: &str) {
        let Some(after) = self.idle_after() else {
            return;
        };
        if (self.config)().local.keep_alive == KeepAlive::Always {
            return;
        }
        let mut models = self.models.lock().unwrap();
        let Some(e) = models.get_mut(model) else {
            return;
        };
        if !e.ready() || !e.owned() || !e.turns.is_empty() {
            return;
        }
        e.cancel_idle();
        let generation = e.generation;
        let hub = self.me.clone();
        let m = model.to_string();
        let task = tokio::spawn(async move {
            tokio::time::sleep(after).await;
            let Some(hub) = hub.upgrade() else { return };
            let still = {
                let models = hub.models.lock().unwrap();
                models
                    .get(&m)
                    .is_some_and(|e| e.generation == generation && e.turns.is_empty())
            };
            if still {
                tracing::info!("stopping {m}: idle");
                let _ = hub.stop(&m).await;
            }
        });
        e.idle = Some(task.abort_handle());
    }

    /// A server another process of this program started and handed over (`/app`): this
    /// hub stops it as one of its own.
    pub fn adopt(&self, model: &str) {
        let mut models = self.models.lock().unwrap();
        models.entry(model.to_string()).or_default().adopted = true;
    }

    /// Let go of `model`'s server, ready and started by this hub, for another process of
    /// this program to adopt (`/app` from the terminal): the hub forgets it, so neither
    /// its timers nor [`LocalHub::shutdown`] stop it. `false` (and nothing changes) when
    /// the hub has no such server.
    pub fn hand_over(&self, model: &str) -> bool {
        let mut models = self.models.lock().unwrap();
        let ours = models
            .get(model)
            .is_some_and(|e| e.ready() && e.owned() && e.load.is_none());
        if ours && let Some(mut e) = models.remove(model) {
            e.cancel_idle();
            e.cancel_grace();
        }
        ours
    }

    /// Give up every start under way and, under `keep_alive = "session"`, stop the
    /// servers this hub owns.
    pub async fn shutdown(&self) {
        let keep = (self.config)().local.keep_alive == KeepAlive::Always;
        let stop: Vec<String> = {
            let models = self.models.lock().unwrap();
            models
                .iter()
                .filter(|(_, e)| e.load.is_some() || (!keep && e.ready() && e.owned()))
                .map(|(m, _)| m.clone())
                .collect()
        };
        for m in stop {
            let _ = self.stop(&m).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_memory_mode_stops_idle_servers_sooner() {
        let home = std::env::temp_dir().join(format!("low-hub-idle-{}", std::process::id()));
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let config = Arc::new(Mutex::new(Config::default()));
        let c = config.clone();
        let hub = LocalHub::new(
            paths.clone(),
            Arc::new(move || c.lock().unwrap().clone()),
            Arc::new(ManagerStarter::new(paths)),
        );
        let minutes = |m: u64| Some(Duration::from_secs(m * 60));
        assert_eq!(hub.idle_after(), minutes(15));
        hub.set_low_memory(true);
        assert_eq!(hub.idle_after(), minutes(5));
        // A time of the user's own is kept.
        config.lock().unwrap().local.idle_minutes = 20;
        assert_eq!(hub.idle_after(), minutes(20));
        config.lock().unwrap().local.idle_minutes = 0;
        assert_eq!(hub.idle_after(), None);
    }
}
