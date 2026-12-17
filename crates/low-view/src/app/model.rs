//! The app's state: projects, their sessions, which are open, what is on screen.

use super::action::{AppAction, Effect, UiAction};
use super::layout::{InspectorTab, Layout, OpenRef, STATE_VERSION, SavedState, ViewMode};
use super::models::ModelsState;
use super::notify::NotifyState;
use super::onboarding::{JobPurpose, Onboarding, Step};
use super::overlays::{PaletteState, RECENT_KEPT, SwitcherState};
use super::rows::{self, RowState};
use super::settings::Settings;
use crate::keymap::Keymap;
use crate::state::AppState;
use crate::tokens::Tokens;
use low_types::{
    JobEvent, JobId, Level, OpenSession, PermissionMode, Project, ProjectId, SessionId,
    SessionMeta, SessionStatus, TodoStatus,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;

/// The views of the model manager (ui-spec.md 6.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ModelsView {
    /// The installed and running models together, the machine line and the Cloud list.
    #[default]
    Library,
    /// The catalog.
    Discover,
    /// Downloads, loads and benchmarks in time order.
    Activity,
}

/// The sections of Settings (ui-spec.md 6.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SettingsSection {
    #[default]
    General,
    Appearance,
    Providers,
    LocalModels,
    Permissions,
    /// MCP servers.
    Mcp,
    Keybindings,
    Context,
    Projects,
    Advanced,
    About,
}

/// Which page fills the window (ui-spec.md 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Onboarding(Step),
    Workspace,
    /// The model manager: the sidebar stays, the page takes the rest.
    Models(ModelsView),
    /// Settings: in the egui app, the whole window with its own navigation.
    Settings(SettingsSection),
    /// The Usage screen (6.13): the sidebar stays, the page takes the rest.
    Usage,
}

/// A session the user has open.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenRow {
    pub id: SessionId,
    pub project: ProjectId,
    /// `provider/model`, once its engine runs.
    pub model: String,
    /// An engine runs for it. Sessions restored from the last run start without one and
    /// are resumed when shown, so starting the app never starts every model.
    pub live: bool,
    /// Its title as soon as the first message is sent (before the saved list has it).
    pub title: Option<String>,
    /// A new session with nothing said in it yet: nothing of it is saved, and leaving it
    /// (another session, New session elsewhere, closing, quitting) discards it. The first
    /// message, command or turn makes it a session ([`SessionFacts::talked`]).
    pub draft: bool,
}

/// What a toast's one button does.
#[derive(Clone, Debug, PartialEq)]
pub struct ToastAction {
    /// "Undo", "New session".
    pub label: String,
    pub then: UiAction,
}

/// A short message in a corner of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub level: Level,
    /// A title over the text, for notifications: "Approval needed".
    pub title: Option<String>,
    pub text: String,
    /// When it goes away, on the [`AppAction::Tick`] clock; `None` = when dismissed.
    pub until: Option<f64>,
    pub action: Option<ToastAction>,
}

/// A memory plan of a local model at a context size, as the host worked it out.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelPlan {
    pub model: String,
    pub ctx: Option<u32>,
    pub plan: Result<low_types::overview::MemoryPlan, String>,
}

/// A session being started that has no id yet.
#[derive(Clone, Debug, PartialEq)]
pub enum Starting {
    /// A folder being added as a project first.
    Folder(PathBuf),
    Project(ProjectId),
}

/// What to do once a folder has been added as a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterAdd {
    NewSession,
    /// Say it was added, offering a session there (ui-spec.md 7.4).
    Toast,
}

/// The sidebar's filter menu (ui-spec.md 5.13, "Search"): "Group by project" or "Most
/// recent first", and "Show archived".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SidebarFilter {
    /// "Most recent first": one flat list, not grouped by project.
    pub recent_first: bool,
    /// "Show archived": the archived sessions are listed too ([`AppModel::archived`]).
    pub show_archived: bool,
}

/// The wall clock, for "2m" and "12 Nov" in the sidebar (ui-spec.md 5.13). The frontend
/// sets it before it draws; nothing ticks for it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Unix seconds.
    pub unix: i64,
    /// Seconds east of UTC, for the day a date falls on.
    pub utc_offset: i32,
}

