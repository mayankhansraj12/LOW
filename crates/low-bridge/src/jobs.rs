//! `jobs.*` and `job.event` (package R2): the host's background jobs (downloads, key
//! checks, model lists) as [`crate::wire::Job`]s, progress limited to four a second.
//!
//! The host reports each job as `AppEvent::Job` (started, progress, log lines, finished).
//! This module keeps the whole wire `Job` of every job this host started and sends it as
//! `job.event` whenever it changes:
//!
//! - The reply to `jobs.start` comes first; nothing about a job is sent before it. A
//!   download is `queued` in the reply and `running` from its first event on, which says
//!   that it is finding the file that fits this machine (listing the repo, reading the
//!   model's header). Key checks and model lists have no steps: `running`, then the end.
//! - The host's log lines and progress become the `note`, with the speed once a second of
//!   it is known; `done` never goes down.
//! - Progress goes out at most every 250 ms per job; a new state goes out at once, and the
//!   last event of a job is always sent. As with session updates, the line is built when
//!   the writer has room, so a client that reads slowly gets the latest state once.
//! - `jobs.cancel` answers once the job has stopped and its `cancelled` event is queued,
//!   so starting the same download again resumes it instead of finding the old job.
//! - A key given to `validate_key` goes to the host and never comes back: specs from the
//!   host leave it out.

use crate::dispatch::{Ctx, Reply};
use crate::stdio::{Out, Reserve};
use crate::wire::{
    self, Job, JobId, JobList, JobResult, JobSpec, JobStarted, JobState, Notification, Request,
    RpcError,
};
use low_core::host::Host;
use low_types::{AppEvent, JobEvent, UnfinishedJob};
use serde_json::Value;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{Notify, broadcast, oneshot};
use tokio::time::Instant;

/// Progress of one job goes out at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(250);
/// How long `jobs.cancel` waits for the job to stop before answering anyway.
const CANCEL_WAIT: Duration = Duration::from_secs(5);
/// The speed is measured over about this long.
const RATE_WINDOW: Duration = Duration::from_secs(3);

/// A download's first step.
const FINDING: &str = "finding the file that fits this machine";
const CANCELLED_PULL: &str = "Cancelled. Starting it again resumes the download.";
const STOPPED_PULL: &str = "Stopped. Starting it again resumes the download.";
/// A sign-in's note while the browser is open.
const SIGN_IN_WAITING: &str = "Waiting for you to finish signing in in your browser";

/// Package R2: answer `jobs.start`, `jobs.cancel`, `jobs.list` and `jobs.discard`
/// (`dispatch.rs` says what a handler may use).
pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    let jobs = ctx.state::<Jobs>();
    Some(match req {
        Request::JobsStart(p) => jobs.start(ctx, &p.spec),
        Request::JobsCancel(p) => jobs.cancel(ctx, p.job).await,
        Request::JobsList(_) => Reply::ok(&JobList {
            jobs: jobs.list(&ctx.host),
        }),
        Request::JobsDiscard(p) => jobs.discard(ctx, p.job),
        _ => return None,
    })
}

/// The jobs this host started, as the client knows them.
#[derive(Default)]
pub(crate) struct Jobs {
    jobs: Mutex<BTreeMap<JobId, Tracked>>,
    /// A job changed outside the pump (its start was answered, or it was cancelled).
    wake: Notify,
    pump: OnceLock<()>,
}

struct Tracked {
    job: Job,
    /// A download's first event, sent before any other however soon the next change comes:
    /// `running`, finding the file.
    first: Option<Job>,
    /// The reply to `jobs.start` was queued, so events may follow.
    announced: bool,
    /// `jobs.cancel` asked for it.
    cancelled: bool,
    /// The host said it ended (or `jobs.cancel` stopped waiting for it).
    finished: bool,
    /// Changed since the last `job.event`.
    dirty: bool,
    /// A new state, sent without waiting for the progress interval.
    urgent: bool,
    last_sent: Option<Instant>,
    rate: Rate,
    /// Told once the job's last event is queued.
    waiters: Vec<oneshot::Sender<()>>,
}

impl Tracked {
    fn new(job: Job) -> Self {
        Self {
            job,
            first: None,
            announced: false,
            cancelled: false,
            finished: false,
            dirty: false,
            urgent: false,
            last_sent: None,
            rate: Rate::default(),
            waiters: Vec::new(),
        }
    }

