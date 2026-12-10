//! Background jobs for the app: model downloads, API key checks, model lists, and signing
//! in to and out of ChatGPT (a sign-in reports [`JobEvent::OpenUrl`] once).
//!
//! [`crate::host::Host::start_job`] returns a [`JobId`] at once; the job then reports on
//! the host's event stream as [`AppEvent::Job`]: `Started`, any number of `Progress` (at
//! most about four a second, never going down) and `Log`, then exactly one `Finished`.
//!
//! A download that stops before it is done (cancelled, failed, or cut off when the app
//! quits) keeps its `.part` files and stays listed in `<state>/jobs.json`, so starting the
//! same spec again resumes it. API keys given to a job are never logged or echoed.

use crate::auth::chatgpt::{self, LoginOptions, LoginProgress};
use crate::config::edit::Added;
use crate::config::{Config, Paths, ProviderType};
use crate::models::{self, Machine, PullProgress};
use crate::secrets::Keys;
use crate::setup::{self, Endpoints};
use low_local::hf::Hub;
use low_local::human_bytes;
use low_providers::CancellationToken;
use low_types::{AppEvent, JobEvent, JobId, JobSpec, KeyCheck, PulledModel, UnfinishedJob};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// What jobs reach outside the process for. Tests point each part somewhere harmless.
#[derive(Clone)]
pub struct JobEnv {
    /// Hugging Face endpoint; `None` reads `HF_ENDPOINT` and `HF_TOKEN` for each job.
    pub hub: Option<Hub>,
    /// Provider addresses for key checks and model lists.
    pub endpoints: Endpoints,
    /// Saved keys, for model lists.
    pub keys: Keys,
    /// The GPU budget for fit verdicts; `None` probes the machine.
    pub machine: Option<Machine>,
    /// The host's local models hub, which a bench measures through (holding the model's
    /// lease); `None` starts its own, as `low local bench` does.
    pub local: Option<Arc<crate::local_hub::LocalHub>>,
}

/// Progress events are at least this far apart (the last one of a job is always sent).
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// A download's rate is the bytes over about this long (F4-03).
pub const RATE_WINDOW: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Record {
    id: JobId,
    spec: JobSpec,
    title: String,
    /// Where the files go; their `.part` files hold what was fetched.
    #[serde(default)]
    files: Vec<PathBuf>,
    #[serde(default)]
    total: u64,
    #[serde(default)]
    done: u64,
    #[serde(default)]
    error: Option<String>,
    updated: i64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct JobsFile {
    v: u32,
    #[serde(default)]
    jobs: Vec<Record>,
}

struct Running {
    spec: JobSpec,
    cancel: CancellationToken,
}

#[derive(Default)]
struct State {
    running: HashMap<JobId, Running>,
    /// Files being downloaded right now, so two jobs never write the same `.part`.
    claimed: BTreeSet<PathBuf>,
    /// Downloads that are running or did not finish (mirrors jobs.json).
    records: Vec<Record>,
}

/// How a job ended.
struct Outcome {
    ok: bool,
    message: String,
    data: Option<serde_json::Value>,
    /// config.toml changed (a model was added), so the host should reload it.
    config_changed: bool,
}

impl Outcome {
    fn failed(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            message: message.into(),
            data: None,
            config_changed: false,
        }
    }

    fn cancelled() -> Self {
        Self::failed("cancelled")
    }
}

fn now_secs() -> i64 {
    crate::project::now_secs()
}

fn on_disk(files: &[PathBuf]) -> u64 {
    files.iter().map(|f| models::bytes_on_disk(f)).sum()
}

/// Replace a key with `***` wherever it shows up in text meant for the user.
fn redact(text: &str, key: &str) -> String {
    let key = key.trim();
    if key.len() >= 4 {
        text.replace(key, "***")
    } else {
        text.to_string()
    }
}

/// Turns download progress into job events: bytes summed over a model's parts, at most
/// one event per [`PROGRESS_EVERY`] (the final one always), and never going down.
struct Meter {
    total: u64,
    /// Bytes of the parts finished before the current one.
    before: u64,
    current: u64,
    label: String,
    /// The highest `done` reported so far.
    reported: u64,
    last: Option<Instant>,
    final_sent: bool,
    /// Bytes done over time, for the rate: the last [`RATE_WINDOW`], and one older.
    samples: std::collections::VecDeque<(Instant, u64)>,
}

impl Meter {
    fn new(total: u64) -> Self {
        Self {
            total,
            before: 0,
            current: 0,
            label: String::new(),
            reported: 0,
            last: None,
            final_sent: false,
            samples: std::collections::VecDeque::new(),
        }
    }

    /// Bytes a second over the last samples; known once a second was measured.
    fn rate(&self) -> Option<u64> {
        let (t0, d0) = *self.samples.front()?;
        let (t1, d1) = *self.samples.back()?;
        let secs = t1.duration_since(t0).as_secs_f64();
        (secs >= 1.0 && d1 > d0).then(|| ((d1 - d0) as f64 / secs).round() as u64)
    }

    fn sample(&mut self, now: Instant, done: u64) {
        self.samples.push_back((now, done));
        while self.samples.len() > 2 && now.duration_since(self.samples[1].0) >= RATE_WINDOW {
            self.samples.pop_front();
        }
    }

    fn progress(&mut self, done: u64, now: Instant) -> Option<JobEvent> {
        let done = if self.total > 0 {
            done.min(self.total)
        } else {
            done
        }
        .max(self.reported);
        self.sample(now, done);
        let last_one = self.total > 0 && done == self.total;
        let due = self
            .last
            .is_none_or(|t| now.duration_since(t) >= PROGRESS_EVERY);
        let moved = done != self.reported || self.last.is_none();
        if (last_one && !self.final_sent) || (due && moved && !last_one) {
            self.final_sent |= last_one;
            self.last = Some(now);
            self.reported = done;
            return Some(JobEvent::Progress {
                rate: self.rate(),
                done,
                total: self.total,
                note: self.label.clone(),
            });
        }
        None
    }

