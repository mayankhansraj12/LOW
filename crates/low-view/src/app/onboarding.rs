//! First run (ui-spec.md 6.3): the welcome, where the model runs, the first project, and
//! the start.
//!
//! The state of the three pages and what their buttons may do, and the onboarding arms of
//! the reducer: [`reduce`] for what the user did, [`outcome`] for the answers of effects,
//! and [`job_event`] for the host's jobs (key checks, model lists and downloads). A
//! download's events map to the states of ui-spec.md 6.5 through [`Download::apply`].

use super::action::{ApiKey, Effect, Outcome};
use super::chatgpt::{self, SignInWait};
use super::model::{AppModel, Route, Starting};
use crate::format;
use low_types::{
    AccountInfo, JobEvent, JobId, JobSpec, KeyCheck, KeyCheckResult, Level, ModelList,
    PermissionMode, ProjectId, PulledModel, SignInResult,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The onboarding pages, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// What LOW is, and the privacy statement.
    Welcome,
    /// Where models run.
    Models,
    /// The first project folder.
    Project,
}

impl Step {
    pub const ALL: [Step; 3] = [Step::Welcome, Step::Models, Step::Project];

    pub const COUNT: u8 = 3;

    /// "step N of 3".
    pub fn number(self) -> u8 {
        match self {
            Self::Welcome => 1,
            Self::Models => 2,
            Self::Project => 3,
        }
    }

    /// Its label in the stepper.
    pub fn label(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome",
            Self::Models => "Model",
            Self::Project => "Project",
        }
    }

    fn back(self) -> Step {
        match self {
            Self::Welcome | Self::Models => Self::Welcome,
            Self::Project => Self::Models,
        }
    }
}

/// Where models run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// A model file on this computer, run by llama-server.
    #[default]
    Local,
    /// A ChatGPT plan (sign in) or a cloud API key.
    Cloud,
    /// An OpenAI-compatible server the user already runs (Ollama, LM Studio, llama-server).
    Server,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::Local, Source::Cloud, Source::Server];

    /// The radio card's title.
    pub fn title(self) -> &'static str {
        match self {
            Self::Local => "On this computer",
            Self::Cloud => "Cloud API key",
            Self::Server => "A server I already run",
        }
    }

    /// The radio card's line.
    pub fn about(self) -> &'static str {
        match self {
            Self::Local => "Private, free, slower",
            Self::Cloud => "ChatGPT plan, or an API key: Claude, OpenAI, OpenRouter, Venice",
            Self::Server => "Ollama, LM Studio, llama-server",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CloudProvider {
    /// A ChatGPT plan, through Sign in with ChatGPT: no key.
    #[default]
    ChatGpt,
    Anthropic,
    OpenAi,
    OpenRouter,
    Venice,
}

impl CloudProvider {
    pub const ALL: [CloudProvider; 5] = [
        Self::ChatGpt,
        Self::Anthropic,
        Self::OpenAi,
        Self::OpenRouter,
        Self::Venice,
    ];

    /// The provider id in config.toml and the credentials file.
    pub fn id(self) -> &'static str {
        match self {
            Self::ChatGpt => chatgpt::CHATGPT,
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::OpenRouter => "openrouter",
            Self::Venice => "venice",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::ChatGpt => "ChatGPT plan",
            Self::Anthropic => "Anthropic",
            Self::OpenAi => "OpenAI",
            Self::OpenRouter => "OpenRouter",
            Self::Venice => "Venice",
        }
    }

    /// What its models are, beside its name.
    pub fn about(self) -> &'static str {
        match self {
            Self::ChatGpt => "Sign in with your ChatGPT account; no API key",
            Self::Anthropic => "Claude models",
            Self::OpenAi => "GPT models",
            Self::OpenRouter => "Models from many vendors with one key",
            Self::Venice => "Private, open models with one key",
        }
    }

    /// Where to create a key (for the ChatGPT plan: where its usage is managed).
    pub fn key_url(self) -> &'static str {
        match self {
            Self::ChatGpt => low_types::CHATGPT_USAGE_URL,
            Self::Anthropic => "https://console.anthropic.com/settings/keys",
            Self::OpenAi => "https://platform.openai.com/api-keys",
            Self::OpenRouter => "https://openrouter.ai/settings/keys",
            Self::Venice => "https://venice.ai/settings/api",
        }
    }

    /// The user signs in instead of pasting a key.
    pub fn signs_in(self) -> bool {
        self == Self::ChatGpt
    }
}

/// The state of a "Test" (a key) or "Detect" (a server).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Check {
    #[default]
    Idle,
    Running,
    /// It answered. `verified` is true when a key passed its test; `note` says what went
    /// wrong after (the model list could not be read).
    Done {
        verified: bool,
        note: Option<String>,
    },
    Failed(String),
}

impl Check {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// A key that passed its test, or a server that answered.
    pub fn passed(&self) -> bool {
        matches!(self, Self::Done { verified: true, .. })
    }
}

/// What a background job of the host was started for, so its result reaches the page that
/// asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobPurpose {
    /// Check a cloud API key (it lists the models when the provider allows).
    KeyCheck(CloudProvider),
    /// The cloud provider's model list, when the key check gave none (and the ChatGPT
    /// plan's, after signing in).
    CloudModels(CloudProvider),
    /// Sign in to the ChatGPT plan in the browser.
    SignIn(CloudProvider),
    /// The models of a server the user runs, by the address typed.
    ServerModels { url: String },
    /// Download a catalog model or a Hugging Face repository.
    Download { model: String },
    /// A pull started from the model manager.
    Pull(JobSpec),
}

/// The fit planner's verdict on this computer, from the quick estimate (ui-spec.md 5.10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fit {
    /// Nothing is known of the memory, or there is no connection.
    #[default]
    Unknown,
    Fits,
    Tight,
    TooBig,
}

/// A catalog model, and how it would run here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suggestion {
    /// The catalog id, which a download takes.
    pub id: String,
    pub name: String,
    pub about: String,
    pub license: String,
    /// The smallest download, in GB.
    pub size_gb: f64,
    pub fit: Fit,
    /// The memory it needs by the quick estimate, in MiB.
    pub need_mib: u64,
    /// The context it would get, when known (from the model's header).
    pub ctx: Option<u32>,
    /// It is installed already, under this id.
    pub installed: Option<String>,
}

/// A local model in config.toml that is not one of the catalog's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Installed {
    pub id: String,
    /// Its file's name.
    pub file: String,
    pub bytes: u64,
    pub fit: Fit,
    pub ctx: Option<u32>,
}

/// This computer, llama-server, and the models it could run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalInfo {
    /// Local models already set up that are not catalog models.
    pub installed: Vec<Installed>,
    /// Path of llama-server, if found.
    pub server: Option<String>,
    /// Its version, e.g. `b6123`.
    pub server_version: Option<String>,
    /// The command that installs llama.cpp here.
    pub install_hint: String,
    /// The computer's memory, in MiB.
    pub memory_mib: Option<u64>,
    /// The chip models run on, e.g. "Apple M5".
    pub chip: Option<String>,
    /// The memory a model may use, in MiB (free GPU memory minus the headroom).
    pub budget_mib: u64,
    /// Every catalog model, smallest first: those that may fit, then those that do not.
    pub suggestions: Vec<Suggestion>,
    /// The one LOW would pick, as an index into `suggestions`.
    pub suggested: Option<usize>,
    /// Hugging Face answers, so models can be downloaded.
    pub online: bool,
}

impl LocalInfo {
    /// "This computer: 16 GB memory, Apple M5, about 10.6 GB usable for models".
    pub fn machine_line(&self) -> String {
        let mut parts = Vec::new();
        if let Some(m) = self.memory_mib {
            parts.push(format!("{} GB memory", (m + 512) / 1024));
        }
        if let Some(c) = self.chip.as_deref().filter(|c| !c.trim().is_empty()) {
            parts.push(c.trim().to_string());
        }
        parts.push(format!(
            "about {} usable for models",
            format::memory(self.budget_mib)
        ));
        format!("This computer: {}", parts.join(", "))
    }

    /// "llama.cpp found: version b6123" (the path is shown beside it).
    pub fn server_line(&self) -> Option<String> {
        self.server.as_ref()?;
        Some(match &self.server_version {
            Some(v) => format!("llama.cpp found: version {v}"),
            None => "llama.cpp found".to_string(),
        })
    }

    /// No catalog model fits (ui-spec.md 6.3, "Nothing fits").
    pub fn nothing_fits(&self) -> bool {
        !self.suggestions.is_empty() && self.suggestions.iter().all(|s| s.fit == Fit::TooBig)
    }

    /// "No suggested model fits in 3.1 GB. A cloud key or a server on another machine will
    /// work."
    pub fn nothing_fits_line(&self) -> String {
        format!(
            "No suggested model fits in {}. A cloud key or a server on another machine will work.",
            format::memory(self.budget_mib)
        )
    }

    /// Why a model that does not fit cannot be chosen: "Needs 14.6 GB; this computer has
    /// 10.6 GB for models."
    pub fn too_big_line(&self, s: &Suggestion) -> String {
        format!(
            "Needs {}; this computer has {} for models.",
            format::memory(s.need_mib),
            format::memory(self.budget_mib)
        )
    }

    pub fn suggestion(&self, id: &str) -> Option<&Suggestion> {
        self.suggestions.iter().find(|s| s.id == id)
    }

    /// The choice a fresh page starts with: a model set up already, else the suggested one.
    fn first_choice(&self) -> Option<LocalChoice> {
        if let Some(m) = self.installed.first() {
            return Some(LocalChoice::Installed(m.id.clone()));
        }
        let s = self.suggestions.get(self.suggested?)?;
        Some(match &s.installed {
            Some(id) => LocalChoice::Installed(id.clone()),
            None => LocalChoice::Catalog(s.id.clone()),
        })
    }
}

/// "64K context".
pub fn context_label(n_ctx: u32) -> String {
    if n_ctx >= 1024 {
        format!("{}K context", n_ctx / 1024)
    } else {
        format!("{n_ctx} context")
    }
}

/// When a folder was last used, from Unix seconds: "last used 2 days ago".
pub fn last_used(now: i64, then: i64) -> String {
    let s = (now - then).max(0);
    let (n, unit) = match s {
        s if s < 60 => return "last used just now".to_string(),
        s if s < 3600 => (s / 60, "minute"),
        s if s < 86_400 => (s / 3600, "hour"),
        s if s < 14 * 86_400 => (s / 86_400, "day"),
        s if s < 61 * 86_400 => (s / (7 * 86_400), "week"),
        s if s < 365 * 86_400 => (s / (30 * 86_400), "month"),
        s => (s / (365 * 86_400), "year"),
    };
    let plural = if n == 1 { "" } else { "s" };
    format!("last used {n} {unit}{plural} ago")
}

/// Why a download was stopped by the user, until the host says it has stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Pause,
    Cancel,
}

/// A download's state (ui-spec.md 6.5), as its job's events leave it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum DownloadState {
    /// Running, its size not known yet.
    #[default]
    Starting,
    /// Running, with a size.
    Downloading,
    /// Stopped by the user, resumable.
    Paused,
    /// Every byte is in; the file is checked and added.
    Verifying,
    /// Stopped by an error; the part downloaded is kept.
    Failed(String),
    /// Added to config.toml as this model (`local/<id>`).
    Finished { model: String },
}

/// How a download ended, for the reducer to act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Ended {
    /// Added as `local/<id>`.
    Finished(String),
    Paused,
    Failed(String),
    /// The user cancelled it: its row goes and its part is deleted.
    Cancelled,
}

/// The fill of a download's bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarTone {
    Accent,
    Muted,
    Error,
}

/// The glyph before a download's line of facts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineMark {
    Spinner,
    Error,
    Check,
}

/// The buttons of a download's row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadButton {
    Pause,
    Resume,
    Cancel,
    Retry,
    Remove,
}

impl DownloadButton {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pause => "Pause",
            Self::Resume => "Resume",
            Self::Cancel => "Cancel",
            Self::Retry => "Retry",
            Self::Remove => "Remove",
        }
    }
}

/// What a download's row shows (ui-spec.md 6.5).
#[derive(Clone, Debug, PartialEq)]
pub struct DownloadView {
    /// The filled fraction and its colour; `None` when there is no bar.
    pub bar: Option<(f32, BarTone)>,
    pub mark: Option<LineMark>,
    pub line: String,
    pub buttons: Vec<DownloadButton>,
    /// The buttons wait for the host to stop the job.
    pub stopping: bool,
    /// "You can continue while it downloads."
    pub keep_going: bool,
}

/// The line under a running download.
pub const KEEP_GOING: &str = "You can continue while it downloads.";

/// A model download.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Download {
    /// What the pull job was given: a catalog id or a Hugging Face repository.
    pub model: String,
    /// What to call it until the file's name is known.
    pub name: String,
    /// The host's job, once started.
    pub job: Option<JobId>,
    pub done: u64,
    pub total: u64,
    /// The file being fetched.
    pub note: String,
    pub state: DownloadState,
    /// Asked to stop; the job has not said so yet.
    pub stop: Option<Stop>,
    /// Bytes a second since `since`.
    pub rate: Option<f64>,
    /// The app clock and `done` at the first progress of this run.
    pub since: Option<(f64, u64)>,
}

/// How long progress is measured before a speed is shown, in seconds.
const RATE_AFTER: f64 = 1.0;