/// Whether LOW's engine runs (ui-spec.md 6.11). While it does not, every session shows
/// "Disconnected" and nothing new can start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum EngineState {
    #[default]
    Running,
    /// It stopped and is being started again.
    Restarting { attempt: u32, of: u32 },
    /// It stopped three times in a minute: the last lines it printed.
    Stopped { log: Vec<String> },
}

impl EngineState {
    pub fn is_down(&self) -> bool {
        *self != EngineState::Running
    }
}

/// What the shell shows of an open session's own state: the totals of the files it
/// changed (the header's changes chip, the Changes badge), its to-dos (the Plan badge) and
/// its permission mode (the header's Allow everything chip, the sidebar's warning ring).
/// The frontend sends them whenever they change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionFacts {
    pub files: usize,
    pub added: u32,
    pub removed: u32,
    pub todos: usize,
    pub todos_done: usize,
    /// The session's permission mode (the status's `mode`).
    pub mode: PermissionMode,
    /// Something was said in it: a message, a turn, a command the user ran. A draft is a
    /// session from then on.
    pub talked: bool,
    /// The running turn's sub-agents, for the header's chip ([`crate::agents::chip`]);
    /// all zero when no turn runs or it has none.
    pub agents: low_types::AgentCounts,
    /// The session has had a sub-agent: its inspector has the Agents tab.
    pub has_agents: bool,
    /// When the running turn's first sub-agent started (Unix ms), for the chip's tooltip
    /// ("0:42"); `None` when no turn runs or none of its sub-agents started.
    pub agents_since_ms: Option<u64>,
    /// Its background commands that run now (plan-windows-shell 2.3): an idle row's second
    /// line says "1 background command running".
    pub processes: usize,
    /// The efforts its model takes, for the palette's "Set effort"; `None` while that is
    /// not known, and every level is offered.
    pub efforts: Option<EffortSet>,
}

/// The levels a model's effort picker offers ([`low_types::ReasoningControl`]), kept as a
/// set so [`SessionFacts`] stays `Copy`. Empty for a model whose effort cannot be set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EffortSet(u8);

impl EffortSet {
    pub fn of(control: &low_types::ReasoningControl) -> Self {
        let levels = control.levels.iter().filter(|_| control.adjustable);
        Self(levels.fold(0, |m, l| m | Self::bit(*l)))
    }

    fn bit(l: low_types::ReasoningLevel) -> u8 {
        let at = low_types::ReasoningLevel::ALL.iter().position(|x| *x == l);
        1 << at.unwrap_or(0)
    }

    pub fn contains(self, l: low_types::ReasoningLevel) -> bool {
        self.0 & Self::bit(l) != 0
    }
}

impl SessionFacts {
    pub fn of(state: &AppState) -> SessionFacts {
        SessionFacts {
            files: state.changes.len(),
            added: state.changes.iter().map(|c| c.added).sum(),
            removed: state.changes.iter().map(|c| c.removed).sum(),
            todos: state.todos.len(),
            todos_done: state
                .todos
                .iter()
                .filter(|t| t.status == TodoStatus::Done)
                .count(),
            mode: state.mode,
            talked: state.busy
                || state.stats.turns > 0
                || state.cells.iter().any(|c| {
                    c.kind == crate::state::CellKind::User
                        || c.call
                            .as_deref()
                            .is_some_and(|k| k.starts_with("user-shell-"))
                }),
            agents: if state.busy {
                state.agents.counts(state.turn())
            } else {
                low_types::AgentCounts::default()
            },
            has_agents: !state.agents.is_empty(),
            agents_since_ms: state
                .busy
                .then(|| {
                    state
                        .agents
                        .of_turn(state.turn())
                        .filter_map(|e| e.node.started_ms)
                        .min()
                })
                .flatten(),
            processes: state.running_processes(),
            efforts: state.reasoning_control.as_ref().map(EffortSet::of),
        }
    }

    /// The changes chip's value for assistive technology: "2 files, 42 added, 4 removed".
    pub fn changes_spoken(&self) -> String {
        let files = match self.files {
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        };
        format!("{files}, {} added, {} removed", self.added, self.removed)
    }
}

/// One project in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectEntry<'a> {
    pub project: &'a Project,
    pub collapsed: bool,
    pub sessions: Vec<SessionEntry>,
    /// Its saved sessions have not been listed yet.
    pub loading: bool,
    /// Its sessions that need the user (the closed project's badge).
    pub need_you: usize,
}