    fn update(&mut self, ev: PullProgress, now: Instant) -> Option<JobEvent> {
        match ev {
            PullProgress::File {
                index,
                parts,
                name,
                size,
            } => {
                self.current = size;
                self.label = if parts > 1 {
                    format!("{name} ({}/{parts})", index + 1)
                } else {
                    name
                };
                None
            }
            PullProgress::Checking { bytes } => Some(JobEvent::Log {
                line: format!("checking the {} downloaded earlier", human_bytes(bytes)),
            }),
            PullProgress::Bytes { done, .. } => self.progress(self.before + done, now),
            PullProgress::Saved { name, reused, .. } => {
                self.before += self.current;
                self.current = 0;
                if reused {
                    Some(JobEvent::Log {
                        line: format!("{name} was already downloaded"),
                    })
                } else {
                    self.progress(self.before, now)
                }
            }
        }
    }
}

/// The jobs of one host.
pub struct Jobs {
    paths: Paths,
    env: JobEnv,
    tx: mpsc::UnboundedSender<AppEvent>,
    rt: Option<tokio::runtime::Handle>,
    next: AtomicU64,
    state: Mutex<State>,
}

impl Jobs {
    pub fn new(paths: Paths, env: JobEnv, tx: mpsc::UnboundedSender<AppEvent>) -> Arc<Self> {
        let records = std::fs::read_to_string(jobs_file(&paths))
            .ok()
            .and_then(|t| serde_json::from_str::<JobsFile>(&t).ok())
            .filter(|f| f.v == 1)
            .map(|f| f.jobs)
            .unwrap_or_default();
        let next = records.iter().map(|r| r.id.0).max().unwrap_or(0) + 1;
        Arc::new(Self {
            paths,
            env,
            tx,
            rt: tokio::runtime::Handle::try_current().ok(),
            next: AtomicU64::new(next),
            state: Mutex::new(State {
                records,
                ..State::default()
            }),
        })
    }

    pub fn env(&self) -> &JobEnv {
        &self.env
    }

    fn emit(&self, id: JobId, event: JobEvent) {
        let _ = self.tx.send(AppEvent::Job { id, event });
    }

    fn log(&self, id: JobId, line: impl Into<String>) {
        self.emit(id, JobEvent::Log { line: line.into() });
    }

