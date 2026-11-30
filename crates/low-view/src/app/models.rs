//! The model manager (ui-spec.md 6.5) and the sidebar foot's summary of it (6.1.1).
//!
//! [`ModelsState`] keeps the latest [`ModelsOverview`], the view on screen, one
//! [`ModelDownload`] per pull (from this run, and those left unfinished by an earlier one), what
//! is happening to each local server, and the catalog rows that are open. Downloads follow
//! the host's job events: every pull this app starts, here or in onboarding, gets a row.
//! The page and the sidebar foot draw from here; what the user does arrives as
//! [`ModelsAction`]s through the reducer.
//!
//! It also keeps who has each local model and who waits for it ([`ModelQueue`], from
//! `AppEvent::Queue`), for the rows, the status line ([`queue_note`]) and the composer's
//! price of reading the conversation again ([`cache_note`]), and each Benchmark run
//! ([`BenchState`]; Bench starts a `JobSpec::Bench`, see [`ModelsAction::bench`]).

use super::action::Effect;
use super::model::{AppModel, ModelsView, OpenRow, Route};
use crate::format;
use low_types::overview::{
    CatalogEntry, Fit, InstalledModel, ModelsOverview, RepoFiles, RunningServer,
};
use low_types::{
    BenchResult, ContextMeter, JobEvent, JobId, JobSpec, LoadStage, LocalState, ModelRow,
    ModelRowSource, PulledModel, SessionId, SessionStatus, UnfinishedJob,
};
use std::collections::{BTreeMap, BTreeSet};

/// A download's first step, before the host names the file. The bridge says the same, so
/// both apps show it.
pub const FINDING: &str = "finding the file that fits this machine";

/// The model manager's four views: the route's [`ModelsView`], by the name this module
/// uses.
pub type ModelsTab = ModelsView;

impl ModelsView {
    pub const ALL: [ModelsTab; 4] = [
        ModelsTab::Installed,
        ModelsTab::Catalog,
        ModelsTab::Downloads,
        ModelsTab::Running,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Installed => "Installed",
            Self::Catalog => "Catalog",
            Self::Downloads => "Downloads",
            Self::Running => "Running",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|t| *t == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> ModelsTab {
        Self::ALL.get(i).copied().unwrap_or_default()
    }
}

/// What the user did in the model manager or the sidebar foot.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelsAction {
    /// Read the overview and the unfinished downloads (on start, "Check again").
    Load,
    /// Show a view, loading what it needs. The sidebar foot's rows send this.
    Open(ModelsTab),
    /// Switch the view.
    Tab(ModelsTab),
    /// Start a pull: a catalog id, a repository or a link, and optionally one of its files.
    Download {
        spec: String,
        file: Option<String>,
    },
    /// A download row's buttons, by the row's spec.
    Pause(JobSpec),
    Resume(JobSpec),
    Cancel(JobSpec),
    Retry(JobSpec),
    Remove(JobSpec),
    ClearFinished,
    /// `local/<id>` becomes `default_model`.
    MakeDefault(String),
    /// Start or stop a local model's llama-server, by its id.
    Run(String),
    Stop(String),
    /// "Remove…" on a stopped model, once confirmed: its entry leaves config.toml and its
    /// file is deleted (ui-spec.md 6.5).
    RemoveModel(String),
    /// Open or close a catalog row (opening reads the repository's file list).
    ToggleRow(String),
    /// Pick a file in an open row's table.
    PickFile {
        row: String,
        file: usize,
    },
    /// Show or hide the models too big for this computer.
    ShowTooBig(bool),
    /// "Add from Hugging Face…": look up what was typed.
    LookUp(String),
    /// "Add a .gguf file…".
    AddFile,
    /// "Start a session" on a finished download: a new session with `local/<id>`.
    StartSession(String),
    /// Bench in a model manager: measure the local model `id` (`granite` or
    /// `local/granite`) and write its speeds to config.toml, as a host job.
    Bench(String),
}

/// The state of a download, as its row shows it (6.5, Downloads).
#[derive(Clone, Debug, PartialEq)]
pub enum PullState {
    /// Queued or running.
    Downloading,
    /// Stopped by "Pause", or cut off (when the app quit, say); starting it again resumes.
    Paused,
    /// Every byte is in and the host checks the file.
    Verifying,
    /// The host's words. The part already downloaded is kept.
    Failed(String),
    /// `model`: `local/<id>`, when it was added to config.toml.
    Finished { model: Option<String> },
}

/// A button of a download row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullButton {
    Pause,
    Resume,
    Cancel,
    Retry,
    Remove,
    StartSession,
}

impl PullButton {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Cancel => "Cancel",
            Self::Retry => "Retry",
            Self::Remove => "Remove",
            Self::StartSession => "Start a session",
        }
    }
}

/// Which button stopped a download that has not ended yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stopping {
    Pause,
    Cancel,
}

/// One download.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelDownload {
    /// What was started; starting it again resumes it.
    pub spec: JobSpec,
    /// The job that runs it now, or ran it last.
    pub job: Option<JobId>,
    /// The catalog id or the repository, as it was asked for.
    pub name: String,
    /// The file, once the host names it.
    pub file: Option<String>,
    /// What the host last said it is doing.
    pub note: String,
    /// Bytes fetched and the file's size (0 while unknown).
    pub done: u64,
    pub total: u64,
    pub state: PullState,
    /// Bytes a second, measured over this run.
    pub rate: Option<u64>,
    stopping: Option<Stopping>,
    /// The first progress of this run that knew the size: when (app seconds) and how much.
    sample: Option<(f64, u64)>,
}

impl ModelDownload {
    fn new(spec: JobSpec) -> Self {
        let name = match &spec {
            JobSpec::Pull { spec, .. } => spec.clone(),
            other => other.title(),
        };
        Self {
            spec,
            job: None,
            name,
            file: None,
            note: FINDING.into(),
            done: 0,
            total: 0,
            state: PullState::Downloading,
            rate: None,
            stopping: None,
            sample: None,
        }
    }

    /// One left unfinished by an earlier run (or an earlier job of this one): paused, or
    /// failed with its reason.
    fn unfinished(u: &UnfinishedJob) -> Self {
        let mut d = Self::new(u.spec.clone());
        d.job = Some(u.id);
        // The host's title is `owner/repo: file.gguf`.
        d.file = u
            .title
            .split_once(": ")
            .map(|(_, f)| f.to_string())
            .filter(|f| !f.is_empty());
        d.done = u.done;
        d.total = u.total;
        d.note.clear();
        d.state = match &u.error {
            Some(e) => PullState::Failed(e.clone()),
            None => PullState::Paused,
        };
        d
    }

    /// Running or being checked: it may still change.
    pub fn is_active(&self) -> bool {
        matches!(self.state, PullState::Downloading | PullState::Verifying)
    }

    pub fn is_finished(&self) -> bool {
        matches!(self.state, PullState::Finished { .. })
    }

    /// What the row is called: the file, or what was asked for until the file is known.
    pub fn title(&self) -> &str {
        self.file.as_deref().unwrap_or(&self.name)
    }

    /// The fraction done while the size is known; a failed row's bar shows what was kept.
    pub fn fraction(&self) -> Option<f32> {
        match self.state {
            PullState::Verifying | PullState::Finished { .. } => Some(1.0),
            _ if self.total > 0 => Some((self.done as f64 / self.total as f64).min(1.0) as f32),
            _ => None,
        }
    }

    /// The whole percentage done ("62%" in the row, "62 %" in the foot).
    pub fn percent(&self) -> u64 {
        match self.state {
            PullState::Verifying | PullState::Finished { .. } => 100,
            _ => format::percent_value(self.done as f64, self.total as f64).min(100),
        }
    }

    /// Seconds left at the measured rate.
    pub fn seconds_left(&self) -> Option<f64> {
        let rate = self.rate.filter(|r| *r > 0)?;
        (self.state == PullState::Downloading && self.total > 0)
            .then(|| self.total.saturating_sub(self.done) as f64 / rate as f64)
    }

    /// The line of facts under the bar (6.5): "2.1 of 3.4 GB · 14 MB/s · about 4 min left",
    /// "Paused at 1.2 of 4.6 GB", "Checking SHA-256", the reason it failed, or "Finished ·
    /// 3.4 GB · added as local/granite-4.2-8b". While the size is not known, what the host
    /// says it is doing.
    pub fn facts(&self) -> String {
        match &self.state {
            PullState::Downloading if self.total == 0 => self.note.clone(),
            PullState::Downloading => {
                let mut parts = vec![format::bytes_of(self.done, self.total)];
                if let (Some(rate), Some(left)) = (self.rate, self.seconds_left()) {
                    parts.push(format::bytes_per_sec(rate));
                    parts.push(format!("about {} left", format::estimate(left)));
                }
                parts.join(" · ")
            }
            PullState::Paused if self.total > 0 => {
                format!("Paused at {}", format::bytes_of(self.done, self.total))
            }
            PullState::Paused => format!("Paused at {}", format::bytes(self.done)),
            PullState::Verifying => "Checking SHA-256".into(),
            PullState::Failed(reason) => reason.clone(),
            PullState::Finished { model } => {
                let mut parts = vec!["Finished".to_string(), format::bytes(self.total)];
                if let Some(m) = model {
                    parts.push(format!("added as {m}"));
                }
                parts.join(" · ")
            }
        }
    }