/// One session in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionEntry {
    pub id: SessionId,
    pub title: String,
    pub status: SessionStatus,
    pub open: bool,
    pub active: bool,
    /// Which of the nine states it is in (ui-spec.md 5.9).
    pub state: RowState,
    /// The host's few words about the state ("edit tests/parser.rs").
    pub detail: Option<String>,
    /// The model's name without its provider ("bonsai-2.5-27b").
    pub model: String,
    /// Messages the user sent.
    pub turns: u32,
    /// Unix seconds of its last activity; 0 when not known.
    pub updated: i64,
    /// Which characters of the title the search matched.
    pub matched: Vec<usize>,
    /// An archived session, listed while "Show archived" is on.
    pub archived: bool,
    /// Its permission mode, as its own state says (Ask until an open session reports).
    /// Allow everything rings its glyph in `warning` (plan-frontier 3.1.3).
    pub mode: PermissionMode,
}

impl SessionEntry {
    /// The second line of its row (ui-spec.md 5.13).
    pub fn line2(&self) -> String {
        rows::second_line(self.state, self.detail.as_deref(), &self.model, self.turns)
    }

    /// The second line of its row with what the open session's own state adds: an idle
    /// one whose background commands run says "1 background command running".
    pub fn line2_with(&self, facts: Option<&SessionFacts>) -> String {
        if self.state == RowState::Idle
            && let Some(said) = crate::procs::status_words(facts.map_or(0, |f| f.processes))
        {
            return said;
        }
        self.line2()
    }

    /// When it was last active, as the row says it: "now", "2m", "12 Nov".
    pub fn time(&self, clock: Clock) -> String {
        if self.updated <= 0 {
            return crate::format::relative(clock.unix, clock.unix, clock.utc_offset);
        }
        crate::format::relative(clock.unix, self.updated, clock.utc_offset)
    }
}

/// The toast that says low-memory mode is on (ui-spec.md 10.3).
pub const LOW_MEMORY_ON: &str =
    "Low-memory mode is on to leave room for the model. Change it in Settings.";