    fn save(&self, st: &State) {
        let file = JobsFile {
            v: 1,
            jobs: st.records.clone(),
        };
        let path = jobs_file(&self.paths);
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
            std::fs::rename(&tmp, &path)
        };
        if let Err(e) = write() {
            tracing::warn!("cannot save {}: {e}", path.display());
        }
    }

    /// Start `spec`; `after(config_changed)` runs once it is done, before `Finished` is
    /// sent. A download or a bench already running for the same spec is returned instead.
    pub fn start(
        self: &Arc<Self>,
        spec: JobSpec,
        cfg: Config,
        after: impl FnOnce(bool) + Send + 'static,
    ) -> JobId {
        let cancel = CancellationToken::new();
        let id = {
            let mut st = self.state.lock().unwrap();
            // One update at a time: starting it again returns the one running.
            if matches!(
                spec,
                JobSpec::Pull { .. } | JobSpec::Bench { .. } | JobSpec::Update
            ) && let Some((id, _)) = st.running.iter().find(|(_, r)| r.spec == spec)
            {
                return *id;
            }
            // One sign-in per provider at a time: the browser answers only one listener.
            if let JobSpec::SignIn { provider, .. } = &spec
                && let Some((id, _)) = st.running.iter().find(|(_, r)| {
                    matches!(&r.spec, JobSpec::SignIn { provider: p, .. } if p == provider)
                })
            {
                return *id;
            }
            let id = JobId(self.next.fetch_add(1, Ordering::SeqCst));
            st.running.insert(
                id,
                Running {
                    spec: spec.clone(),
                    cancel: cancel.clone(),
                },
            );
            id
        };
        self.emit(
            id,
            JobEvent::Started {
                title: spec.title(),
            },
        );
        let jobs = self.clone();
        let task = async move {
            let out = match &spec {
                JobSpec::Pull { spec: input, file } => {
                    jobs.run_pull(id, &spec, input, file.as_deref(), &cfg, &cancel)
                        .await
                }
                JobSpec::ValidateKey { provider, key } => {
                    jobs.run_validate(provider, key, &cfg, &cancel).await
                }
                JobSpec::ListModels { provider } => jobs.run_list(provider, &cfg, &cancel).await,
                JobSpec::SignIn {
                    provider,
                    consent,
                    fresh,
                } => {
                    jobs.run_sign_in(id, provider, *consent, *fresh, &cfg, &cancel)
                        .await
                }
                JobSpec::SignOut { provider } => jobs.run_sign_out(provider, &cfg, &cancel).await,
                JobSpec::Bench { model } => jobs.run_bench(model, &cfg, &cancel).await,
                JobSpec::UsageImport => jobs.run_usage_import(id, &cfg, &cancel).await,
                JobSpec::Update => jobs.run_update(id, &cancel).await,
            };
            after(out.config_changed);
            jobs.state.lock().unwrap().running.remove(&id);
            jobs.emit(
                id,
                JobEvent::Finished {
                    ok: out.ok,
                    message: out.message,
                    data: out.data,
                },
            );
        };
        match tokio::runtime::Handle::try_current()
            .ok()
            .or_else(|| self.rt.clone())
        {
            Some(rt) => {
                rt.spawn(task);
            }
            None => panic!("host jobs need a tokio runtime"),
        }
        id
    }

    /// Stop a job. A download keeps what it fetched and resumes when started again.
    pub fn cancel(&self, id: JobId) {
        if let Some(r) = self.state.lock().unwrap().running.get(&id) {
            r.cancel.cancel();
        }
    }

    pub fn running(&self) -> Vec<(JobId, JobSpec)> {
        let st = self.state.lock().unwrap();
        let mut v: Vec<(JobId, JobSpec)> = st
            .running
            .iter()
            .map(|(id, r)| (*id, r.spec.clone()))
            .collect();
        v.sort_by_key(|(id, _)| *id);
        v
    }

    /// Cancel everything and wait (up to `wait`) for the jobs to stop, so downloads leave
    /// complete `.part` files behind.
    pub async fn stop_all(&self, wait: Duration) {
        for r in self.state.lock().unwrap().running.values() {
            r.cancel.cancel();
        }
        let deadline = Instant::now() + wait;
        while !self.state.lock().unwrap().running.is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Downloads that stopped before they were done, oldest first; running ones are left out.
    pub fn unfinished(&self) -> Vec<UnfinishedJob> {
        let st = self.state.lock().unwrap();
        st.records
            .iter()
            .filter(|r| {
                !st.running.contains_key(&r.id) && !st.running.values().any(|x| x.spec == r.spec)
            })
            .map(|r| UnfinishedJob {
                id: r.id,
                spec: r.spec.clone(),
                title: r.title.clone(),
                done: if r.files.is_empty() {
                    r.done
                } else {
                    on_disk(&r.files)
                },
                total: r.total,
                error: r.error.clone(),
                updated: r.updated,
            })
            .collect()
    }

    /// Forget an unfinished download and delete its partial files (finished files stay).
    /// `false` when there is no such download, or it is running.
    pub fn discard(&self, id: JobId) -> bool {
        let mut st = self.state.lock().unwrap();
        if st.running.contains_key(&id) {
            return false;
        }
        let Some(i) = st.records.iter().position(|r| r.id == id) else {
            return false;
        };
        let r = st.records.remove(i);
        for f in &r.files {
            for p in models::partial_files(f) {
                let _ = std::fs::remove_file(p);
            }
        }
        self.save(&st);
        true
    }

    fn update_record(&self, id: JobId, error: Option<String>) {
        let mut st = self.state.lock().unwrap();
        if let Some(r) = st.records.iter_mut().find(|r| r.id == id) {
            r.done = on_disk(&r.files);
            r.error = error;
            r.updated = now_secs();
            self.save(&st);
        }
    }

    fn finish_record(&self, id: JobId) {
        let mut st = self.state.lock().unwrap();
        st.records.retain(|r| r.id != id);
        self.save(&st);
    }

    async fn run_pull(
        self: &Arc<Self>,
        id: JobId,
        spec: &JobSpec,
        input: &str,
        file: Option<&str>,
        cfg: &Config,
        cancel: &CancellationToken,
    ) -> Outcome {
        let hub = self.env.hub.clone().unwrap_or_else(Hub::from_env);
        let planned = tokio::select! {
            p = models::plan(cfg, &hub, input, None, self.env.machine.clone()) => p,
            _ = cancel.cancelled() => return Outcome::cancelled(),
        };
        let plan = match planned {
            Ok(p) => p,
            Err(e) => return Outcome::failed(format!("{e:#}")),
        };
        self.log(
            id,
            format!(
                "{} @ {}",
                plan.repo,
                &plan.commit[..plan.commit.len().min(7)]
            ),
        );
        if let Some(e) = &plan.assess_error {
            self.log(
                id,
                format!("could not judge the fit ({e}); showing sizes only"),
            );
        }
        let choice = match plan.choose(file) {
            Ok(i) => i,
            Err(e) => return Outcome::failed(format!("{e:#}")),
        };
        let chosen = &plan.choices[choice];
        let (label, total) = (chosen.label.clone(), chosen.size);
        let fit = chosen
            .fit
            .as_ref()
            .map(models::fit_label)
            .unwrap_or_else(|| "fit not known".into());
        self.log(id, format!("{label} · {} · {fit}", human_bytes(total)));
        if chosen
            .fit
            .as_ref()
            .is_some_and(|p| p.verdict == low_local::fit::Verdict::NoFit)
        {
            self.log(
                id,
                format!("warning: {label} is probably too big for this machine"),
            );
        }
        let files = models::destinations(&self.paths, &plan, choice);
        {
            let mut st = self.state.lock().unwrap();
            if files.iter().any(|f| st.claimed.contains(f)) {
                return Outcome::failed(format!("{label} is already being downloaded"));
            }
            st.claimed.extend(files.iter().cloned());
            // This run replaces any earlier attempt at the same download.
            st.records
                .retain(|r| r.spec != *spec && !r.files.iter().any(|f| files.contains(f)));
            st.records.push(Record {
                id,
                spec: spec.clone(),
                title: format!("{}: {label}", plan.repo),
                done: on_disk(&files),
                files: files.clone(),
                total,
                error: None,
                updated: now_secs(),
            });
            self.save(&st);
        }

        // Downloading hashes the part fetched earlier and writes to disk without awaiting,
        // so it runs on a blocking thread, away from the runtime's workers.
        let jobs = self.clone();
        let paths = self.paths.clone();
        let token = cancel.clone();
        let rt = tokio::runtime::Handle::current();
        let fetched = tokio::task::spawn_blocking(move || {
            let mut meter = Meter::new(total);
            let mut report = |ev: PullProgress| {
                if let Some(event) = meter.update(ev, Instant::now()) {
                    jobs.emit(id, event);
                }
            };
            rt.block_on(async {
                tokio::select! {
                    r = models::download(&paths, &hub, &plan, choice, &mut report) => Some(r),
                    _ = token.cancelled() => None,
                }
            })
        })
        .await;
        {
            let mut st = self.state.lock().unwrap();
            for f in &files {
                st.claimed.remove(f);
            }
        }
        let pulled = match fetched {
            Ok(Some(Ok(p))) => p,
            Ok(Some(Err(e))) => {
                let message = format!("{e:#}");
                self.update_record(id, Some(message.clone()));
                return Outcome::failed(message);
            }
            Ok(None) => {
                self.update_record(id, None);
                return Outcome::failed("paused; start the download again to resume");
            }
            Err(e) => {
                let message = format!("the download stopped unexpectedly ({e})");
                self.update_record(id, Some(message.clone()));
                return Outcome::failed(message);
            }
        };
        self.finish_record(id);
        let (model, ok, message) =
            match models::register(&self.paths, &pulled.suggested_id, &pulled) {
                Ok(Added::New(m)) => (Some(m.clone()), true, format!("added local/{m}")),
                Ok(Added::Existing(m)) => (
                    Some(m.clone()),
                    true,
                    format!("already configured as local/{m}"),
                ),
                Err(e) => (
                    None,
                    false,
                    format!("downloaded, but could not add it to config.toml ({e})"),
                ),
            };
        let data = PulledModel {
            model: model.map(|m| format!("local/{m}")),
            path: pulled.path.clone(),
            bytes: pulled.size,
            fetched: pulled.fetched,
            source: pulled.source.clone(),
        };
        Outcome {
            ok,
            message,
            data: serde_json::to_value(&data).ok(),
            config_changed: ok,
        }
    }

    async fn run_validate(
        &self,
        provider: &str,
        key: &str,
        cfg: &Config,
        cancel: &CancellationToken,
    ) -> Outcome {
        let started = std::time::Instant::now();
        let checked = tokio::select! {
            r = setup::check_key(&self.env.endpoints, cfg, provider, key) => r,
            _ = cancel.cancelled() => return Outcome::cancelled(),
        };
        // The provider card's "tested today, 420 ms" (`keys.status` `checked`).
        let works = matches!(&checked, Ok((r, _)) if r.check == KeyCheck::Works);
        let latency = u64::try_from(started.elapsed().as_millis()).ok();
        if let Err(e) = crate::provider_state::record_check(&self.paths, provider, works, latency) {
            tracing::warn!("could not record the key check of {provider}: {e}");
        }
        match checked {
            Ok((result, message)) => Outcome {
                ok: result.check == KeyCheck::Works,
                message: redact(&message, key),
                data: serde_json::to_value(&result).ok(),
                config_changed: false,
            },
            Err(e) => Outcome::failed(redact(&e, key)),
        }
    }

    async fn run_list(&self, provider: &str, cfg: &Config, cancel: &CancellationToken) -> Outcome {
        let listed = tokio::select! {
            r = setup::list_models(&self.env.endpoints, cfg, &self.env.keys, provider) => r,
            _ = cancel.cancelled() => return Outcome::cancelled(),
        };
        match listed {
            Ok(list) => Outcome {
                ok: true,
                message: match list.models.len() {
                    1 => "1 model".to_string(),
                    n => format!("{n} models"),
                },
                data: serde_json::to_value(&list).ok(),
                config_changed: false,
            },
            Err(e) => Outcome::failed(e),
        }
    }
}