    /// A second sentence: "The part already downloaded is kept." after a failure.
    pub fn detail(&self) -> Option<&'static str> {
        matches!(self.state, PullState::Failed(_)).then_some("The part already downloaded is kept.")
    }

    /// The buttons at the right of the row (6.5).
    pub fn buttons(&self) -> &'static [PullButton] {
        use PullButton::*;
        match &self.state {
            PullState::Downloading if self.stopping.is_some() => &[],
            PullState::Downloading => &[Pause, Cancel],
            PullState::Paused => &[Resume, Cancel],
            PullState::Verifying => &[],
            PullState::Failed(_) => &[Retry, Remove],
            PullState::Finished { model: Some(_) } => &[StartSession],
            PullState::Finished { model: None } => &[],
        }
    }

    /// "62 % · 4 min", for the sidebar foot.
    pub fn short(&self) -> String {
        let percent = format!("{} %", self.percent());
        match &self.state {
            PullState::Verifying => "Checking SHA-256".into(),
            _ => match self.seconds_left() {
                Some(left) => format!("{percent} · {}", format::estimate(left)),
                None => percent,
            },
        }
    }

    /// Fold in one job event, seen at `now` (app seconds). Returns the model a finished
    /// pull added.
    fn apply(&mut self, event: &JobEvent, now: f64) {
        match event {
            JobEvent::Started { .. } | JobEvent::OpenUrl { .. } => {}
            JobEvent::Log { line } => self.note = line.clone(),
            JobEvent::Progress {
                done, total, note, ..
            } => {
                if *total > 0 {
                    self.total = *total;
                }
                self.done = self.done.max(*done);
                if let Some(f) = file_name(note) {
                    self.file = Some(f);
                }
                self.note = note.clone();
                if self.total > 0 {
                    match self.sample {
                        Some((at, from)) if now - at >= 1.0 && self.done > from => {
                            self.rate = Some(((self.done - from) as f64 / (now - at)) as u64);
                        }
                        Some(_) => {}
                        None => self.sample = Some((now, self.done)),
                    }
                }
                self.state = if self.total > 0 && self.done >= self.total {
                    PullState::Verifying
                } else {
                    PullState::Downloading
                };
            }
            JobEvent::Finished { ok, message, data } => {
                let pulled = data
                    .clone()
                    .and_then(|d| serde_json::from_value::<PulledModel>(d).ok());
                if let Some(p) = &pulled {
                    self.total = self.total.max(p.bytes);
                    self.done = self.total;
                    if let Some(name) = p.path.file_name() {
                        self.file = Some(name.to_string_lossy().into_owned());
                    }
                }
                self.state = match (ok, pulled) {
                    (true, p) => PullState::Finished {
                        model: p.and_then(|p| p.model),
                    },
                    // Fetched but not added to config.toml: the host says why.
                    (false, Some(_)) => PullState::Failed(message.clone()),
                    (false, None) if self.stopping.is_some() || is_stopped(message) => {
                        PullState::Paused
                    }
                    (false, None) => PullState::Failed(message.clone()),
                };
                self.note.clear();
                self.rate = None;
                self.sample = None;
            }
        }
    }
}

/// The host's words for a download that was stopped rather than failed.
fn is_stopped(message: &str) -> bool {
    message == "cancelled" || message.starts_with("paused")
}

/// The file named at the start of a progress note: "granite-4.2-3b-Q4_K_M.gguf" or
/// "model-00001-of-00002.gguf (1/2)".
fn file_name(note: &str) -> Option<String> {
    let first = note.split(", ").next().unwrap_or(note);
    let end = first.to_ascii_lowercase().find(".gguf")? + ".gguf".len();
    Some(first[..end].to_string())
}

/// What is happening to a local model's server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerOp {
    Starting,
    Stopping,
    /// It could not start: why.
    Failed(String),
}

/// How a local model is, as its card and the sidebar foot show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelState {
    Running,
    Loading,
    Stopped,
    Failed(String),
}

/// What an open catalog row (or the Hugging Face dialog) shows.
#[derive(Clone, Debug, PartialEq)]
pub enum FileList {
    /// "Reading the file list".
    Reading,
    Ready(RepoFiles),
    Failed(String),
}

/// The key of the Hugging Face dialog's file list in [`ModelsState::files`].
pub const LOOKUP: &str = "\u{0}lookup";

/// The model manager's state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ModelsState {
    pub tab: ModelsTab,
    /// The latest overview; `None` until it is first read.
    pub overview: Option<ModelsOverview>,
    /// The overview is being read ("Looking at this computer").
    pub loading: bool,
    /// Why it could not be read.
    pub error: Option<String>,
    /// `default_model` in config.toml.
    pub default_model: Option<String>,
    /// Where model files are kept, for display: `~/.local/share/low/models`.
    pub models_dir: Option<String>,
    /// One per pull, oldest first.
    pub downloads: Vec<ModelDownload>,
    /// Local servers being started or stopped, or that failed to start, by model id.
    pub servers: BTreeMap<String, ServerOp>,
    /// Open catalog rows, by catalog id.
    pub open: BTreeSet<String>,
    /// File lists read, by catalog id ([`LOOKUP`] for the Hugging Face dialog).
    pub files: BTreeMap<String, FileList>,
    /// The file picked in each list (the recommended one until another is picked).
    pub picked: BTreeMap<String, usize>,
    pub show_too_big: bool,
    /// What was last looked up in "Add from Hugging Face…".
    pub lookup: String,
    /// The models to choose (`models.list`), in the host's order: the one list of the
    /// model pickers, the sidebar foot and Settings › Default model. Cheap to read, so it
    /// is read at start-up and again on `ModelsChanged`; server events keep its local
    /// rows' states.
    pub rows: Vec<ModelRow>,
    /// `rows` was read at least once.
    pub rows_read: bool,
    /// Who has each local model and who waits for it, by model id.
    pub queues: BTreeMap<String, ModelQueue>,
    /// Bench runs of this app run, by model id.
    pub benches: BTreeMap<String, BenchState>,
}

impl ModelsAction {
    /// Bench in a model manager: [`ModelsAction::Bench`]. It runs as a host job, which
    /// the reducer starts as it starts a download again.
    pub fn bench(id: &str) -> ModelsAction {
        ModelsAction::Bench(id.to_string())
    }
}

/// Who has a local model and who waits for it, as the host last said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelQueue {
    /// The session whose turn has the model.
    pub holder: Option<SessionId>,
    /// Sessions whose turns wait for it, first in line first.
    pub waiting: Vec<SessionId>,
    /// The session that had it last, now or before: its prompt is the one in the server's
    /// cache.
    pub cached: Option<SessionId>,
}

/// A Bench of a local model (`JobSpec::Bench`).
#[derive(Clone, Debug, PartialEq)]
pub enum BenchState {
    /// Waiting for the model or measuring it.
    Running {
        job: Option<JobId>,
    },
    /// Measured, and written to config.toml.
    Done {
        read_tps: f32,
        gen_tps: f32,
    },
    Failed(String),
}

impl BenchState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running { .. })
    }
}

/// What the status line says of a session's place at a local model ([`queue_note`]).
#[derive(Clone, Debug, PartialEq)]
pub struct QueueNote {
    /// The local model id.
    pub model: String,
    /// The session waits in line for it (else its turn waits on its user while the model
    /// serves another session).
    pub queued: bool,
    /// The title of the session that has the model now.
    pub behind: Option<String>,
    /// The server's cache holds another session's prompt, so this one is read again.
    pub rereads: bool,
}

impl QueueNote {
    /// The status line's activity for it, with the session's meter for the time a re-read
    /// takes.
    pub fn activity<'a>(&'a self, meter: &ContextMeter) -> format::Activity<'a> {
        if !self.queued {
            return format::Activity::ApprovalLent;
        }
        let secs = if meter.read_tps > 0.0 {
            f64::from(meter.full_reread_secs)
        } else {
            0.0
        };
        format::Activity::Queued {
            model: &self.model,
            behind: self.behind.as_deref(),
            reread: (self.rereads && meter.used > 0).then_some((meter.used, secs)),
        }
    }
}

/// The local model id of an open session, when it has one: `local/granite` is `granite`.
fn local_model_of(m: &AppModel, id: &SessionId) -> Option<String> {
    let row = m.open_row(id)?;
    row.model
        .strip_prefix("local/")
        .map(str::to_string)
        .filter(|s| !s.is_empty())
}

/// What the status line says of an open session at its local model: queued behind another
/// session, or (its turn waiting for its user) the model lent to another session. `None`
/// when neither, or the session has no local model.
pub fn queue_note(m: &AppModel, id: &SessionId) -> Option<QueueNote> {
    let model = local_model_of(m, id)?;
    let q = m.models.queues.get(&model)?;
    let behind = q.holder.as_ref().filter(|h| *h != id).map(|h| m.title(h));
    let status = m.statuses.get(id).copied().unwrap_or_default();
    let holds = q.holder.as_ref() == Some(id);
    if q.waiting.contains(id) || (status == SessionStatus::Queued && !holds) {
        return Some(QueueNote {
            model,
            queued: true,
            behind,
            rereads: q.cached.as_ref() != Some(id),
        });
    }
    let lent = status == SessionStatus::NeedsApproval && q.holder.as_ref().is_some_and(|h| h != id);
    lent.then_some(QueueNote {
        model,
        queued: false,
        behind,
        rereads: false,
    })
}

/// Before sending, what the composer says when the local model's cache holds another
/// session's prompt: "This session is not in the model's cache: about 2.5 min to re-read
/// 18K tokens." (ui-spec.md 5.18, plan 2.6). `None` when the cache holds this session, or
/// nothing is known of it, or the conversation is empty.
pub fn cache_note(m: &AppModel, id: &SessionId, meter: &ContextMeter) -> Option<String> {
    let model = local_model_of(m, id)?;
    let q = m.models.queues.get(&model)?;
    let other = q.holder.as_ref().or(q.cached.as_ref())?;
    if other == id || meter.used == 0 {
        return None;
    }
    let tokens = format::tokens(meter.used);
    Some(if meter.read_tps > 0.0 && meter.full_reread_secs > 0.0 {
        format!(
            "This session is not in the model's cache: about {} to re-read {tokens} tokens.",
            format::estimate(f64::from(meter.full_reread_secs))
        )
    } else {
        format!("This session is not in the model's cache: it will re-read {tokens} tokens.")
    })
}

impl ModelsState {
    /// The overview, for other screens (the inspector's Model tab).
    pub fn overview(&self) -> Option<&ModelsOverview> {
        self.overview.as_ref()
    }

    pub fn download(&self, spec: &JobSpec) -> Option<&ModelDownload> {
        self.downloads.iter().find(|d| &d.spec == spec)
    }

    fn download_mut(&mut self, spec: &JobSpec) -> Option<&mut ModelDownload> {
        self.downloads.iter_mut().find(|d| &d.spec == spec)
    }

    fn by_job(&mut self, id: JobId) -> Option<&mut ModelDownload> {
        self.downloads.iter_mut().find(|d| d.job == Some(id))
    }

    /// Downloads still running.
    pub fn active(&self) -> impl Iterator<Item = &ModelDownload> {
        self.downloads.iter().filter(|d| d.is_active())
    }