#[derive(Debug)]
pub struct AppModel {
    pub route: Route,
    /// Pinned first, then the most recently opened.
    pub projects: Vec<Project>,
    /// The list of projects has arrived (until then the sidebar shows none, not "No
    /// projects yet").
    pub projects_loaded: bool,
    /// Saved sessions per project, newest first.
    pub sessions: BTreeMap<ProjectId, Vec<SessionMeta>>,
    /// Archived sessions per project, newest first: read while the filter shows them.
    pub archived: BTreeMap<ProjectId, Vec<SessionMeta>>,
    /// The sidebar's filter menu.
    pub sidebar_filter: SidebarFilter,
    /// Saved sessions another LOW process has open, and which: the chat area says so when
    /// one is selected, with Try again (ui-spec.md 6.12).
    pub elsewhere: HashMap<SessionId, low_types::Holder>,
    pub statuses: HashMap<SessionId, SessionStatus>,
    /// The host's words for each status ([`low_types::AppEvent::Status`]'s `detail`).
    pub details: HashMap<SessionId, String>,
    /// Live sub-agents of each session's running turn, for the sidebar's marker
    /// ([`low_types::AppEvent::Status`]'s `agents`); a session with none is not in it.
    pub agents: HashMap<SessionId, u32>,
    /// Unix seconds of each open session's last change of state.
    pub activity: HashMap<SessionId, i64>,
    /// Open sessions, in the order they were opened (the Ctrl+Tab order).
    pub open: Vec<OpenRow>,
    /// The session on screen.
    pub active: Option<SessionId>,
    pub starting: Option<Starting>,
    /// The sidebar's search text.
    pub search: String,
    pub collapsed: BTreeSet<ProjectId>,
    pub toasts: VecDeque<Toast>,
    /// The toast under the pointer: it stays while it is there.
    pub hovered_toast: Option<u64>,
    pub onboarding: Onboarding,
    /// The model manager and the sidebar foot.
    pub models: ModelsState,
    /// The Settings route's state.
    pub settings: Settings,
    pub layout: Layout,
    /// How each session is shown, when not in [`Self::default_view`].
    pub views: HashMap<SessionId, ViewMode>,
    /// The view new sessions start in (`[app] default_view`).
    pub default_view: ViewMode,
    /// What the open sessions' own state says, for the header and the inspector's badges.
    pub facts: HashMap<SessionId, SessionFacts>,
    /// The open sessions' own commands, `(name, description)`, which the palette lists
    /// for the session on screen.
    pub user_commands: HashMap<SessionId, Vec<(String, String)>>,
    /// The user was told that low-memory mode is on (once, ever).
    pub low_memory_told: bool,
    /// The first message, typed while the first session waits for its model's download:
    /// sent once that session opens.
    pub first_message: Option<String>,
    /// config.toml does not read and LOW runs on defaults: the error app banner
    /// (ui-spec.md 6.11), from `AppEvent::ConfigProblem`.
    pub config_problem: Option<low_types::ConfigProblem>,
    pub engine: EngineState,
    /// A default model is configured.
    pub has_model: bool,
    /// The model for new sessions (`--model`); `None` = the configured default.
    pub new_session_model: Option<String>,
    /// The skills last read, and for which project (`None`: the user's own only).
    pub skills: Vec<low_types::SkillInfo>,
    pub skills_project: Option<ProjectId>,
    /// The last memory plan asked of a local model at a context size (the detail panel).
    pub model_plan: Option<ModelPlan>,
    /// A block a link named (`low://session/<id>#6.3`): the session's view scrolls to it
    /// and opens it once it is on screen, then takes it.
    pub reveal: Option<(SessionId, String)>,
    /// Seconds on the app clock, from the last [`AppAction::Tick`].
    pub now: f64,
    pub clock: Clock,
    /// Opens in flight, so a second click does not start a second engine.
    pub(crate) opening: Vec<OpenSession>,
    pub(crate) after_add: Option<AfterAdd>,
    /// Host jobs started from here, and what for.
    pub(crate) jobs: HashMap<JobId, JobPurpose>,
    /// Jobs that finished before the app heard they had started (results kept briefly).
    pub(crate) early: HashMap<JobId, JobEvent>,
    /// The chords of the keyboard map in effect (7.1).
    pub keymap: Keymap,
    pub palette: PaletteState,
    pub switcher: SwitcherState,
    /// Sessions in the order they were put on screen, the most recent first.
    pub recent: Vec<SessionId>,
    /// What notifications keep: settings, focus, what stands for each session (6.7).
    pub notify: NotifyState,
    /// "You're using your ChatGPT plan" is shown: the first sign-in that allows plan use.
    pub plan_welcome: bool,
    /// The trust dialog of a folder opened for the first time, and the open it holds.
    pub trust: super::trust::TrustState,
    /// The question before a chat works in a very broad folder (the home folder), and
    /// the open it holds.
    pub broad: super::broad::BroadState,
    /// Settings › MCP servers.
    pub mcp: super::mcp::McpModel,
    /// Allow everything's confirmation dialog and "Forget confirmations".
    pub permissions: super::permissions::PermissionsModel,
    /// The Usage screen.
    pub usage: super::usage::UsageModel,
    /// The Review tab's kept marks and comment drafts, per session.
    pub review: super::review::ReviewState,
    /// How each open session runs its commands (`Host::session_sandbox`), as the frontend
    /// last read it: the Allow everything dialog says the session's own.
    pub sandboxes: HashMap<SessionId, low_types::SessionSandbox>,
    next_toast: u64,
}

impl AppModel {
    /// A model for a fresh start. Without a default model the app opens on onboarding.
    pub fn new(has_model: bool) -> Self {
        Self {
            route: if has_model {
                Route::Workspace
            } else {
                Route::Onboarding(Step::Welcome)
            },
            projects: Vec::new(),
            projects_loaded: false,
            sessions: BTreeMap::new(),
            archived: BTreeMap::new(),
            sidebar_filter: SidebarFilter::default(),
            elsewhere: HashMap::new(),
            statuses: HashMap::new(),
            details: HashMap::new(),
            agents: HashMap::new(),
            activity: HashMap::new(),
            open: Vec::new(),
            active: None,
            starting: None,
            search: String::new(),
            collapsed: BTreeSet::new(),
            toasts: VecDeque::new(),
            hovered_toast: None,
            onboarding: Onboarding::default(),
            models: ModelsState::default(),
            settings: Settings::default(),
            layout: Layout::default(),
            views: HashMap::new(),
            default_view: ViewMode::Rich,
            facts: HashMap::new(),
            user_commands: HashMap::new(),
            engine: EngineState::Running,
            config_problem: None,
            low_memory_told: false,
            first_message: None,
            has_model,
            new_session_model: None,
            skills: Vec::new(),
            skills_project: None,
            model_plan: None,
            reveal: None,
            now: 0.0,
            clock: Clock::default(),
            opening: Vec::new(),
            after_add: None,
            jobs: HashMap::new(),
            early: HashMap::new(),
            keymap: Keymap::default(),
            palette: PaletteState::default(),
            switcher: SwitcherState::default(),
            recent: Vec::new(),
            notify: NotifyState::default(),
            plan_welcome: false,
            trust: Default::default(),
            broad: Default::default(),
            mcp: Default::default(),
            permissions: Default::default(),
            usage: Default::default(),
            review: Default::default(),
            sandboxes: HashMap::new(),
            next_toast: 1,
        }
    }