impl Download {
    pub fn new(model: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            name: name.into(),
            ..Default::default()
        }
    }

    /// The job runs (or is about to).
    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            DownloadState::Starting | DownloadState::Downloading | DownloadState::Verifying
        )
    }

    /// The file name, or the model's until it is known.
    pub fn file(&self) -> &str {
        if self.note.is_empty() {
            &self.name
        } else {
            &self.note
        }
    }

    /// The share done, when the size is known.
    pub fn fraction(&self) -> Option<f32> {
        (self.total > 0).then(|| (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32)
    }

    /// Start (again): a new run with no speed measured yet.
    fn restart(&mut self) {
        self.state = DownloadState::Starting;
        self.stop = None;
        self.job = None;
        self.rate = None;
        self.since = None;
    }

    /// One of the job's events at `now` on the app clock. Returns how the download ended,
    /// when it did.
    pub fn apply(&mut self, event: &JobEvent, now: f64) -> Option<Ended> {
        match event {
            JobEvent::Started { .. } | JobEvent::Log { .. } | JobEvent::OpenUrl { .. } => None,
            JobEvent::Progress {
                done, total, note, ..
            } => {
                self.done = *done;
                self.total = *total;
                if !note.is_empty() {
                    self.note = note.clone();
                }
                match self.since {
                    None => self.since = Some((now, *done)),
                    Some((t0, d0)) if now - t0 >= RATE_AFTER => {
                        self.rate = Some(done.saturating_sub(d0) as f64 / (now - t0));
                    }
                    Some(_) => {}
                }
                self.state = if *total == 0 {
                    DownloadState::Starting
                } else if done >= total {
                    DownloadState::Verifying
                } else {
                    DownloadState::Downloading
                };
                None
            }
            JobEvent::Finished { ok, message, data } => {
                let stop = self.stop.take();
                let pulled = data
                    .clone()
                    .and_then(|d| serde_json::from_value::<PulledModel>(d).ok());
                if let (true, Some(model)) = (*ok, pulled.as_ref().and_then(|p| p.model.clone())) {
                    let bytes = pulled.map_or(self.total, |p| p.bytes);
                    self.done = bytes;
                    self.total = bytes;
                    self.state = DownloadState::Finished {
                        model: model.clone(),
                    };
                    return Some(Ended::Finished(model));
                }
                // A job stopped by a pause or cancel says "paused" (or "cancelled" while it
                // was still choosing the file), also when something else stopped it; an
                // error that came first is still an error.
                let stopped = message.starts_with("paused") || message == "cancelled";
                match stop {
                    Some(Stop::Cancel) => Some(Ended::Cancelled),
                    _ if stopped => {
                        self.state = DownloadState::Paused;
                        Some(Ended::Paused)
                    }
                    _ => {
                        let reason = sentence(message);
                        self.state = DownloadState::Failed(reason.clone());
                        Some(Ended::Failed(reason))
                    }
                }
            }
        }
    }

    /// "2.1 of 3.4 GB · 14 MB/s · about 4 min left".
    pub fn facts(&self) -> String {
        let mut parts = vec![format::bytes_of(self.done, self.total)];
        if let Some(rate) = self.rate.filter(|r| *r >= 1.0) {
            parts.push(format::bytes_per_sec(rate as u64));
            let left = self.total.saturating_sub(self.done) as f64 / rate;
            parts.push(format!("about {} left", format::estimate(left)));
        }
        parts.join(" · ")
    }

    /// The bar, the line and the buttons of its state (ui-spec.md 6.5).
    pub fn view(&self) -> DownloadView {
        use DownloadButton as B;
        let frac = self.fraction().unwrap_or(0.0);
        let v = |bar, mark, line: String, buttons: Vec<DownloadButton>, keep_going| DownloadView {
            bar,
            mark,
            line,
            buttons,
            stopping: self.stop.is_some(),
            keep_going,
        };
        match &self.state {
            DownloadState::Starting => v(
                None,
                Some(LineMark::Spinner),
                "Downloading".into(),
                vec![B::Pause, B::Cancel],
                true,
            ),
            DownloadState::Downloading => v(
                Some((frac, BarTone::Accent)),
                None,
                self.facts(),
                vec![B::Pause, B::Cancel],
                true,
            ),
            DownloadState::Paused => {
                let at = if self.total > 0 {
                    format::bytes_of(self.done, self.total)
                } else {
                    format::bytes(self.done)
                };
                v(
                    Some((frac, BarTone::Muted)),
                    None,
                    format!("Paused at {at}"),
                    vec![B::Resume, B::Cancel],
                    false,
                )
            }
            DownloadState::Verifying => v(
                Some((1.0, BarTone::Accent)),
                Some(LineMark::Spinner),
                "Checking SHA-256".into(),
                Vec::new(),
                true,
            ),
            DownloadState::Failed(reason) => v(
                Some((frac, BarTone::Error)),
                Some(LineMark::Error),
                format!("{reason} The part already downloaded is kept."),
                vec![B::Retry, B::Remove],
                false,
            ),
            DownloadState::Finished { model } => v(
                None,
                Some(LineMark::Check),
                format!(
                    "Finished · {} · added as {model}",
                    format::bytes(self.total)
                ),
                Vec::new(),
                false,
            ),
        }
    }
}

/// An error message as a sentence: a capital first letter and a full stop.
fn sentence(message: &str) -> String {
    let m = message.trim();
    let mut out: String = match m.chars().next() {
        Some(c) => c.to_uppercase().chain(m.chars().skip(1)).collect(),
        None => "The download stopped".to_string(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CloudForm {
    pub provider: CloudProvider,
    pub key: ApiKey,
    /// Where a key already saved for this provider comes from, e.g. `$ANTHROPIC_API_KEY`.
    pub saved_key: Option<String>,
    /// "Use a different key" was pressed: the field shows although a key was found.
    pub replace_saved: bool,
    /// The model to choose first once the models are listed, when the provider has one.
    pub suggested: Option<String>,
    pub check: Check,
    /// The model list is being fetched after the key check (or the sign-in).
    pub listing: bool,
    pub models: Vec<String>,
    pub model: Option<String>,
    /// Models' display names by id, when the provider gives them (the ChatGPT plan's).
    pub names: BTreeMap<String, String>,
    /// The ChatGPT plan: who is signed in, as last read or as the sign-in left it.
    pub account: Option<AccountInfo>,
    /// A ChatGPT sign-in waits for the browser.
    pub signing_in: Option<SignInWait>,
    /// Why the last sign-in or the plan's model list failed, in the host's words.
    pub plan_error: Option<String>,
}

impl CloudForm {
    /// Signed in to the ChatGPT plan with plan use allowed.
    pub fn plan_ready(&self) -> bool {
        self.provider.signs_in() && self.account.as_ref().is_some_and(chatgpt::plan_ready)
    }

    /// Signed in, but plan use is not allowed: "Enable ChatGPT plan usage" asks again.
    pub fn plan_off(&self) -> bool {
        self.account
            .as_ref()
            .is_some_and(|a| a.state == low_types::SignInState::SignedIn && !a.plan_usage)
    }

    /// The line about the account once there is one: "Signed in as ada@example.com", that
    /// plan use is off, or that the sign-in expired.
    pub fn account_line(&self) -> Option<String> {
        use low_types::SignInState as S;
        let a = self
            .account
            .as_ref()
            .filter(|a| matches!(a.state, S::SignedIn | S::Expired))?;
        Some(chatgpt::status(a))
    }

    /// What a listed model is called: its display name, else its id.
    pub fn model_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.names.get(id).map_or(id, String::as_str)
    }

    /// The key found for the provider is the one to use: the field gives way to it.
    pub fn uses_saved(&self) -> bool {
        self.saved_key.is_some() && !self.replace_saved
    }

    pub fn has_key(&self) -> bool {
        !self.key.is_blank() || self.uses_saved()
    }

    /// "Using ANTHROPIC_API_KEY from your environment", or the key saved earlier.
    pub fn saved_line(&self) -> Option<String> {
        let s = self.saved_key.as_deref().filter(|_| self.uses_saved())?;
        Some(match s.strip_prefix('$') {
            Some(var) => format!("Using {var} from your environment"),
            None => format!("Using {s}"),
        })
    }

    /// The result beside "Test": "Key works · 14 models".
    pub fn passed_line(&self) -> String {
        if self.listing || self.models.is_empty() {
            "Key works".to_string()
        } else {
            format!("Key works · {}", models_count(self.models.len()))
        }
    }
}

fn models_count(n: usize) -> String {
    match n {
        1 => "1 model".to_string(),
        n => format!("{n} models"),
    }
}

/// The servers a preset chip stands for (ui-spec.md 6.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Ollama,
    LmStudio,
    LlamaServer,
    Custom,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Ollama,
        Preset::LmStudio,
        Preset::LlamaServer,
        Preset::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::LlamaServer => "llama-server",
            Self::Custom => "Custom",
        }
    }

    /// Its usual address, as the chip shows it.
    pub fn address(self) -> Option<&'static str> {
        match self {
            Self::Ollama => Some("127.0.0.1:11434"),
            Self::LmStudio => Some("127.0.0.1:1234"),
            Self::LlamaServer => Some("127.0.0.1:8080"),
            Self::Custom => None,
        }
    }

    /// The chip's text: "Ollama 127.0.0.1:11434".
    pub fn chip(self) -> String {
        match self.address() {
            Some(a) => format!("{} {a}", self.label()),
            None => self.label().to_string(),
        }
    }

    /// The address it fills in.
    pub fn url(self) -> Option<String> {
        self.address().map(|a| format!("http://{a}/v1"))
    }

    /// The preset whose address this is, else Custom.
    pub fn of(url: &str) -> Preset {
        let url = url.trim().trim_end_matches('/');
        Self::ALL
            .into_iter()
            .find(|p| p.url().as_deref() == Some(url))
            .unwrap_or(Preset::Custom)
    }
}

/// The default of "Context window", in tokens.
pub const DEFAULT_WINDOW: u32 = 32_768;

#[derive(Clone, Debug, PartialEq)]
pub struct ServerForm {
    /// The preset chip that is selected.
    pub preset: Preset,
    pub url: String,
    pub key: ApiKey,
    /// The provider id it is saved under, from the address (`ollama-server`, `lmstudio`,
    /// `llama`, else `server`).
    pub name: String,
    /// "Detect": running, answered (`Done`), or nothing answered (`Failed`).
    pub check: Check,
    /// The address that answered (with `/v1` when the server needed it).
    pub base_url: Option<String>,
    pub models: Vec<String>,
    pub model: Option<String>,
    /// The model's name, typed when the server lists none.
    pub typed: String,
    /// "Context window", in tokens, for when the server does not report it.
    pub window: u32,
}

impl Default for ServerForm {
    fn default() -> Self {
        let preset = Preset::default();
        let url = preset.url().unwrap_or_default();
        Self {
            preset,
            name: Self::name_for(&url),
            url,
            key: ApiKey::default(),
            check: Check::Idle,
            base_url: None,
            models: Vec::new(),
            model: None,
            typed: String::new(),
            window: DEFAULT_WINDOW,
        }
    }
}

/// Built-in provider ids a server cannot be saved under.
const RESERVED: [&str; 7] = [
    "local",
    "anthropic",
    "openai",
    "openrouter",
    "venice",
    "ollama",
    "claude",
];

impl ServerForm {
    /// A name for `[providers.<name>]`: letters, digits, `-` and `_`, not a built-in one.
    pub fn name_problem(&self) -> Option<&'static str> {
        let n = self.name.trim();
        if n.is_empty() {
            Some("give the server a short name")
        } else if !n
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            Some("use letters, digits, - and _ only")
        } else if RESERVED.contains(&n.to_ascii_lowercase().as_str()) {
            Some("that name is taken by a built-in provider")
        } else {
            None
        }
    }

    /// The port of an address.
    fn port(url: &str) -> Option<&str> {
        url.split("://")
            .nth(1)
            .unwrap_or(url)
            .split('/')
            .next()
            .and_then(|host| host.rsplit_once(':'))
            .map(|(_, p)| p)
    }

    /// A suggested name from the address: the usual ports of Ollama, LM Studio and
    /// llama-server.
    pub fn suggest_name(url: &str) -> Option<&'static str> {
        match Self::port(url) {
            Some("11434") => Some("ollama-server"),
            Some("1234") => Some("lmstudio"),
            Some("8080") => Some("llama"),
            _ => None,
        }
    }

    fn name_for(url: &str) -> String {
        Self::suggest_name(url).unwrap_or("server").to_string()
    }

    /// The kind of server at an address, by its usual port.
    fn kind(url: &str) -> Option<&'static str> {
        match Self::port(url) {
            Some("11434") => Some("Ollama"),
            Some("1234") => Some("LM Studio"),
            Some("8080") => Some("llama-server"),
            _ => None,
        }
    }

    /// It answered to "Detect".
    pub fn answered(&self) -> bool {
        matches!(self.check, Check::Done { .. }) && self.base_url.is_some()
    }

    /// The result beside "Detect": "Ollama · 4 models"; or why it gave none.
    pub fn result_line(&self) -> Option<String> {
        match &self.check {
            Check::Idle => None,
            Check::Running => Some("Detecting".into()),
            Check::Done { .. } if self.models.is_empty() => {
                Some("It answers, but lists no models: type the model's name".into())
            }
            Check::Done { .. } => {
                let n = models_count(self.models.len());
                Some(
                    match Self::kind(self.base_url.as_deref().unwrap_or(&self.url)) {
                        Some(kind) => format!("{kind} · {n}"),
                        None => n,
                    },
                )
            }
            Check::Failed(_) => Some("Nothing answers at this address".into()),
        }
    }

    /// The model to use: the one chosen from the list, or the one typed.
    pub fn chosen(&self) -> Option<String> {
        if self.models.is_empty() {
            let t = self.typed.trim();
            (!t.is_empty()).then(|| t.to_string())
        } else {
            self.model.clone()
        }
    }

    fn set_url(&mut self, url: String) {
        self.name = Self::name_for(&url);
        self.url = url;
        self.check = Check::Idle;
        self.base_url = None;
        self.models.clear();
        self.model = None;
    }
}

/// What the local path's list has chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalChoice {
    /// A model in config.toml, by id.
    Installed(String),
    /// A catalog model to download, by id.
    Catalog(String),
    /// "Other": the Hugging Face repository typed in its field.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LocalForm {
    /// `None` until this computer was looked at.
    pub info: Option<LocalInfo>,
    /// Looking at this computer, since then on the app clock (first time, or "Check again").
    pub probing: Option<f64>,
    pub choice: Option<LocalChoice>,
    /// The Hugging Face repository typed under "Other".
    pub repo: String,
    /// A model file is being registered.
    pub adding: bool,
    pub download: Option<Download>,
    /// "Continue" was pressed for the download: its model becomes the default when done.
    pub use_when_done: bool,
    /// "How to install" is open.
    pub install_open: bool,
    pub error: Option<String>,
}