    /// The counts of the four views: installed models, none, rows that have not
    /// finished, running servers.
    pub fn counts(&self) -> [Option<usize>; 4] {
        let o = self.overview.as_ref();
        [
            o.map(|o| o.installed.len()),
            None,
            Some(self.downloads.iter().filter(|d| !d.is_finished()).count()),
            o.map(|o| o.running.len()),
        ]
    }

    /// How a local model is: its server's state, or what was last asked of it.
    pub fn state_of(&self, id: &str) -> ModelState {
        let running = self
            .overview
            .as_ref()
            .is_some_and(|o| o.running.iter().any(|r| r.model == id));
        match self.servers.get(id) {
            Some(ServerOp::Starting) => ModelState::Loading,
            Some(ServerOp::Failed(e)) if !running => ModelState::Failed(e.clone()),
            _ if running => ModelState::Running,
            _ => ModelState::Stopped,
        }
    }

    pub fn is_default(&self, m: &InstalledModel) -> bool {
        self.default_model.as_deref() == Some(m.model.as_str())
    }

    /// The download row a catalog model has, if one runs for it.
    pub fn downloading(&self, c: &CatalogEntry) -> bool {
        self.active().any(|d| match &d.spec {
            JobSpec::Pull { spec, .. } => *spec == c.id || spec.starts_with(&c.repo),
            _ => false,
        })
    }

    /// The catalog in order, the models too big for this computer apart (6.5, Catalog).
    pub fn catalog(&self) -> (Vec<&CatalogEntry>, Vec<&CatalogEntry>) {
        let Some(o) = &self.overview else {
            return (Vec::new(), Vec::new());
        };
        o.catalog.iter().partition(|c| c.fit != Fit::NoFit)
    }

    /// The file picked in a list: the one chosen, else the recommended one.
    pub fn picked(&self, key: &str) -> Option<usize> {
        let FileList::Ready(f) = self.files.get(key)? else {
            return None;
        };
        self.picked.get(key).copied().or(f.recommended)
    }

    /// The local models among the models to choose.
    pub fn local_rows(&self) -> impl Iterator<Item = &ModelRow> {
        self.rows
            .iter()
            .filter(|r| r.source == ModelRowSource::Local)
    }

    /// How the local model of a row is: what was last asked of it, else its server's
    /// state as the host's events tell it.
    pub fn row_state(&self, row: &ModelRow) -> ModelState {
        let id = Self::local_id(&row.id);
        let ready = matches!(row.state, Some(LocalState::Ready { .. }));
        match self.servers.get(id) {
            Some(ServerOp::Starting) => ModelState::Loading,
            Some(ServerOp::Failed(e)) if !ready => ModelState::Failed(e.clone()),
            _ => match &row.state {
                Some(LocalState::Ready { .. }) => ModelState::Running,
                Some(LocalState::Loading { .. }) => ModelState::Loading,
                Some(LocalState::Failed { message }) => ModelState::Failed(message.clone()),
                Some(LocalState::Stopped) | None => ModelState::Stopped,
            },
        }
    }

    /// What a model picker says at the right of a row: a local model's state ("Ready",
    /// "Loading", "Could not load"), or when it is stopped its fit when it does not fit
    /// well ("Tight", "Too big"), else "Stopped" (ui-spec.md 5.17, as the Mac app says it).
    /// Nothing for other models.
    pub fn row_note(&self, row: &ModelRow) -> Option<&'static str> {
        if row.source != ModelRowSource::Local {
            return None;
        }
        Some(match self.row_state(row) {
            ModelState::Running => "Ready",
            ModelState::Loading => "Loading",
            ModelState::Failed(_) => "Could not load",
            ModelState::Stopped => match row.fit {
                Some(Fit::Tight) => "Tight",
                Some(Fit::NoFit) => "Too big",
                Some(Fit::Fits | Fit::Unknown) | None => "Stopped",
            },
        })
    }

    /// The model to choose with this id (`provider/model`).
    pub fn row(&self, id: &str) -> Option<&ModelRow> {
        self.rows.iter().find(|r| r.id == id)
    }

    /// The model the sidebar foot shows, and what it says (6.1.1). `None` when no local
    /// model is set up. From the models to choose once they were read; from the overview
    /// before that.
    pub fn foot(&self) -> Option<FootModel> {
        if self.rows_read {
            return self.foot_of_rows();
        }
        self.foot_of_overview()
    }

    fn foot_of_rows(&self) -> Option<FootModel> {
        let local: Vec<&ModelRow> = self.local_rows().collect();
        let running: Vec<&ModelRow> = local
            .iter()
            .copied()
            .filter(|r| self.row_state(r) == ModelState::Running)
            .collect();
        let row = match running.as_slice() {
            [] => {
                let default = self.default_model.as_deref();
                local
                    .iter()
                    .find(|r| self.row_state(r) == ModelState::Loading)
                    .or_else(|| {
                        local
                            .iter()
                            .find(|r| matches!(self.row_state(r), ModelState::Failed(_)))
                    })
                    .or_else(|| local.iter().find(|r| Some(r.id.as_str()) == default))
                    .or(local.first())
                    .copied()?
            }
            [one] => *one,
            several => {
                let names: Vec<&str> = several.iter().map(|r| Self::local_id(&r.id)).collect();
                return Some(FootModel {
                    name: names.join(", "),
                    line: FootLine::Several(several.len()),
                    stop: None,
                });
            }
        };
        let missing = self
            .overview
            .as_ref()
            .is_some_and(|o| o.machine.server_binary.is_none());
        let state = self.row_state(row);
        let line = match state {
            _ if missing && running.is_empty() => FootLine::Missing,
            ModelState::Running => FootLine::Ready,
            ModelState::Loading => FootLine::Loading,
            ModelState::Stopped => FootLine::Stopped,
            ModelState::Failed(_) => FootLine::Failed,
        };
        let id = Self::local_id(&row.id);
        let stoppable = matches!(state, ModelState::Running | ModelState::Loading)
            && !matches!(self.servers.get(id), Some(ServerOp::Stopping));
        Some(FootModel {
            name: id.to_string(),
            line,
            stop: stoppable.then(|| id.to_string()),
        })
    }

    fn foot_of_overview(&self) -> Option<FootModel> {
        let o = self.overview.as_ref()?;
        let local_default = self
            .default_model
            .as_deref()
            .and_then(|m| m.strip_prefix("local/"))
            .filter(|id| o.installed.iter().any(|i| i.id == *id));
        let busy = self
            .servers
            .iter()
            .find(|(_, op)| !matches!(op, ServerOp::Stopping))
            .map(|(id, _)| id.as_str());
        let id = match o.running.as_slice() {
            [] => busy
                .or(local_default)
                .or(o.installed.first().map(|m| m.id.as_str()))?,
            [one] => one.model.as_str(),
            several => {
                let names: Vec<&str> = several.iter().map(|r| r.model.as_str()).collect();
                return Some(FootModel {
                    name: names.join(", "),
                    line: FootLine::Several(several.len()),
                    stop: None,
                });
            }
        };
        let state = self.state_of(id);
        let line = if o.machine.server_binary.is_none() && o.running.is_empty() {
            FootLine::Missing
        } else {
            match state {
                ModelState::Running => FootLine::Ready,
                ModelState::Loading => FootLine::Loading,
                ModelState::Stopped => FootLine::Stopped,
                ModelState::Failed(_) => FootLine::Failed,
            }
        };
        let stoppable = matches!(state, ModelState::Running | ModelState::Loading)
            && !matches!(self.servers.get(id), Some(ServerOp::Stopping));
        Some(FootModel {
            name: id.to_string(),
            line,
            stop: stoppable.then(|| id.to_string()),
        })
    }

    /// The sidebar foot's download rows: two at most, and how many more there are.
    pub fn foot_downloads(&self) -> (Vec<&ModelDownload>, usize) {
        let active: Vec<&ModelDownload> = self.active().collect();
        let more = active.len().saturating_sub(2);
        (active.into_iter().take(2).collect(), more)
    }

    // --- Changes, made by the reducer ---------------------------------------------------

    /// A pull is about to start (or start again): its row, in the downloading state. A
    /// bench is about to start: it runs.
    pub(crate) fn starting(&mut self, spec: JobSpec) {
        if let JobSpec::Bench { model } = &spec {
            self.benches
                .insert(model.clone(), BenchState::Running { job: None });
            return;
        }
        match self.download_mut(&spec) {
            Some(d) => {
                // A paused or failed download resumes from its part; a finished one starts
                // over.
                if d.is_finished() {
                    d.done = 0;
                    d.total = 0;
                    d.file = None;
                }
                d.state = PullState::Downloading;
                d.stopping = None;
                d.rate = None;
                d.sample = None;
                d.note = FINDING.into();
            }
            None => self.downloads.push(ModelDownload::new(spec)),
        }
    }

    /// The host started the job for a pull or a bench.
    pub(crate) fn started(&mut self, spec: &JobSpec, id: JobId) {
        if let JobSpec::Bench { model } = spec {
            self.benches
                .insert(model.clone(), BenchState::Running { job: Some(id) });
            return;
        }
        if let Some(d) = self.download_mut(spec) {
            d.job = Some(id);
        } else {
            let mut d = ModelDownload::new(spec.clone());
            d.job = Some(id);
            self.downloads.push(d);
        }
    }

    /// A pull or a bench could not be started.
    pub(crate) fn start_failed(&mut self, spec: &JobSpec, error: String) {
        if let JobSpec::Bench { model } = spec {
            self.benches
                .insert(model.clone(), BenchState::Failed(error));
            return;
        }
        if let Some(d) = self.download_mut(spec) {
            d.state = PullState::Failed(error);
        }
    }

    /// A job event, and how it ended a pull or a bench, if it did.
    pub(crate) fn job(&mut self, id: JobId, event: &JobEvent, now: f64) -> Option<PullEnd> {
        if let Some(b) = self
            .benches
            .values_mut()
            .find(|b| matches!(b, BenchState::Running { job: Some(j) } if *j == id))
        {
            let JobEvent::Finished { ok, message, data } = event else {
                return None;
            };
            let result = data
                .clone()
                .and_then(|d| serde_json::from_value::<BenchResult>(d).ok());
            return Some(match (ok, result) {
                (true, Some(r)) => {
                    *b = BenchState::Done {
                        read_tps: r.read_tps,
                        gen_tps: r.gen_tps,
                    };
                    PullEnd::Added
                }
                _ => {
                    let why = if message.is_empty() {
                        "The model could not be measured.".to_string()
                    } else {
                        message.clone()
                    };
                    *b = BenchState::Failed(why.clone());
                    PullEnd::Failed(why)
                }
            });
        }
        let d = self.by_job(id)?;
        d.apply(event, now);
        let cancelled = d.stopping == Some(Stopping::Cancel);
        let done = matches!(event, JobEvent::Finished { .. });
        if done {
            d.stopping = None;
        }
        if !done {
            return None;
        }
        let end = match &d.state {
            PullState::Finished { model: Some(_) } => PullEnd::Added,
            PullState::Failed(reason) => PullEnd::Failed(reason.clone()),
            _ => PullEnd::Stopped,
        };
        if cancelled && d.state == PullState::Paused {
            // Stopped by "Cancel": the row goes away.
            self.downloads.retain(|x| x.job != Some(id));
        }
        Some(end)
    }

    /// Downloads an earlier run left unfinished, merged with this run's rows.
    pub(crate) fn unfinished(&mut self, list: &[UnfinishedJob]) {
        for u in list {
            match self.download_mut(&u.spec) {
                // This run knows it better, unless it only knows it from the list.
                Some(d) if d.is_active() || d.job != Some(u.id) => {}
                Some(d) => {
                    d.done = d.done.max(u.done);
                    d.total = d.total.max(u.total);
                }
                None => self.downloads.push(ModelDownload::unfinished(u)),
            }
        }
    }

    /// "Pause" or "Cancel" on a running row: the job to cancel.
    pub(crate) fn stop(&mut self, spec: &JobSpec, cancel: bool) -> Option<JobId> {
        let d = self.download_mut(spec)?;
        if d.state != PullState::Downloading {
            return None;
        }
        d.stopping = Some(if cancel {
            Stopping::Cancel
        } else {
            Stopping::Pause
        });
        d.job
    }

    /// A local model's reading and writing speeds, as Bench measured them in this run,
    /// else the reading speed config.toml has from an earlier one (tokens a second).
    pub fn speeds(&self, id: &str) -> (Option<f32>, Option<f32>) {
        let id = Self::local_id(id);
        if let Some(BenchState::Done { read_tps, gen_tps }) = self.benches.get(id) {
            return (Some(*read_tps), Some(*gen_tps));
        }
        let read = self
            .row(&format!("local/{id}"))
            .and_then(|r| r.read_tps)
            .filter(|t| *t > 0.0);
        (read, None)
    }

    /// How many sessions wait for a local model now.
    pub fn waiting_for(&self, id: &str) -> usize {
        self.queues
            .get(Self::local_id(id))
            .map_or(0, |q| q.waiting.len())
    }

    /// How many sessions other than `session` wait for a local model now: "1 other session
    /// is waiting for this model" (6.1.5).
    pub fn others_waiting_for(&self, id: &str, session: &SessionId) -> usize {
        self.queues
            .get(Self::local_id(id))
            .map_or(0, |q| q.waiting.iter().filter(|w| *w != session).count())
    }

    /// The low-memory warning for an installed model's card ([`leaves_little`]), from the
    /// overview; the caller asks only in low-memory mode.
    pub fn leaves_little(&self, m: &InstalledModel) -> Option<String> {
        leaves_little(self.overview.as_ref()?, m)
    }

    /// The overview's running server of a local model (`granite` or `local/granite`), when
    /// the overview was read and lists one (11.4 D8).
    pub fn running_server(&self, id: &str) -> Option<&RunningServer> {
        let id = Self::local_id(id);
        self.overview
            .as_ref()?
            .running
            .iter()
            .find(|r| r.model == id)
    }

    /// Whether a local model's Bench runs now (the button is disabled meanwhile).
    pub fn benching(&self, id: &str) -> bool {
        self.benches
            .get(Self::local_id(id))
            .is_some_and(BenchState::is_running)
    }

    /// Forget a row; the job it last ran, so its partial file can be discarded.
    pub(crate) fn forget(&mut self, spec: &JobSpec) -> Option<JobId> {
        let i = self.downloads.iter().position(|d| &d.spec == spec)?;
        self.downloads.remove(i).job
    }
}