    /// What to do at start-up: read the projects and the models to choose, and resume the
    /// session that was on screen last time (the other open ones are resumed when shown).
    pub fn start(&mut self, saved: &SavedState) -> Vec<Effect> {
        self.layout.window = saved.window;
        self.low_memory_told = saved.low_memory_told;
        self.layout.sidebar = saved.sidebar;
        self.layout.inspector = saved.inspector;
        self.review.prefs = saved.review;
        self.collapsed.extend(saved.collapsed.iter().cloned());
        self.recent = saved.recent.iter().take(RECENT_KEPT).cloned().collect();
        for r in &saved.open {
            if !self.open.iter().any(|o| o.id == r.id) {
                self.open.push(OpenRow {
                    id: r.id.clone(),
                    project: r.project.clone(),
                    model: String::new(),
                    live: false,
                    title: None,
                    draft: false,
                });
            }
            if let Some(v) = saved.views.get(&r.id) {
                self.views.insert(r.id.clone(), *v);
            }
            if let Some(k) = saved.kept.get(&r.id).filter(|k| !k.is_empty()) {
                let review = self.review.sessions.entry(r.id.clone()).or_default();
                review.kept.extend(k.iter().cloned());
            }
        }
        self.active = saved
            .active
            .clone()
            .filter(|a| self.open.iter().any(|o| &o.id == a));
        let mut fx = vec![Effect::LoadProjects, Effect::LoadModelRows];
        if self.route == Route::Workspace
            && let Some(row) = self.active_row().cloned()
        {
            fx.extend(self.resume(&row.project, &row.id));
        }
        fx
    }

    /// What `app.toml` should contain now.
    pub fn saved(&self) -> SavedState {
        // A draft is not kept: quitting discards it.
        let kept = || self.open.iter().filter(|o| !o.draft);
        SavedState {
            v: STATE_VERSION,
            active: self
                .active
                .clone()
                .filter(|a| self.open_row(a).is_some_and(|o| !o.draft)),
            collapsed: self.collapsed.iter().cloned().collect(),
            recent: self.recent.clone(),
            window: self.layout.window,
            low_memory_told: self.low_memory_told,
            sidebar: self.layout.sidebar,
            inspector: self.layout.inspector,
            review: self.review.prefs,
            views: kept()
                .filter_map(|o| {
                    let v = self.view(&o.id);
                    (v != ViewMode::Rich).then(|| (o.id.clone(), v))
                })
                .collect(),
            kept: kept()
                .filter_map(|o| {
                    let r = self.review.of(&o.id).filter(|r| !r.kept.is_empty())?;
                    Some((o.id.clone(), r.kept.iter().cloned().collect()))
                })
                .collect(),
            open: kept()
                .map(|o| OpenRef {
                    project: o.project.clone(),
                    id: o.id.clone(),
                })
                .collect(),
        }
    }

    pub fn project(&self, id: &ProjectId) -> Option<&Project> {
        self.projects.iter().find(|p| &p.id == id)
    }

    pub fn status(&self, id: &SessionId) -> SessionStatus {
        self.statuses.get(id).copied().unwrap_or_default()
    }

    /// Which of the nine states a session is in: its status, or "Disconnected" while the
    /// engine is down.
    pub fn row_state(&self, id: &SessionId) -> RowState {
        RowState::of(self.status(id), self.engine.is_down())
    }

    pub fn open_row(&self, id: &SessionId) -> Option<&OpenRow> {
        self.open.iter().find(|o| &o.id == id)
    }

    pub fn active_row(&self) -> Option<&OpenRow> {
        self.active.as_ref().and_then(|a| self.open_row(a))
    }