impl LocalForm {
    /// What a download of the choice is given, and what to call it.
    fn choice_spec(&self) -> Option<(String, String)> {
        match self.choice.as_ref()? {
            LocalChoice::Catalog(id) => {
                let name = self
                    .info
                    .as_ref()
                    .and_then(|i| i.suggestion(id))
                    .map_or_else(|| id.clone(), |s| s.name.clone());
                Some((id.clone(), name))
            }
            LocalChoice::Other => {
                let r = self.repo.trim();
                (!r.is_empty()).then(|| (r.to_string(), r.to_string()))
            }
            LocalChoice::Installed(_) => None,
        }
    }

    fn online(&self) -> bool {
        self.info.as_ref().is_some_and(|i| i.online)
    }
}

/// The first session, kept until the download it needs finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FirstSession {
    Folder(PathBuf),
    Project(ProjectId),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectForm {
    /// A folder chosen in the dialog or dropped.
    pub path: Option<PathBuf>,
    /// Or a project LOW already knows.
    pub existing: Option<ProjectId>,
    /// Folders found from the terminal that are ticked.
    pub ticked: Vec<ProjectId>,
    /// "How much should LOW ask before acting?"
    pub mode: PermissionMode,
}

impl ProjectForm {
    /// "Start" can run: a folder is chosen or ticked.
    pub fn is_chosen(&self) -> bool {
        self.path.is_some() || self.existing.is_some() || !self.ticked.is_empty()
    }
}

/// The app banner after onboarding was skipped, and its button (ui-spec.md 6.3, 6.12).
pub const NO_MODEL: &str = "No model is set up.";
pub const SET_UP_MODEL: &str = "Set up a model";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Onboarding {
    pub source: Source,
    pub cloud: CloudForm,
    pub server: ServerForm,
    pub local: LocalForm,
    pub project: ProjectForm,
    /// The choice is being written to config.toml.
    pub saving: bool,
    pub error: Option<String>,
    /// "Start" was pressed while the model downloads: the first session opens once it is
    /// ready.
    pub first_session: Option<FirstSession>,
}

impl Onboarding {
    /// The model "Continue" saves now, as `provider/model`. A local model to download is
    /// saved when its download finishes.
    pub fn chosen_model(&self) -> Option<String> {
        match self.source {
            Source::Local => match &self.local.choice {
                Some(LocalChoice::Installed(id)) => Some(format!("local/{id}")),
                _ => None,
            },
            Source::Cloud if self.cloud.provider.signs_in() => self
                .cloud
                .model
                .as_ref()
                .filter(|_| self.cloud.plan_ready() && !self.cloud.listing)
                .map(|m| format!("{}/{m}", self.cloud.provider.id())),
            Source::Cloud => self
                .cloud
                .model
                .as_ref()
                .filter(|_| self.cloud.has_key() && self.cloud.check.passed())
                .map(|m| format!("{}/{m}", self.cloud.provider.id())),
            Source::Server => self
                .server
                .chosen()
                .filter(|_| self.server.name_problem().is_none() && self.server.answered())
                .map(|m| format!("{}/{m}", self.server.name.trim())),
        }
    }

    /// Why "Continue" is disabled, or `None` when it is enabled.
    pub fn continue_blocker(&self) -> Option<&'static str> {
        if self.saving {
            return Some("Saving");
        }
        match self.source {
            Source::Local => {
                let l = &self.local;
                let Some(info) = &l.info else {
                    return Some("Looking at this computer");
                };
                match &l.choice {
                    None => Some("Choose a model"),
                    Some(LocalChoice::Installed(_)) => None,
                    Some(c) => {
                        let spec = l.choice_spec();
                        let downloading = l
                            .download
                            .as_ref()
                            .filter(|d| d.is_active() || d.state == DownloadState::Paused);
                        match (spec, downloading) {
                            (None, _) if *c == LocalChoice::Other => {
                                Some("Type a repository or choose a file")
                            }
                            (None, _) => Some("Choose a model"),
                            (Some((spec, _)), Some(d)) if d.model == spec => None,
                            (Some(_), Some(d)) if d.is_active() => {
                                Some("Another model is downloading")
                            }
                            (Some(_), _) if !info.online => Some("No connection"),
                            (Some(_), _) => None,
                        }
                    }
                }
            }
            Source::Cloud if self.cloud.provider.signs_in() => {
                let c = &self.cloud;
                if c.signing_in.is_some() {
                    Some("Finish signing in in your browser")
                } else if c.plan_off() {
                    Some("Enable ChatGPT plan usage first")
                } else if !c.plan_ready() {
                    Some("Sign in first")
                } else if c.listing {
                    Some("Listing the models")
                } else {
                    self.chosen_model().is_none().then_some("Choose a model")
                }
            }
            Source::Cloud if !self.cloud.check.passed() => Some("Test the key first"),
            Source::Server if !self.server.answered() => Some("Detect the server first"),
            _ => self.chosen_model().is_none().then_some("Choose a model"),
        }
    }

    pub fn can_continue(&self) -> bool {
        self.continue_blocker().is_none()
    }

    /// "Start" is enabled once a folder is chosen or ticked.
    pub fn can_start(&self) -> bool {
        self.project.is_chosen()
    }

    /// The download that the first session waits for, as the session banner says it:
    /// "granite-4.2-8b is downloading (62 %). Your first message is sent when it is ready."
    pub fn download_banner(&self) -> Option<String> {
        let d = self.local.download.as_ref().filter(|d| d.is_active())?;
        if !self.local.use_when_done {
            return None;
        }
        Some(format!(
            "{} is downloading ({}). Your first message is sent when it is ready.",
            d.model,
            format::percent(d.done as f64, d.total as f64)
        ))
    }
}

/// What the user did on an onboarding page.
#[derive(Clone, Debug, PartialEq)]
pub enum OnboardingAction {
    /// "Get started" on the welcome page.
    Start,
    /// "Skip for now": straight to the workspace.
    Skip,
    Back,
    /// A step of the stepper that is done: back to it.
    GoTo(Step),
    /// Save the model choice and go on to the project folder.
    Continue,
    Source(Source),
    Provider(CloudProvider),
    Key(ApiKey),
    /// "Use a different key" instead of the one found.
    UseDifferentKey,
    TestKey,
    CloudModel(String),
    /// "Continue with ChatGPT": sign in in the browser. `consent` asks for the consent page
    /// again ("Enable ChatGPT plan usage"); `fresh` registers LOW again ("Register again").
    SignIn {
        consent: bool,
        fresh: bool,
    },
    /// Stop waiting for the browser.
    CancelSignIn,
    /// "Open the page again".
    OpenSignInAgain,
    Preset(Preset),
    ServerUrl(String),
    ServerKey(ApiKey),
    /// "Detect".
    TestServer,
    ServerModel(String),
    /// The model's name, typed when the server lists none.
    ServerTyped(String),
    /// "Context window", in tokens.
    ServerWindow(u32),
    /// A row of the local model list.
    Local(LocalChoice),
    /// The repository typed under "Other".
    Repo(String),
    /// Choose a `.gguf` file and register it.
    AddModelFile,
    /// Download the chosen model now (the row's "Download").
    Download,
    Pause,
    Resume,
    CancelDownload,
    Retry,
    RemoveDownload,
    /// Look at this computer and for llama.cpp again.
    CheckAgain,
    /// "How to install" opens or closes the instructions.
    HowToInstall,
    /// Copy the install command.
    CopyInstall,
    /// "Locate…": choose the llama-server program.
    LocateServer,
    PickFolder,
    /// A folder dropped on the project step.
    DropFolder(PathBuf),
    /// Tick or untick a folder found from the terminal.
    ChooseProject(ProjectId),
    Mode(PermissionMode),
    /// "Start": open the first session in the chosen folder.
    Finish,
}

// ---------------------------------------------------------------------------------------
// The reducer's onboarding arms

/// What the model page needs loaded for the current choice.
pub(super) fn models_page_effects(m: &mut AppModel) -> Vec<Effect> {
    let now = m.now;
    let o = &mut m.onboarding;
    match o.source {
        Source::Local if o.local.info.is_none() && o.local.probing.is_none() => {
            o.local.probing = Some(now);
            vec![Effect::LoadLocal]
        }
        Source::Cloud => vec![find(o.cloud.provider)],
        _ => Vec::new(),
    }
}

/// What a cloud provider needs read first: the key found for it, or who is signed in.
fn find(p: CloudProvider) -> Effect {
    if p.signs_in() {
        Effect::FindAccount(p)
    } else {
        Effect::FindKey(p)
    }
}