/// How a pull ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PullEnd {
    /// It added a model to config.toml.
    Added,
    /// Paused, cancelled, or fetched without being added.
    Stopped,
    Failed(String),
}

/// The sidebar foot's local model row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootModel {
    /// The model's id; with several running, their ids.
    pub name: String,
    pub line: FootLine,
    /// The local model its Stop button stops: one that runs or loads.
    pub stop: Option<String>,
}

/// The second line of the foot's model row (6.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootLine {
    Ready,
    Loading,
    Stopped,
    Failed,
    /// llama.cpp is not installed.
    Missing,
    Several(usize),
}

impl FootLine {
    /// The words. The memory a running model takes is not known yet (ui-spec.md 11.4 D8),
    /// so "Ready" stands alone.
    pub fn text(self) -> String {
        match self {
            Self::Ready => "Ready".into(),
            Self::Loading => "Loading".into(),
            Self::Stopped => "Stopped · starts when a session needs it".into(),
            Self::Failed => "Could not load".into(),
            Self::Missing => "llama.cpp not found".into(),
            Self::Several(n) => format!("{n} models running"),
        }
    }
}

/// "16 GB memory · Apple M5 · 10.6 GB usable for models": the machine card's line, then
/// "· llama.cpp b6123" when the host says which llama-server it would start.
pub fn machine_line(o: &ModelsOverview) -> String {
    let m = &o.machine;
    let ram = format!("{} GB memory", (m.ram_total_mb + 512) / 1024);
    let mut parts = vec![ram];
    if !m.cpu.is_empty() {
        parts.push(m.cpu.clone());
    }
    parts.push(format!("{} usable for models", format::memory(m.budget_mb)));
    if let Some(v) = m.server_version.as_deref().filter(|v| !v.trim().is_empty()) {
        parts.push(format!("llama.cpp {}", v.trim()));
    }
    parts.join(" · ")
}

/// "64K" for 65,536 (as `low_core::models::ctx_k`).
pub fn ctx_k(n: u32) -> String {
    if n >= 1024 {
        format!("{}K", n / 1024)
    } else {
        n.to_string()
    }
}

/// How a file of a repository would run: "Fits · 64K context · q8_0 KV", "Tight · 32K
/// context", "Too big", or "Unknown".
pub fn file_fit(f: &low_types::overview::RepoFile) -> String {
    let word = match f.fit {
        Fit::Fits => "Fits",
        Fit::Tight => "Tight",
        Fit::NoFit => return "Too big".into(),
        Fit::Unknown => return "Unknown".into(),
    };
    let mut parts = vec![word.to_string()];
    if let Some(c) = f.ctx {
        parts.push(format!("{} context", ctx_k(c)));
    }
    if let Some(kv) = &f.kv {
        parts.push(format!("{kv} KV"));
    }
    parts.join(" · ")
}

/// Why the recommended file is recommended, when the mockup's reason applies: it fits
/// with the context LOW aims for.
pub fn recommended_because(f: &RepoFiles) -> Option<String> {
    let r = &f.files[f.recommended?];
    let target = f.target_ctx?;
    (r.fit == Fit::Fits && r.ctx.is_some_and(|c| c >= target)).then(|| {
        format!(
            "Recommended: the largest file that still runs with the full {} context.",
            ctx_k(target)
        )
    })
}

impl ModelsState {
    /// A local model's id without its provider: `local/granite-4.2-3b` is `granite-4.2-3b`.
    pub fn local_id(model: &str) -> &str {
        model.strip_prefix("local/").unwrap_or(model)
    }

    /// The models to choose by their heading (`ModelRow::group`), the groups in the order
    /// they first come: "Local models", "ChatGPT plan · ada@example.com", "Anthropic", ….
    pub fn grouped(rows: &[ModelRow]) -> Vec<(&str, Vec<&ModelRow>)> {
        let mut out: Vec<(&str, Vec<&ModelRow>)> = Vec::new();
        for r in rows {
            match out.iter_mut().find(|(g, _)| *g == r.group) {
                Some((_, list)) => list.push(r),
                None => out.push((r.group.as_str(), vec![r])),
            }
        }
        out
    }

    /// What Stop asks first when sessions use the model (ui-spec.md 6.5; plan 1.2): `None`
    /// when none does.
    pub fn stop_question(sessions: usize) -> Option<String> {
        match sessions {
            0 => None,
            1 => Some(
                "1 session uses this model. If it is answering, it stops; otherwise it loads \
                 the model again on its next message."
                    .into(),
            ),
            n => Some(format!(
                "{n} sessions use this model. One that is answering stops; the others load it \
                 again on their next message."
            )),
        }
    }

    /// The open sessions that use a local model (`granite-4.2-3b` or `local/granite-4.2-3b`).
    pub fn sessions_using<'a>(m: &'a AppModel, id: &str) -> Vec<&'a OpenRow> {
        let id = Self::local_id(id);
        let name = format!("local/{id}");
        m.open
            .iter()
            .filter(|o| o.live && (o.model == name || o.model == id))
            .collect()
    }
}

/// The models to choose arrived (`Outcome::ModelRows`), for the pickers, the sidebar foot
/// and Settings › Default model.
pub(crate) fn rows_loaded(m: &mut AppModel, rows: Vec<ModelRow>) -> Vec<Effect> {
    let s = &mut m.models;
    s.rows = rows;
    s.rows_read = true;
    Vec::new()
}