impl Jobs {
    async fn run_sign_in(
        &self,
        id: JobId,
        provider: &str,
        consent: bool,
        fresh: bool,
        cfg: &Config,
        cancel: &CancellationToken,
    ) -> Outcome {
        if crate::settings::provider_kind(cfg, provider) != ProviderType::Chatgpt {
            return Outcome::failed(format!("{provider} does not sign in; it takes an API key"));
        }
        let opts = LoginOptions {
            slot: provider.to_string(),
            consent,
            fresh,
            port: chatgpt::auth_port_from_env(),
            timeout: chatgpt::LOGIN_TIMEOUT,
        };
        // The page to open is sent once; the other steps are quick and not reported.
        let on = |p: LoginProgress| {
            if let LoginProgress::OpenUrl(url) = p {
                self.emit(id, JobEvent::OpenUrl { url });
            }
        };
        let ep = &self.env.endpoints.chatgpt;
        match chatgpt::login(&self.env.keys, &self.paths, ep, opts, &on, cancel.clone()).await {
            Ok(result) => {
                let who = result
                    .account
                    .label
                    .clone()
                    .unwrap_or_else(|| "your ChatGPT account".into());
                let message = if result.account.plan_usage {
                    format!("Signed in as {who}")
                } else {
                    format!(
                        "Signed in as {who}, but ChatGPT plan use isn't enabled for LOW. \
                         Enable it, or use an API key."
                    )
                };
                Outcome {
                    ok: true,
                    message,
                    data: serde_json::to_value(&result).ok(),
                    config_changed: false,
                }
            }
            Err(e) => Outcome::failed(e.user_message()),
        }
    }

    /// Read older sessions' usage into the history ([`crate::usage::import`]), reporting
    /// progress in logs read.
    async fn run_usage_import(
        &self,
        id: JobId,
        cfg: &Config,
        cancel: &CancellationToken,
    ) -> Outcome {
        let (paths, cfg, stop) = (self.paths.clone(), cfg.clone(), cancel.clone());
        let tx = self.tx.clone();
        let meter = Mutex::new(Meter::new(0));
        let read = tokio::task::spawn_blocking(move || {
            let progress = |done: u64, total: u64| {
                let mut m = meter.lock().unwrap();
                m.total = total;
                m.label = format!("{done} of {total} sessions");
                if let Some(event) = m.progress(done, Instant::now()) {
                    let _ = tx.send(AppEvent::Job { id, event });
                }
            };
            crate::usage::import(&paths, &cfg, &progress, &stop)
        })
        .await;
        match read {
            _ if cancel.is_cancelled() => Outcome::cancelled(),
            Ok(Ok(r)) => Outcome {
                ok: true,
                message: match r.logs {
                    1 => "Read 1 older session".into(),
                    n => format!("Read {n} older sessions"),
                },
                data: serde_json::to_value(&r).ok(),
                config_changed: false,
            },
            Ok(Err(e)) => Outcome::failed(format!("Could not read older sessions: {e}")),
            Err(e) => Outcome::failed(format!("Could not read older sessions: {e}")),
        }
    }