    fn changed(&mut self, urgent: bool) {
        self.dirty = true;
        self.urgent |= urgent;
        self.job.updated = now_secs();
    }

    fn running(&mut self) {
        if self.job.state == JobState::Queued {
            self.job.state = JobState::Running;
            self.urgent = true;
        }
    }

    fn apply(&mut self, event: JobEvent) {
        match event {
            // The bridge made the job from the same spec; nothing new for the client.
            JobEvent::Started { .. } => return,
            JobEvent::Progress {
                done,
                total,
                note,
                rate,
            } => {
                self.running();
                if rate.is_some() {
                    self.job.rate = rate;
                }
                if total > 0 {
                    self.job.total = total;
                }
                self.job.done = self.job.done.max(done);
                let now = Instant::now();
                self.rate.add(now, self.job.done);
                // The host's rate where it measured one, so the note and `rate` agree.
                let per_second = rate.map(|r| r as f64).or(self.rate.per_second());
                self.job.note = Some(match per_second {
                    Some(r) => format!("{note}, {}", speed(r)),
                    None => note,
                });
            }
            JobEvent::Log { line } => {
                self.running();
                self.job.note = Some(line);
            }
            // A sign-in's page: the client opens it once, so it goes out at once.
            JobEvent::OpenUrl { url } => {
                self.running();
                self.job.open_url = Some(url);
                self.job.note = Some(SIGN_IN_WAITING.into());
                self.changed(true);
                return;
            }
            JobEvent::Finished { ok, message, data } => {
                self.finish(ok, message, data);
                return;
            }
        }
        self.changed(false);
    }

    fn finish(&mut self, ok: bool, message: String, data: Option<Value>) {
        self.finished = true;
        let result = data.and_then(|d| wire_result(&self.job.spec, d));
        let pull = matches!(self.job.spec, JobSpec::Pull { .. });
        // A key that was refused is an answer too: the check itself worked.
        let checked = matches!(result, Some(JobResult::ValidateKey(_)));
        self.job.note = None;
        self.job.open_url = None;
        if ok || checked {
            self.job.state = JobState::Done;
            self.job.message = Some(match &result {
                Some(JobResult::Pull(p)) => {
                    self.job.total = self.job.total.max(p.bytes);
                    self.job.done = self.job.total;
                    downloaded(p, &message)
                }
                _ => message,
            });
            self.job.result = result;
        } else if self.cancelled {
            self.job.state = JobState::Cancelled;
            self.job.message = Some(if pull { CANCELLED_PULL } else { "Cancelled." }.into());
        } else {
            self.job.state = JobState::Failed;
            self.job.message = Some(message);
        }
        self.changed(true);
    }

    /// When the job's next event may go out, seen at `now`: once announced, at once for its
    /// first event or a new state, else when its progress interval is over.
    fn due(&self, now: Instant) -> Option<Instant> {
        if !self.announced || (!self.dirty && self.first.is_none()) {
            return None;
        }
        match self.last_sent {
            Some(at) if !self.urgent && self.first.is_none() => Some(at + PROGRESS_EVERY),
            _ => Some(now),
        }
    }

    /// The next event to send, marked as sent; and whether it is the job's last.
    fn take(&mut self, now: Instant) -> (Job, bool) {
        self.last_sent = Some(now);
        if let Some(first) = self.first.take() {
            // It said `running`: what changed since is progress, which waits its turn, but
            // an end still goes at once.
            self.urgent &= self.finished;
            return (first, false);
        }
        self.dirty = false;
        self.urgent = false;
        (self.job.clone(), self.finished)
    }
}

impl Jobs {
    fn start(self: &Arc<Self>, ctx: &Ctx, spec: &JobSpec) -> Reply {
        let core = match core_spec(ctx, spec) {
            Ok(s) => s,
            Err(e) => return Reply::err(e),
        };
        self.run_pump(ctx);
        let job = {
            // Held while the host registers the job, so its first events find it here.
            let mut jobs = self.jobs.lock().unwrap();
            let id = JobId(ctx.host.start_job(core.clone()).0);
            let now = now_secs();
            // A download already running for this spec is that job.
            jobs.entry(id)
                .or_insert_with(|| {
                    Tracked::new(Job {
                        rate: None,
                        id,
                        spec: wire_spec(&core),
                        title: core.title(),
                        state: match core {
                            low_types::JobSpec::Pull { .. } => JobState::Queued,
                            _ => JobState::Running,
                        },
                        done: 0,
                        total: 0,
                        note: None,
                        open_url: None,
                        message: None,
                        result: None,
                        started: now,
                        updated: now,
                    })
                })
                .job
                .clone()
        };
        let jobs = self.clone();
        let id = job.id;
        Reply::ok(&JobStarted { job }).then(move || jobs.announce(id))
    }