/// A local model's server changed state (`AppEvent::Server`): its row follows, and what
/// was asked of it is settled. The model manager's overview is read again when it shows
/// and the server started, failed or stopped.
pub(crate) fn server_event(m: &mut AppModel, model: String, state: LocalState) -> Vec<Effect> {
    let s = &mut m.models;
    let id = format!("local/{model}");
    for r in s.rows.iter_mut().filter(|r| r.id == id) {
        r.state = Some(state.clone());
    }
    let settled = match &state {
        LocalState::Failed { message } => {
            s.servers
                .insert(model.clone(), ServerOp::Failed(message.clone()));
            true
        }
        // Stopping a model that loads or runs: it is not stopped yet.
        LocalState::Loading { .. } | LocalState::Ready { .. }
            if matches!(s.servers.get(&model), Some(ServerOp::Stopping)) =>
        {
            matches!(state, LocalState::Ready { .. })
        }
        LocalState::Loading { .. } => {
            s.servers.remove(&model);
            false
        }
        LocalState::Ready { .. } | LocalState::Stopped => {
            s.servers.remove(&model);
            true
        }
    };
    let manager = matches!(m.route, Route::Models(_)) && s.overview.is_some();
    if settled && !s.loading && (manager || model_tab_shows(m, &model)) {
        vec![Effect::LoadModels]
    } else {
        Vec::new()
    }
}

/// Whether the inspector's Model tab is on screen for a session on this local model, so
/// its memory comes from the overview's running server (6.1.5, 12.7): the overview is read
/// when the tab is shown and on server events, never otherwise.
pub fn model_tab_shows(m: &AppModel, model: &str) -> bool {
    m.route == Route::Workspace
        && m.inspector_shown() == Some(super::layout::InspectorTab::Model)
        && m.active
            .as_ref()
            .and_then(|id| local_model_of(m, id))
            .is_some_and(|id| id == ModelsState::local_id(model))
}

/// Who holds a local model and who waits for it (`AppEvent::Queue`), for the rows, the
/// status line and the Running view. The model manager's overview, which lists who uses
/// each running model, is read again when it shows.
pub(crate) fn queue_event(
    m: &mut AppModel,
    model: String,
    holder: Option<SessionId>,
    waiting: Vec<SessionId>,
) -> Vec<Effect> {
    let s = &mut m.models;
    let q = s.queues.entry(model).or_default();
    if holder.is_some() {
        q.cached = holder.clone();
    }
    q.holder = holder;
    q.waiting = waiting;
    if matches!(m.route, Route::Models(ModelsView::Running)) && s.overview.is_some() && !s.loading {
        vec![Effect::LoadModels]
    } else {
        Vec::new()
    }
}

/// The model manager's warning in low-memory mode (10.3, 12.7), on the card of an
/// installed model that is not running and has a plan, on a machine with no GPU or a
/// unified one, when what the plan leaves of the memory available is below 1 GB: "This
/// model leaves 614 MB for everything else. LOW and other applications may become slow."
/// The sum is in whole MB, and 0 when the plan needs more than is available. The caller
/// asks only in low-memory mode.
pub fn leaves_little(o: &ModelsOverview, m: &InstalledModel) -> Option<String> {
    let plan = m.plan.as_ref()?;
    if o.running.iter().any(|r| r.model == m.id) {
        return None;
    }
    let gpus = &o.machine.gpus;
    if !(gpus.is_empty() || gpus.iter().any(|g| g.unified)) {
        return None;
    }
    let left = o.machine.ram_available_mb.saturating_sub(plan.used_mib());
    (left < 1024).then(|| {
        format!(
            "This model leaves {left} MB for everything else. LOW and other applications may \
             become slow."
        )
    })
}

/// A stopped model's meta line: "would use 3.1 of 10.6 GB at 64K context".
pub fn would_use(m: &InstalledModel) -> Option<String> {
    let p = m.plan.as_ref()?;
    Some(format!(
        "would use {} at {} context",
        format::memory_of(p.used_mib(), p.budget_mib),
        ctx_k(p.ctx)
    ))
}

// ---------------------------------------------------------------------------------------
// The load sequence (ui-spec.md 5.10)

/// The four segments the load sequence draws. The host reports five stages; `Weights` and
/// `Setup` are both drawn as [`LoadSegment::Load`] (R2: 3 to 7 s pass between them with
/// no marker). The Mac's `LoadSegment.of` is the same mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LoadSegment {
    Start,
    Read,
    Load,
    Warm,
}

impl LoadSegment {
    pub const ALL: [LoadSegment; 4] = [Self::Start, Self::Read, Self::Load, Self::Warm];

    /// The segment a host stage is drawn in; before the first stage, `Start`.
    pub fn of(stage: Option<LoadStage>) -> LoadSegment {
        match stage {
            None | Some(LoadStage::Start) => Self::Start,
            Some(LoadStage::Read) => Self::Read,
            Some(LoadStage::Weights | LoadStage::Setup) => Self::Load,
            Some(LoadStage::Warm) => Self::Warm,
        }
    }

    /// Its word under the bar.
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::Read => "Read",
            Self::Load => "Load",
            Self::Warm => "Warm",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// How one segment of the stage bar is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SegmentFill {
    /// Passed: `ink`.
    Passed,
    /// The live one: `accent` filled to this share of the segment, or, with no recorded
    /// load to measure against (`None`), filled whole in `accent_soft`.
    Live(Option<f32>),
    /// Not reached: `border`.
    Ahead,
}

/// The load sequence of one model, as both apps draw it: the words, the four segments and
/// the memory parts that fill as the stages pass.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadView {
    pub model: String,
    /// "Loading bonsai-2.5-27b · about 9 s left" (`format::load_line`).
    pub words: String,
    pub segments: [(LoadSegment, SegmentFill); 4],
    /// The share of the whole load done, never past 0.9 before Ready; `None` without a
    /// record.
    pub progress: Option<f32>,
    pub eta_ms: Option<u64>,
    /// What the server's memory breakdown says the model takes, once it has said it.
    pub parts: Option<low_types::LoadParts>,
}

/// The load view of `model` at `stage`, `elapsed_secs` after the load started.
/// `progress` is the share of the whole load against the last recorded load; the live
/// segment's fill is that share over the four equal segments.
pub fn load_view(
    model: &str,
    stage: Option<LoadStage>,
    progress: Option<f32>,
    eta_ms: Option<u64>,
    elapsed_secs: f64,
    parts: Option<low_types::LoadParts>,
) -> LoadView {
    let live = LoadSegment::of(stage).index();
    let progress = progress
        .filter(|p| p.is_finite())
        .map(|p| p.clamp(0.0, 0.9));
    let n = LoadSegment::ALL.len() as f32;
    let segments = LoadSegment::ALL.map(|seg| {
        let i = seg.index();
        let fill = if i < live {
            SegmentFill::Passed
        } else if i == live {
            SegmentFill::Live(progress.map(|p| (p * n - i as f32).clamp(0.0, 1.0)))
        } else {
            SegmentFill::Ahead
        };
        (seg, fill)
    });
    LoadView {
        model: model.to_string(),
        words: format::load_line(model, stage, eta_ms, elapsed_secs),
        segments,
        progress,
        eta_ms,
        parts,
    }
}

impl LoadView {
    /// The view of a session's loading model (`AppState.loading`).
    pub fn of_session(l: &crate::state::Loading, elapsed_secs: f64) -> LoadView {
        load_view(&l.model, l.stage, l.progress, l.eta_ms, elapsed_secs, None)
    }