    /// Measure a local model's speeds and write them to config.toml ([`crate::bench`]).
    async fn run_bench(&self, model: &str, cfg: &Config, cancel: &CancellationToken) -> Outcome {
        let measured = match &self.env.local {
            Some(hub) => crate::bench::run_on(hub, &self.paths, cfg, model, cancel).await,
            None => crate::bench::run(&self.paths, cfg, model, cancel).await,
        };
        match measured {
            Ok(r) => Outcome {
                ok: true,
                message: format!(
                    "Input {:.1} tokens a second, output {:.1}",
                    r.read_tps, r.gen_tps
                ),
                data: serde_json::to_value(&r).ok(),
                config_changed: true,
            },
            Err(_) if cancel.is_cancelled() => Outcome::cancelled(),
            Err(e) => Outcome::failed(format!("{e:#}")),
        }
    }

    /// Get the release the last check found ready beside this installation
    /// ([`crate::update::stage`]): progress in bytes downloaded, then "Checking the
    /// download" and "Getting LOW … ready". It is put in place when LOW quits
    /// ([`crate::update::at_exit`]); a .deb ends with the command that installs it.
    async fn run_update(&self, id: JobId, cancel: &CancellationToken) -> Outcome {
        use crate::update::{self, Progress, StageError};
        let state = update::State::global();
        let done = |version: String, command: Option<String>| {
            let message = match &command {
                Some(c) => format!("LOW {version} is downloaded. To install it, run: {c}"),
                None => format!("LOW {version} is ready. Restart LOW to finish."),
            };
            Outcome {
                ok: true,
                message,
                data: serde_json::to_value(low_types::UpdateDone { version, command }).ok(),
                config_changed: false,
            }
        };
        if let Some(version) = state.ready() {
            return done(version, None);
        }
        let Some(release) = state.found() else {
            return Outcome::failed("No newer LOW was found: check for updates first.");
        };
        let install = match update::install::current() {
            Ok(i) => i,
            Err(low_types::InstallUpdate::Other { why, command, .. }) => {
                return Outcome::failed(match command {
                    Some(c) => format!("{why} ({c})"),
                    None => why,
                });
            }
            Err(low_types::InstallUpdate::Own { .. }) => {
                return Outcome::failed("LOW cannot tell how it was installed.");
            }
        };
        let version = release.version.clone();
        let mut meter = Meter::new(0);
        let mut progress = |p: Progress| {
            let now = Instant::now();
            let event = match p {
                Progress::Download { file, done, total } => {
                    meter.total = total;
                    meter.label = format!("Downloading {file}");
                    meter.progress(done, now)
                }
                Progress::Checking | Progress::Preparing => {
                    let note = if p == Progress::Checking {
                        "Checking the download".to_string()
                    } else {
                        format!("Getting LOW {version} ready")
                    };
                    meter.label = note.clone();
                    let done = meter.reported.max(meter.total);
                    meter.reported = done;
                    meter.last = Some(now);
                    Some(JobEvent::Progress {
                        done,
                        total: meter.total,
                        note,
                        rate: None,
                    })
                }
            };
            if let Some(event) = event {
                let _ = self.tx.send(AppEvent::Job { id, event });
            }
        };
        let staged = update::stage(
            &install,
            &release,
            &self.paths.cache,
            state.runner(),
            &mut progress,
            cancel,
        )
        .await;
        match staged {
            Ok(staged) => {
                let (version, command) = (staged.version.clone(), staged.command.clone());
                if staged.needs_apply() {
                    state.set_ready(staged, self.paths.state.join(update::RESULT_FILE));
                }
                done(version, command)
            }
            Err(StageError::Cancelled) => Outcome::failed("Cancelled."),
            Err(StageError::Failed(e)) => Outcome::failed(e),
        }
    }

    async fn run_sign_out(
        &self,
        provider: &str,
        cfg: &Config,
        cancel: &CancellationToken,
    ) -> Outcome {
        if crate::settings::provider_kind(cfg, provider) != ProviderType::Chatgpt {
            return Outcome::failed(format!("{provider} does not sign in"));
        }
        let ep = &self.env.endpoints.chatgpt;
        // Not cancelled half-way: the tokens are always cleared once revocation was tried.
        let _ = cancel;
        match chatgpt::sign_out(&self.env.keys, &self.paths, ep, provider).await {
            Ok(result) => Outcome {
                ok: true,
                message: if result.revoked {
                    "Signed out of ChatGPT".into()
                } else {
                    "Signed out on this computer. OpenAI did not confirm it; you can \
                     disconnect LOW in ChatGPT settings."
                        .into()
                },
                data: serde_json::to_value(&result).ok(),
                config_changed: false,
            },
            Err(e) => Outcome::failed(format!("Could not sign out of ChatGPT: {e}")),
        }
    }
}