    /// The start reply is queued: the job's events may follow. A download's first says it
    /// runs, finding its file, even when it has moved on (or ended) already.
    fn announce(&self, id: JobId) {
        if let Some(t) = self.jobs.lock().unwrap().get_mut(&id)
            && !t.announced
        {
            t.announced = true;
            if matches!(t.job.spec, JobSpec::Pull { .. }) {
                if t.job.state == JobState::Queued {
                    t.job.state = JobState::Running;
                    t.job.note = Some(FINDING.into());
                    t.job.updated = now_secs();
                }
                t.first = Some(Job {
                    state: JobState::Running,
                    note: Some(FINDING.into()),
                    message: None,
                    result: None,
                    updated: now_secs(),
                    ..t.job.clone()
                });
            }
        }
        self.wake.notify_one();
    }

    async fn cancel(&self, ctx: &Ctx, id: JobId) -> Reply {
        let stopped = {
            let mut jobs = self.jobs.lock().unwrap();
            match jobs.get_mut(&id) {
                Some(t) if !t.finished => {
                    t.cancelled = true;
                    t.announced = true;
                    let (tx, rx) = oneshot::channel();
                    t.waiters.push(tx);
                    rx
                }
                // Finished, unknown, or left from an earlier run: nothing runs.
                _ => return Reply::empty(),
            }
        };
        ctx.host.cancel_job(low_types::JobId(id.0));
        if tokio::time::timeout(CANCEL_WAIT, stopped).await.is_err() {
            // Still stopping (hashing a large part file, say): say so now; the host's own
            // end is ignored when it comes.
            let sent = {
                let mut jobs = self.jobs.lock().unwrap();
                jobs.get_mut(&id).and_then(|t| {
                    if !t.finished {
                        t.finish(false, String::new(), None);
                    }
                    let (tx, rx) = oneshot::channel();
                    t.waiters.push(tx);
                    (t.dirty).then_some(rx)
                })
            };
            self.wake.notify_one();
            if let Some(sent) = sent {
                let _ = tokio::time::timeout(Duration::from_secs(1), sent).await;
            }
        }
        Reply::empty()
    }

    /// Running jobs, then downloads that stopped and can be started again: those the host
    /// keeps for later (also from an earlier run), and those that failed before they fetched
    /// anything, unless the same spec was started again since.
    /// `jobs.discard`: forget a download that stopped before it finished and delete what
    /// it fetched. One still running, or one this host does not know, changes nothing.
    fn discard(&self, ctx: &Ctx, id: JobId) -> Reply {
        let mut jobs = self.jobs.lock().unwrap();
        if jobs.get(&id).is_some_and(|t| !t.finished) {
            return Reply::empty();
        }
        ctx.host.discard_job(low_types::JobId(id.0));
        // Not listed any more, nor the earlier tries of the same download.
        if let Some(spec) = jobs.remove(&id).map(|t| t.job.spec) {
            jobs.retain(|_, t| !(t.finished && t.job.spec == spec));
        }
        Reply::empty()
    }

    fn list(&self, host: &Host) -> Vec<Job> {
        let jobs = self.jobs.lock().unwrap();
        let mut out: Vec<Job> = jobs
            .values()
            .filter(|t| !t.finished)
            .map(|t| t.job.clone())
            .collect();
        for (id, spec) in host.running_jobs() {
            let id = JobId(id.0);
            if !jobs.contains_key(&id) {
                let now = now_secs();
                out.push(Job {
                    rate: None,
                    id,
                    spec: wire_spec(&spec),
                    title: spec.title(),
                    state: JobState::Running,
                    done: 0,
                    total: 0,
                    note: None,
                    open_url: None,
                    message: None,
                    result: None,
                    started: now,
                    updated: now,
                });
            }
        }
        let mut stopped: BTreeMap<JobId, Job> = BTreeMap::new();
        for u in host.unfinished_jobs() {
            let id = JobId(u.id.0);
            let job = match jobs.get(&id) {
                Some(t) if t.finished => {
                    let mut j = t.job.clone();
                    j.done = j.done.max(u.done);
                    j.total = j.total.max(u.total);
                    j
                }
                // Ending as we speak; listed as running above.
                Some(_) => continue,
                None => stopped_download(&u),
            };
            stopped.insert(id, job);
        }
        for t in jobs.values() {
            let gave_up = t.finished
                && matches!(t.job.state, JobState::Failed | JobState::Cancelled)
                && matches!(t.job.spec, JobSpec::Pull { .. });
            let again = jobs
                .values()
                .any(|o| o.job.id > t.job.id && o.job.spec == t.job.spec);
            if gave_up && !again {
                stopped.entry(t.job.id).or_insert_with(|| t.job.clone());
            }
        }
        out.extend(stopped.into_values());
        out
    }