    /// The view of a local model in the model list, when it is loading.
    pub fn of_local(model: &str, state: &LocalState, elapsed_secs: f64) -> Option<LoadView> {
        match state {
            LocalState::Loading {
                stage,
                progress,
                eta_ms,
                parts,
                ..
            } => Some(load_view(
                model,
                *stage,
                *progress,
                *eta_ms,
                elapsed_secs,
                *parts,
            )),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn pull(spec: &str) -> JobSpec {
        JobSpec::Pull {
            spec: spec.into(),
            file: None,
        }
    }

    fn progress(done: u64, total: u64, note: &str) -> JobEvent {
        JobEvent::Progress {
            rate: None,
            done,
            total,
            note: note.into(),
        }
    }

    fn finished(ok: bool, message: &str, data: Option<serde_json::Value>) -> JobEvent {
        JobEvent::Finished {
            ok,
            message: message.into(),
            data,
        }
    }

    fn running(s: &mut ModelsState, spec: &JobSpec, id: u64) {
        s.starting(spec.clone());
        s.started(spec, JobId(id));
    }

    const GB: u64 = 1_000_000_000;

    #[test]
    fn each_download_state_follows_from_its_job_events() {
        let mut s = ModelsState::default();
        let spec = pull("granite-4.2-8b");
        running(&mut s, &spec, 2);
        let d = s.download(&spec).unwrap();
        assert_eq!(d.state, PullState::Downloading);
        assert_eq!(d.facts(), FINDING);
        assert_eq!(d.buttons(), [PullButton::Pause, PullButton::Cancel]);
        assert_eq!(d.fraction(), None);

        // The file is named; the size comes with the first progress, the rate a second on.
        s.job(
            JobId(2),
            &JobEvent::Log {
                line: "Q4_K_M.gguf · 3.4 GB · fits".into(),
            },
            1.0,
        );
        assert_eq!(
            s.download(&spec).unwrap().facts(),
            "Q4_K_M.gguf · 3.4 GB · fits"
        );
        let note = "granite-4.2-8b-Q4_K_M.gguf";
        s.job(JobId(2), &progress(GB, 3_400_000_000, note), 2.0);
        assert_eq!(s.download(&spec).unwrap().facts(), "1.0 of 3.4 GB");
        s.job(
            JobId(2),
            &progress(2_100_000_000, 3_400_000_000, note),
            2.0 + 1100.0 / 14.0,
        );
        let d = s.download(&spec).unwrap();
        assert_eq!(d.title(), note);
        assert_eq!(d.rate, Some(14_000_000));
        assert_eq!(d.facts(), "2.1 of 3.4 GB · 14 MB/s · about 1.5 min left");
        assert_eq!(d.percent(), 62);
        assert_eq!(d.short(), "62 % · 1.5 min");

        // Every byte in: the host checks the file.
        s.job(
            JobId(2),
            &progress(3_400_000_000, 3_400_000_000, note),
            100.0,
        );
        let d = s.download(&spec).unwrap();
        assert_eq!(d.state, PullState::Verifying);
        assert_eq!(d.facts(), "Checking SHA-256");
        assert!(d.buttons().is_empty());
        assert_eq!(d.fraction(), Some(1.0));

        let data = json!({"model": "local/granite-4.2-8b", "path": "/m/granite-4.2-8b-Q4_K_M.gguf",
                          "bytes": 3_400_000_000u64, "fetched": 3_400_000_000u64, "source": "x"});
        assert_eq!(
            s.job(
                JobId(2),
                &finished(true, "added local/granite-4.2-8b", Some(data)),
                101.0
            ),
            Some(PullEnd::Added)
        );
        let d = s.download(&spec).unwrap();
        assert_eq!(
            d.state,
            PullState::Finished {
                model: Some("local/granite-4.2-8b".into())
            }
        );
        assert_eq!(
            d.facts(),
            "Finished · 3.4 GB · added as local/granite-4.2-8b"
        );
        assert_eq!(d.buttons(), [PullButton::StartSession]);
    }

    #[test]
    fn pause_cancel_failure_and_restart() {
        let mut s = ModelsState::default();
        let spec = pull("gemma-4-e4b");
        running(&mut s, &spec, 3);
        s.job(
            JobId(3),
            &progress(1_200_000_000, 4_600_000_000, "g.gguf"),
            1.0,
        );
        assert_eq!(s.stop(&spec, false), Some(JobId(3)));
        assert!(s.download(&spec).unwrap().buttons().is_empty(), "stopping");
        assert_eq!(
            s.job(
                JobId(3),
                &finished(false, "paused; start the download again to resume", None),
                2.0
            ),
            Some(PullEnd::Stopped)
        );
        let d = s.download(&spec).unwrap();
        assert_eq!(d.state, PullState::Paused);
        assert_eq!(d.facts(), "Paused at 1.2 of 4.6 GB");
        assert_eq!(d.buttons(), [PullButton::Resume, PullButton::Cancel]);
        assert_eq!(s.stop(&spec, true), None, "a paused row has no job to stop");

        // Resuming starts the same spec again: a new job, the same row.
        running(&mut s, &spec, 4);
        assert_eq!(s.downloads.len(), 1);
        assert_eq!(s.download(&spec).unwrap().state, PullState::Downloading);
        s.job(
            JobId(4),
            &finished(false, "connection reset by peer", None),
            3.0,
        );
        let d = s.download(&spec).unwrap();
        assert_eq!(
            d.state,
            PullState::Failed("connection reset by peer".into())
        );
        assert_eq!(d.facts(), "connection reset by peer");
        assert_eq!(d.detail(), Some("The part already downloaded is kept."));
        assert_eq!(d.buttons(), [PullButton::Retry, PullButton::Remove]);
        assert_eq!(d.fraction(), Some(1_200_000_000.0 / 4_600_000_000.0));

        // Cancel on a running row: once it stops, the row goes away.
        running(&mut s, &spec, 5);
        assert_eq!(s.stop(&spec, true), Some(JobId(5)));
        s.job(
            JobId(5),
            &finished(false, "paused; start the download again to resume", None),
            4.0,
        );
        assert!(s.download(&spec).is_none());
    }

    #[test]
    fn unfinished_downloads_come_back_paused_or_failed() {
        let mut s = ModelsState::default();
        let spec = pull("ibm-granite/granite-4.2-8b-GGUF");
        let failed = pull("qwen3.5-4b");
        s.unfinished(&[
            UnfinishedJob {
                id: JobId(2),
                spec: spec.clone(),
                title: "ibm-granite/granite-4.2-8b-GGUF: granite-4.2-8b-Q4_K_M.gguf".into(),
                done: 104_857_600,
                total: 4_900_000_000,
                error: None,
                updated: 0,
            },
            UnfinishedJob {
                id: JobId(5),
                spec: failed.clone(),
                title: "Download qwen3.5-4b".into(),
                done: 0,
                total: 0,
                error: Some("no model repo".into()),
                updated: 0,
            },
        ]);
        let d = s.download(&spec).unwrap();
        assert_eq!(d.title(), "granite-4.2-8b-Q4_K_M.gguf");
        assert_eq!(d.state, PullState::Paused);
        assert_eq!(d.facts(), "Paused at 105 MB of 4.9 GB");
        let f = s.download(&failed).unwrap();
        assert_eq!(f.title(), "qwen3.5-4b");
        assert_eq!(f.state, PullState::Failed("no model repo".into()));
        // Read again: nothing doubles.
        s.unfinished(&[UnfinishedJob {
            id: JobId(2),
            spec: spec.clone(),
            title: String::new(),
            done: 2,
            total: 4_900_000_000,
            error: None,
            updated: 0,
        }]);
        assert_eq!(s.downloads.len(), 2);
        assert_eq!(s.forget(&spec), Some(JobId(2)));
        assert_eq!(s.downloads.len(), 1);
    }

    #[test]
    fn file_names_and_fits_are_worded_like_the_mockup() {
        assert_eq!(
            file_name("granite-4.2-3b-Q4_K_M.gguf, 18.4 MB/s").as_deref(),
            Some("granite-4.2-3b-Q4_K_M.gguf")
        );
        assert_eq!(
            file_name("m-00001-of-00002.gguf (1/2)").as_deref(),
            Some("m-00001-of-00002.gguf")
        );
        assert_eq!(file_name("finding the file"), None);
        let f = |fit, ctx, kv: Option<&str>| low_types::overview::RepoFile {
            label: "x.gguf".into(),
            size: 0,
            fit,
            ctx,
            kv: kv.map(Into::into),
        };
        assert_eq!(
            file_fit(&f(Fit::Fits, Some(65536), Some("q8_0"))),
            "Fits · 64K context · q8_0 KV"
        );
        assert_eq!(
            file_fit(&f(Fit::Tight, Some(32768), None)),
            "Tight · 32K context"
        );
        assert_eq!(file_fit(&f(Fit::NoFit, None, None)), "Too big");
        let files = RepoFiles {
            repo: "o/m".into(),
            files: vec![f(Fit::Fits, Some(65536), None)],
            recommended: Some(0),
            target_ctx: Some(65536),
        };
        assert_eq!(
            recommended_because(&files).as_deref(),
            Some("Recommended: the largest file that still runs with the full 64K context.")
        );
    }

    #[test]
    fn the_reducer_follows_every_pull_and_loads_once() {
        use crate::app::{AppAction, AppModel, Effect, JobPurpose, Outcome, UiAction};
        let mut m = AppModel::new(true);
        let ui = |m: &mut AppModel, a: ModelsAction| m.apply(AppAction::Ui(UiAction::Models(a)));
        // Opening loads the overview and the unfinished downloads, once.
        assert_eq!(
            ui(&mut m, ModelsAction::Open(ModelsTab::Running)),
            [Effect::LoadModels, Effect::LoadDownloads]
        );
        assert_eq!(m.models.tab, ModelsTab::Running);
        assert_eq!(m.route, crate::app::Route::Models(ModelsTab::Running));
        assert!(ui(&mut m, ModelsAction::Open(ModelsTab::Downloads)).is_empty());
        assert_eq!(m.models.tab, ModelsTab::Downloads);
        // The view switch moves the route along; the shell's own way in is the same.
        ui(&mut m, ModelsAction::Tab(ModelsTab::Catalog));
        assert_eq!(m.route, crate::app::Route::Models(ModelsTab::Catalog));
        m.apply(AppAction::Ui(UiAction::OpenModels(ModelsTab::Installed)));
        assert_eq!(m.models.tab, ModelsTab::Installed);
        assert_eq!(m.route, crate::app::Route::Models(ModelsTab::Installed));

        // A pull onboarding starts has a row too.
        m.apply(AppAction::Done(Outcome::JobStarted {
            id: JobId(9),
            purpose: JobPurpose::Download {
                model: "qwen3.5-4b".into(),
            },
        }));
        let spec = pull("qwen3.5-4b");
        assert_eq!(s_job(&m, &spec), Some(JobId(9)));
        // Starting it again from the manager while it runs does nothing.
        assert!(
            ui(
                &mut m,
                ModelsAction::Download {
                    spec: "qwen3.5-4b".into(),
                    file: None
                }
            )
            .is_empty()
        );

        // Run and Stop go out once each, however often they are pressed.
        assert_eq!(
            ui(&mut m, ModelsAction::Run("g".into())),
            [Effect::RunModel("g".into())]
        );
        assert!(ui(&mut m, ModelsAction::Run("g".into())).is_empty());
        assert_eq!(m.models.state_of("g"), ModelState::Loading);
        assert_eq!(
            ui(&mut m, ModelsAction::Stop("g".into())),
            [Effect::StopModel("g".into())]
        );
        assert!(ui(&mut m, ModelsAction::Stop("g".into())).is_empty());

        // A model file added while the overview is shown: the overview is read again.
        m.apply(AppAction::Done(Outcome::Models {
            overview: Err("no".into()),
            default_model: None,
            models_dir: String::new(),
        }));
        assert_eq!(m.models.error.as_deref(), Some("no"));
        assert!(
            !m.apply(AppAction::Done(Outcome::LocalAdded(Ok("q".into()))))
                .contains(&Effect::LoadModels)
        );
    }

    fn s_job(m: &crate::app::AppModel, spec: &JobSpec) -> Option<JobId> {
        m.models.download(spec).and_then(|d| d.job)
    }
    fn row(id: &str, group: &str, source: ModelRowSource) -> ModelRow {
        ModelRow {
            hint: None,
            id: id.into(),
            name: id.split_once('/').map_or(id, |(_, m)| m).into(),
            provider: id.split_once('/').map_or("", |(p, _)| p).into(),
            group: group.into(),
            source,
            state: None,
            fit: None,
            read_tps: None,
        }
    }

    fn rows() -> Vec<ModelRow> {
        vec![
            row(
                "local/granite-4.2-3b",
                "Local models",
                ModelRowSource::Local,
            ),
            row("local/bonsai-2-9b", "Local models", ModelRowSource::Local),
            row(
                "chatgpt/gpt-6.2-sol",
                "ChatGPT plan · ada@example.com",
                ModelRowSource::ChatgptPlan,
            ),
            row(
                "anthropic/claude-opus-5-5",
                "Anthropic",
                ModelRowSource::ApiKey,
            ),
        ]
    }

    fn server(m: &mut AppModel, model: &str, state: LocalState) -> Vec<Effect> {
        m.apply(crate::app::AppAction::Host(low_types::AppEvent::Server {
            model: model.into(),
            state,
        }))
    }

    #[test]
    fn the_models_to_choose_follow_the_host_and_its_servers() {
        let mut m = AppModel::new(true);
        assert_eq!(m.models.foot(), None, "nothing read yet");
        m.apply(crate::app::AppAction::Done(crate::app::Outcome::ModelRows(
            rows(),
        )));
        assert!(m.models.rows_read);
        let groups: Vec<(&str, usize)> = ModelsState::grouped(&m.models.rows)
            .into_iter()
            .map(|(g, r)| (g, r.len()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Local models", 2),
                ("ChatGPT plan · ada@example.com", 1),
                ("Anthropic", 1)
            ]
        );
        let foot = m.models.foot().unwrap();
        assert_eq!(foot.name, "granite-4.2-3b");
        assert_eq!(foot.line, FootLine::Stopped);
        assert_eq!(foot.stop, None);
        let local = m.models.row("local/bonsai-2-9b").unwrap().clone();
        assert_eq!(m.models.row_note(&local), Some("Stopped"));
        let cloud = m.models.row("anthropic/claude-opus-5-5").unwrap().clone();
        assert_eq!(m.models.row_note(&cloud), None);

        // bonsai loads, then runs: the foot shows it, with Stop.
        let fx = server(
            &mut m,
            "bonsai-2-9b",
            LocalState::Loading {
                stage: None,
                eta_ms: None,
                parts: None,
                progress: None,
                needed_mib: Some(5000),
                budget_mib: None,
            },
        );
        assert!(fx.is_empty());
        let foot = m.models.foot().unwrap();
        assert_eq!(
            (foot.name.as_str(), foot.line),
            ("bonsai-2-9b", FootLine::Loading)
        );
        assert_eq!(foot.stop.as_deref(), Some("bonsai-2-9b"));
        server(
            &mut m,
            "bonsai-2-9b",
            LocalState::Ready {
                port: 41232,
                ctx: 32768,
                owned: true,
            },
        );
        let local = m.models.row("local/bonsai-2-9b").unwrap().clone();
        assert_eq!(m.models.row_note(&local), Some("Ready"));
        assert_eq!(m.models.foot().unwrap().line, FootLine::Ready);

        // Stop: asked, then stopped.
        m.apply(crate::app::AppAction::Ui(crate::app::UiAction::Models(
            ModelsAction::Stop("bonsai-2-9b".into()),
        )));
        assert_eq!(m.models.foot().unwrap().stop, None, "stopping already");
        server(&mut m, "bonsai-2-9b", LocalState::Stopped);
        assert!(m.models.servers.is_empty());
        let foot = m.models.foot().unwrap();
        assert_eq!(
            (foot.name.as_str(), foot.line),
            ("granite-4.2-3b", FootLine::Stopped)
        );

        // A failed start says so until the next one.
        server(
            &mut m,
            "granite-4.2-3b",
            LocalState::Failed {
                message: "out of memory".into(),
            },
        );
        assert_eq!(m.models.foot().unwrap().line, FootLine::Failed);
        server(
            &mut m,
            "granite-4.2-3b",
            LocalState::Loading {
                stage: None,
                eta_ms: None,
                parts: None,
                progress: None,
                needed_mib: None,
                budget_mib: None,
            },
        );
        assert_eq!(m.models.foot().unwrap().line, FootLine::Loading);

        // A stopped model's fit, in the pickers.
        let mut fits = row("local/q", "Local models", ModelRowSource::Local);
        fits.fit = Some(Fit::Tight);
        assert_eq!(m.models.row_note(&fits), Some("Tight"));
        fits.fit = Some(Fit::Fits);
        assert_eq!(
            m.models.row_note(&fits),
            Some("Stopped"),
            "as the Mac app says it"
        );

        // ModelsChanged reads them again.
        let fx = m.apply(crate::app::AppAction::Host(
            low_types::AppEvent::ModelsChanged,
        ));
        assert_eq!(fx, [Effect::LoadModelRows]);
    }

    /// The overview of the bridge's models fixture: an 8 GB Apple M2 whose llama-server is
    /// `b6123`, with granite installed and running.
    fn bridge_overview() -> ModelsOverview {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/bridge/models.jsonl"
        );
        let text = std::fs::read_to_string(path).expect("the models fixture");
        text.lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v["msg"].get("result").cloned())
            .find(|r| r.get("machine").is_some())
            .map(|r| serde_json::from_value(r).expect("an overview"))
            .expect("an overview in the fixture")
    }