fn jobs_file(paths: &Paths) -> PathBuf {
    paths.state.join("jobs.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Host, HostConfig};
    use crate::secrets::MemoryKeyStore;
    use crate::testserver::{self, REPO, Request, Response};
    use low_types::{KeyCheckResult, ModelList};
    use std::path::Path;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn progress_is_throttled_summed_over_parts_and_never_goes_down() {
        let t0 = Instant::now();
        let mut m = Meter::new(1000);
        let mut out = Vec::new();
        let first = PullProgress::File {
            index: 0,
            parts: 2,
            name: "a.gguf".into(),
            size: 600,
        };
        assert!(m.update(first, t0).is_none());
        // A hundred updates in one second give at most four events.
        for i in 0..100u64 {
            let bytes = PullProgress::Bytes {
                done: i * 6,
                total: 600,
            };
            out.extend(m.update(bytes, t0 + ms(i * 10)));
        }
        assert!(out.len() <= 4, "{out:?}");
        assert!(matches!(&out[0], JobEvent::Progress { note, .. } if note == "a.gguf (1/2)"));
        // The server started the file over: nothing goes backwards.
        let restart = PullProgress::Bytes {
            done: 0,
            total: 600,
        };
        out.extend(m.update(restart, t0 + ms(1100)));
        let saved = |name: &str| PullProgress::Saved {
            name: name.into(),
            path: PathBuf::from(name),
            reused: false,
        };
        out.extend(m.update(saved("a.gguf"), t0 + ms(1200)));
        let second = PullProgress::File {
            index: 1,
            parts: 2,
            name: "b.gguf".into(),
            size: 400,
        };
        out.extend(m.update(second, t0 + ms(1205)));
        // The last bytes are always reported, however soon after the previous event.
        let last = PullProgress::Bytes {
            done: 400,
            total: 400,
        };
        out.extend(m.update(last, t0 + ms(1210)));
        out.extend(m.update(saved("b.gguf"), t0 + ms(1220)));
        let dones: Vec<u64> = out
            .iter()
            .filter_map(|e| match e {
                JobEvent::Progress { done, total, .. } => {
                    assert_eq!(*total, 1000);
                    Some(*done)
                }
                _ => None,
            })
            .collect();
        assert!(dones.windows(2).all(|w| w[0] <= w[1]), "{dones:?}");
        assert_eq!(dones.last(), Some(&1000));
        assert_eq!(dones.iter().filter(|d| **d == 1000).count(), 1);
        assert!(matches!(
            m.update(PullProgress::Checking { bytes: 2_000_000 }, t0),
            Some(JobEvent::Log { line }) if line.contains("2 MB")
        ));
    }

    #[test]
    fn the_rate_is_smoothed_over_the_last_seconds() {
        let t0 = Instant::now();
        let mut m = Meter::new(1_000_000_000);
        let rate_at = |m: &mut Meter, at: u64, done: u64| match m.progress(done, t0 + ms(at)) {
            Some(JobEvent::Progress { rate, .. }) => Some(rate),
            _ => None,
        };
        assert_eq!(rate_at(&mut m, 0, 0), Some(None), "not known at first");
        assert_eq!(
            rate_at(&mut m, 500, 10_000_000),
            Some(None),
            "half a second"
        );
        // 20 MB/s, with a stall in the middle: the rate is the average, not the last step.
        assert_eq!(rate_at(&mut m, 1_000, 20_000_000), Some(Some(20_000_000)));
        assert_eq!(rate_at(&mut m, 1_500, 20_000_000), None, "nothing moved");
        assert_eq!(rate_at(&mut m, 2_000, 40_000_000), Some(Some(20_000_000)));
        // Old samples leave the window: a faster link shows within a few seconds.
        for i in 1..=10u64 {
            m.progress(40_000_000 + i * 25_000_000, t0 + ms(2_000 + i * 500));
        }
        let r = m.rate().unwrap();
        assert!((45_000_000..=50_000_000).contains(&r), "{r}");
        assert!(m.samples.len() <= 10, "{}", m.samples.len());
    }

    fn start_host(
        home: &Path,
        hub: Option<Hub>,
        endpoints: Endpoints,
    ) -> (Host, mpsc::UnboundedReceiver<AppEvent>) {
        let h = home.to_path_buf();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg = HostConfig::new(paths);
        cfg.hub = hub;
        cfg.endpoints = endpoints;
        cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
        cfg.machine = Some(Machine {
            free_mib: 16_000,
            about: "a test machine".into(),
        });
        Host::start(cfg)
    }

    fn scratch(tag: &str) -> PathBuf {
        let home = std::env::temp_dir().join(format!("low-jobs-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        home
    }

    /// The events of job `id`, up to and including `Finished`.
    async fn events_of(rx: &mut mpsc::UnboundedReceiver<AppEvent>, id: JobId) -> Vec<JobEvent> {
        let mut out = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(e) = rx.recv().await {
                if let AppEvent::Job { id: got, event } = e
                    && got == id
                {
                    let done = matches!(event, JobEvent::Finished { .. });
                    out.push(event);
                    if done {
                        break;
                    }
                }
            }
        })
        .await
        .expect("the job finished in time");
        out
    }

    async fn until_stalled(fake: &testserver::FakeHub) {
        tokio::time::timeout(Duration::from_secs(10), async {
            while !fake.has_stalled() {
                tokio::time::sleep(ms(10)).await;
            }
        })
        .await
        .expect("the download started");
        // Let the client take in what was sent.
        tokio::time::sleep(ms(500)).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_cancelled_pull_resumes_and_registers_the_model() {
        let fake = testserver::fake_hub().await;
        let home = scratch("pull");
        let (host, mut rx) = start_host(&home, Some(fake.hub()), Endpoints::default());
        let spec = JobSpec::Pull {
            spec: REPO.into(),
            file: Some("Q8_0".into()),
        };
        let cut = fake.large.len() / 3;
        fake.stall_after(Some(cut));
        let id = host.start_job(spec.clone());
        assert_eq!(
            host.start_job(spec.clone()),
            id,
            "a second start returns the running job"
        );
        assert_eq!(host.running_jobs(), vec![(id, spec.clone())]);
        until_stalled(&fake).await;
        host.cancel_job(id);
        let first = events_of(&mut rx, id).await;
        assert_eq!(
            first[0],
            JobEvent::Started {
                title: "Download org/Model-GGUF (Q8_0)".into()
            }
        );
        match first.last() {
            Some(JobEvent::Finished {
                ok: false,
                message,
                data: None,
            }) => assert!(message.contains("resume"), "{message}"),
            other => panic!("{other:?}"),
        }
        assert!(host.running_jobs().is_empty());

        let dest = home.join("data/models/org/Model-GGUF/Model-Q8_0.gguf");
        let [part, part_id] = models::partial_files(&dest);
        let have = std::fs::metadata(&part).unwrap().len();
        assert!(have > 0 && have <= cut as u64, "kept {have} of {cut} bytes");
        assert!(part_id.exists());
        let unfinished = host.unfinished_jobs();
        assert_eq!(unfinished.len(), 1, "{unfinished:?}");
        let u = &unfinished[0];
        assert_eq!((u.id, &u.spec), (id, &spec));
        assert_eq!((u.done, u.total), (have, fake.large.len() as u64));
        assert!(u.error.is_none() && u.title.contains("Model-Q8_0.gguf"));

        // A restarted app still knows about it.
        let (again, _rx2) = start_host(&home, Some(fake.hub()), Endpoints::default());
        assert_eq!(again.unfinished_jobs(), unfinished);

        // Starting it again resumes where it stopped.
        fake.stall_after(None);
        let id2 = host.start_job(spec.clone());
        assert!(id2 > id);
        let second = events_of(&mut rx, id2).await;
        let Some(JobEvent::Finished {
            ok: true,
            message,
            data: Some(data),
        }) = second.last()
        else {
            panic!("{second:?}")
        };
        assert_eq!(message, "added local/model-q8_0");
        let pulled: PulledModel = serde_json::from_value(data.clone()).unwrap();
        assert_eq!(pulled.model.as_deref(), Some("local/model-q8_0"));
        assert_eq!(pulled.bytes, fake.large.len() as u64);
        assert_eq!(pulled.fetched, fake.large.len() as u64 - have);
        assert_eq!(std::fs::read(&pulled.path).unwrap(), *fake.large);
        let dones: Vec<u64> = second
            .iter()
            .filter_map(|e| match e {
                JobEvent::Progress { done, .. } => Some(*done),
                _ => None,
            })
            .collect();
        assert!(dones.windows(2).all(|w| w[0] <= w[1]), "{dones:?}");
        assert_eq!(dones.last(), Some(&(fake.large.len() as u64)));
        assert!(
            second
                .iter()
                .any(|e| matches!(e, JobEvent::Log { line } if line.contains("checking")))
        );
        let wanted = format!("bytes={have}-");
        assert!(
            fake.seen()
                .iter()
                .any(|r| r.header("range") == Some(wanted.as_str())),
            "resumed with a range request"
        );

        // The model is registered, the host sees it, and nothing is left to resume.
        assert!(host.config().local_model("model-q8_0").is_some());
        assert!(host.unfinished_jobs().is_empty());
        assert!(!part.exists() && !part_id.exists());
        let saved: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(home.join("state/jobs.json")).unwrap())
                .unwrap();
        assert_eq!(saved["jobs"], serde_json::json!([]));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn unfinished_pulls_can_be_discarded_and_failed_plans_leave_nothing() {
        let fake = testserver::fake_hub().await;
        let home = scratch("discard");
        let (host, mut rx) = start_host(&home, Some(fake.hub()), Endpoints::default());

        let id = host.start_job(JobSpec::Pull {
            spec: "org/Missing".into(),
            file: None,
        });
        match events_of(&mut rx, id).await.last() {
            Some(JobEvent::Finished {
                ok: false, message, ..
            }) => {
                assert!(message.contains("org/Missing"), "{message}")
            }
            other => panic!("{other:?}"),
        }
        assert!(host.unfinished_jobs().is_empty());

        fake.stall_after(Some(1000));
        let id = host.start_job(JobSpec::Pull {
            spec: REPO.into(),
            file: Some("Model-Q4_K.gguf".into()),
        });
        until_stalled(&fake).await;
        // Shutting down stops the download and keeps it resumable.
        host.shutdown().await;
        assert!(matches!(
            events_of(&mut rx, id).await.last(),
            Some(JobEvent::Finished { ok: false, .. })
        ));
        let dest = home.join("data/models/org/Model-GGUF/Model-Q4_K.gguf");
        let [part, part_id] = models::partial_files(&dest);
        assert!(part.exists() && part_id.exists());
        assert_eq!(host.unfinished_jobs().len(), 1);
        assert!(!host.discard_job(JobId(999)));
        assert!(host.discard_job(id));
        assert!(!part.exists() && !part_id.exists());
        assert!(host.unfinished_jobs().is_empty());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn checks_keys_and_lists_models_without_echoing_keys() {
        const GOOD: &str = "sk-ant-good-4242";
        let server = testserver::serve(|r: &Request| match r.path.as_str() {
            "/v1/models" if r.header("x-api-key") == Some(GOOD) => {
                Response::json(r#"{"data":[{"id":"claude-opus-5-5"}]}"#)
            }
            "/v1/models" => Response::status(401),
            "/api/tags" => {
                Response::json(r#"{"models":[{"name":"qwen3:8b"},{"name":"gemma3:4b"}]}"#)
            }
            _ => Response::status(404),
        })
        .await;
        let home = scratch("keys");
        let (host, mut rx) = start_host(&home, None, Endpoints::all_at(&server.url));
        let mut seen = Vec::new();
        for (key, works) in [(GOOD, true), ("sk-ant-wrong-1111", false)] {
            let id = host.start_job(JobSpec::ValidateKey {
                provider: "anthropic".into(),
                key: key.into(),
            });
            let events = events_of(&mut rx, id).await;
            let Some(JobEvent::Finished {
                ok,
                data: Some(data),
                ..
            }) = events.last()
            else {
                panic!("{events:?}")
            };
            assert_eq!(*ok, works);
            let r: KeyCheckResult = serde_json::from_value(data.clone()).unwrap();
            let want = if works {
                KeyCheck::Works
            } else {
                KeyCheck::Rejected
            };
            assert_eq!(r.check, want);
            seen.extend(events);
        }
        let shown = serde_json::to_string(&seen).unwrap();
        assert!(!shown.contains("sk-ant-"), "{shown}");

        let id = host.start_job(JobSpec::ListModels {
            provider: "ollama".into(),
        });
        let events = events_of(&mut rx, id).await;
        let Some(JobEvent::Finished {
            ok: true,
            message,
            data: Some(data),
        }) = events.last()
        else {
            panic!("{events:?}")
        };
        assert_eq!(message, "2 models");
        let list: ModelList = serde_json::from_value(data.clone()).unwrap();
        let ids: Vec<&str> = list.models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["qwen3:8b", "gemma3:4b"]);

        let id = host.start_job(JobSpec::ListModels {
            provider: "nobody".into(),
        });
        assert!(matches!(
            events_of(&mut rx, id).await.last(),
            Some(JobEvent::Finished { ok: false, .. })
        ));
        // Only downloads are kept for later.
        assert!(host.unfinished_jobs().is_empty());
        assert!(!home.join("state/jobs.json").exists());
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Wait for the host to say the models to choose changed.
    async fn models_changed(rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        let wait = async {
            while let Some(e) = rx.recv().await {
                if e == AppEvent::ModelsChanged {
                    return;
                }
            }
            panic!("the host stopped");
        };
        tokio::time::timeout(Duration::from_secs(10), wait)
            .await
            .expect("the models to choose change");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn signing_in_and_out_of_chatgpt_as_jobs() {
        use crate::auth::fake::FakeOpenAi;
        let fake = FakeOpenAi::start().await;
        let home = scratch("signin");
        let (host, mut rx) = start_host(&home, None, Endpoints::all_at(&fake.url));
        let spec = JobSpec::SignIn {
            provider: "chatgpt".into(),
            consent: false,
            fresh: false,
        };
        let id = host.start_job(spec.clone());
        assert_eq!(
            host.start_job(JobSpec::SignIn {
                provider: "chatgpt".into(),
                consent: true,
                fresh: false,
            }),
            id,
            "one sign-in per provider at a time"
        );
        // The page comes first, then the user goes through it.
        let first = tokio::time::timeout(Duration::from_secs(10), async {
            let mut seen = Vec::new();
            while let Some(e) = rx.recv().await {
                if let AppEvent::Job { id: got, event } = e
                    && got == id
                {
                    let url = match &event {
                        JobEvent::OpenUrl { url } => Some(url.clone()),
                        _ => None,
                    };
                    seen.push(event);
                    if let Some(url) = url {
                        return (seen, url);
                    }
                }
            }
            panic!("no page")
        })
        .await
        .unwrap();
        let (mut events, url) = first;
        assert!(url.starts_with("http://127.0.0.1:") && url.contains("/auth/start?a="));
        fake.browse(&url).await.unwrap();
        events.extend(events_of(&mut rx, id).await);
        assert_eq!(
            events[0],
            JobEvent::Started {
                title: "Sign in to ChatGPT".into()
            }
        );
        assert!(matches!(events[1], JobEvent::OpenUrl { .. }));
        assert_eq!(events.len(), 3, "{events:?}");
        let Some(JobEvent::Finished {
            ok: true,
            message,
            data: Some(data),
        }) = events.last()
        else {
            panic!("{events:?}")
        };
        assert_eq!(message, "Signed in as ada@example.com");
        let r: low_types::SignInResult = serde_json::from_value(data.clone()).unwrap();
        assert!(r.first_time && r.account.plan_usage);
        // The models to choose follow: the plan's arrive in the background.
        models_changed(&mut rx).await;
        let rows = host.model_rows();
        let plan: Vec<(&str, &str)> = rows
            .iter()
            .filter(|r| r.source == low_types::ModelRowSource::ChatgptPlan)
            .map(|r| (r.id.as_str(), r.group.as_str()))
            .collect();
        assert_eq!(
            plan.first(),
            Some(&("chatgpt/gpt-6.2-sol", "ChatGPT plan · ada@example.com")),
            "{rows:?}"
        );

        // The plan's models, through the same job as any provider's.
        let id = host.start_job(JobSpec::ListModels {
            provider: "chatgpt".into(),
        });
        let Some(JobEvent::Finished {
            ok: true,
            data: Some(data),
            ..
        }) = events_of(&mut rx, id).await.pop()
        else {
            panic!()
        };
        let list: ModelList = serde_json::from_value(data).unwrap();
        assert_eq!(list.default, Some(0));
        assert_eq!(list.models[0].id, "gpt-6.2-sol");

        // A cancelled sign-in frees its port.
        let id = host.start_job(spec.clone());
        let url = loop {
            match rx.recv().await {
                Some(AppEvent::Job {
                    id: got,
                    event: JobEvent::OpenUrl { url },
                }) if got == id => break url,
                Some(_) => {}
                None => panic!("no page"),
            }
        };
        host.cancel_job(id);
        let Some(JobEvent::Finished {
            ok: false, message, ..
        }) = events_of(&mut rx, id).await.pop()
        else {
            panic!()
        };
        assert_eq!(message, "Cancelled.");
        assert!(fake.browse(&url).await.is_err(), "nobody listens");

        let id = host.start_job(JobSpec::SignOut {
            provider: "chatgpt".into(),
        });
        let events = events_of(&mut rx, id).await;
        let Some(JobEvent::Finished {
            ok: true,
            message,
            data: Some(data),
        }) = events.last()
        else {
            panic!("{events:?}")
        };
        assert_eq!(message, "Signed out of ChatGPT");
        let out: low_types::SignOutResult = serde_json::from_value(data.clone()).unwrap();
        assert!(out.revoked);
        assert_eq!(out.account.state, low_types::SignInState::SignedOut);
        models_changed(&mut rx).await;
        assert!(
            host.model_rows()
                .iter()
                .all(|r| r.source != low_types::ModelRowSource::ChatgptPlan)
        );

        // A keyed provider does not sign in.
        let id = host.start_job(JobSpec::SignIn {
            provider: "anthropic".into(),
            consent: false,
            fresh: false,
        });
        assert!(matches!(
            events_of(&mut rx, id).await.last(),
            Some(JobEvent::Finished { ok: false, .. })
        ));
        host.shutdown().await;
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn keys_are_scrubbed_from_messages() {
        assert_eq!(
            redact("bad key sk-12345 here", "sk-12345"),
            "bad key *** here"
        );
        assert_eq!(redact("short", "ab"), "short");
    }
}