    fn run_pump(self: &Arc<Self>, ctx: &Ctx) {
        self.pump.get_or_init(|| {
            // Subscribed before the first job starts, so none of its events is missed.
            let events = ctx.events();
            tokio::spawn(self.clone().pump(events, ctx.out.clone()));
        });
    }

    /// Fold the host's job events in and send the changed jobs as `job.event`, each when
    /// the writer has room and its interval allows.
    async fn pump(self: Arc<Self>, mut events: broadcast::Receiver<AppEvent>, out: Out) {
        let mut reserve: Option<Reserve> = None;
        loop {
            let due = self.next_due();
            let ready = due.is_some_and(|at| at <= Instant::now());
            if ready && reserve.is_none() {
                reserve = Some(out.reserve());
            }
            tokio::select! {
                biased;
                permit = async { reserve.as_mut().expect("reserving").await }, if reserve.is_some() => {
                    reserve = None;
                    let Some(permit) = permit else { return };
                    match self.take_due() {
                        Some((line, waiters)) => {
                            drop(permit.send(line));
                            for w in waiters {
                                let _ = w.send(());
                            }
                        }
                        None => drop(permit),
                    }
                }
                e = events.recv() => match e {
                    Ok(AppEvent::Job { id, event }) => {
                        if let Some(t) = self.jobs.lock().unwrap().get_mut(&JobId(id.0))
                            && !t.finished
                        {
                            t.apply(event);
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(n)) => {
                        tracing::warn!("job events fell behind by {n}; some progress was skipped");
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                },
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() && !ready => {}
            }
        }
    }

    fn next_due(&self) -> Option<Instant> {
        let now = Instant::now();
        let jobs = self.jobs.lock().unwrap();
        jobs.values().filter_map(|t| t.due(now)).min()
    }

    /// The line of the job that is due first, marked as sent, and who waits for its last
    /// event when this is it.
    fn take_due(&self) -> Option<(String, Vec<oneshot::Sender<()>>)> {
        let now = Instant::now();
        let mut jobs = self.jobs.lock().unwrap();
        let t = jobs
            .values_mut()
            .filter(|t| t.due(now).is_some_and(|at| at <= now))
            .min_by_key(|t| t.due(now))?;
        let (job, last) = t.take(now);
        let waiters = if last {
            std::mem::take(&mut t.waiters)
        } else {
            Vec::new()
        };
        Some((Notification::JobEvent(job).to_line(), waiters))
    }
}

/// The host's spec for a wire spec. A key check without a key checks the saved one.
fn core_spec(ctx: &Ctx, spec: &JobSpec) -> Result<low_types::JobSpec, RpcError> {
    Ok(match spec {
        JobSpec::Pull { spec, file } => {
            let spec = spec.trim();
            if spec.is_empty() {
                return Err(RpcError::bad_params(
                    "jobs.start: a pull names a catalog model, an owner/repo or a huggingface.co link",
                ));
            }
            low_types::JobSpec::Pull {
                spec: spec.to_string(),
                file: file
                    .as_deref()
                    .map(str::trim)
                    .filter(|f| !f.is_empty())
                    .map(str::to_string),
            }
        }
        JobSpec::ValidateKey { provider, key } => {
            let key = match key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
                Some(k) => k.to_string(),
                // Nothing saved either: the job says that no key was given.
                None => saved_key(ctx, provider).unwrap_or_default(),
            };
            low_types::JobSpec::ValidateKey {
                provider: provider.clone(),
                key,
            }
        }
        JobSpec::ListModels { provider } => low_types::JobSpec::ListModels {
            provider: provider.clone(),
        },
        JobSpec::SignIn {
            provider,
            consent,
            fresh,
        } => low_types::JobSpec::SignIn {
            provider: provider.clone(),
            consent: *consent,
            fresh: *fresh,
        },
        JobSpec::SignOut { provider } => low_types::JobSpec::SignOut {
            provider: provider.clone(),
        },
        JobSpec::Bench { model } => low_types::JobSpec::Bench {
            model: model.clone(),
        },
        JobSpec::UsageImport => low_types::JobSpec::UsageImport,
        JobSpec::Update => low_types::JobSpec::Update,
    })
}

/// The key `provider` would use now, wherever it is saved.
fn saved_key(ctx: &Ctx, provider: &str) -> Option<String> {
    let cfg = ctx.host.config();
    let (kind, env) = match cfg.providers.get(provider) {
        Some(pc) => (pc.kind, pc.api_key_env.clone()),
        None => (low_core::secrets::builtin_kind(provider)?, None),
    };
    let (key, _) = ctx.keys.lookup(provider, kind, env.as_deref())?;
    Some(key.expose().to_string())
}

/// A spec as the client sees it: never with a key.
fn wire_spec(spec: &low_types::JobSpec) -> JobSpec {
    match spec {
        low_types::JobSpec::Pull { spec, file } => JobSpec::Pull {
            spec: spec.clone(),
            file: file.clone(),
        },
        low_types::JobSpec::ValidateKey { provider, .. } => JobSpec::ValidateKey {
            provider: provider.clone(),
            key: None,
        },
        low_types::JobSpec::ListModels { provider } => JobSpec::ListModels {
            provider: provider.clone(),
        },
        low_types::JobSpec::SignIn {
            provider,
            consent,
            fresh,
        } => JobSpec::SignIn {
            provider: provider.clone(),
            consent: *consent,
            fresh: *fresh,
        },
        low_types::JobSpec::SignOut { provider } => JobSpec::SignOut {
            provider: provider.clone(),
        },
        low_types::JobSpec::Bench { model } => JobSpec::Bench {
            model: model.clone(),
        },
        low_types::JobSpec::UsageImport => JobSpec::UsageImport,
        low_types::JobSpec::Update => JobSpec::Update,
    }
}

/// An account as the client sees it.
pub(crate) fn wire_account(a: &low_types::AccountInfo) -> wire::Account {
    wire::Account {
        state: match a.state {
            low_types::SignInState::None => wire::SignInState::None,
            low_types::SignInState::SignedOut => wire::SignInState::SignedOut,
            low_types::SignInState::Expired => wire::SignInState::Expired,
            low_types::SignInState::SignedIn => wire::SignInState::SignedIn,
        },
        label: a.label.clone(),
        email: a.email.clone(),
        plan_usage: a.plan_usage,
    }
}

/// What a finished job produced, from the data the host sent with it.
fn wire_result(spec: &JobSpec, data: Value) -> Option<JobResult> {
    Some(match spec {
        JobSpec::Pull { .. } => {
            let p: low_types::PulledModel = serde_json::from_value(data).ok()?;
            JobResult::Pull(wire::PulledModel {
                model: p.model,
                path: p.path.display().to_string(),
                bytes: p.bytes,
                fetched: p.fetched,
                source: p.source,
            })
        }
        JobSpec::ValidateKey { .. } => {
            let r: low_types::KeyCheckResult = serde_json::from_value(data).ok()?;
            JobResult::ValidateKey(wire::KeyCheckResult {
                provider: r.provider,
                check: match r.check {
                    low_types::KeyCheck::Works => wire::KeyCheck::Works,
                    low_types::KeyCheck::Rejected => wire::KeyCheck::Rejected,
                    low_types::KeyCheck::Unknown => wire::KeyCheck::Unknown,
                },
                models: r.models,
            })
        }
        JobSpec::ListModels { .. } => {
            let l: low_types::ModelList = serde_json::from_value(data).ok()?;
            JobResult::ListModels(wire::ModelList {
                provider: l.provider,
                base_url: l.base_url,
                models: l
                    .models
                    .into_iter()
                    .map(|m| wire::ListedModel {
                        id: m.id,
                        name: m.name,
                        detail: m.detail,
                    })
                    .collect(),
                default: l.default.and_then(|d| u32::try_from(d).ok()),
            })
        }
        JobSpec::SignIn { .. } => {
            let r: low_types::SignInResult = serde_json::from_value(data).ok()?;
            JobResult::SignIn(wire::SignInResult {
                provider: r.provider,
                account: wire_account(&r.account),
                first_time: r.first_time,
            })
        }
        JobSpec::SignOut { .. } => {
            let r: low_types::SignOutResult = serde_json::from_value(data).ok()?;
            JobResult::SignOut(wire::SignOutResult {
                provider: r.provider,
                revoked: r.revoked,
                account: wire_account(&r.account),
            })
        }
        JobSpec::Bench { .. } => {
            let r: low_types::BenchResult = serde_json::from_value(data).ok()?;
            JobResult::Bench(wire::BenchResult {
                model: r.model,
                read_tps: r.read_tps,
                gen_tps: r.gen_tps,
            })
        }
        JobSpec::UsageImport => JobResult::UsageImport(serde_json::from_value(data).ok()?),
        JobSpec::Update => JobResult::Update(serde_json::from_value(data).ok()?),
    })
}

/// `Downloaded granite-4.2-3b-Q4_K_M.gguf (2.0 GB) and added it as local/...`, from what
/// the host said (`added local/...`, `already configured as local/...`).
fn downloaded(p: &wire::PulledModel, said: &str) -> String {
    let file = Path::new(&p.path)
        .file_name()
        .map_or_else(|| p.path.clone(), |f| f.to_string_lossy().into_owned());
    let size = low_local::human_bytes(p.bytes);
    match said.strip_prefix("added ") {
        Some(model) => format!("Downloaded {file} ({size}) and added it as {model}"),
        None => format!("Downloaded {file} ({size}); {said}"),
    }
}

/// A download the host keeps from before this host knew it (an earlier run).
fn stopped_download(u: &UnfinishedJob) -> Job {
    Job {
        rate: None,
        id: JobId(u.id.0),
        spec: wire_spec(&u.spec),
        title: u.spec.title(),
        state: if u.error.is_some() {
            JobState::Failed
        } else {
            JobState::Cancelled
        },
        done: u.done,
        total: u.total,
        note: None,
        open_url: None,
        message: Some(u.error.clone().unwrap_or_else(|| STOPPED_PULL.into())),
        result: None,
        started: u.updated,
        updated: u.updated,
    }
}

/// Bytes per second over the last few seconds of a download.
#[derive(Default)]
struct Rate {
    samples: VecDeque<(Instant, u64)>,
}

impl Rate {
    fn add(&mut self, at: Instant, done: u64) {
        self.samples.push_back((at, done));
        // Keep one sample older than the window, so the window is always covered.
        while self.samples.len() > 2 && at.duration_since(self.samples[1].0) >= RATE_WINDOW {
            self.samples.pop_front();
        }
    }