    #[test]
    fn the_machine_line_ends_with_the_servers_version_when_known() {
        let mut o = bridge_overview();
        assert_eq!(
            machine_line(&o),
            "8 GB memory · Apple M2 · 4.3 GB usable for models · llama.cpp b6123"
        );
        o.machine.server_version = None;
        assert_eq!(
            machine_line(&o),
            "8 GB memory · Apple M2 · 4.3 GB usable for models"
        );
        o.machine.server_version = Some("  ".into());
        assert_eq!(
            machine_line(&o),
            "8 GB memory · Apple M2 · 4.3 GB usable for models"
        );
    }

    /// The low-memory warning's sum and words (12.7): left of the memory available after
    /// the plan, below 1 GB, for a stopped model on unified memory or no GPU.
    #[test]
    fn a_plan_that_leaves_less_than_1_gb_says_so() {
        use low_types::overview::{Gpu, MemoryPlan};
        let mut o = bridge_overview();
        // The fixture's granite runs: no warning on it.
        let mut m = o.installed[0].clone();
        assert!(o.running.iter().any(|r| r.model == m.id));
        assert_eq!(leaves_little(&o, &m), None, "running");
        o.running.clear();
        let plan = |used: u64| MemoryPlan {
            weights_mib: used - 600,
            kv_mib: 400,
            compute_mib: 200,
            budget_mib: 4437,
            ctx: 32768,
            kv: "f16".into(),
        };
        // 8 GB unified, 3,000 MB available: a 2,386 MB plan leaves 614 MB.
        o.machine.ram_available_mb = 3000;
        m.plan = Some(plan(2386));
        assert_eq!(
            leaves_little(&o, &m).as_deref(),
            Some(
                "This model leaves 614 MB for everything else. LOW and other applications may \
                 become slow."
            )
        );
        // 1,024 MB left is enough; 1,023 is not.
        m.plan = Some(plan(1976));
        assert_eq!(leaves_little(&o, &m), None);
        m.plan = Some(plan(1977));
        assert!(leaves_little(&o, &m).unwrap().contains(" 1023 MB "));
        // More than is available: 0.
        m.plan = Some(plan(5000));
        assert!(
            leaves_little(&o, &m)
                .unwrap()
                .starts_with("This model leaves 0 MB for everything else.")
        );
        // No plan: nothing to sum.
        m.plan = None;
        assert_eq!(leaves_little(&o, &m), None);
        // No GPU: the model is in the same memory.
        m.plan = Some(plan(2386));
        o.machine.gpus.clear();
        assert!(leaves_little(&o, &m).is_some());
        // A GPU of its own: the model is not in the system's memory.
        o.machine.gpus.push(Gpu {
            name: "RTX".into(),
            backend: "cuda".into(),
            total_mb: 8192,
            free_mb: 8000,
            unified: false,
        });
        assert_eq!(leaves_little(&o, &m), None);
    }

    #[test]
    fn stop_asks_first_when_sessions_use_the_model() {
        assert_eq!(ModelsState::stop_question(0), None);
        assert_eq!(
            ModelsState::stop_question(2).as_deref(),
            Some(
                "2 sessions use this model. One that is answering stops; the others load it \
                 again on their next message."
            )
        );
        assert!(
            ModelsState::stop_question(1)
                .unwrap()
                .starts_with("1 session uses this model.")
        );
        assert_eq!(
            ModelsState::local_id("local/granite-4.2-3b"),
            "granite-4.2-3b"
        );
        let m = AppModel::new(true);
        assert!(ModelsState::sessions_using(&m, "granite-4.2-3b").is_empty());
    }

    fn queue_rig() -> (AppModel, SessionId, SessionId) {
        let mut m = AppModel::new(true);
        let a = SessionId("20261128-1010-m4d2qa".into());
        let b = SessionId("20261128-1012-x7p3vd".into());
        for (id, title) in [(&a, "Fix flaky parser test"), (&b, "Add a CSV export")] {
            m.open.push(OpenRow {
                id: id.clone(),
                project: low_types::ProjectId("p".into()),
                model: "local/granite-4.2-3b".into(),
                live: true,
                title: Some(title.into()),
            });
        }
        (m, a, b)
    }

    /// The inspector's Model tab of a session on a local model: the overview is read again
    /// when its server settles only while the tab shows, never otherwise (6.1.5, 12.7).
    #[test]
    fn a_server_event_reads_the_overview_only_while_the_model_tab_shows() {
        use crate::app::{AppAction, InspectorTab, Outcome, UiAction};
        let (mut m, a, b) = queue_rig();
        assert_eq!(m.route, Route::Workspace);
        m.active = Some(a.clone());
        let ready = || LocalState::Ready {
            port: 51234,
            ctx: 65_536,
            owned: true,
        };
        // The inspector shows Changes: nothing is read.
        m.apply(AppAction::Ui(UiAction::ShowInspector(InspectorTab::Review)));
        assert!(!model_tab_shows(&m, "granite-4.2-3b"));
        assert!(server(&mut m, "granite-4.2-3b", ready()).is_empty());
        // The Model tab shows: a server that settles reads the overview.
        m.apply(AppAction::Ui(UiAction::InspectorTab(InspectorTab::Model)));
        assert!(model_tab_shows(&m, "granite-4.2-3b"));
        assert_eq!(
            server(&mut m, "granite-4.2-3b", ready()),
            [Effect::LoadModels]
        );
        // Loading is no settled state; another model's server is not this tab's.
        let loading = LocalState::Loading {
            stage: None,
            eta_ms: None,
            parts: None,
            progress: None,
            needed_mib: None,
            budget_mib: None,
        };
        assert!(server(&mut m, "granite-4.2-3b", loading).is_empty());
        assert!(server(&mut m, "bonsai-2-9b", ready()).is_empty());
        assert_eq!(
            server(&mut m, "granite-4.2-3b", LocalState::Stopped),
            [Effect::LoadModels]
        );
        // While it is read, nothing more is asked.
        m.apply(AppAction::Ui(UiAction::Models(ModelsAction::Load)));
        assert!(server(&mut m, "granite-4.2-3b", ready()).is_empty());
        m.apply(AppAction::Done(Outcome::Models {
            overview: Ok(Box::new(bridge_overview())),
            default_model: None,
            models_dir: "~/models".into(),
        }));
        assert_eq!(
            server(&mut m, "granite-4.2-3b", ready()),
            [Effect::LoadModels]
        );
        // A session on a cloud model, or the pane closed: nothing.
        m.open[1].model = "anthropic/claude-opus-5-5".into();
        m.active = Some(b);
        assert!(server(&mut m, "granite-4.2-3b", ready()).is_empty());
        m.active = Some(a);
        m.apply(AppAction::Ui(UiAction::ToggleInspector));
        assert_eq!(m.inspector_shown(), None);
        assert!(server(&mut m, "granite-4.2-3b", ready()).is_empty());
    }

