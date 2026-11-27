//! The app's state: projects, their sessions, which are open, what is on screen.

use super::action::{AppAction, Effect};
use super::layout::{Layout, OpenRef, STATE_VERSION, SavedState};
use super::onboarding::{JobPurpose, Onboarding, Step};
use low_types::{
    JobEvent, JobId, Level, OpenSession, Project, ProjectId, SessionId, SessionMeta, SessionStatus,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;

/// Which page fills the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Onboarding(Step),
    Workspace,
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
}

/// A short message in a corner of the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Toast {
    pub id: u64,
    pub level: Level,
    pub text: String,
    /// When it goes away, on the [`AppAction::Tick`] clock; `None` = when dismissed.
    pub until: Option<f64>,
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
}

/// One project in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectEntry<'a> {
    pub project: &'a Project,
    pub collapsed: bool,
    pub sessions: Vec<SessionEntry>,
}

/// One session in the sidebar.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionEntry {
    pub id: SessionId,
    pub title: String,
    pub status: SessionStatus,
    pub open: bool,
    pub active: bool,
}

#[derive(Debug)]
pub struct AppModel {
    pub route: Route,
    /// Pinned first, then the most recently opened.
    pub projects: Vec<Project>,
    /// Saved sessions per project, newest first.
    pub sessions: BTreeMap<ProjectId, Vec<SessionMeta>>,
    pub statuses: HashMap<SessionId, SessionStatus>,
    /// Open sessions, in the order they were opened (the Ctrl+Tab order).
    pub open: Vec<OpenRow>,
    /// The session on screen.
    pub active: Option<SessionId>,
    pub starting: Option<Starting>,
    /// The sidebar's search text.
    pub search: String,
    pub collapsed: BTreeSet<ProjectId>,
    pub toasts: VecDeque<Toast>,
    pub onboarding: Onboarding,
    pub layout: Layout,
    /// A default model is configured.
    pub has_model: bool,
    /// The model for new sessions (`--model`); `None` = the configured default.
    pub new_session_model: Option<String>,
    /// Seconds on the app clock, from the last [`AppAction::Tick`].
    pub now: f64,
    /// Opens in flight, so a second click does not start a second engine.
    pub(crate) opening: Vec<OpenSession>,
    pub(crate) after_add: Option<AfterAdd>,
    /// Host jobs started from here, and what for.
    pub(crate) jobs: HashMap<JobId, JobPurpose>,
    /// Jobs that finished before the app heard they had started (results kept briefly).
    pub(crate) early: HashMap<JobId, JobEvent>,
    next_toast: u64,
}

const INFO_SECS: f64 = 6.0;
const WARN_SECS: f64 = 10.0;
pub(crate) const MAX_TOASTS: usize = 4;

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
            sessions: BTreeMap::new(),
            statuses: HashMap::new(),
            open: Vec::new(),
            active: None,
            starting: None,
            search: String::new(),
            collapsed: BTreeSet::new(),
            toasts: VecDeque::new(),
            onboarding: Onboarding::default(),
            layout: Layout::default(),
            has_model,
            new_session_model: None,
            now: 0.0,
            opening: Vec::new(),
            after_add: None,
            jobs: HashMap::new(),
            early: HashMap::new(),
            next_toast: 1,
        }
    }

    /// What to do at start-up: read the projects, and resume the session that was on
    /// screen last time (the other open ones are resumed when shown).
    pub fn start(&mut self, saved: &SavedState) -> Vec<Effect> {
        self.layout.window = saved.window;
        self.layout.sidebar = saved.sidebar;
        for r in &saved.open {
            if !self.open.iter().any(|o| o.id == r.id) {
                self.open.push(OpenRow {
                    id: r.id.clone(),
                    project: r.project.clone(),
                    model: String::new(),
                    live: false,
                    title: None,
                });
            }
        }
        self.active = saved
            .active
            .clone()
            .filter(|a| self.open.iter().any(|o| &o.id == a));
        let mut fx = vec![Effect::LoadProjects];
        if self.route == Route::Workspace
            && let Some(row) = self.active_row().cloned()
        {
            fx.extend(self.resume(&row.project, &row.id));
        }
        fx
    }

    /// What `app.toml` should contain now.
    pub fn saved(&self) -> SavedState {
        SavedState {
            v: STATE_VERSION,
            active: self.active.clone(),
            window: self.layout.window,
            sidebar: self.layout.sidebar,
            open: self
                .open
                .iter()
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

    pub fn open_row(&self, id: &SessionId) -> Option<&OpenRow> {
        self.open.iter().find(|o| &o.id == id)
    }

    pub fn active_row(&self) -> Option<&OpenRow> {
        self.active.as_ref().and_then(|a| self.open_row(a))
    }

    pub fn is_live(&self, id: &SessionId) -> bool {
        self.open_row(id).is_some_and(|o| o.live)
    }

    /// The project a session belongs to, from the open sessions or the saved ones.
    pub fn project_of(&self, id: &SessionId) -> Option<&ProjectId> {
        self.open_row(id).map(|o| &o.project).or_else(|| {
            self.sessions
                .iter()
                .find(|(_, list)| list.iter().any(|m| &m.id == id))
                .map(|(p, _)| p)
        })
    }

    /// A session's title for display.
    pub fn title(&self, id: &SessionId) -> String {
        let live = self.open_row(id).and_then(|o| o.title.as_deref());
        let saved = || {
            self.sessions
                .values()
                .flatten()
                .find(|m| &m.id == id)
                .map(|m| m.title.as_str())
        };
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

    /// The sidebar's contents, filtered by the search text: open sessions that are not
    /// saved yet first, then the saved ones, newest first.
    pub fn sidebar(&self) -> Vec<ProjectEntry<'_>> {
        let q = self.search.trim().to_lowercase();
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
            let name_hit = q.is_empty() || p.name.to_lowercase().contains(&q);
            if !name_hit {
                sessions.retain(|s| s.title.to_lowercase().contains(&q));
                if sessions.is_empty() {
                    continue;
                }
            }
            out.push(ProjectEntry {
                project: p,
                collapsed: self.collapsed.contains(&p.id) && q.is_empty(),
                sessions,
            });
        }
        out
    }

    fn entry(&self, id: &SessionId) -> SessionEntry {
        SessionEntry {
            id: id.clone(),
            title: self.title(id),
            status: self.status(id),
            open: self.open_row(id).is_some(),
            active: self.active.as_ref() == Some(id),
        }
    }

    pub(crate) fn toast(&mut self, level: Level, text: impl Into<String>) {
        let until = match level {
            Level::Info => Some(self.now + INFO_SECS),
            Level::Warn => Some(self.now + WARN_SECS),
            Level::Error => None,
        };
        let text = text.into();
        // The same message twice in a row is shown once.
        if self.toasts.back().is_some_and(|t| t.text == text) {
            return;
        }
        self.toasts.push_back(Toast {
            id: self.next_toast,
            level,
            text,
            until,
        });
        self.next_toast += 1;
        while self.toasts.len() > MAX_TOASTS {
            self.toasts.pop_front();
        }
    }

    /// When the next toast expires, so the frontend can draw one frame then.
    pub fn next_expiry(&self) -> Option<f64> {
        self.toasts
            .iter()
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

    /// Feed an action, for code that holds the model directly.
    pub fn apply(&mut self, action: AppAction) -> Vec<Effect> {
        super::reduce(self, action)
    }
}