    /// Known once a second of the download was measured.
    fn per_second(&self) -> Option<f64> {
        let (t0, d0) = *self.samples.front()?;
        let (t1, d1) = *self.samples.back()?;
        let secs = t1.duration_since(t0).as_secs_f64();
        (secs >= 1.0 && d1 > d0).then(|| (d1 - d0) as f64 / secs)
    }
}

/// `18.4 MB/s`, `640 KB/s`.
fn speed(bytes_per_second: f64) -> String {
    if bytes_per_second >= 1e6 {
        format!("{:.1} MB/s", bytes_per_second / 1e6)
    } else if bytes_per_second >= 1e3 {
        format!("{:.0} KB/s", bytes_per_second / 1e3)
    } else {
        format!("{bytes_per_second:.0} B/s")
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(spec: JobSpec) -> Tracked {
        let mut t = Tracked::new(Job {
            rate: None,
            id: JobId(1),
            spec,
            title: "Download m".into(),
            state: JobState::Queued,
            done: 0,
            total: 0,
            note: None,
            open_url: None,
            message: None,
            result: None,
            started: 0,
            updated: 0,
        });
        t.announced = true;
        t
    }

    fn pull() -> JobSpec {
        JobSpec::Pull {
            spec: "o/m".into(),
            file: None,
        }
    }

    #[test]
    fn progress_never_goes_back_and_shows_the_speed() {
        let mut t = job(pull());
        t.apply(JobEvent::Progress {
            rate: None,
            done: 0,
            total: 100,
            note: "m.gguf".into(),
        });
        assert_eq!(t.job.state, JobState::Running);
        assert_eq!(t.job.note.as_deref(), Some("m.gguf"));
        t.apply(JobEvent::Progress {
            rate: None,
            done: 60,
            total: 100,
            note: "m.gguf".into(),
        });
        t.apply(JobEvent::Progress {
            rate: None,
            done: 40,
            total: 100,
            note: "m.gguf".into(),
        });
        assert_eq!(t.job.done, 60);
        // A second of samples gives a speed.
        let start = Instant::now();
        let mut r = Rate::default();
        r.add(start, 0);
        assert_eq!(r.per_second(), None);
        r.add(start + Duration::from_millis(500), 1_000_000);
        assert_eq!(r.per_second(), None);
        r.add(start + Duration::from_secs(2), 36_800_000);
        assert_eq!(speed(r.per_second().unwrap()), "18.4 MB/s");
        // Old samples leave the window.
        r.add(start + Duration::from_secs(10), 100_000_000);
        assert!(r.samples.len() <= 3, "{:?}", r.samples);
        assert_eq!(speed(640_000.0), "640 KB/s");
        assert_eq!(speed(12.0), "12 B/s");
    }

    #[test]
    fn a_finished_pull_says_what_it_added() {
        let mut t = job(pull());
        let data = serde_json::json!({
            "model": "local/m-q4_k_m",
            "path": "/models/o/m/m-Q4_K_M.gguf",
            "bytes": 2_034_219_520u64,
            "fetched": 2_034_219_520u64,
            "source": "https://huggingface.co/o/m/blob/c0ffee/m-Q4_K_M.gguf",
        });
        t.apply(JobEvent::Finished {
            ok: true,
            message: "added local/m-q4_k_m".into(),
            data: Some(data),
        });
        assert_eq!(t.job.state, JobState::Done);
        assert_eq!(
            t.job.message.as_deref(),
            Some("Downloaded m-Q4_K_M.gguf (2.0 GB) and added it as local/m-q4_k_m")
        );
        assert_eq!((t.job.done, t.job.total), (2_034_219_520, 2_034_219_520));
        assert!(t.urgent && t.finished && t.job.note.is_none());
    }

    #[test]
    fn a_refused_key_is_a_finished_check_and_a_stop_is_a_cancel() {
        let mut t = job(JobSpec::ValidateKey {
            provider: "anthropic".into(),
            key: None,
        });
        let data = serde_json::json!({"provider": "anthropic", "check": "rejected"});
        t.apply(JobEvent::Finished {
            ok: false,
            message: "anthropic rejected this key".into(),
            data: Some(data),
        });
        assert_eq!(t.job.state, JobState::Done);
        assert!(matches!(
            t.job.result,
            Some(JobResult::ValidateKey(wire::KeyCheckResult {
                check: wire::KeyCheck::Rejected,
                ..
            }))
        ));

        let mut t = job(pull());
        t.cancelled = true;
        t.apply(JobEvent::Finished {
            ok: false,
            message: "paused; start the download again to resume".into(),
            data: None,
        });
        assert_eq!(t.job.state, JobState::Cancelled);
        assert_eq!(t.job.message.as_deref(), Some(CANCELLED_PULL));

        let mut t = job(pull());
        t.apply(JobEvent::Finished {
            ok: false,
            message: "no model repo `o/m` with revision `main`".into(),
            data: None,
        });
        assert_eq!(t.job.state, JobState::Failed);
    }

    #[test]
    fn a_download_starts_with_running_even_when_it_ended_already() {
        let jobs = Jobs::default();
        let mut t = job(pull());
        t.announced = false;
        t.apply(JobEvent::Finished {
            ok: false,
            message: "no model repo `o/m` with revision `main`".into(),
            data: None,
        });
        jobs.jobs.lock().unwrap().insert(JobId(1), t);
        jobs.announce(JobId(1));
        let now = Instant::now();
        let mut all = jobs.jobs.lock().unwrap();
        let t = all.get_mut(&JobId(1)).unwrap();
        let (first, last) = t.take(now);
        assert_eq!(
            (first.state, first.note.as_deref(), last),
            (JobState::Running, Some(FINDING), false)
        );
        assert_eq!(t.due(now), Some(now), "the end follows at once");
        let (end, last) = t.take(now);
        assert_eq!((end.state, last), (JobState::Failed, true));
        assert_eq!(t.due(now), None);
    }

    fn sign_in() -> JobSpec {
        JobSpec::SignIn {
            provider: "chatgpt".into(),
            consent: false,
            fresh: false,
        }
    }

    #[test]
    fn a_sign_in_sends_its_page_at_once_and_drops_it_at_the_end() {
        let now = Instant::now();
        let mut t = job(sign_in());
        t.job.state = JobState::Running;
        t.last_sent = Some(now);
        let url = "http://127.0.0.1:49152/auth/start?a=Zk3vQ0pXr1cT9w";
        t.apply(JobEvent::OpenUrl { url: url.into() });
        assert_eq!(t.job.open_url.as_deref(), Some(url));
        assert_eq!(t.job.note.as_deref(), Some(SIGN_IN_WAITING));
        assert_eq!(t.due(now), Some(now), "the page goes out at once");
        let (sent, last) = t.take(now);
        assert_eq!((sent.open_url.as_deref(), last), (Some(url), false));

        let data = serde_json::json!({
            "provider": "chatgpt",
            "account": {"state": "signed_in", "label": "ada@example.com",
                        "email": "ada@example.com", "plan_usage": true},
            "first_time": true,
        });
        t.apply(JobEvent::Finished {
            ok: true,
            message: "Signed in as ada@example.com".into(),
            data: Some(data),
        });
        assert_eq!(t.job.state, JobState::Done);
        assert_eq!((t.job.open_url.as_ref(), t.job.note.as_ref()), (None, None));
        assert_eq!(
            t.job.result,
            Some(JobResult::SignIn(wire::SignInResult {
                provider: "chatgpt".into(),
                account: wire::Account {
                    state: wire::SignInState::SignedIn,
                    label: Some("ada@example.com".into()),
                    email: Some("ada@example.com".into()),
                    plan_usage: true,
                },
                first_time: true,
            }))
        );
    }

    #[test]
    fn a_cancelled_or_declined_sign_in_says_why_and_keeps_no_page() {
        let mut t = job(sign_in());
        t.apply(JobEvent::OpenUrl {
            url: "http://127.0.0.1:49152/auth/start?a=x".into(),
        });
        t.cancelled = true;
        t.apply(JobEvent::Finished {
            ok: false,
            message: "Sign-in was cancelled.".into(),
            data: None,
        });
        assert_eq!(t.job.state, JobState::Cancelled);
        assert_eq!(t.job.message.as_deref(), Some("Cancelled."));
        assert!(t.job.open_url.is_none());

        let declined = "You declined to connect LOW to your ChatGPT plan. Nothing was changed.";
        let mut t = job(sign_in());
        t.apply(JobEvent::OpenUrl {
            url: "http://127.0.0.1:49152/auth/start?a=x".into(),
        });
        t.apply(JobEvent::Finished {
            ok: false,
            message: declined.into(),
            data: None,
        });
        assert_eq!(t.job.state, JobState::Failed);
        assert_eq!(t.job.message.as_deref(), Some(declined));
        assert!(t.job.open_url.is_none() && t.job.result.is_none());

        let mut t = job(JobSpec::SignOut {
            provider: "chatgpt".into(),
        });
        let data = serde_json::json!({
            "provider": "chatgpt", "revoked": false,
            "account": {"state": "signed_out", "email": "ada@example.com"},
        });
        t.apply(JobEvent::Finished {
            ok: true,
            message: "Signed out of ChatGPT".into(),
            data: Some(data),
        });
        assert!(matches!(
            t.job.result,
            Some(JobResult::SignOut(wire::SignOutResult {
                revoked: false,
                account: wire::Account {
                    state: wire::SignInState::SignedOut,
                    plan_usage: false,
                    ..
                },
                ..
            }))
        ));
    }

    #[test]
    fn progress_waits_for_its_interval_but_a_new_state_does_not() {
        let now = Instant::now();
        let mut t = job(pull());
        assert_eq!(t.due(now), None, "nothing changed");
        t.apply(JobEvent::Log {
            line: "o/m @ c0ffee".into(),
        });
        assert_eq!(t.due(now), Some(now), "a new state");
        t.dirty = false;
        t.urgent = false;
        t.last_sent = Some(now);
        t.apply(JobEvent::Progress {
            rate: None,
            done: 1,
            total: 2,
            note: "m.gguf".into(),
        });
        assert_eq!(t.due(now), Some(now + PROGRESS_EVERY), "progress waits");
        t.apply(JobEvent::Finished {
            ok: false,
            message: "failed".into(),
            data: None,
        });
        assert_eq!(t.due(now), Some(now), "the end does not");
        t.announced = false;
        assert_eq!(t.due(now), None, "not before the start reply");
    }
}