    /// The overview's running server and who else waits for it, for the Model tab.
    #[test]
    fn the_running_server_and_the_others_waiting_come_from_the_overview_and_queue() {
        let (mut m, a, b) = queue_rig();
        assert!(m.models.running_server("granite-4.2-3b").is_none());
        m.apply(crate::app::AppAction::Done(crate::app::Outcome::Models {
            overview: Ok(Box::new(bridge_overview())),
            default_model: None,
            models_dir: "~/models".into(),
        }));
        let r = m.models.running_server("local/granite-4.2-3b").unwrap();
        assert_eq!(r.port, 41231);
        assert!(m.models.running_server("bonsai-2-9b").is_none());
        m.models.queues.insert(
            "granite-4.2-3b".into(),
            ModelQueue {
                holder: Some(a.clone()),
                waiting: vec![b.clone()],
                cached: Some(a.clone()),
            },
        );
        assert_eq!(m.models.others_waiting_for("granite-4.2-3b", &a), 1);
        assert_eq!(m.models.others_waiting_for("local/granite-4.2-3b", &b), 0);
        assert_eq!(m.models.waiting_for("granite-4.2-3b"), 1);
    }

    fn meter(used: u32, secs: f32) -> ContextMeter {
        ContextMeter {
            window: 65_536,
            used,
            read_tps: if secs > 0.0 { used as f32 / secs } else { 0.0 },
            full_reread_secs: secs,
            ..Default::default()
        }
    }

    /// `tests/fixtures/bridge/queue.jsonl`, as the app hears it: the second session waits
    /// behind the first, then has the model, then nobody has; Bench measures and writes.
    #[test]
    fn the_queue_fixture_replays() {
        use crate::app::{AppAction, JobPurpose, Outcome, UiAction};
        use low_types::AppEvent;
        let (mut m, a, b) = queue_rig();
        let text = include_str!("../../../../tests/fixtures/bridge/queue.jsonl");
        let mut said = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let v: serde_json::Value = serde_json::from_str(line).unwrap();
            let msg = &v["msg"];
            match (v["dir"].as_str(), msg["method"].as_str()) {
                (Some("h2c"), Some("app.event")) => {
                    let e: AppEvent = serde_json::from_value(msg["params"].clone()).unwrap();
                    m.apply(AppAction::Host(e));
                    let note = queue_note(&m, &b).map(|n| {
                        format::status_line(n.activity(&meter(18_000, 150.0)), 0.0).spoken()
                    });
                    said.push(note);
                }
                (Some("c2h"), Some("jobs.start")) => {
                    let fx = m.apply(AppAction::Ui(UiAction::Models(ModelsAction::bench(
                        "local/granite-4.2-3b",
                    ))));
                    let spec = JobSpec::Bench {
                        model: "granite-4.2-3b".into(),
                    };
                    assert_eq!(
                        fx,
                        [Effect::StartJob {
                            spec: spec.clone(),
                            purpose: JobPurpose::Pull(spec.clone()),
                        }]
                    );
                    assert!(m.models.benching("granite-4.2-3b"));
                }
                (Some("h2c"), None) => {
                    let id = JobId(msg["result"]["job"]["id"].as_u64().unwrap());
                    let spec: JobSpec =
                        serde_json::from_value(msg["result"]["job"]["spec"].clone()).unwrap();
                    m.apply(AppAction::Done(Outcome::JobStarted {
                        id,
                        purpose: JobPurpose::Pull(spec),
                    }));
                }
                (Some("h2c"), Some("job.event")) => {
                    let p = &msg["params"];
                    let event = JobEvent::Finished {
                        ok: p["state"] == "done",
                        message: p["message"].as_str().unwrap_or("").into(),
                        data: Some(p["result"].clone()),
                    };
                    m.apply(AppAction::Host(AppEvent::Job {
                        id: JobId(p["id"].as_u64().unwrap()),
                        event,
                    }));
                }
                other => panic!("unexpected line {other:?}"),
            }
        }
        let behind = "Queued for granite-4.2-3b · behind \"Fix flaky parser test\" · will re-read 18K tok, about 2.5 min";
        assert_eq!(
            said,
            [
                Some(behind.to_string()),
                Some(behind.to_string()),
                // The first turn finished; the queue has not said so yet.
                Some(behind.to_string()),
                None,
                None,
                None,
            ]
        );
        let q = &m.models.queues["granite-4.2-3b"];
        assert_eq!(
            q,
            &ModelQueue {
                holder: None,
                waiting: vec![],
                cached: Some(b.clone()),
            }
        );
        assert_eq!(
            m.models.benches["granite-4.2-3b"],
            BenchState::Done {
                read_tps: 412.5,
                gen_tps: 38.2
            }
        );
        assert_eq!(
            m.models.speeds("local/granite-4.2-3b"),
            (Some(412.5), Some(38.2))
        );
        assert!(!m.models.benching("granite-4.2-3b"));
        let _ = a;
    }

    #[test]
    fn the_cache_note_prices_reading_the_conversation_again() {
        use crate::app::AppAction;
        use low_types::AppEvent;
        let (mut m, a, b) = queue_rig();
        let model = "granite-4.2-3b".to_string();
        // Nothing known of the model yet.
        assert_eq!(cache_note(&m, &a, &meter(18_000, 150.0)), None);
        m.apply(AppAction::Host(AppEvent::Queue {
            model: model.clone(),
            holder: Some(a.clone()),
            waiting: vec![],
        }));
        m.apply(AppAction::Host(AppEvent::Queue {
            model,
            holder: None,
            waiting: vec![],
        }));
        // a's prompt is in the cache; b would read its own again.
        assert_eq!(cache_note(&m, &a, &meter(18_000, 150.0)), None);
        assert_eq!(
            cache_note(&m, &b, &meter(18_000, 150.0)).as_deref(),
            Some("This session is not in the model's cache: about 2.5 min to re-read 18K tokens.")
        );
        assert_eq!(
            cache_note(&m, &b, &meter(18_000, 0.0)).as_deref(),
            Some("This session is not in the model's cache: it will re-read 18K tokens.")
        );
        assert_eq!(cache_note(&m, &b, &meter(0, 0.0)), None, "nothing to read");
    }

    #[test]
    fn a_lent_model_says_so_while_its_session_waits_for_approval() {
        use crate::app::AppAction;
        use low_types::AppEvent;
        let (mut m, a, b) = queue_rig();
        m.apply(AppAction::Host(AppEvent::Status {
            id: a.clone(),
            status: SessionStatus::NeedsApproval,
            detail: None,
        }));
        m.apply(AppAction::Host(AppEvent::Queue {
            model: "granite-4.2-3b".into(),
            holder: Some(b.clone()),
            waiting: vec![],
        }));
        let n = queue_note(&m, &a).unwrap();
        assert!(!n.queued);
        assert_eq!(
            format::status_line(n.activity(&meter(1_000, 5.0)), 3.0).spoken(),
            "Waiting for your approval · the model is serving another session"
        );
        assert_eq!(queue_note(&m, &b), None, "the holder is not queued");
    }

    #[test]
    fn a_bench_that_fails_says_why() {
        let mut s = ModelsState::default();
        let spec = JobSpec::Bench {
            model: "granite".into(),
        };
        running(&mut s, &spec, 4);
        assert!(s.download(&spec).is_none(), "a bench is not a download");
        assert_eq!(
            s.job(
                JobId(4),
                &finished(false, "the server answered 500", None),
                1.0
            ),
            Some(PullEnd::Failed("the server answered 500".into()))
        );
        assert_eq!(s.speeds("granite"), (None, None));
        s.start_failed(&spec, "no host".into());
        assert_eq!(s.benches["granite"], BenchState::Failed("no host".into()));
    }

    /// The stage bar of `tests/fixtures/ui/load-format.json`'s `segments` (the Mac app
    /// draws the same; LOW_BLESS=1 writes the outputs).
    #[test]
    fn the_stage_bar_is_the_fixture_s() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/ui/load-format.json");
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let bless = std::env::var_os("LOW_BLESS").is_some();
        let mut wrong = Vec::new();
        for c in doc["segments"].as_array_mut().unwrap() {
            let stage: Option<LoadStage> = serde_json::from_value(c["stage"].clone()).unwrap();
            let progress = c["progress"].as_f64().map(|p| p as f32);
            let v = load_view("m", stage, progress, None, 0.0, None);
            let got: Vec<serde_json::Value> = v
                .segments
                .iter()
                .map(|(seg, fill)| {
                    let fill = match fill {
                        SegmentFill::Passed => serde_json::json!("passed"),
                        SegmentFill::Ahead => serde_json::json!("ahead"),
                        SegmentFill::Live(None) => serde_json::json!("live"),
                        SegmentFill::Live(Some(f)) => {
                            serde_json::json!((f64::from(*f) * 100.0).round() / 100.0)
                        }
                    };
                    serde_json::json!([seg.label(), fill])
                })
                .collect();
            let got = serde_json::Value::from(got);
            if bless {
                c["bar"] = got;
            } else if c["bar"] != got {
                wrong.push(c["case"].to_string());
            }
        }
        if bless {
            std::fs::write(&path, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
        }
        assert!(wrong.is_empty(), "differ from load-format.json: {wrong:?}");
        assert_eq!(LoadSegment::of(Some(LoadStage::Setup)), LoadSegment::Load);
        assert_eq!(LoadSegment::of(None), LoadSegment::Start);
    }
}