    /// Whether the session is a draft: new, with nothing said in it ([`OpenRow::draft`]).
    pub fn is_draft(&self, id: &SessionId) -> bool {
        self.open_row(id).is_some_and(|o| o.draft)
    }

    pub fn is_live(&self, id: &SessionId) -> bool {
        self.open_row(id).is_some_and(|o| o.live)
    }

    /// How a session is shown.
    pub fn view(&self, id: &SessionId) -> ViewMode {
        self.views.get(id).copied().unwrap_or(self.default_view)
    }

    /// What the session's own state says (nothing until its view has reported).
    pub fn facts(&self, id: &SessionId) -> SessionFacts {
        self.facts.get(id).copied().unwrap_or_default()
    }

    /// The session's permission mode, as its own state says: Ask until its view reports.
    pub fn mode(&self, id: &SessionId) -> PermissionMode {
        self.facts(id).mode
    }

    /// How session `id` runs its commands, as the host last said: the sandbox it was opened
    /// with, never the one Settings has now (`None`: not said).
    pub fn sandbox_of(&self, id: &SessionId) -> Option<&low_types::SessionSandbox> {
        self.sandboxes.get(id)
    }

    /// Whether commands run inside the OS sandbox: it is on and its check passed, as the
    /// host last said (`None`: not said yet). The idle status line of a session in Allow
    /// everything says it ("Allow everything · sandbox on").
    pub fn sandbox_on(&self) -> Option<bool> {
        self.settings
            .facts
            .sandbox
            .as_ref()
            .map(|s| s.enabled && s.state == low_types::SandboxState::Verified)
    }

    /// The saved record of a session, if it has one.
    pub fn meta(&self, id: &SessionId) -> Option<&SessionMeta> {
        self.sessions
            .values()
            .flatten()
            .chain(self.archived.values().flatten())
            .find(|m| &m.id == id)
    }

    /// The project a session belongs to, from the open sessions or the saved ones.
    pub fn project_of(&self, id: &SessionId) -> Option<&ProjectId> {
        self.open_row(id).map(|o| &o.project).or_else(|| {
            self.sessions
                .iter()
                .chain(&self.archived)
                .find(|(_, list)| list.iter().any(|m| &m.id == id))
                .map(|(p, _)| p)
        })
    }

    /// A session's title for display.
    pub fn title(&self, id: &SessionId) -> String {
        let live = self.open_row(id).and_then(|o| o.title.as_deref());
        let saved = || self.meta(id).map(|m| m.title.as_str());
        live.map(str::trim)
            .filter(|t| !t.is_empty())
            .or_else(|| saved().map(str::trim).filter(|t| !t.is_empty()))
            .unwrap_or("New session")
            .to_string()
    }