/// What the user did.
pub(super) fn reduce(m: &mut AppModel, a: OnboardingAction) -> Vec<Effect> {
    use OnboardingAction as A;
    let now = m.now;
    let o = &mut m.onboarding;
    match a {
        A::Start => {
            m.route = Route::Onboarding(Step::Models);
            models_page_effects(m)
        }
        A::Skip => {
            m.route = Route::Workspace;
            match m.active_row().cloned() {
                Some(row) => m.resume(&row.project, &row.id),
                None => Vec::new(),
            }
        }
        A::Back => {
            if let Route::Onboarding(step) = m.route {
                m.route = Route::Onboarding(step.back());
            }
            Vec::new()
        }
        A::GoTo(step) => match m.route {
            Route::Onboarding(at) if step.number() < at.number() => {
                m.route = Route::Onboarding(step);
                if step == Step::Models {
                    models_page_effects(m)
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        },
        A::Continue => continue_(m),
        A::Source(s) => {
            o.source = s;
            o.error = None;
            models_page_effects(m)
        }
        A::Provider(p) => {
            if o.cloud.provider == p {
                return Vec::new();
            }
            // A sign-in waiting for the browser stops: its result would have nowhere to go.
            let mut fx: Vec<Effect> = o
                .cloud
                .signing_in
                .as_ref()
                .and_then(|w| w.job)
                .map(Effect::CancelJob)
                .into_iter()
                .collect();
            o.cloud = CloudForm {
                provider: p,
                ..Default::default()
            };
            fx.push(find(p));
            fx
        }
        A::Key(k) => {
            let c = &mut o.cloud;
            c.key = k;
            c.check = Check::Idle;
            c.listing = false;
            c.models.clear();
            c.model = None;
            Vec::new()
        }
        A::UseDifferentKey => {
            let c = &mut o.cloud;
            c.replace_saved = true;
            c.check = Check::Idle;
            c.listing = false;
            c.models.clear();
            c.model = None;
            Vec::new()
        }
        A::TestKey => {
            let c = &mut o.cloud;
            if c.provider.signs_in() {
                return Vec::new();
            }
            if !c.has_key() {
                c.check = Check::Failed("Paste a key first.".into());
                return Vec::new();
            }
            c.check = Check::Running;
            c.listing = false;
            let key = (!c.uses_saved()).then(|| ApiKey::new(c.key.trimmed()));
            vec![Effect::CheckKey {
                provider: c.provider,
                key,
            }]
        }
        A::CloudModel(id) => {
            o.cloud.model = Some(id);
            Vec::new()
        }
        A::SignIn { consent, fresh } => {
            let c = &mut o.cloud;
            if !c.provider.signs_in() || c.signing_in.is_some() {
                return Vec::new();
            }
            c.plan_error = None;
            c.signing_in = Some(SignInWait::default());
            c.listing = false;
            c.models.clear();
            c.names.clear();
            c.model = None;
            vec![Effect::StartJob {
                spec: chatgpt::sign_in_spec(c.provider.id(), consent, fresh),
                purpose: JobPurpose::SignIn(c.provider),
            }]
        }
        A::CancelSignIn => {
            let Some(w) = o.cloud.signing_in.as_mut() else {
                return Vec::new();
            };
            if w.cancelling {
                return Vec::new();
            }
            w.cancelling = true;
            // Before the job is known to have started, it is cancelled once it is.
            w.job.map(Effect::CancelJob).into_iter().collect()
        }
        A::OpenSignInAgain => o
            .cloud
            .signing_in
            .as_ref()
            .filter(|w| !w.cancelling)
            .and_then(|w| w.url.clone())
            .map(Effect::OpenUrl)
            .into_iter()
            .collect(),
        A::Preset(p) => {
            let s = &mut o.server;
            s.preset = p;
            if let Some(url) = p.url() {
                s.set_url(url);
            }
            Vec::new()
        }
        A::ServerUrl(url) => {
            let s = &mut o.server;
            s.preset = Preset::of(&url);
            s.set_url(url);
            Vec::new()
        }
        A::ServerKey(k) => {
            o.server.key = k;
            Vec::new()
        }
        A::TestServer => {
            let url = o.server.url.trim().trim_end_matches('/').to_string();
            if url.is_empty() {
                o.server.check = Check::Failed("Type the server's address first.".into());
                return Vec::new();
            }
            o.server.check = Check::Running;
            o.server.url = url.clone();
            vec![Effect::StartJob {
                spec: JobSpec::ListModels {
                    provider: url.clone(),
                },
                purpose: JobPurpose::ServerModels { url },
            }]
        }
        A::ServerModel(id) => {
            o.server.model = Some(id);
            Vec::new()
        }
        A::ServerTyped(name) => {
            o.server.typed = name;
            Vec::new()
        }
        A::ServerWindow(n) => {
            o.server.window = n;
            Vec::new()
        }
        A::Local(choice) => {
            let l = &mut o.local;
            let choice = match (&choice, l.info.as_ref()) {
                (LocalChoice::Catalog(id), Some(info)) => match info.suggestion(id) {
                    Some(s) if s.fit == Fit::TooBig => return Vec::new(),
                    Some(Suggestion {
                        installed: Some(installed),
                        ..
                    }) => LocalChoice::Installed(installed.clone()),
                    _ => choice,
                },
                _ => choice,
            };
            l.choice = Some(choice);
            Vec::new()
        }
        A::Repo(text) => {
            o.local.repo = text;
            o.local.choice = Some(LocalChoice::Other);
            Vec::new()
        }
        A::AddModelFile => vec![Effect::PickModelFile],
        A::Download => match o.local.choice_spec() {
            Some((spec, name)) => start_download(m, spec, name),
            None => Vec::new(),
        },
        A::Pause => {
            let Some(d) = o.local.download.as_mut().filter(|d| d.is_active()) else {
                return Vec::new();
            };
            if d.stop.is_some() {
                return Vec::new();
            }
            d.stop = Some(Stop::Pause);
            d.job.map(Effect::CancelJob).into_iter().collect()
        }
        A::Resume | A::Retry => {
            let Some(d) =
                o.local.download.as_mut().filter(|d| {
                    matches!(d.state, DownloadState::Paused | DownloadState::Failed(_))
                })
            else {
                return Vec::new();
            };
            d.restart();
            o.local.error = None;
            vec![pull(d.model.clone())]
        }
        A::CancelDownload => {
            let l = &mut o.local;
            let Some(d) = l.download.as_mut() else {
                return Vec::new();
            };
            match d.job {
                Some(job) if d.is_active() => {
                    if d.stop != Some(Stop::Cancel) {
                        d.stop = Some(Stop::Cancel);
                        return vec![Effect::CancelJob(job)];
                    }
                    Vec::new()
                }
                job => {
                    let finished = matches!(d.state, DownloadState::Finished { .. });
                    l.download = None;
                    l.use_when_done = false;
                    match job {
                        Some(job) if !finished => vec![Effect::DiscardJob(job)],
                        _ => Vec::new(),
                    }
                }
            }
        }
        A::RemoveDownload => {
            let l = &mut o.local;
            match l.download.as_ref() {
                Some(d) if matches!(d.state, DownloadState::Failed(_)) => {
                    let job = d.job;
                    l.download = None;
                    l.use_when_done = false;
                    job.map(Effect::DiscardJob).into_iter().collect()
                }
                _ => Vec::new(),
            }
        }
        A::CheckAgain => {
            if o.local.probing.is_some() {
                return Vec::new();
            }
            o.local.probing = Some(now);
            o.local.error = None;
            vec![Effect::LoadLocal]
        }
        A::HowToInstall => {
            o.local.install_open = !o.local.install_open;
            Vec::new()
        }
        A::CopyInstall => {
            let Some(cmd) = o
                .local
                .info
                .as_ref()
                .map(|i| i.install_hint.clone())
                .filter(|c| !c.is_empty())
            else {
                return Vec::new();
            };
            m.toast(Level::Info, "Copied the install command");
            vec![Effect::Copy(cmd)]
        }
        A::LocateServer => vec![Effect::PickServerBinary],
        A::PickFolder => vec![Effect::PickFolder],
        A::DropFolder(path) => {
            o.project.path = Some(path);
            o.project.existing = None;
            Vec::new()
        }
        A::ChooseProject(id) => {
            let p = &mut o.project;
            if let Some(i) = p.ticked.iter().position(|t| *t == id) {
                p.ticked.remove(i);
            } else {
                p.ticked.push(id);
            }
            Vec::new()
        }
        A::Mode(mode) => {
            o.project.mode = mode;
            Vec::new()
        }
        A::Finish => finish(m),
    }
}

fn pull(spec: String) -> Effect {
    Effect::StartJob {
        spec: JobSpec::Pull {
            spec: spec.clone(),
            file: None,
        },
        purpose: JobPurpose::Download { model: spec },
    }
}

/// Download `spec`, unless that download runs already; one at a time.
fn start_download(m: &mut AppModel, spec: String, name: String) -> Vec<Effect> {
    let l = &mut m.onboarding.local;
    if l.download.as_ref().is_some_and(|d| d.is_active()) {
        return Vec::new();
    }
    if !l.online() {
        return Vec::new();
    }
    l.error = None;
    l.use_when_done = false;
    l.download = Some(Download::new(spec.clone(), name));
    vec![pull(spec)]
}

fn continue_(m: &mut AppModel) -> Vec<Effect> {
    let o = &mut m.onboarding;
    if !o.can_continue() {
        return Vec::new();
    }
    o.error = None;
    match o.source {
        Source::Local => {
            if let Some(model) = o.chosen_model() {
                o.saving = true;
                return vec![Effect::SetDefaultModel(model)];
            }
            // A model to download: it becomes the default once it is in.
            let Some((spec, name)) = o.local.choice_spec() else {
                return Vec::new();
            };
            let running = o
                .local
                .download
                .as_ref()
                .is_some_and(|d| d.model == spec && d.is_active());
            let fx = if running {
                Vec::new()
            } else if o
                .local
                .download
                .as_ref()
                .is_some_and(|d| d.model == spec && d.state == DownloadState::Paused)
            {
                reduce(m, OnboardingAction::Resume)
            } else {
                start_download(m, spec, name)
            };
            m.onboarding.local.use_when_done = true;
            m.route = Route::Onboarding(Step::Project);
            fx
        }
        Source::Cloud => {
            let Some(model) = o.chosen_model() else {
                return Vec::new();
            };
            o.saving = true;
            let mut fx = Vec::new();
            if !o.cloud.uses_saved() && !o.cloud.key.is_blank() {
                fx.push(Effect::StoreKey {
                    provider: o.cloud.provider.id().to_string(),
                    key: ApiKey::new(o.cloud.key.trimmed()),
                });
            }
            fx.push(Effect::SetDefaultModel(model));
            fx
        }
        Source::Server => {
            let (Some(model), Some(id)) = (o.chosen_model(), o.server.chosen()) else {
                return Vec::new();
            };
            o.saving = true;
            let s = &o.server;
            let name = s.name.trim().to_string();
            let mut fx = vec![Effect::AddProvider {
                name: name.clone(),
                base_url: s.base_url.clone().unwrap_or_default(),
                key: (!s.key.is_blank()).then(|| ApiKey::new(s.key.trimmed())),
            }];
            if s.window != DEFAULT_WINDOW {
                fx.push(Effect::SetModelWindow {
                    provider: name,
                    model: id,
                    tokens: s.window,
                });
            }
            fx.push(Effect::SetDefaultModel(model));
            fx
        }
    }
}

/// The project to open the first session in: the folder chosen, else the first one ticked.
fn first_session(m: &AppModel) -> Option<FirstSession> {
    let p = &m.onboarding.project;
    if let Some(path) = &p.path {
        return Some(FirstSession::Folder(path.clone()));
    }
    if let Some(id) = &p.existing {
        return Some(FirstSession::Project(id.clone()));
    }
    m.projects
        .iter()
        .find(|x| p.ticked.contains(&x.id))
        .map(|x| FirstSession::Project(x.id.clone()))
        .or_else(|| p.ticked.first().cloned().map(FirstSession::Project))
}

/// Open the first session, or add its folder when no model is set up.
fn open_first(m: &mut AppModel, first: FirstSession) -> Vec<Effect> {
    match (first, m.has_model) {
        (FirstSession::Folder(path), true) => super::reduce::add_folder_then_start(m, path),
        (FirstSession::Project(id), true) => super::reduce::new_session(m, id),
        (FirstSession::Folder(path), false) => vec![Effect::AddProject(path)],
        (FirstSession::Project(_), false) => Vec::new(),
    }
}

/// "Start": the permission mode, the first project and its session.
fn finish(m: &mut AppModel) -> Vec<Effect> {
    let Some(first) = first_session(m).filter(|_| m.onboarding.can_start()) else {
        return Vec::new();
    };
    m.route = Route::Workspace;
    let mut fx = vec![Effect::SetDefaultMode(m.onboarding.project.mode)];
    let l = &m.onboarding.local;
    let waits =
        !m.has_model && l.use_when_done && l.download.as_ref().is_some_and(|d| d.is_active());
    if waits {
        // The model is still downloading: the session opens when it is ready.
        m.starting = Some(match &first {
            FirstSession::Folder(path) => Starting::Folder(path.clone()),
            FirstSession::Project(id) => Starting::Project(id.clone()),
        });
        m.onboarding.first_session = Some(first);
    } else {
        fx.extend(open_first(m, first));
    }
    fx
}

/// The first session can wait no longer (its download stopped): add its folder and show
/// the workspace without it.
fn give_up_first(m: &mut AppModel) -> Vec<Effect> {
    let Some(first) = m.onboarding.first_session.take() else {
        return Vec::new();
    };
    // No session opens for it: the message typed meanwhile goes nowhere.
    m.first_message = None;
    let ours = match (&first, &m.starting) {
        (FirstSession::Folder(a), Some(Starting::Folder(b))) => a == b,
        (FirstSession::Project(a), Some(Starting::Project(b))) => a == b,
        _ => false,
    };
    if ours {
        m.starting = None;
    }
    match first {
        FirstSession::Folder(path) => vec![Effect::AddProject(path)],
        FirstSession::Project(_) => Vec::new(),
    }
}

/// A job that could not be started, settled like one that failed.
pub(super) fn job_failed(m: &mut AppModel, purpose: JobPurpose, error: String) -> Vec<Effect> {
    let event = JobEvent::Finished {
        ok: false,
        message: error,
        data: None,
    };
    finished(m, None, purpose, event)
}

/// An event of a job started from onboarding.
pub(super) fn job_event(
    m: &mut AppModel,
    id: JobId,
    purpose: JobPurpose,
    event: JobEvent,
) -> Vec<Effect> {
    match (&purpose, &event) {
        (JobPurpose::Download { .. }, _) => download_event(m, id, &event),
        (JobPurpose::SignIn(p), JobEvent::OpenUrl { url }) => {
            let c = &mut m.onboarding.cloud;
            match c
                .signing_in
                .as_mut()
                .filter(|w| c.provider == *p && w.job == Some(id))
            {
                Some(w) => w.open(url).map(Effect::OpenUrl).into_iter().collect(),
                None => Vec::new(),
            }
        }
        (_, JobEvent::Finished { .. }) => finished(m, Some(id), purpose, event),
        _ => Vec::new(),
    }
}

/// The host started a job onboarding asked for: a sign-in learns its job, and one
/// cancelled before that is cancelled now.
pub(super) fn started(m: &mut AppModel, id: JobId, purpose: &JobPurpose) -> Vec<Effect> {
    let c = &mut m.onboarding.cloud;
    match (purpose, c.signing_in.as_mut()) {
        (JobPurpose::SignIn(p), Some(w)) if c.provider == *p && w.job.is_none() => {
            w.job = Some(id);
            if w.cancelling {
                vec![Effect::CancelJob(id)]
            } else {
                Vec::new()
            }
        }
        _ => Vec::new(),
    }
}

/// The ChatGPT plan's models, listed by the host.
fn list_plan(c: &mut CloudForm) -> Vec<Effect> {
    c.listing = true;
    c.plan_error = None;
    vec![Effect::StartJob {
        spec: JobSpec::ListModels {
            provider: c.provider.id().to_string(),
        },
        purpose: JobPurpose::CloudModels(c.provider),
    }]
}

fn download_event(m: &mut AppModel, id: JobId, event: &JobEvent) -> Vec<Effect> {
    let now = m.now;
    let l = &mut m.onboarding.local;
    let Some(d) = l.download.as_mut().filter(|d| d.job == Some(id)) else {
        return Vec::new();
    };
    match d.apply(event, now) {
        None => Vec::new(),
        Some(Ended::Finished(model)) => {
            let id = model.strip_prefix("local/").unwrap_or(&model).to_string();
            let spec = d.model.clone();
            let info = l.info.get_or_insert_with(Default::default);
            let from_catalog = match info.suggestions.iter_mut().find(|s| s.id == spec) {
                Some(s) => {
                    s.installed = Some(id.clone());
                    true
                }
                None => false,
            };
            if !from_catalog && !info.installed.iter().any(|m| m.id == id) {
                info.installed.push(Installed {
                    id: id.clone(),
                    file: d.note.clone(),
                    bytes: d.total,
                    ..Default::default()
                });
            }
            let chose_it = match &l.choice {
                Some(LocalChoice::Catalog(c)) => *c == spec,
                Some(LocalChoice::Other) => l.repo.trim() == spec,
                _ => false,
            };
            if chose_it {
                l.choice = Some(LocalChoice::Installed(id));
            }
            l.error = None;
            if std::mem::take(&mut l.use_when_done) {
                vec![Effect::SetDefaultModel(model)]
            } else {
                Vec::new()
            }
        }
        Some(Ended::Paused) => give_up_first(m),
        Some(Ended::Failed(reason)) => {
            m.toast(Level::Error, format!("The download failed. {reason}"));
            give_up_first(m)
        }
        Some(Ended::Cancelled) => {
            l.download = None;
            l.use_when_done = false;
            let mut fx = vec![Effect::DiscardJob(id)];
            fx.extend(give_up_first(m));
            fx
        }
    }
}

/// "OpenAI rejected the key".
fn rejected(p: CloudProvider) -> String {
    format!("{} rejected the key", p.name())
}

/// A finished job's result: what the page that started it shows. `id` is `None` for a job
/// that could not be started.
fn finished(
    m: &mut AppModel,
    id: Option<JobId>,
    purpose: JobPurpose,
    event: JobEvent,
) -> Vec<Effect> {
    let JobEvent::Finished { ok, message, data } = event else {
        return Vec::new();
    };
    let o = &mut m.onboarding;
    match purpose {
        JobPurpose::SignIn(p) => {
            let c = &mut o.cloud;
            let ours = c.provider == p
                && c.signing_in
                    .as_ref()
                    .is_some_and(|w| id.is_none() || w.job == id);
            if !ours {
                return Vec::new();
            }
            let wait = c.signing_in.take().unwrap_or_default();
            let result = data
                .filter(|_| ok)
                .and_then(|d| serde_json::from_value::<SignInResult>(d).ok());
            let Some(r) = result else {
                // Cancelled here or by the host: back to the button, with nothing to say.
                if !wait.cancelling && !chatgpt::is_cancelled(&message) {
                    c.plan_error = Some(message);
                }
                return Vec::new();
            };
            let ready = chatgpt::plan_ready(&r.account);
            c.account = Some(r.account);
            if r.first_time && ready {
                m.plan_welcome = true;
            }
            if ready {
                list_plan(&mut m.onboarding.cloud)
            } else {
                Vec::new()
            }
        }
        JobPurpose::KeyCheck(p) => {
            let c = &mut o.cloud;
            if c.provider != p || !c.check.is_running() {
                return Vec::new();
            }
            let result = data.and_then(|d| serde_json::from_value::<KeyCheckResult>(d).ok());
            let Some(r) = result else {
                c.check = Check::Failed(sentence(&message));
                return Vec::new();
            };
            match r.check {
                KeyCheck::Rejected => {
                    c.check = Check::Failed(rejected(p));
                    return Vec::new();
                }
                // Not checked (offline, or another answer): it has not passed its test.
                KeyCheck::Unknown => {
                    c.check = Check::Failed(sentence(&message));
                    return Vec::new();
                }
                KeyCheck::Works => {
                    c.check = Check::Done {
                        verified: true,
                        note: None,
                    }
                }
            }
            if r.models.is_empty() {
                // OpenRouter checks the key without listing models. Ask for the list.
                c.listing = true;
                return vec![Effect::StartJob {
                    spec: JobSpec::ListModels {
                        provider: p.id().to_string(),
                    },
                    purpose: JobPurpose::CloudModels(p),
                }];
            }
            let suggested = c
                .suggested
                .as_ref()
                .and_then(|s| r.models.iter().position(|m| m == s));
            c.model = suggested.or(Some(0)).and_then(|i| r.models.get(i).cloned());
            c.models = r.models;
            Vec::new()
        }
        JobPurpose::CloudModels(p) => {
            let c = &mut o.cloud;
            if c.provider != p || !c.listing {
                return Vec::new();
            }
            c.listing = false;
            match data.and_then(|d| serde_json::from_value::<ModelList>(d).ok()) {
                Some(list) => {
                    c.names = list
                        .models
                        .iter()
                        .filter_map(|m| Some((m.id.clone(), m.name.clone()?)))
                        .collect();
                    let ids: Vec<String> = list.models.into_iter().map(|m| m.id).collect();
                    c.model = list.default.or(Some(0)).and_then(|i| ids.get(i).cloned());
                    c.models = ids;
                }
                // The plan's list says why in the host's words (an expired sign-in, a plan
                // that cannot be used here).
                None if p.signs_in() => c.plan_error = Some(sentence(&message)),
                None => {
                    let note = format!("Could not list the models ({message}).");
                    c.check = match &c.check {
                        Check::Done { verified, .. } => Check::Done {
                            verified: *verified,
                            note: Some(note),
                        },
                        _ => Check::Failed(note),
                    };
                }
            }
            Vec::new()
        }
        JobPurpose::ServerModels { url } => {
            let s = &mut o.server;
            if s.url != url || !s.check.is_running() {
                return Vec::new();
            }
            match data.and_then(|d| serde_json::from_value::<ModelList>(d).ok()) {
                Some(list) => {
                    let ids: Vec<String> = list.models.into_iter().map(|m| m.id).collect();
                    s.check = Check::Done {
                        verified: true,
                        note: None,
                    };
                    s.base_url = Some(list.base_url.unwrap_or(url));
                    s.model = ids.first().cloned();
                    s.models = ids;
                }
                None => {
                    s.check = Check::Failed(message);
                    s.base_url = None;
                    s.models.clear();
                    s.model = None;
                }
            }
            Vec::new()
        }
        // A pull of the model manager: its row followed the job; one that could not be
        // started fails there.
        JobPurpose::Pull(spec) => {
            if id.is_none() {
                m.models.start_failed(&spec, message);
            }
            Vec::new()
        }
        JobPurpose::Download { model } => {
            // A download that could not be started.
            let l = &mut o.local;
            match l.download.as_mut() {
                Some(d) if d.model == model && (id.is_none() || d.job == id) => {
                    d.state = DownloadState::Failed(sentence(&message));
                }
                _ => {}
            }
            Vec::new()
        }
    }
}

/// The answers of onboarding's effects.
pub(super) fn outcome(m: &mut AppModel, o: Outcome) -> Vec<Effect> {
    let now = m.now;
    match o {
        Outcome::Local(info) => {
            let l = &mut m.onboarding.local;
            l.probing = None;
            let keep = match &l.choice {
                Some(LocalChoice::Installed(id)) => {
                    info.installed.iter().any(|x| x.id == *id)
                        || info
                            .suggestions
                            .iter()
                            .any(|s| s.installed.as_deref() == Some(id))
                }
                Some(LocalChoice::Catalog(id)) => info
                    .suggestion(id)
                    .is_some_and(|s| s.fit != Fit::TooBig && s.installed.is_none()),
                Some(LocalChoice::Other) => true,
                None => false,
            };
            if !keep {
                l.choice = info.first_choice();
            }
            l.info = Some(info);
            Vec::new()
        }
        Outcome::AccountFound { provider, account } => {
            let c = &mut m.onboarding.cloud;
            if c.provider != provider || c.signing_in.is_some() {
                return Vec::new();
            }
            c.account = account;
            if c.plan_ready() && c.models.is_empty() && !c.listing {
                return list_plan(c);
            }
            Vec::new()
        }
        Outcome::KeyFound {
            provider,
            source,
            suggested,
        } => {
            let c = &mut m.onboarding.cloud;
            if c.provider == provider {
                c.saved_key = source;
                c.suggested = suggested;
            }
            Vec::new()
        }
        Outcome::LocalAdded(result) => {
            let l = &mut m.onboarding.local;
            l.adding = false;
            match result {
                Ok(id) => {
                    l.choice = Some(LocalChoice::Installed(id.clone()));
                    l.error = None;
                    let info = l.info.get_or_insert_with(Default::default);
                    if !info.installed.iter().any(|x| x.id == id) {
                        info.installed.push(Installed {
                            id,
                            ..Default::default()
                        });
                    }
                    // Look again, for the file's size and how it fits.
                    if l.probing.is_none() {
                        l.probing = Some(now);
                        return vec![Effect::LoadLocal];
                    }
                    Vec::new()
                }
                Err(e) => {
                    l.error = Some(e);
                    Vec::new()
                }
            }
        }
        Outcome::DefaultModelSet(result) => {
            let o = &mut m.onboarding;
            let asked = std::mem::take(&mut o.saving);
            match result {
                Ok(model) => {
                    m.has_model = true;
                    if asked && o.error.is_none() && m.route == Route::Onboarding(Step::Models) {
                        m.route = Route::Onboarding(Step::Project);
                    } else if m.route == Route::Workspace {
                        m.toast(Level::Info, format!("Default model: {model}"));
                    }
                    match m.onboarding.first_session.take() {
                        Some(first) => open_first(m, first),
                        None => Vec::new(),
                    }
                }
                Err(e) => {
                    o.error = Some(e);
                    give_up_first(m)
                }
            }
        }
        Outcome::ServerBinaryPicked(Some(path)) => vec![Effect::SetServerBinary(path)],
        Outcome::ServerBinaryPicked(None) => Vec::new(),
        Outcome::ServerBinarySet(Ok(())) => {
            // "Locate…" in the model manager: it reads this computer again.
            let models = if matches!(m.route, Route::Models(_)) {
                super::reduce::reduce(
                    m,
                    super::action::AppAction::Ui(super::action::UiAction::Models(
                        super::models::ModelsAction::Load,
                    )),
                )
            } else {
                Vec::new()
            };
            let l = &mut m.onboarding.local;
            l.error = None;
            if l.probing.is_some() {
                return models;
            }
            l.probing = Some(now);
            let mut fx = vec![Effect::LoadLocal];
            fx.extend(models);
            fx
        }
        Outcome::ServerBinarySet(Err(e)) => {
            m.onboarding.local.error = Some(e);
            Vec::new()
        }
        Outcome::DefaultModeSet(Ok(())) => Vec::new(),
        Outcome::DefaultModeSet(Err(e)) => {
            m.toast(
                Level::Error,
                format!("Could not save how much LOW asks: {e}"),
            );
            Vec::new()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppAction, UiAction, reduce as app_reduce};
    use low_types::{AppEvent, ListedModel, OpenSession, Project};
    use serde_json::json;

    fn ob(m: &mut AppModel, a: OnboardingAction) -> Vec<Effect> {
        app_reduce(m, AppAction::Ui(UiAction::Onboarding(a)))
    }
    fn done(m: &mut AppModel, o: Outcome) -> Vec<Effect> {
        app_reduce(m, AppAction::Done(o))
    }
    fn tick(m: &mut AppModel, now: f64) {
        app_reduce(m, AppAction::Tick { now });
    }
    fn job(m: &mut AppModel, id: u64, event: JobEvent) -> Vec<Effect> {
        app_reduce(
            m,
            AppAction::Host(AppEvent::Job {
                id: JobId(id),
                event,
            }),
        )
    }
    fn started(m: &mut AppModel, id: u64, purpose: JobPurpose) -> Vec<Effect> {
        done(
            m,
            Outcome::JobStarted {
                id: JobId(id),
                purpose,
            },
        )
    }
    fn finished(ok: bool, message: &str, data: serde_json::Value) -> JobEvent {
        JobEvent::Finished {
            ok,
            message: message.into(),
            data: (!data.is_null()).then_some(data),
        }
    }
    fn progress(done: u64, total: u64) -> JobEvent {
        JobEvent::Progress {
            rate: None,
            done,
            total,
            note: "granite-4.2-8b-Q4_K_M.gguf".into(),
        }
    }
    fn listed(base_url: Option<&str>, ids: &[&str]) -> serde_json::Value {
        serde_json::to_value(ModelList {
            provider: "x".into(),
            base_url: base_url.map(str::to_string),
            models: ids
                .iter()
                .map(|id| ListedModel {
                    id: id.to_string(),
                    name: None,
                    detail: None,
                })
                .collect(),
            default: None,
        })
        .unwrap()
    }
    fn pulled(model: &str, bytes: u64) -> serde_json::Value {
        json!({"model": model, "path": "/models/m.gguf", "bytes": bytes, "fetched": bytes,
               "source": "https://huggingface.co/x"})
    }
    fn works(provider: &str, models: &[&str]) -> serde_json::Value {
        json!({"provider": provider, "check": "works", "models": models})
    }
    fn project(id: &str) -> Project {
        Project {
            scratch: false,
            broad: None,
            id: ProjectId(id.into()),
            path: PathBuf::from(format!("/work/{id}")),
            name: id.into(),
            last_opened: 0,
            pinned: false,
            trusted: false,
            trust_pending: false,
            missing: false,
        }
    }
    const GB: u64 = 1_000_000_000;
    const PAUSED: &str = "paused; start the download again to resume";

    /// What `low_app::setup` reports for a computer with about 10.6 GB for models.
    fn info(online: bool) -> LocalInfo {
        let s = |id: &str, gb: f64, fit: Fit| Suggestion {
            id: id.into(),
            name: id.to_uppercase(),
            about: "dense".into(),
            license: "Apache-2.0".into(),
            size_gb: gb,
            fit,
            need_mib: (gb * 1000.0) as u64 + 1536,
            ctx: None,
            installed: None,
        };
        LocalInfo {
            server: Some("/usr/bin/llama-server".into()),
            install_hint: "brew install llama.cpp".into(),
            memory_mib: Some(16_384),
            chip: Some("Apple M5".into()),
            budget_mib: 10_854,
            suggestions: vec![
                s("qwen3.5-4b", 3.0, Fit::Fits),
                s("granite-4.2-8b", 3.4, Fit::Fits),
                s("gemma-4-26b", 14.6, Fit::TooBig),
            ],
            suggested: Some(1),
            online,
            ..Default::default()
        }
    }

    fn on_models(source: Source) -> AppModel {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(source));
        m
    }

    /// The cloud path with Anthropic chosen (the ChatGPT plan comes first).
    fn on_anthropic() -> AppModel {
        let mut m = on_models(Source::Cloud);
        ob(&mut m, OnboardingAction::Provider(CloudProvider::Anthropic));
        m
    }

    #[test]
    fn server_names_are_checked_and_suggested() {
        let mut f = ServerForm::default();
        assert_eq!(f.name_problem(), None);
        f.name = "openai".into();
        assert!(f.name_problem().is_some());
        f.name = "my server".into();
        assert!(f.name_problem().is_some());
        f.name = "lab-2".into();
        assert_eq!(f.name_problem(), None);
        assert_eq!(
            ServerForm::suggest_name("http://127.0.0.1:11434"),
            Some("ollama-server")
        );
        assert_eq!(ServerForm::suggest_name("https://example.com/v1"), None);
    }

    #[test]
    fn words_follow_the_spec() {
        let i = info(true);
        assert_eq!(
            i.machine_line(),
            "This computer: 16 GB memory, Apple M5, about 10.6 GB usable for models"
        );
        assert_eq!(i.server_line().as_deref(), Some("llama.cpp found"));
        let versioned = LocalInfo {
            server_version: Some("b6123".into()),
            ..i.clone()
        };
        assert_eq!(
            versioned.server_line().as_deref(),
            Some("llama.cpp found: version b6123")
        );
        assert_eq!(
            i.too_big_line(&i.suggestions[2]),
            "Needs 15.8 GB; this computer has 10.6 GB for models."
        );
        let small = LocalInfo {
            budget_mib: 3174,
            suggestions: vec![Suggestion {
                fit: Fit::TooBig,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(small.nothing_fits());
        assert_eq!(
            small.nothing_fits_line(),
            "No suggested model fits in 3.1 GB. A cloud key or a server on another machine will work."
        );
        assert_eq!(context_label(65_536), "64K context");
        let day = 86_400;
        assert_eq!(last_used(10 * day, 8 * day), "last used 2 days ago");
        assert_eq!(last_used(30 * day, 9 * day), "last used 3 weeks ago");
        assert_eq!(last_used(100, 70), "last used just now");
        assert_eq!(last_used(day, 0), "last used 1 day ago");
        assert_eq!(Preset::Ollama.chip(), "Ollama 127.0.0.1:11434");
        assert_eq!(Preset::of("http://127.0.0.1:1234/v1/"), Preset::LmStudio);
        assert_eq!(Preset::of("http://10.0.0.2:1234/v1"), Preset::Custom);
    }

    /// The job events of a download, in turn, and the state of ui-spec.md 6.5 each leaves.
    #[test]
    fn every_job_event_maps_to_its_download_state() {
        use DownloadButton as B;
        let mut d = Download::new("granite-4.2-8b", "IBM Granite 4.2 8B");
        // Started, and logs: no size yet.
        assert_eq!(d.apply(&JobEvent::Started { title: "t".into() }, 0.0), None);
        assert_eq!(d.apply(&JobEvent::Log { line: "l".into() }, 0.0), None);
        let v = d.view();
        assert_eq!(d.state, DownloadState::Starting);
        assert_eq!((v.bar, v.mark), (None, Some(LineMark::Spinner)));
        assert_eq!(v.line, "Downloading");
        assert_eq!(v.buttons, [B::Pause, B::Cancel]);
        assert!(v.keep_going);
        assert_eq!(d.file(), "IBM Granite 4.2 8B");
        // Progress without a size stays there.
        d.apply(&progress(5, 0), 0.5);
        assert_eq!(d.state, DownloadState::Starting);
        // Progress with a size: downloading, with the speed after a second.
        d.since = None;
        d.apply(&progress(GB, 34 * GB / 10), 1.0);
        d.apply(&progress(GB + 28 * GB / 1000, 34 * GB / 10), 3.0);
        let v = d.view();
        assert_eq!(d.state, DownloadState::Downloading);
        assert_eq!(d.file(), "granite-4.2-8b-Q4_K_M.gguf");
        assert_eq!(v.bar.map(|b| b.1), Some(BarTone::Accent));
        assert_eq!(v.line, "1.0 of 3.4 GB · 14 MB/s · about 2.8 min left");
        assert_eq!(v.buttons, [B::Pause, B::Cancel]);
        // Every byte in: verifying.
        d.apply(&progress(34 * GB / 10, 34 * GB / 10), 4.0);
        let v = d.view();
        assert_eq!(d.state, DownloadState::Verifying);
        assert_eq!(v.bar, Some((1.0, BarTone::Accent)));
        assert_eq!(v.line, "Checking SHA-256");
        assert!(v.buttons.is_empty());
        // Finished with the model added.
        let end = d.apply(
            &finished(true, "added", pulled("local/granite-4.2-8b", 34 * GB / 10)),
            5.0,
        );
        assert_eq!(end, Some(Ended::Finished("local/granite-4.2-8b".into())));
        let v = d.view();
        assert_eq!((v.bar, v.mark), (None, Some(LineMark::Check)));
        assert_eq!(v.line, "Finished · 3.4 GB · added as local/granite-4.2-8b");

        // Paused by the user.
        let mut d = Download::new("m", "m");
        d.apply(&progress(12 * GB / 10, 46 * GB / 10), 0.0);
        d.stop = Some(Stop::Pause);
        assert!(d.view().stopping, "the buttons wait for the job");
        let end = d.apply(&finished(false, PAUSED, json!(null)), 1.0);
        assert_eq!(end, Some(Ended::Paused));
        let v = d.view();
        assert_eq!(v.line, "Paused at 1.2 of 4.6 GB");
        assert_eq!(v.bar.map(|b| b.1), Some(BarTone::Muted));
        assert_eq!(v.buttons, [B::Resume, B::Cancel]);
        assert!(!v.keep_going && !v.stopping);
        // Stopped elsewhere, or while it still chose the file: paused too.
        let mut d = Download::new("m", "m");
        let end = d.apply(&finished(false, "cancelled", json!(null)), 0.0);
        assert_eq!(end, Some(Ended::Paused));
        assert_eq!(d.view().line, "Paused at 0 MB");
        // Cancelled by the user.
        let mut d = Download::new("m", "m");
        d.stop = Some(Stop::Cancel);
        let end = d.apply(&finished(false, PAUSED, json!(null)), 0.0);
        assert_eq!(end, Some(Ended::Cancelled));
        // Failed: the reason as a sentence; the part is kept.
        let mut d = Download::new("m", "m");
        d.apply(&progress(GB, 2 * GB), 0.0);
        let end = d.apply(&finished(false, "connection lost", json!(null)), 1.0);
        assert_eq!(end, Some(Ended::Failed("Connection lost.".into())));
        let v = d.view();
        assert_eq!(v.mark, Some(LineMark::Error));
        assert_eq!(v.bar, Some((0.5, BarTone::Error)));
        assert_eq!(
            v.line,
            "Connection lost. The part already downloaded is kept."
        );
        assert_eq!(v.buttons, [B::Retry, B::Remove]);
        // Downloaded but not added to config.toml: a failure.
        let mut d = Download::new("m", "m");
        let msg = "downloaded, but could not add it to config.toml (x)";
        let end = d.apply(&finished(false, msg, json!(null)), 0.0);
        assert!(matches!(end, Some(Ended::Failed(_))));
    }

    #[test]
    fn continue_is_enabled_as_6_3_says() {
        // Cloud: once a key has passed its test.
        let mut m = on_anthropic();
        assert_eq!(m.onboarding.continue_blocker(), Some("Test the key first"));
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-1")));
        assert!(!m.onboarding.can_continue(), "typed, not tested");
        ob(&mut m, OnboardingAction::TestKey);
        assert!(!m.onboarding.can_continue(), "testing");
        started(&mut m, 1, JobPurpose::KeyCheck(CloudProvider::Anthropic));
        job(
            &mut m,
            1,
            finished(true, "works", works("anthropic", &["a"])),
        );
        assert!(m.onboarding.can_continue(), "passed");
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-2")));
        assert!(!m.onboarding.can_continue(), "a new key needs a new test");

        // Local: a model chosen that is installed or can be downloaded.
        let mut m = on_models(Source::Local);
        assert_eq!(
            m.onboarding.continue_blocker(),
            Some("Looking at this computer")
        );
        done(&mut m, Outcome::Local(info(true)));
        assert_eq!(
            m.onboarding.local.choice,
            Some(LocalChoice::Catalog("granite-4.2-8b".into())),
            "the suggested model is selected"
        );
        assert!(m.onboarding.can_continue());
        let big = LocalChoice::Catalog("gemma-4-26b".into());
        ob(&mut m, OnboardingAction::Local(big));
        assert_eq!(
            m.onboarding.local.choice,
            Some(LocalChoice::Catalog("granite-4.2-8b".into())),
            "a model that does not fit cannot be chosen"
        );
        ob(&mut m, OnboardingAction::Local(LocalChoice::Other));
        assert!(!m.onboarding.can_continue(), "no repository typed");
        ob(
            &mut m,
            OnboardingAction::Repo("ibm-granite/granite-4.2-3b-GGUF".into()),
        );
        assert!(m.onboarding.can_continue());
        // No connection: nothing can be downloaded, an installed model still works.
        let mut m = on_models(Source::Local);
        done(&mut m, Outcome::Local(info(false)));
        assert_eq!(m.onboarding.continue_blocker(), Some("No connection"));
        let mut offline = info(false);
        offline.installed.push(Installed {
            id: "mine".into(),
            ..Default::default()
        });
        done(&mut m, Outcome::Local(offline));
        ob(
            &mut m,
            OnboardingAction::Local(LocalChoice::Installed("mine".into())),
        );
        assert!(m.onboarding.can_continue());

        // Server: once it answered and a model is chosen or typed.
        let mut m = on_models(Source::Server);
        assert_eq!(
            m.onboarding.continue_blocker(),
            Some("Detect the server first")
        );
        ob(&mut m, OnboardingAction::TestServer);
        let url = m.onboarding.server.url.clone();
        started(&mut m, 2, JobPurpose::ServerModels { url: url.clone() });
        job(
            &mut m,
            2,
            finished(true, "0 models", listed(Some(&url), &[])),
        );
        assert_eq!(m.onboarding.continue_blocker(), Some("Choose a model"));
        ob(&mut m, OnboardingAction::ServerTyped("qwen3:8b".into()));
        assert!(m.onboarding.can_continue());
    }

    #[test]
    fn start_is_enabled_once_a_folder_is_chosen_or_ticked() {
        let mut m = AppModel::new(false);
        m.route = Route::Onboarding(Step::Project);
        assert!(!m.onboarding.can_start());
        assert!(ob(&mut m, OnboardingAction::Finish).is_empty());
        ob(
            &mut m,
            OnboardingAction::ChooseProject(ProjectId("p".into())),
        );
        assert!(m.onboarding.can_start(), "ticked");
        ob(
            &mut m,
            OnboardingAction::ChooseProject(ProjectId("p".into())),
        );
        assert!(!m.onboarding.can_start(), "unticked again");
        ob(
            &mut m,
            OnboardingAction::DropFolder(PathBuf::from("/work/api")),
        );
        assert!(m.onboarding.can_start(), "dropped");
    }

    #[test]
    fn the_cloud_path_tests_then_stores_the_key() {
        let mut m = on_anthropic();
        done(
            &mut m,
            Outcome::KeyFound {
                provider: CloudProvider::Anthropic,
                source: None,
                suggested: Some("claude-opus-5-5".into()),
            },
        );
        ob(&mut m, OnboardingAction::Key(ApiKey::new(" sk-ant-test\n")));
        let fx = ob(&mut m, OnboardingAction::TestKey);
        assert_eq!(
            fx,
            [Effect::CheckKey {
                provider: CloudProvider::Anthropic,
                key: Some(ApiKey::new("sk-ant-test")),
            }]
        );
        started(&mut m, 1, JobPurpose::KeyCheck(CloudProvider::Anthropic));
        let models = ["claude-haiku-5-5", "claude-opus-5-5"];
        job(
            &mut m,
            1,
            finished(true, "works", works("anthropic", &models)),
        );
        let c = &m.onboarding.cloud;
        assert!(c.check.passed());
        assert_eq!(c.passed_line(), "Key works · 2 models");
        assert_eq!(
            c.model.as_deref(),
            Some("claude-opus-5-5"),
            "the suggested one"
        );
        let fx = ob(&mut m, OnboardingAction::Continue);
        assert_eq!(
            fx,
            [
                Effect::StoreKey {
                    provider: "anthropic".into(),
                    key: ApiKey::new("sk-ant-test"),
                },
                Effect::SetDefaultModel("anthropic/claude-opus-5-5".into()),
            ]
        );
        assert!(!format!("{fx:?}").contains("sk-ant"), "keys never print");
        assert!(ob(&mut m, OnboardingAction::Continue).is_empty(), "saving");
        done(&mut m, Outcome::KeyStored(Ok(())));
        done(
            &mut m,
            Outcome::DefaultModelSet(Ok("anthropic/claude-opus-5-5".into())),
        );
        assert!(m.has_model);
        assert_eq!(m.route, Route::Onboarding(Step::Project));
    }

    #[test]
    fn a_rejected_or_unchecked_key_does_not_pass() {
        let mut m = on_models(Source::Cloud);
        ob(&mut m, OnboardingAction::Provider(CloudProvider::OpenAi));
        assert!(ob(&mut m, OnboardingAction::TestKey).is_empty(), "no key");
        assert_eq!(
            m.onboarding.cloud.check,
            Check::Failed("Paste a key first.".into())
        );
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-bad")));
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 4, JobPurpose::KeyCheck(CloudProvider::OpenAi));
        let refused = json!({"provider": "openai", "check": "rejected"});
        job(
            &mut m,
            4,
            finished(false, "openai rejected this key", refused),
        );
        assert_eq!(
            m.onboarding.cloud.check,
            Check::Failed("OpenAI rejected the key".into())
        );
        assert!(!m.onboarding.can_continue());
        // Offline, the key cannot be checked, so it has not passed.
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 5, JobPurpose::KeyCheck(CloudProvider::OpenAi));
        let unknown = json!({"provider": "openai", "check": "unknown"});
        let msg = "could not check the key right now (offline)";
        assert!(job(&mut m, 5, finished(false, msg, unknown)).is_empty());
        assert_eq!(
            m.onboarding.cloud.check,
            Check::Failed("Could not check the key right now (offline).".into())
        );
        assert!(!m.onboarding.can_continue());
        // No key saved: the check could not start.
        ob(&mut m, OnboardingAction::TestKey);
        done(
            &mut m,
            Outcome::JobFailed {
                purpose: JobPurpose::KeyCheck(CloudProvider::OpenAi),
                error: "no key".into(),
            },
        );
        assert_eq!(m.onboarding.cloud.check, Check::Failed("No key.".into()));
    }

    #[test]
    fn a_key_from_the_environment_replaces_the_field() {
        let mut m = on_anthropic();
        done(
            &mut m,
            Outcome::KeyFound {
                provider: CloudProvider::Anthropic,
                source: Some("$ANTHROPIC_API_KEY".into()),
                suggested: None,
            },
        );
        assert_eq!(
            m.onboarding.cloud.saved_line().as_deref(),
            Some("Using ANTHROPIC_API_KEY from your environment")
        );
        let fx = ob(&mut m, OnboardingAction::TestKey);
        assert_eq!(
            fx,
            [Effect::CheckKey {
                provider: CloudProvider::Anthropic,
                key: None
            }]
        );
        // The job can finish before the app hears it started.
        job(
            &mut m,
            6,
            finished(true, "works", works("anthropic", &["m"])),
        );
        started(&mut m, 6, JobPurpose::KeyCheck(CloudProvider::Anthropic));
        assert_eq!(
            ob(&mut m, OnboardingAction::Continue),
            [Effect::SetDefaultModel("anthropic/m".into())],
            "nothing to store"
        );
        // "Use a different key" brings the field back.
        let mut m = on_anthropic();
        m.onboarding.cloud.saved_key = Some("$ANTHROPIC_API_KEY".into());
        ob(&mut m, OnboardingAction::UseDifferentKey);
        assert_eq!(m.onboarding.cloud.saved_line(), None);
        assert!(!m.onboarding.cloud.has_key());
    }

    #[test]
    fn openrouter_lists_the_models_after_the_check() {
        let mut m = on_models(Source::Cloud);
        let p = CloudProvider::OpenRouter;
        ob(&mut m, OnboardingAction::Provider(p));
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-or-1")));
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 2, JobPurpose::KeyCheck(p));
        let ok = json!({"provider": "openrouter", "check": "works"});
        let fx = job(&mut m, 2, finished(true, "works", ok));
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::ListModels {
                    provider: "openrouter".into()
                },
                purpose: JobPurpose::CloudModels(p),
            }]
        );
        assert_eq!(m.onboarding.cloud.passed_line(), "Key works");
        started(&mut m, 3, JobPurpose::CloudModels(p));
        job(
            &mut m,
            3,
            finished(true, "2", listed(None, &["a/one", "b/two"])),
        );
        assert_eq!(
            m.onboarding.chosen_model().as_deref(),
            Some("openrouter/a/one")
        );
    }

    #[test]
    fn the_server_path_detects_and_adds_the_provider() {
        let mut m = on_models(Source::Server);
        assert_eq!(m.onboarding.server.url, "http://127.0.0.1:11434/v1");
        ob(&mut m, OnboardingAction::Preset(Preset::LmStudio));
        assert_eq!(m.onboarding.server.url, "http://127.0.0.1:1234/v1");
        assert_eq!(m.onboarding.server.name, "lmstudio");
        ob(
            &mut m,
            OnboardingAction::ServerUrl("http://127.0.0.1:11434/v1/".into()),
        );
        assert_eq!(m.onboarding.server.preset, Preset::Ollama);
        ob(&mut m, OnboardingAction::ServerKey(ApiKey::new("tok")));
        let url = "http://127.0.0.1:11434/v1".to_string();
        let fx = ob(&mut m, OnboardingAction::TestServer);
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::ListModels {
                    provider: url.clone()
                },
                purpose: JobPurpose::ServerModels { url: url.clone() },
            }]
        );
        let s = &m.onboarding.server;
        assert_eq!(s.result_line().as_deref(), Some("Detecting"));
        started(&mut m, 1, JobPurpose::ServerModels { url: url.clone() });
        let two = listed(Some(&url), &["qwen3:8b", "granite4:8b"]);
        job(&mut m, 1, finished(true, "2 models", two));
        assert_eq!(
            m.onboarding.server.result_line().as_deref(),
            Some("Ollama · 2 models")
        );
        ob(&mut m, OnboardingAction::ServerModel("granite4:8b".into()));
        ob(&mut m, OnboardingAction::ServerWindow(16_384));
        let fx = ob(&mut m, OnboardingAction::Continue);
        assert_eq!(
            fx,
            [
                Effect::AddProvider {
                    name: "ollama-server".into(),
                    base_url: url.clone(),
                    key: Some(ApiKey::new("tok")),
                },
                Effect::SetModelWindow {
                    provider: "ollama-server".into(),
                    model: "granite4:8b".into(),
                    tokens: 16_384,
                },
                Effect::SetDefaultModel("ollama-server/granite4:8b".into()),
            ]
        );
        done(&mut m, Outcome::ProviderAdded(Ok(())));
        done(
            &mut m,
            Outcome::DefaultModelSet(Ok("ollama-server/granite4:8b".into())),
        );
        assert_eq!(m.route, Route::Onboarding(Step::Project));

        // Nothing answers.
        let mut m = on_models(Source::Server);
        ob(&mut m, OnboardingAction::TestServer);
        let url = m.onboarding.server.url.clone();
        started(&mut m, 2, JobPurpose::ServerModels { url });
        job(&mut m, 2, finished(false, "no model list", json!(null)));
        assert_eq!(
            m.onboarding.server.result_line().as_deref(),
            Some("Nothing answers at this address")
        );
        assert!(!m.onboarding.can_continue());
        // It answers with no models: the name is typed.
        ob(&mut m, OnboardingAction::TestServer);
        let url = m.onboarding.server.url.clone();
        started(&mut m, 3, JobPurpose::ServerModels { url });
        job(&mut m, 3, finished(true, "0 models", listed(None, &[])));
        assert_eq!(
            m.onboarding.server.result_line().as_deref(),
            Some("It answers, but lists no models: type the model's name")
        );
        ob(&mut m, OnboardingAction::ServerTyped(" my-model ".into()));
        let fx = ob(&mut m, OnboardingAction::Continue);
        assert_eq!(
            fx.last(),
            Some(&Effect::SetDefaultModel("ollama-server/my-model".into()))
        );
        assert_eq!(fx.len(), 2, "the default window is not written");
    }

    /// A local model downloads while the user goes on; "Start" waits for it, then the
    /// first session opens.
    #[test]
    fn the_local_path_downloads_and_the_first_session_waits_for_it() {
        let mut m = AppModel::new(false);
        assert_eq!(ob(&mut m, OnboardingAction::Start), [Effect::LoadLocal]);
        assert!(m.onboarding.local.probing.is_some());
        done(&mut m, Outcome::Local(info(true)));
        assert_eq!(m.onboarding.local.probing, None);
        let fx = ob(&mut m, OnboardingAction::Continue);
        let purpose = JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        };
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::Pull {
                    spec: "granite-4.2-8b".into(),
                    file: None
                },
                purpose: purpose.clone(),
            }],
            "a pull job"
        );
        assert_eq!(m.route, Route::Onboarding(Step::Project), "go on meanwhile");
        started(&mut m, 8, purpose);
        job(&mut m, 8, progress(GB, 2 * GB));
        assert_eq!(
            m.onboarding.download_banner().as_deref(),
            Some(
                "granite-4.2-8b is downloading (50 %). Your first message is sent when it is ready."
            )
        );
        // "Start" before it is done: the mode is written and the session waits.
        assert_eq!(
            ob(&mut m, OnboardingAction::PickFolder),
            [Effect::PickFolder]
        );
        done(
            &mut m,
            Outcome::FolderPicked(Some(PathBuf::from("/work/api"))),
        );
        ob(&mut m, OnboardingAction::Mode(PermissionMode::AcceptEdits));
        let fx = ob(&mut m, OnboardingAction::Finish);
        assert_eq!(fx, [Effect::SetDefaultMode(PermissionMode::AcceptEdits)]);
        assert_eq!(m.route, Route::Workspace);
        assert_eq!(
            m.starting,
            Some(Starting::Folder(PathBuf::from("/work/api")))
        );
        // Done: the default model, then the folder is added and the session opens.
        let added = pulled("local/granite-4.2-8b", 2 * GB);
        let fx = job(&mut m, 8, finished(true, "added", added));
        assert_eq!(fx, [Effect::SetDefaultModel("local/granite-4.2-8b".into())]);
        let fx = done(
            &mut m,
            Outcome::DefaultModelSet(Ok("local/granite-4.2-8b".into())),
        );
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/api"))]);
        let fx = done(&mut m, Outcome::ProjectAdded(Ok(project("api"))));
        assert_eq!(
            fx,
            [
                Effect::LoadSessions(ProjectId("api".into())),
                Effect::Open(OpenSession::New {
                    profile: None,
                    project: ProjectId("api".into()),
                    model: None
                }),
            ]
        );
        assert!(m.has_model);
    }

    #[test]
    fn a_download_that_fails_after_start_lets_the_workspace_go() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        done(&mut m, Outcome::Local(info(true)));
        ob(&mut m, OnboardingAction::Continue);
        let purpose = JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        };
        started(&mut m, 9, purpose);
        ob(
            &mut m,
            OnboardingAction::DropFolder(PathBuf::from("/work/api")),
        );
        ob(&mut m, OnboardingAction::Finish);
        let fx = job(&mut m, 9, finished(false, "connection lost", json!(null)));
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/api"))]);
        assert_eq!(m.starting, None, "no session waits");
        assert!(!m.has_model);
        assert!(m.toasts.back().unwrap().text.contains("Connection lost"));
    }

    #[test]
    fn an_installed_model_is_saved_at_once_and_start_opens_the_session() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        let mut i = info(true);
        i.installed.push(Installed {
            id: "q".into(),
            ..Default::default()
        });
        done(&mut m, Outcome::Local(i));
        assert_eq!(
            m.onboarding.local.choice,
            Some(LocalChoice::Installed("q".into()))
        );
        assert_eq!(
            ob(&mut m, OnboardingAction::Continue),
            [Effect::SetDefaultModel("local/q".into())]
        );
        done(&mut m, Outcome::DefaultModelSet(Ok("local/q".into())));
        assert_eq!(m.route, Route::Onboarding(Step::Project));
        m.projects.push(project("t"));
        ob(
            &mut m,
            OnboardingAction::ChooseProject(ProjectId("t".into())),
        );
        let fx = ob(&mut m, OnboardingAction::Finish);
        assert_eq!(
            fx,
            [
                Effect::SetDefaultMode(PermissionMode::Ask),
                Effect::Open(OpenSession::New {
                    profile: None,
                    project: ProjectId("t".into()),
                    model: None
                }),
            ],
            "Ask first is the default"
        );
        // A .gguf file chosen under "Other" is registered and chosen.
        let mut m = on_models(Source::Local);
        done(&mut m, Outcome::Local(info(true)));
        assert_eq!(
            ob(&mut m, OnboardingAction::AddModelFile),
            [Effect::PickModelFile]
        );
        let path = PathBuf::from("/m/x.gguf");
        let fx = done(&mut m, Outcome::ModelFilePicked(Some(path.clone())));
        assert_eq!(fx, [Effect::AddLocalModel(path)]);
        let fx = done(&mut m, Outcome::LocalAdded(Ok("x".into())));
        assert_eq!(
            fx,
            [Effect::LoadLocal],
            "looked at again for its size and fit"
        );
        assert_eq!(m.onboarding.chosen_model().as_deref(), Some("local/x"));
    }

    #[test]
    fn a_download_pauses_resumes_cancels_and_is_removed() {
        let mut m = on_models(Source::Local);
        done(&mut m, Outcome::Local(info(true)));
        assert_eq!(ob(&mut m, OnboardingAction::Download).len(), 1);
        assert!(
            ob(&mut m, OnboardingAction::Download).is_empty(),
            "one at a time"
        );
        assert_eq!(m.route, Route::Onboarding(Step::Models), "Download stays");
        let purpose = JobPurpose::Download {
            model: "granite-4.2-8b".into(),
        };
        started(&mut m, 3, purpose.clone());
        tick(&mut m, 1.0);
        job(&mut m, 3, progress(GB, 4 * GB));
        assert_eq!(
            ob(&mut m, OnboardingAction::Pause),
            [Effect::CancelJob(JobId(3))]
        );
        assert!(
            ob(&mut m, OnboardingAction::Pause).is_empty(),
            "asked already"
        );
        job(&mut m, 3, finished(false, PAUSED, json!(null)));
        let d = m.onboarding.local.download.clone().unwrap();
        assert_eq!(d.state, DownloadState::Paused);
        let fx = ob(&mut m, OnboardingAction::Resume);
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::Pull {
                    spec: "granite-4.2-8b".into(),
                    file: None
                },
                purpose: purpose.clone(),
            }]
        );
        started(&mut m, 4, purpose.clone());
        // Cancel while running: stop it, then forget its part.
        assert_eq!(
            ob(&mut m, OnboardingAction::CancelDownload),
            [Effect::CancelJob(JobId(4))]
        );
        let fx = job(&mut m, 4, finished(false, PAUSED, json!(null)));
        assert_eq!(fx, [Effect::DiscardJob(JobId(4))]);
        assert!(m.onboarding.local.download.is_none());
        // A failure: a toast, then Remove forgets it.
        ob(&mut m, OnboardingAction::Download);
        started(&mut m, 5, purpose.clone());
        let msg = "Not enough disk space: needs 3.4 GB, 1.1 GB free";
        job(&mut m, 5, finished(false, msg, json!(null)));
        assert!(
            m.toasts
                .back()
                .unwrap()
                .text
                .contains("Not enough disk space")
        );
        assert_eq!(
            ob(&mut m, OnboardingAction::RemoveDownload),
            [Effect::DiscardJob(JobId(5))]
        );
        assert!(m.onboarding.local.download.is_none());
        // Paused, then cancelled: only the part is forgotten.
        ob(&mut m, OnboardingAction::Download);
        started(&mut m, 6, purpose);
        ob(&mut m, OnboardingAction::Pause);
        job(&mut m, 6, finished(false, PAUSED, json!(null)));
        assert_eq!(
            ob(&mut m, OnboardingAction::CancelDownload),
            [Effect::DiscardJob(JobId(6))]
        );
    }

    #[test]
    fn llama_cpp_missing_offers_how_to_install_locate_and_check_again() {
        let mut m = on_models(Source::Local);
        let mut i = info(true);
        i.server = None;
        done(&mut m, Outcome::Local(i));
        assert_eq!(
            m.onboarding.local.info.as_ref().unwrap().server_line(),
            None
        );
        assert!(m.onboarding.can_continue(), "a model can be chosen first");
        ob(&mut m, OnboardingAction::HowToInstall);
        assert!(m.onboarding.local.install_open);
        assert_eq!(
            ob(&mut m, OnboardingAction::CopyInstall),
            [Effect::Copy("brew install llama.cpp".into())]
        );
        assert_eq!(
            ob(&mut m, OnboardingAction::LocateServer),
            [Effect::PickServerBinary]
        );
        let path = PathBuf::from("/opt/llama/llama-server");
        let fx = done(&mut m, Outcome::ServerBinaryPicked(Some(path.clone())));
        assert_eq!(fx, [Effect::SetServerBinary(path)]);
        assert_eq!(
            done(&mut m, Outcome::ServerBinarySet(Ok(()))),
            [Effect::LoadLocal]
        );
        assert!(
            ob(&mut m, OnboardingAction::CheckAgain).is_empty(),
            "looking"
        );
        done(&mut m, Outcome::Local(info(true)));
        assert_eq!(
            ob(&mut m, OnboardingAction::CheckAgain),
            [Effect::LoadLocal]
        );
    }

    #[test]
    fn skipping_goes_to_the_workspace_with_no_model() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Skip);
        assert_eq!(m.route, Route::Workspace);
        assert!(!m.has_model, "the workspace shows the no-model banner");
        assert_eq!(NO_MODEL, "No model is set up.");
        let fx = app_reduce(&mut m, AppAction::Ui(UiAction::SetUpModel));
        assert_eq!(m.route, Route::Onboarding(Step::Models));
        assert_eq!(fx, [Effect::LoadLocal]);
    }

    #[test]
    fn the_stepper_goes_back_only_to_done_steps() {
        let mut m = AppModel::new(false);
        assert!(ob(&mut m, OnboardingAction::GoTo(Step::Models)).is_empty());
        assert_eq!(m.route, Route::Onboarding(Step::Welcome), "not ahead");
        m.route = Route::Onboarding(Step::Project);
        ob(&mut m, OnboardingAction::GoTo(Step::Welcome));
        assert_eq!(m.route, Route::Onboarding(Step::Welcome));
        m.route = Route::Onboarding(Step::Project);
        ob(&mut m, OnboardingAction::Back);
        assert_eq!(m.route, Route::Onboarding(Step::Models));
        ob(&mut m, OnboardingAction::Back);
        assert_eq!(m.route, Route::Onboarding(Step::Welcome));
    }

    // -----------------------------------------------------------------------------------
    // The ChatGPT plan

    const START: &str = "http://127.0.0.1:49152/auth/start?a=Zk3vQ0pXr1cT9w";

    fn account(plan: bool) -> low_types::AccountInfo {
        low_types::AccountInfo {
            state: low_types::SignInState::SignedIn,
            label: Some("ada@example.com".into()),
            email: Some("ada@example.com".into()),
            plan_usage: plan,
        }
    }
    fn signed_in(plan: bool, first_time: bool) -> serde_json::Value {
        serde_json::to_value(SignInResult {
            provider: "chatgpt".into(),
            account: account(plan),
            first_time,
        })
        .unwrap()
    }
    fn plan_models() -> serde_json::Value {
        json!({"provider": "chatgpt", "models": [
            {"id": "gpt-6.2-sol", "name": "GPT-6.2 Sol"},
            {"id": "gpt-6.1-sol", "name": "GPT-6.1 Sol"}], "default": 0})
    }
    fn sign_in_fx(consent: bool, fresh: bool) -> Vec<Effect> {
        vec![Effect::StartJob {
            spec: JobSpec::SignIn {
                provider: "chatgpt".into(),
                consent,
                fresh,
            },
            purpose: JobPurpose::SignIn(CloudProvider::ChatGpt),
        }]
    }
    fn list_fx() -> Vec<Effect> {
        vec![Effect::StartJob {
            spec: JobSpec::ListModels {
                provider: "chatgpt".into(),
            },
            purpose: JobPurpose::CloudModels(CloudProvider::ChatGpt),
        }]
    }
    fn sign_in(consent: bool, fresh: bool) -> OnboardingAction {
        OnboardingAction::SignIn { consent, fresh }
    }
    /// The cloud path, nobody signed in yet, and a sign-in started as job `id`.
    fn signing_in(id: u64) -> AppModel {
        let mut m = on_models(Source::Cloud);
        done(
            &mut m,
            Outcome::AccountFound {
                provider: CloudProvider::ChatGpt,
                account: None,
            },
        );
        assert_eq!(ob(&mut m, sign_in(false, false)), sign_in_fx(false, false));
        started(&mut m, id, JobPurpose::SignIn(CloudProvider::ChatGpt));
        m
    }

    #[test]
    fn the_chatgpt_plan_comes_first_and_reads_the_account() {
        assert_eq!(CloudProvider::ALL[0], CloudProvider::ChatGpt);
        assert_eq!(
            Source::Cloud.about(),
            "ChatGPT plan, or an API key: Claude, OpenAI, OpenRouter, Venice"
        );
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        let fx = ob(&mut m, OnboardingAction::Source(Source::Cloud));
        assert_eq!(fx, [Effect::FindAccount(CloudProvider::ChatGpt)]);
        assert_eq!(m.onboarding.continue_blocker(), Some("Sign in first"));
        // No key to test for it.
        assert!(ob(&mut m, OnboardingAction::TestKey).is_empty());
        // Back from another provider, it is read again.
        ob(&mut m, OnboardingAction::Provider(CloudProvider::OpenAi));
        let fx = ob(&mut m, OnboardingAction::Provider(CloudProvider::ChatGpt));
        assert_eq!(fx, [Effect::FindAccount(CloudProvider::ChatGpt)]);
    }

    #[test]
    fn signing_in_opens_the_page_once_then_lists_the_plans_models() {
        let mut m = signing_in(1);
        let c = &m.onboarding.cloud;
        assert_eq!(c.signing_in.as_ref().and_then(|w| w.job), Some(JobId(1)));
        assert_eq!(
            m.onboarding.continue_blocker(),
            Some("Finish signing in in your browser")
        );
        // A second click does not start a second sign-in.
        assert!(ob(&mut m, sign_in(false, false)).is_empty());
        // The page opens once per job; "Open the page again" opens it again.
        assert!(
            ob(&mut m, OnboardingAction::OpenSignInAgain).is_empty(),
            "no page yet"
        );
        let note = JobEvent::Progress {
            rate: None,
            done: 0,
            total: 0,
            note: "Waiting for you to finish signing in in your browser".into(),
        };
        assert!(job(&mut m, 1, note).is_empty());
        let open = JobEvent::OpenUrl { url: START.into() };
        assert_eq!(
            job(&mut m, 1, open.clone()),
            [Effect::OpenUrl(START.into())]
        );
        assert!(job(&mut m, 1, open).is_empty(), "once per job");
        assert_eq!(
            ob(&mut m, OnboardingAction::OpenSignInAgain),
            [Effect::OpenUrl(START.into())]
        );
        // Another job's page is not opened.
        assert!(
            job(
                &mut m,
                9,
                JobEvent::OpenUrl {
                    url: "http://127.0.0.1:2/x".into()
                }
            )
            .is_empty()
        );
        // Signed in, the first time with plan use: the welcome, then the plan's models.
        let fx = job(
            &mut m,
            1,
            finished(true, "Signed in as ada@example.com", signed_in(true, true)),
        );
        assert_eq!(fx, list_fx());
        assert!(m.plan_welcome);
        let c = &m.onboarding.cloud;
        assert!(c.signing_in.is_none());
        assert_eq!(
            c.account_line().as_deref(),
            Some("Signed in as ada@example.com")
        );
        assert_eq!(m.onboarding.continue_blocker(), Some("Listing the models"));
        started(&mut m, 2, JobPurpose::CloudModels(CloudProvider::ChatGpt));
        job(&mut m, 2, finished(true, "2 models", plan_models()));
        let c = &m.onboarding.cloud;
        assert_eq!(c.models, ["gpt-6.2-sol", "gpt-6.1-sol"]);
        assert_eq!(c.model.as_deref(), Some("gpt-6.2-sol"), "the first listed");
        assert_eq!(
            c.model_name("gpt-6.1-sol"),
            "GPT-6.1 Sol",
            "the name is shown"
        );
        ob(&mut m, OnboardingAction::CloudModel("gpt-6.1-sol".into()));
        // Continue saves the model under the slot, and no key.
        assert_eq!(
            ob(&mut m, OnboardingAction::Continue),
            [Effect::SetDefaultModel("chatgpt/gpt-6.1-sol".into())]
        );
        // "Got it" closes the welcome.
        app_reduce(&mut m, AppAction::Ui(UiAction::DismissPlanWelcome));
        assert!(!m.plan_welcome);
    }

    #[test]
    fn a_later_sign_in_shows_no_welcome() {
        let mut m = signing_in(1);
        job(&mut m, 1, finished(true, "ok", signed_in(true, false)));
        assert!(!m.plan_welcome);
    }

    #[test]
    fn cancel_stops_the_job_and_says_nothing() {
        let mut m = signing_in(1);
        assert_eq!(
            ob(&mut m, OnboardingAction::CancelSignIn),
            [Effect::CancelJob(JobId(1))]
        );
        assert!(
            ob(&mut m, OnboardingAction::CancelSignIn).is_empty(),
            "once"
        );
        // A page reported after Cancel is not opened.
        assert!(job(&mut m, 1, JobEvent::OpenUrl { url: START.into() }).is_empty());
        assert!(ob(&mut m, OnboardingAction::OpenSignInAgain).is_empty());
        job(&mut m, 1, finished(false, "Cancelled.", json!(null)));
        let c = &m.onboarding.cloud;
        assert!(c.signing_in.is_none());
        assert_eq!(c.plan_error, None);
        assert_eq!(m.onboarding.continue_blocker(), Some("Sign in first"));
        // Cancelled before the host said it started: cancelled once it has.
        let mut m = on_models(Source::Cloud);
        ob(&mut m, sign_in(false, false));
        assert!(ob(&mut m, OnboardingAction::CancelSignIn).is_empty());
        assert_eq!(
            started(&mut m, 2, JobPurpose::SignIn(CloudProvider::ChatGpt)),
            [Effect::CancelJob(JobId(2))]
        );
        // Choosing another provider stops a sign-in that waits.
        let mut m = signing_in(3);
        assert_eq!(
            ob(&mut m, OnboardingAction::Provider(CloudProvider::Anthropic)),
            [
                Effect::CancelJob(JobId(3)),
                Effect::FindKey(CloudProvider::Anthropic)
            ]
        );
        job(&mut m, 3, finished(true, "ok", signed_in(true, true)));
        assert!(m.onboarding.cloud.account.is_none(), "too late");
        assert!(!m.plan_welcome);
    }

    /// Every way a sign-in fails shows the host's sentence as it is, and the button comes
    /// back (with "Register again" as a fresh registration).
    #[test]
    fn each_sign_in_error_is_shown_in_the_plans_words() {
        let errors = [
            "You declined to connect LOW to your ChatGPT plan. Nothing was changed.",
            "OpenAI did not finish registering LOW. Try again.",
            "The sign-in came back for a different registration. Nothing was changed.",
            "The sign-in could not be completed. Try again.",
            "LOW could not verify the sign-in from OpenAI. Nothing was saved.",
            "You signed in as bo@example.com, but this account is ada@example.com. Nothing was \
             changed. To add another account: `low auth login chatgpt --as <name>`.",
            "Sign-in timed out. Try again. If the browser showed an error from OpenAI, choose \
             Register again.",
        ];
        for (i, e) in errors.iter().enumerate() {
            let id = i as u64 + 1;
            let mut m = signing_in(id);
            job(&mut m, id, JobEvent::OpenUrl { url: START.into() });
            assert!(job(&mut m, id, finished(false, e, json!(null))).is_empty());
            let c = &m.onboarding.cloud;
            assert_eq!(c.plan_error.as_deref(), Some(*e));
            assert!(c.signing_in.is_none() && c.account.is_none());
            assert!(!m.onboarding.can_continue());
            assert!(!m.plan_welcome);
            // Trying again clears it; "Register again" registers afresh.
            assert_eq!(ob(&mut m, sign_in(false, true)), sign_in_fx(false, true));
            assert_eq!(m.onboarding.cloud.plan_error, None);
        }
        // A sign-in that could not be started says why.
        let mut m = on_models(Source::Cloud);
        ob(&mut m, sign_in(false, false));
        done(
            &mut m,
            Outcome::JobFailed {
                purpose: JobPurpose::SignIn(CloudProvider::ChatGpt),
                error: "LOW could not listen for the browser on this computer (in use).".into(),
            },
        );
        let c = &m.onboarding.cloud;
        assert!(c.signing_in.is_none());
        assert_eq!(
            c.plan_error.as_deref(),
            Some("LOW could not listen for the browser on this computer (in use).")
        );
    }

    #[test]
    fn plan_use_not_allowed_asks_for_consent_again() {
        let mut m = signing_in(1);
        let fx = job(&mut m, 1, finished(true, "ok", signed_in(false, true)));
        assert!(fx.is_empty(), "no models without plan use");
        assert!(!m.plan_welcome, "not using the plan yet");
        assert_eq!(
            m.onboarding.cloud.account_line().as_deref(),
            Some(
                "Signed in as ada@example.com, but ChatGPT plan use isn't enabled for LOW. \
                 Enable it, or use an API key."
            )
        );
        assert_eq!(
            m.onboarding.continue_blocker(),
            Some("Enable ChatGPT plan usage first")
        );
        assert_eq!(ob(&mut m, sign_in(true, false)), sign_in_fx(true, false));
        started(&mut m, 2, JobPurpose::SignIn(CloudProvider::ChatGpt));
        assert_eq!(
            job(&mut m, 2, finished(true, "ok", signed_in(true, true))),
            list_fx()
        );
        assert!(m.plan_welcome);
    }

    #[test]
    fn an_account_signed_in_before_lists_its_models_at_once() {
        let mut m = on_models(Source::Cloud);
        let fx = done(
            &mut m,
            Outcome::AccountFound {
                provider: CloudProvider::ChatGpt,
                account: Some(account(true)),
            },
        );
        assert_eq!(fx, list_fx());
        assert!(!m.plan_welcome, "only after a sign-in");
        // Its list fails in the host's words.
        let expired = "Your ChatGPT sign-in has expired or was disconnected. Sign in again.";
        started(&mut m, 5, JobPurpose::CloudModels(CloudProvider::ChatGpt));
        job(&mut m, 5, finished(false, expired, json!(null)));
        assert_eq!(m.onboarding.cloud.plan_error.as_deref(), Some(expired));
        assert!(!m.onboarding.can_continue());
        // An expired sign-in lists nothing and says so.
        let mut m = on_models(Source::Cloud);
        let gone = low_types::AccountInfo {
            state: low_types::SignInState::Expired,
            ..account(true)
        };
        let fx = done(
            &mut m,
            Outcome::AccountFound {
                provider: CloudProvider::ChatGpt,
                account: Some(gone),
            },
        );
        assert!(fx.is_empty());
        assert_eq!(m.onboarding.cloud.account_line().as_deref(), Some(expired));
        assert_eq!(m.onboarding.continue_blocker(), Some("Sign in first"));
    }

    #[test]
    fn a_usage_limit_notice_offers_manage_usage() {
        let mut m = AppModel::new(true);
        let text = format!(
            "Usage limit reached. Review your plan or app limit in ChatGPT settings: {}",
            low_types::CHATGPT_USAGE_URL
        );
        app_reduce(
            &mut m,
            AppAction::Host(AppEvent::Notice {
                level: Level::Error,
                text,
            }),
        );
        let t = m.toasts.back().unwrap();
        let a = t.action.clone().unwrap();
        assert_eq!(a.label, "Manage usage");
        assert_eq!(
            app_reduce(&mut m, AppAction::Ui(a.then)),
            [Effect::OpenUrl(low_types::CHATGPT_USAGE_URL.into())]
        );
    }
}