    /// "project › session" for the header.
    pub fn heading(&self) -> Option<(String, String)> {
        let row = self.active_row()?;
        let project = self
            .project(&row.project)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "(unknown folder)".into());
        Some((project, self.title(&row.id)))
    }

    /// The project new sessions go to: the one on screen, else the most recent.
    pub fn current_project(&self) -> Option<&ProjectId> {
        let starting = match &self.starting {
            Some(Starting::Project(p)) => Some(p),
            _ => None,
        };
        self.active_row()
            .map(|r| &r.project)
            .or(starting)
            .or_else(|| self.projects.first().map(|p| &p.id))
    }

    /// The brand row's status light (ui-spec.md 6.1.1): from every session's state.
    pub fn brand_light(&self) -> crate::brand::Light {
        crate::brand::Light::of(self.statuses.values().copied())
    }

    /// How many sessions need the user: it prefixes the window title (ui-spec.md 6.7).
    pub fn need_you(&self) -> usize {
        self.statuses.values().filter(|s| s.needs_user()).count()
    }

    /// The window's title: "LOW", or "(2) LOW" while two sessions need the user.
    pub fn window_title(&self) -> String {
        match self.need_you() {
            0 => "LOW".to_string(),
            n => format!("({n}) LOW"),
        }
    }

    /// The sidebar's contents, filtered by the search text: open sessions that are not
    /// saved yet first, then the saved ones, newest first. Searching keeps the sessions
    /// whose title has the query's letters in order, and the projects that have one,
    /// shown open (ui-spec.md 6.1.1).
    pub fn sidebar(&self) -> Vec<ProjectEntry<'_>> {
        let q = self.search.trim();
        let mut out = Vec::new();
        for p in &self.projects {
            let saved = self.sessions.get(&p.id).map(Vec::as_slice).unwrap_or(&[]);
            let mut sessions: Vec<SessionEntry> = self
                .open
                .iter()
                .filter(|o| o.project == p.id && !saved.iter().any(|m| m.id == o.id))
                .map(|o| self.entry(&o.id))
                .collect();
            sessions.extend(saved.iter().map(|m| self.entry(&m.id)));
            // "Show archived": a project's archived sessions after the others.
            if self.sidebar_filter.show_archived {
                let archived = self.archived.get(&p.id).map(Vec::as_slice).unwrap_or(&[]);
                for m in archived {
                    if !sessions.iter().any(|s| s.id == m.id) {
                        let mut e = self.entry(&m.id);
                        e.archived = true;
                        sessions.push(e);
                    }
                }
            }
            let need_you = sessions.iter().filter(|s| s.status.needs_user()).count();
            if !q.is_empty() {
                sessions.retain_mut(|s| match rows::matches(q, &s.title) {
                    Some(at) => {
                        s.matched = at;
                        true
                    }
                    None => false,
                });
                if sessions.is_empty() {
                    continue;
                }
            }
            out.push(ProjectEntry {
                project: p,
                collapsed: self.collapsed.contains(&p.id) && q.is_empty(),
                loading: !self.sessions.contains_key(&p.id),
                need_you,
                sessions,
            });
        }
        out
    }

    /// Every session the sidebar lists, in its order (Mod+1 to Mod+9, the session above
    /// or below, the next that needs the user).
    pub fn sidebar_order(&self) -> Vec<(ProjectId, SessionId)> {
        if self.sidebar_filter.recent_first {
            return self
                .sidebar_recent()
                .into_iter()
                .map(|(p, s)| (p.id.clone(), s.id))
                .collect();
        }
        self.sidebar()
            .into_iter()
            .filter(|p| !p.collapsed)
            .flat_map(|p| {
                let pid = p.project.id.clone();
                p.sessions.into_iter().map(move |s| (pid.clone(), s.id))
            })
            .collect()
    }

    /// "Most recent first": the sidebar's sessions in one list, the most recently active
    /// first, with their projects; folded projects are listed too (ui-spec.md 6.1.1).
    pub fn sidebar_recent(&self) -> Vec<(&Project, SessionEntry)> {
        let mut all: Vec<(&Project, SessionEntry)> = self
            .sidebar()
            .into_iter()
            .flat_map(|p| {
                let project = p.project;
                p.sessions.into_iter().map(move |s| (project, s))
            })
            .collect();
        // Sessions not saved yet have no time: they are the newest. The sort is stable.
        all.sort_by_key(|(_, s)| {
            std::cmp::Reverse(if s.updated > 0 { s.updated } else { i64::MAX })
        });
        all
    }

    /// The filter button's value (ui-spec.md 8.3): "Grouped by project, archived shown".
    pub fn sidebar_filter_words(&self) -> String {
        let f = self.sidebar_filter;
        let grouping = if f.recent_first {
            "Most recent first"
        } else {
            "Grouped by project"
        };
        if f.show_archived {
            format!("{grouping}, archived shown")
        } else {
            grouping.to_string()
        }
    }

    fn entry(&self, id: &SessionId) -> SessionEntry {
        let meta = self.meta(id);
        let open = self.open_row(id);
        let model = open
            .map(|o| o.model.as_str())
            .filter(|m| !m.is_empty())
            .or(meta.map(|m| m.model.as_str()))
            .unwrap_or("");
        let updated = meta
            .map(|m| m.updated)
            .unwrap_or(0)
            .max(self.activity.get(id).copied().unwrap_or(0));
        SessionEntry {
            id: id.clone(),
            title: self.title(id),
            status: self.status(id),
            open: open.is_some(),
            active: self.active.as_ref() == Some(id),
            state: self.row_state(id),
            detail: self.details.get(id).cloned(),
            model: rows::short_model(model).to_string(),
            turns: meta.map(|m| m.turns).unwrap_or(0),
            updated,
            matched: Vec::new(),
            archived: false,
            mode: self.mode(id),
        }
    }

    /// The session on screen is open in another LOW process: the chat area's empty state
    /// (ui-spec.md 6.11), its title and its text naming the program and its process, in
    /// the words of 12.5.
    pub fn open_elsewhere(&self) -> Option<(&'static str, String)> {
        let id = self.active.as_ref()?;
        if self.is_live(id) {
            return None;
        }
        let h = self.elsewhere.get(id)?;
        let program = match h.app.as_deref() {
            // `low -p` (`headless`) runs in a terminal too.
            Some("terminal" | "interactive" | "headless") => "low in a terminal",
            Some("app") => "the LOW app",
            _ => "another LOW process",
        };
        Some((
            "This session is open elsewhere",
            format!("It is in use by {program} (process {}).", h.pid),
        ))
    }

    /// The inspector's tab, and whether it is shown at the window's width.
    pub fn inspector_shown(&self) -> Option<InspectorTab> {
        self.layout
            .shown(crate::group::Pane::Inspector)
            .then_some(self.layout.inspector.tab)
    }

    pub(crate) fn toast(&mut self, level: Level, text: impl Into<String>) -> Option<u64> {
        self.toast_with(level, text, None)
    }

    /// The first session waits for the download of its model (onboarding's "Start" was
    /// pressed before it finished): the chat area takes its first message meanwhile.
    pub fn waits_for_download(&self) -> bool {
        self.starting.is_some()
            && self.onboarding.first_session.is_some()
            && self.onboarding.download_banner().is_some()
    }

    /// Low-memory mode is on (ui-spec.md 10.3): the user is told once, by a neutral toast.
    pub fn tell_low_memory(&mut self) -> Vec<Effect> {
        if self.low_memory_told {
            return Vec::new();
        }
        self.low_memory_told = true;
        self.toast(Level::Info, LOW_MEMORY_ON);
        vec![Effect::SaveState]
    }

    /// A toast with a button, e.g. "Undo".
    pub fn toast_with(
        &mut self,
        level: Level,
        text: impl Into<String>,
        action: Option<ToastAction>,
    ) -> Option<u64> {
        let until = match level {
            Level::Info | Level::Warn => {
                Some(self.now + f64::from(Tokens::get().motion.toast_ms) / 1000.0)
            }
            Level::Error => None,
        };
        let text = text.into();
        // The same message twice in a row is shown once.
        if action.is_none() && self.toasts.back().is_some_and(|t| t.text == text) {
            return None;
        }
        let id = self.next_toast;
        self.toasts.push_back(Toast {
            id,
            level,
            title: None,
            text,
            until,
            action,
        });
        self.next_toast += 1;
        // Three at most: a fourth removes the oldest (ui-spec.md 5.15).
        while self.toasts.len() > Tokens::get().layout.toast_max {
            self.toasts.pop_front();
        }
        Some(id)
    }

    /// A notification shown as a toast: a title, the text, and "Show", which opens the
    /// session (ui-spec.md 6.7). Returns its id.
    pub(crate) fn session_toast(
        &mut self,
        level: Level,
        title: &str,
        text: String,
        project: ProjectId,
        session: SessionId,
    ) -> Option<u64> {
        let show = ToastAction {
            label: "Show".into(),
            then: UiAction::SelectSession {
                project,
                id: session,
            },
        };
        let id = self.toast_with(level, text, Some(show))?;
        if let Some(t) = self.toasts.iter_mut().find(|t| t.id == id) {
            t.title = Some(title.to_string());
        }
        Some(id)
    }

    /// When the next toast expires, so the frontend can draw one frame then.
    pub fn next_expiry(&self) -> Option<f64> {
        self.toasts
            .iter()
            .filter(|t| Some(t.id) != self.hovered_toast)
            .filter_map(|t| t.until)
            .min_by(f64::total_cmp)
    }

    /// Effects to resume a saved session (none when it runs or is being opened).
    pub(crate) fn resume(&mut self, project: &ProjectId, id: &SessionId) -> Vec<Effect> {
        if self.is_live(id)
            || self
                .opening
                .iter()
                .any(|r| matches!(r, OpenSession::Resume { id: x, .. } if x == id))
        {
            return Vec::new();
        }
        let req = OpenSession::Resume {
            project: project.clone(),
            id: id.clone(),
        };
        self.opening.push(req.clone());
        vec![Effect::Open(req)]
    }

    /// The model manager's state, for other screens (the inspector's Model tab reads the
    /// overview from it).
    pub fn models(&self) -> &ModelsState {
        &self.models
    }

    /// Feed an action, for code that holds the model directly.
    pub fn apply(&mut self, action: AppAction) -> Vec<Effect> {
        super::reduce(self, action)
    }
}
