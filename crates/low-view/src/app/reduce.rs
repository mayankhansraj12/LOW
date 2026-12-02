//! [`reduce`]: the only place the app model changes.

use super::action::{AppAction, Effect, HostChange, Outcome, Request, TerminalOutcome, UiAction};
use super::layout::{InspectorTab, WindowSize, clamp_width};
use super::model::{AfterAdd, AppModel, Clock, EngineState, OpenRow, Route, Starting, ToastAction};
use super::models::{FileList, LOOKUP, ModelsAction, PullEnd, ServerOp};
use super::onboarding::{self, JobPurpose, Step, models_page_effects, reduce as onboarding};
use super::{notify, overlays};
use crate::group::{Pane, WidthClass};
use low_types::{
    AppEvent, JobEvent, JobId, JobSpec, Level, OpenSession, ProjectFlags, ProjectId, SessionId,
    SessionStatus,
};

/// Finished jobs kept while the app waits to hear they started (normally none).
const EARLY_JOBS: usize = 16;

/// Apply one action to the model and return the work it asks for, in order.
pub fn reduce(m: &mut AppModel, action: AppAction) -> Vec<Effect> {
    let before = m.active.clone();
    let mut fx = match action {
        AppAction::Host(e) => host(m, e),
        AppAction::Ui(a) => ui(m, a),
        AppAction::Done(o) => done(m, o),
        AppAction::Tick { now } => {
            m.now = now;
            let held = m.hovered_toast;
            m.toasts
                .retain(|t| Some(t.id) == held || t.until.is_none_or(|u| u > now));
            Vec::new()
        }
        AppAction::Clock { unix, utc_offset } => {
            m.clock = Clock { unix, utc_offset };
            Vec::new()
        }
        AppAction::SessionFacts { id, facts } => {
            let before = m.facts.insert(id.clone(), facts).unwrap_or_default();
            // Something was said in a draft: it is a session now, kept and restored.
            let mut saved = Vec::new();
            if facts.talked
                && let Some(row) = m.open.iter_mut().find(|o| o.id == id && o.draft)
            {
                row.draft = false;
                saved.push(Effect::SaveState);
            }
            let first =
                before.files == 0 && before.todos == 0 && (facts.files > 0 || facts.todos > 0);
            // It opens once by itself, the first time the session on screen changes a file
            // or makes a plan (ui-spec.md 4.4); it takes no room from the sidebar.
            if first && m.layout.inspector.auto && on_screen(m, &id) {
                let inspector = &mut m.layout.inspector;
                inspector.auto = false;
                inspector.visible = true;
                inspector.tab = if facts.files > 0 {
                    InspectorTab::Review
                } else {
                    InspectorTab::Plan
                };
                return vec![Effect::SaveState];
            }
            saved
        }
        AppAction::SessionCommands { id, commands } => {
            m.user_commands.insert(id, commands);
            Vec::new()
        }
        AppAction::SessionModel { id, model } => {
            // What Stop counts and "Use in this session" checks follow the switch.
            if let Some(row) = m.open.iter_mut().find(|o| o.id == id) {
                row.model = model;
            }
            Vec::new()
        }
        AppAction::External(request) => super::external::reduce(m, request),
        AppAction::Engine(state) => {
            let was_down = m.engine.is_down();
            m.engine = state;
            if was_down && !m.engine.is_down() {
                m.toast(Level::Info, "Engine restarted. Your sessions were resumed.");
            }
            Vec::new()
        }
    };
    // A session that came on screen: the order of use, and its notification withdrawn.
    if m.active != before {
        fx.extend(overlays::shown(m));
    }
    // A new chat in a very broad folder waits for "This is your home folder." first, and
    // an undecided folder's first session for "Trust this folder?".
    let fx = super::broad::hold(m, fx);
    super::trust::hold(m, fx)
}

fn on_screen(m: &AppModel, id: &SessionId) -> bool {
    m.route == Route::Workspace && m.active.as_ref() == Some(id)
}

/// A finished turn stops being "unread" once the session is on screen.
fn mark_seen(m: &mut AppModel, id: &SessionId) {
    if let Some(s) = m.statuses.get_mut(id)
        && *s == SessionStatus::Finished
    {
        *s = SessionStatus::Idle;
        m.details.remove(id);
    }
}

fn host(m: &mut AppModel, e: AppEvent) -> Vec<Effect> {
    match e {
        AppEvent::SessionOpened { id, model, .. } => {
            // Rows are added by the open's own result (`Outcome::Opened`); a row that is
            // gone was closed while it opened.
            if let Some(row) = m.open.iter_mut().find(|o| o.id == id) {
                row.live = true;
                row.model = model;
            }
            Vec::new()
        }
        AppEvent::OpenFailed { project, error } => {
            if m.starting == Some(Starting::Project(project)) {
                m.starting = None;
            }
            m.toast(Level::Error, format!("Could not open the session: {error}"));
            Vec::new()
        }
        AppEvent::SessionClosed { id } => {
            if let Some(row) = m.open.iter_mut().find(|o| o.id == id) {
                row.live = false;
            }
            if m.status(&id).is_active() {
                m.statuses.insert(id.clone(), SessionStatus::Idle);
                m.details.remove(&id);
            }
            m.agents.remove(&id);
            notify::closed(m, &id)
        }
        AppEvent::Status {
            id,
            status,
            detail,
            agents,
        } => {
            match agents {
                0 => m.agents.remove(&id),
                n => m.agents.insert(id.clone(), n),
            };
            let previous = m.status(&id);
            let shown = if status == SessionStatus::Finished && on_screen(m, &id) {
                SessionStatus::Idle
            } else {
                status
            };
            m.statuses.insert(id.clone(), shown);
            match detail.clone().filter(|_| shown != SessionStatus::Idle) {
                Some(d) => m.details.insert(id.clone(), d),
                None => m.details.remove(&id),
            };
            if m.clock.unix > 0 {
                m.activity.insert(id.clone(), m.clock.unix);
            }
            let mut fx = notify::status(m, &id, previous, status, detail.as_deref());
            // A run that ended changes the Usage page's figures.
            fx.extend(super::usage::status_changed(m, previous, status));
            fx
        }
        AppEvent::Titled { id, title } => {
            for list in m.sessions.values_mut() {
                if let Some(meta) = list.iter_mut().find(|s| s.id == id) {
                    meta.title = title.clone();
                }
            }
            if let Some(row) = m.open.iter_mut().find(|o| o.id == id) {
                row.title = Some(title);
            }
            Vec::new()
        }
        AppEvent::SessionsChanged { project } => {
            let mut fx = vec![Effect::LoadSessions(project.clone())];
            if m.sidebar_filter.show_archived {
                fx.push(Effect::LoadArchived(project));
            }
            fx
        }
        AppEvent::ProjectsChanged => vec![Effect::LoadProjects],
        AppEvent::Notice { level, text } => {
            // A ChatGPT plan's usage limit points at its settings: "Manage usage" opens them.
            let action = text
                .contains(low_types::CHATGPT_USAGE_URL)
                .then(|| ToastAction {
                    label: super::chatgpt::MANAGE_USAGE.into(),
                    then: UiAction::OpenUrl(low_types::CHATGPT_USAGE_URL.into()),
                });
            m.toast_with(level, text, action);
            Vec::new()
        }
        AppEvent::Job { id, event } => job_event(m, id, event),
        AppEvent::Server { model, state } => super::models::server_event(m, model, state),
        AppEvent::ModelsChanged => vec![Effect::LoadModelRows],
        AppEvent::Queue {
            model,
            holder,
            waiting,
        } => super::models::queue_event(m, model, holder, waiting),
        AppEvent::External(request) => super::external::reduce(m, request),
        AppEvent::ConfigProblem { problem } => {
            m.config_problem = problem;
            Vec::new()
        }
        AppEvent::McpChanged => super::mcp::changed(m),
        AppEvent::Sandbox(status) => {
            m.settings.facts.sandbox = Some(status);
            m.settings.checking_sandbox = false;
            Vec::new()
        }
    }
}

fn job_event(m: &mut AppModel, id: JobId, event: JobEvent) -> Vec<Effect> {
    // The Usage screen's import of older sessions.
    if let Some(fx) = super::usage::job_event(m, id, &event) {
        return fx;
    }
    let event = match super::settings::job_event(m, id, event) {
        Ok(fx) => return fx,
        Err(event) => event,
    };
    // Every pull has a row in the model manager, whichever page started it; a model it
    // added changes the overview.
    let mut fx = Vec::new();
    match m.models.job(id, &event, m.now) {
        Some(PullEnd::Added) if m.models.overview.is_some() => fx.push(Effect::LoadModels),
        // A failed download says so in its row and a toast (ui-spec.md 6.11).
        Some(PullEnd::Failed(reason)) => {
            m.toast(Level::Error, reason);
        }
        _ => {}
    }
    fx.extend(purpose_event(m, id, event));
    fx
}

fn purpose_event(m: &mut AppModel, id: JobId, event: JobEvent) -> Vec<Effect> {
    let Some(purpose) = m.jobs.get(&id).cloned() else {
        // A job can finish before the app hears it started; keep the result for then.
        if matches!(event, JobEvent::Finished { .. }) && m.early.len() < EARLY_JOBS {
            m.early.insert(id, event);
        }
        return Vec::new();
    };
    if matches!(event, JobEvent::Finished { .. }) {
        m.jobs.remove(&id);
    }
    // Every job the app starts is onboarding's: key checks, model lists and downloads.
    onboarding::job_event(m, id, purpose, event)
}

/// Choosing a session closes the sidebar's drawer (ui-spec.md 4.5).
fn close_sidebar_drawer(m: &mut AppModel) {
    if m.layout.drawer == Some(Pane::Sidebar) {
        m.layout.drawer = None;
    }
}

/// The draft on screen, if one is and it is not `keep`, is discarded: its engine stops,
/// its row goes, and nothing of it was saved. The caller puts something else on screen.
fn leave_draft(m: &mut AppModel, keep: Option<&SessionId>) -> Vec<Effect> {
    let Some(id) = m
        .active
        .clone()
        .filter(|a| Some(a) != keep && m.is_draft(a))
    else {
        return Vec::new();
    };
    m.open.retain(|o| o.id != id);
    m.statuses.remove(&id);
    m.details.remove(&id);
    m.agents.remove(&id);
    m.facts.remove(&id);
    m.user_commands.remove(&id);
    m.views.remove(&id);
    m.recent.retain(|r| *r != id);
    m.active = None;
    vec![Effect::Close(id)]
}

/// Put a session on screen, resuming it if no engine runs for it. A draft left behind is
/// discarded.
pub(super) fn select(m: &mut AppModel, project: ProjectId, id: SessionId) -> Vec<Effect> {
    let mut left = leave_draft(m, Some(&id));
    m.starting = None;
    if m.open_row(&id).is_none() {
        m.open.push(OpenRow {
            id: id.clone(),
            project: project.clone(),
            model: String::new(),
            live: false,
            title: None,
            draft: false,
        });
    }
    m.active = Some(id.clone());
    if !matches!(m.route, Route::Onboarding(_)) {
        m.route = Route::Workspace;
    }
    close_sidebar_drawer(m);
    mark_seen(m, &id);
    left.extend(m.resume(&project, &id));
    left.push(Effect::SaveState);
    left
}

/// "New session": on a draft of the same project already, it only shows it.
pub(super) fn new_session(m: &mut AppModel, project: ProjectId) -> Vec<Effect> {
    if !m.engine.is_down()
        && m.active_row()
            .is_some_and(|r| r.draft && r.project == project)
    {
        if !matches!(m.route, Route::Onboarding(_)) {
            m.route = Route::Workspace;
        }
        close_sidebar_drawer(m);
        return Vec::new();
    }
    let model = m.new_session_model.clone();
    new_session_with(m, project, model)
}

/// A new session in a project, with a model of its own (`None`: the default). It opens as
/// a draft, and a draft on screen is discarded.
pub(super) fn new_session_with(
    m: &mut AppModel,
    project: ProjectId,
    model: Option<String>,
) -> Vec<Effect> {
    if m.engine.is_down() {
        // "New session" is disabled while the engine is down (ui-spec.md 6.11).
        return Vec::new();
    }
    let mut left = leave_draft(m, None);
    m.starting = Some(Starting::Project(project.clone()));
    if !matches!(m.route, Route::Onboarding(_)) {
        m.route = Route::Workspace;
    }
    let busy = m
        .opening
        .iter()
        .any(|r| matches!(r, OpenSession::New { project: p, .. } if *p == project));
    if busy {
        return left;
    }
    let req = OpenSession::New {
        profile: None,
        project,
        model,
    };
    m.opening.push(req.clone());
    left.push(Effect::Open(req));
    left
}

pub(super) fn add_folder_then_start(m: &mut AppModel, path: std::path::PathBuf) -> Vec<Effect> {
    m.after_add = Some(AfterAdd::NewSession);
    m.starting = Some(Starting::Folder(path.clone()));
    vec![Effect::AddProject(path)]
}

fn cycle(m: &mut AppModel, forward: bool) -> Vec<Effect> {
    let n = m.open.len();
    if n == 0 {
        return Vec::new();
    }
    let current = m
        .active
        .as_ref()
        .and_then(|a| m.open.iter().position(|o| &o.id == a));
    let i = match (current, forward) {
        (Some(c), true) => (c + 1) % n,
        (Some(c), false) => (c + n - 1) % n,
        (None, true) => 0,
        (None, false) => n - 1,
    };
    let row = m.open[i].clone();
    select(m, row.project, row.id)
}

fn close(m: &mut AppModel, id: SessionId) -> Vec<Effect> {
    let Some(pos) = m.open.iter().position(|o| o.id == id) else {
        return Vec::new();
    };
    let row = m.open.remove(pos);
    m.opening
        .retain(|r| !matches!(r, OpenSession::Resume { id: x, .. } if *x == id));
    m.statuses.remove(&id);
    m.details.remove(&id);
    m.agents.remove(&id);
    m.facts.remove(&id);
    m.user_commands.remove(&id);
    m.views.remove(&id);
    let mut fx = Vec::new();
    if row.live {
        fx.push(Effect::Close(id.clone()));
    }
    if m.active.as_ref() == Some(&id) {
        m.active = None;
        let next = m
            .open
            .get(pos)
            .or_else(|| pos.checked_sub(1).and_then(|i| m.open.get(i)))
            .cloned();
        if let Some(n) = next {
            m.active = Some(n.id.clone());
            mark_seen(m, &n.id);
            fx.extend(m.resume(&n.project, &n.id));
        }
    }
    fx.push(Effect::SaveState);
    fx
}

/// A session did not open: it leaves the opening list and the sidebar's open rows, and a
/// toast says why.
fn open_failed(m: &mut AppModel, request: OpenSession, error: &str) -> Vec<Effect> {
    m.opening.retain(|r| *r != request);
    match &request {
        OpenSession::New { project, .. } => {
            if m.starting == Some(Starting::Project(project.clone())) {
                m.starting = None;
            }
        }
        OpenSession::Resume { id, .. } => {
            m.open.retain(|o| o.id != *id || o.live);
            if m.active.as_ref() == Some(id) && !m.is_live(id) {
                m.active = None;
            }
        }
    }
    m.toast(Level::Error, format!("Could not open the session: {error}"));
    vec![Effect::SaveState]
}

/// Archive a session: it stops if it runs, leaves the sidebar, and a toast offers Undo.
/// One that was never saved has nothing to archive and is only closed.
fn archive(m: &mut AppModel, id: SessionId) -> Vec<Effect> {
    let Some(project) = m.project_of(&id).cloned() else {
        return Vec::new();
    };
    let saved = m
        .sessions
        .get(&project)
        .is_some_and(|l| l.iter().any(|s| s.id == id));
    let mut fx = close(m, id.clone());
    if saved {
        if let Some(list) = m.sessions.get_mut(&project) {
            list.retain(|s| s.id != id);
        }
        fx.push(Effect::ArchiveSession {
            project: project.clone(),
            id: id.clone(),
            archived: true,
        });
        m.toast_with(
            Level::Info,
            "Session archived",
            Some(ToastAction {
                label: "Undo".into(),
                then: UiAction::UnarchiveSession { project, id },
            }),
        );
    }
    fx
}

/// A side pane's width from a drag, kept within its limits.
fn pane_width(current: &mut f32, pane: Pane, w: f32) -> Vec<Effect> {
    let w = clamp_width(pane, w);
    if (w - *current).abs() < 0.5 {
        return Vec::new();
    }
    *current = w;
    vec![Effect::SaveState]
}

pub(super) fn ui(m: &mut AppModel, a: UiAction) -> Vec<Effect> {
    match a {
        UiAction::SelectSession { project, id } => select(m, project, id),
        UiAction::NewSession(None)
            if m.current_project()
                .is_some_and(|p| super::broad::implicit_goes_to_scratch(m, p)) =>
        {
            // The current or last project is the home folder (or as broad): a scratch
            // folder rather than a chat there nobody asked for.
            if m.engine.is_down() {
                return Vec::new();
            }
            vec![Effect::Scratch]
        }
        UiAction::NewSession(project) => match project.or_else(|| m.current_project().cloned()) {
            Some(p) => new_session(m, p),
            None => vec![Effect::PickFolder],
        },
        UiAction::NewScratchSession => {
            if m.engine.is_down() {
                return Vec::new();
            }
            vec![Effect::Scratch]
        }
        UiAction::Revealed => {
            m.reveal = None;
            Vec::new()
        }
        UiAction::ForkSession { id, at } => match m.project_of(&id).cloned() {
            Some(project) if !m.engine.is_down() => vec![Effect::Fork { project, id, at }],
            Some(_) => Vec::new(),
            None => {
                m.toast(
                    Level::Error,
                    "Could not fork the session: it is not saved yet",
                );
                Vec::new()
            }
        },
        UiAction::PlanModel { model, ctx } => vec![Effect::PlanModel {
            model,
            ctx,
            kv: None,
        }],
        UiAction::OpenFolder => vec![Effect::PickFolder],
        UiAction::AddProject => {
            m.after_add = Some(AfterAdd::Toast);
            vec![Effect::PickFolder]
        }
        UiAction::CloseSession(id) => close(m, id),
        UiAction::NextSession => cycle(m, true),
        UiAction::PrevSession => cycle(m, false),
        UiAction::Search(text) => {
            m.search = text;
            Vec::new()
        }
        UiAction::ToggleProject(p) => {
            if !m.collapsed.remove(&p) {
                m.collapsed.insert(p);
            }
            vec![Effect::SaveState]
        }
        UiAction::ToggleSidebar => {
            if m.layout.toggle(Pane::Sidebar) {
                vec![Effect::SaveState]
            } else {
                Vec::new()
            }
        }
        UiAction::ToggleInspector => {
            // Once the user opens or closes it, it never opens by itself.
            m.layout.inspector.auto = false;
            m.layout.toggle(Pane::Inspector);
            vec![Effect::SaveState]
        }
        UiAction::ShowReview => {
            m.layout.inspector.auto = false;
            if m.inspector_shown() == Some(InspectorTab::Review) {
                m.layout.set_shown(Pane::Inspector, false);
            } else {
                m.layout.inspector.tab = InspectorTab::Review;
                m.layout.set_shown(Pane::Inspector, true);
            }
            vec![Effect::SaveState]
        }
        UiAction::ShowAgents => {
            m.layout.inspector.auto = false;
            if m.inspector_shown() == Some(InspectorTab::Agents) {
                m.layout.set_shown(Pane::Inspector, false);
            } else {
                m.layout.inspector.tab = InspectorTab::Agents;
                m.layout.set_shown(Pane::Inspector, true);
            }
            vec![Effect::SaveState]
        }
        UiAction::ShowInspector(tab) => {
            m.layout.inspector.auto = false;
            m.layout.inspector.tab = tab;
            m.layout.set_shown(Pane::Inspector, true);
            vec![Effect::SaveState]
        }
        UiAction::InspectorTab(tab) => {
            if m.layout.inspector.tab == tab {
                return Vec::new();
            }
            m.layout.inspector.tab = tab;
            vec![Effect::SaveState]
        }
        UiAction::CloseDrawer => {
            m.layout.drawer = None;
            Vec::new()
        }
        UiAction::SidebarWidth(w) => pane_width(&mut m.layout.sidebar.width, Pane::Sidebar, w),
        UiAction::InspectorWidth(w) => {
            pane_width(&mut m.layout.inspector.width, Pane::Inspector, w)
        }
        UiAction::WindowSize { width, height } => {
            let same = m
                .layout
                .window
                .is_some_and(|w| (w.width - width).abs() < 0.5 && (w.height - height).abs() < 0.5);
            if same {
                return Vec::new();
            }
            m.layout.window = Some(WindowSize { width, height });
            // Drawers exist only in narrow windows.
            if matches!(WidthClass::of(width), WidthClass::Wide | WidthClass::Medium) {
                m.layout.drawer = None;
            }
            vec![Effect::SaveState]
        }
        UiAction::SetView { id, view } => {
            if m.view(&id) == view {
                return Vec::new();
            }
            if view == m.default_view {
                m.views.remove(&id);
            } else {
                m.views.insert(id, view);
            }
            vec![Effect::SaveState]
        }
        UiAction::ToggleView => match m.active.clone() {
            Some(id) if m.route == Route::Workspace => {
                let view = m.view(&id).toggled();
                ui(m, UiAction::SetView { id, view })
            }
            _ => Vec::new(),
        },
        UiAction::RenameSession { id, title } => {
            let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
            let Some(project) = m.project_of(&id).cloned() else {
                return Vec::new();
            };
            if title.is_empty() || title == m.title(&id) {
                return Vec::new();
            }
            // Shown at once; the host's lists follow.
            if let Some(row) = m.open.iter_mut().find(|o| o.id == id) {
                row.title = Some(title.clone());
            }
            for list in m.sessions.values_mut() {
                if let Some(meta) = list.iter_mut().find(|s| s.id == id) {
                    meta.title = title.clone();
                }
            }
            vec![Effect::RenameSession { project, id, title }]
        }
        UiAction::ArchiveSession(id) => archive(m, id),
        UiAction::UnarchiveSession { project, id } => vec![Effect::ArchiveSession {
            project,
            id,
            archived: false,
        }],
        UiAction::PinProject { project, pinned } => vec![Effect::SetProjectFlags {
            project,
            flags: ProjectFlags {
                pinned: Some(pinned),
                ..Default::default()
            },
        }],
        UiAction::RemoveProject(p) => {
            let open: Vec<SessionId> = m
                .open
                .iter()
                .filter(|o| o.project == p)
                .map(|o| o.id.clone())
                .collect();
            let mut fx = Vec::new();
            for id in open {
                fx.extend(close(m, id));
            }
            fx.retain(|e| *e != Effect::SaveState);
            m.projects.retain(|x| x.id != p);
            m.sessions.remove(&p);
            m.collapsed.remove(&p);
            fx.push(Effect::RemoveProject(p));
            fx.push(Effect::SaveState);
            fx
        }
        UiAction::CopyPath(p) => match m.project(&p) {
            Some(project) => {
                let path = project.path.display().to_string();
                m.toast(Level::Info, "Copied");
                vec![Effect::Copy(path)]
            }
            None => Vec::new(),
        },
        UiAction::RevealProject(p) => match m.project(&p) {
            Some(project) => vec![Effect::Reveal(project.path.clone())],
            None => Vec::new(),
        },
        UiAction::DismissToast(id) => {
            m.toasts.retain(|t| t.id != id);
            if m.hovered_toast == Some(id) {
                m.hovered_toast = None;
            }
            Vec::new()
        }
        UiAction::ToastAction(id) => {
            let Some(pos) = m.toasts.iter().position(|t| t.id == id) else {
                return Vec::new();
            };
            let toast = m.toasts.remove(pos);
            if m.hovered_toast == Some(id) {
                m.hovered_toast = None;
            }
            match toast.and_then(|t| t.action) {
                Some(a) => ui(m, a.then),
                None => Vec::new(),
            }
        }
        UiAction::HoverToast(id) => {
            m.hovered_toast = id;
            Vec::new()
        }
        UiAction::CopyResumeCommand(id) => {
            m.toast(Level::Info, "Copied");
            vec![Effect::Copy(format!("low --resume {id}"))]
        }
        // The shell's way in and the model manager's own are the same.
        UiAction::OpenModels(view) => models(m, ModelsAction::Open(view)),
        UiAction::OpenSettings(section) => {
            if !matches!(m.route, Route::Onboarding(_)) {
                m.route = Route::Settings(section);
                m.layout.drawer = None;
                let target = super::settings::Target { section, row: None };
                return super::settings::open(m, Some(target));
            }
            Vec::new()
        }
        UiAction::LeaveRoute => {
            if matches!(
                m.route,
                Route::Models(_) | Route::Settings(_) | Route::Usage
            ) {
                m.route = Route::Workspace;
                super::settings::left(m);
            }
            Vec::new()
        }
        UiAction::RetryEngine => vec![Effect::RestartEngine],
        UiAction::CopyEngineLog => match &m.engine {
            EngineState::Stopped { log } => {
                let text = log.join("\n");
                m.toast(Level::Info, "Copied");
                vec![Effect::Copy(text)]
            }
            _ => Vec::new(),
        },
        UiAction::OpenLogs => vec![Effect::OpenLogs],
        UiAction::SetUpModel => {
            m.route = Route::Onboarding(Step::Models);
            models_page_effects(m)
        }
        UiAction::Onboarding(a) => onboarding(m, a),
        UiAction::Palette(a) => overlays::palette(m, a),
        UiAction::Switcher(a) => overlays::switcher(m, a),
        UiAction::Invoke(a) => overlays::invoke(m, a),
        UiAction::WindowFocus(focused) => notify::focus(m, focused),
        UiAction::Models(a) => models(m, a),
        UiAction::Settings(a) => super::settings::reduce(m, a),
        UiAction::Mcp(a) => super::mcp::reduce(m, a),
        UiAction::Permissions(a) => super::permissions::reduce(m, a),
        UiAction::Usage(a) => super::usage::reduce(m, a),
        UiAction::Review(a) => super::review::reduce(m, a),
        UiAction::Trust(a) => super::trust::reduce(m, a),
        UiAction::Broad(a) => super::broad::reduce(m, a),
        UiAction::OpenUrl(url) => vec![Effect::OpenUrl(url)],
        UiAction::DismissPlanWelcome => {
            m.plan_welcome = false;
            Vec::new()
        }
        UiAction::InsertOldMessage { session, text } => {
            vec![Effect::Request(Request::Draft { session, text })]
        }
        UiAction::FirstMessage(text) => {
            if m.waits_for_download() && !text.trim().is_empty() {
                m.first_message = Some(text);
            }
            Vec::new()
        }
        UiAction::ReloadConfig => vec![Effect::ReloadConfig],
        UiAction::SetSidebarFilter(filter) => {
            let before = m.sidebar_filter;
            m.sidebar_filter = filter;
            if !filter.show_archived {
                m.archived.clear();
                Vec::new()
            } else if !before.show_archived {
                m.projects
                    .iter()
                    .map(|p| Effect::LoadArchived(p.id.clone()))
                    .collect()
            } else {
                Vec::new()
            }
        }
        UiAction::LocateProject(project) => vec![Effect::PickProjectFolder(project)],
        UiAction::RelocateProject { project, path } => {
            vec![Effect::RelocateProject { project, path }]
        }
        UiAction::ChangeLocalModel { model, change } => {
            vec![Effect::ChangeLocalModel { model, change }]
        }
        UiAction::Copy { text, said } => {
            m.toast(Level::Info, said);
            vec![Effect::Copy(text)]
        }
    }
}

fn pull_spec(spec: String, file: Option<String>) -> JobSpec {
    JobSpec::Pull { spec, file }
}

/// Start (or start again, which resumes) a pull from the model manager.
fn start_pull(m: &mut AppModel, spec: JobSpec) -> Vec<Effect> {
    if m.models.download(&spec).is_some_and(|d| d.is_active()) {
        return Vec::new();
    }
    m.models.starting(spec.clone());
    vec![Effect::StartJob {
        spec: spec.clone(),
        purpose: JobPurpose::Pull(spec),
    }]
}

fn load_models(m: &mut AppModel) -> Vec<Effect> {
    m.models.loading = true;
    vec![Effect::LoadModels, Effect::LoadDownloads]
}

/// The model manager and the sidebar foot (ui-spec.md 6.5, 6.1.1).
fn models(m: &mut AppModel, a: ModelsAction) -> Vec<Effect> {
    let s = &mut m.models;
    match a {
        ModelsAction::Load => load_models(m),
        ModelsAction::Open(tab) => {
            s.tab = tab;
            if !matches!(m.route, Route::Onboarding(_)) {
                m.route = Route::Models(tab);
            }
            let s = &mut m.models;
            if s.overview.is_none() && !s.loading {
                load_models(m)
            } else {
                Vec::new()
            }
        }
        ModelsAction::Tab(tab) => {
            s.tab = tab;
            if let Route::Models(_) = m.route {
                m.route = Route::Models(tab);
            }
            Vec::new()
        }
        ModelsAction::Download { spec, file } => {
            let spec = spec.trim().to_string();
            if spec.is_empty() {
                return Vec::new();
            }
            start_pull(m, pull_spec(spec, file))
        }
        ModelsAction::Pause(spec) => s
            .stop(&spec, false)
            .map(Effect::CancelJob)
            .into_iter()
            .collect(),
        ModelsAction::Cancel(spec) => match s.stop(&spec, true) {
            Some(job) => vec![Effect::CancelJob(job)],
            // Paused: nothing runs, the row goes away.
            None => {
                if s.download(&spec).is_some_and(|d| !d.is_active()) {
                    s.forget(&spec);
                }
                Vec::new()
            }
        },
        ModelsAction::Resume(spec) | ModelsAction::Retry(spec) => start_pull(m, spec),
        ModelsAction::Bench(id) => start_pull(
            m,
            JobSpec::Bench {
                model: super::models::ModelsState::local_id(&id).to_string(),
            },
        ),
        ModelsAction::Remove(spec) => {
            if s.download(&spec).is_some_and(|d| d.is_active()) {
                return Vec::new();
            }
            s.forget(&spec)
                .map(Effect::DiscardJob)
                .into_iter()
                .collect()
        }
        ModelsAction::ClearFinished => {
            s.downloads.retain(|d| !d.is_finished());
            Vec::new()
        }
        ModelsAction::MakeDefault(model) => vec![Effect::SetDefaultModel(model)],
        ModelsAction::Run(id) => {
            if matches!(s.servers.get(&id), Some(ServerOp::Starting)) {
                return Vec::new();
            }
            s.servers.insert(id.clone(), ServerOp::Starting);
            vec![Effect::RunModel(id)]
        }
        ModelsAction::Stop(id) => {
            if matches!(s.servers.get(&id), Some(ServerOp::Stopping)) {
                return Vec::new();
            }
            s.servers.insert(id.clone(), ServerOp::Stopping);
            vec![Effect::StopModel(id)]
        }
        ModelsAction::RemoveModel(id) => vec![Effect::DeleteModel(id)],
        ModelsAction::ToggleRow(id) => {
            if s.open.remove(&id) {
                return Vec::new();
            }
            s.open.insert(id.clone());
            match s.files.get(&id) {
                Some(FileList::Reading | FileList::Ready(_)) => Vec::new(),
                _ => {
                    s.files.insert(id.clone(), FileList::Reading);
                    vec![Effect::ListFiles {
                        key: id.clone(),
                        spec: id,
                    }]
                }
            }
        }
        ModelsAction::PickFile { row, file } => {
            s.picked.insert(row, file);
            Vec::new()
        }
        ModelsAction::ShowTooBig(on) => {
            s.show_too_big = on;
            Vec::new()
        }
        ModelsAction::LookUp(text) => {
            let spec = text.trim().to_string();
            if spec.is_empty() {
                return Vec::new();
            }
            s.lookup = spec.clone();
            s.picked.remove(LOOKUP);
            s.files.insert(LOOKUP.into(), FileList::Reading);
            vec![Effect::ListFiles {
                key: LOOKUP.into(),
                spec,
            }]
        }
        ModelsAction::AddFile => vec![Effect::PickModelFile],
        ModelsAction::StartSession(model) => match m.current_project().cloned() {
            Some(project) => {
                m.route = Route::Workspace;
                new_session_with(m, project, Some(model))
            }
            None => vec![Effect::PickFolder],
        },
    }
}

/// What a failed change through the host says.
fn change_failed(what: HostChange, error: &str) -> String {
    let what = match what {
        HostChange::Rename => "rename the session",
        HostChange::Archive => "archive the session",
        HostChange::Unarchive => "bring the session back",
        HostChange::Pin => "change the project",
        HostChange::Remove => "remove the project",
        HostChange::Relocate => "move the project",
    };
    format!("Could not {what}: {error}")
}

fn done(m: &mut AppModel, o: Outcome) -> Vec<Effect> {
    match o {
        Outcome::Projects(list) => {
            m.projects = list;
            m.projects_loaded = true;
            m.projects
                .iter()
                .filter(|p| !m.sessions.contains_key(&p.id))
                .map(|p| Effect::LoadSessions(p.id.clone()))
                .collect()
        }
        Outcome::ProjectFolderPicked { project, path } => match path {
            Some(path) => vec![Effect::RelocateProject { project, path }],
            None => Vec::new(),
        },
        // Changed: the model starts again with it, as "Try again" would.
        Outcome::LocalModelChanged { model, result } => match result {
            Ok(()) => models(m, ModelsAction::Run(model)),
            Err(e) => {
                m.toast(Level::Error, format!("Could not change {model}: {e}"));
                Vec::new()
            }
        },
        Outcome::Archived { project, list } => {
            if m.sidebar_filter.show_archived {
                m.archived.insert(project, list);
            }
            Vec::new()
        }
        Outcome::Sessions { project, list } => {
            m.sessions.insert(project, list);
            Vec::new()
        }
        Outcome::Opened {
            request,
            id,
            project,
            model,
        } => {
            let Some(pos) = m.opening.iter().position(|r| *r == request) else {
                // Closed while it was opening.
                return vec![Effect::Close(id)];
            };
            m.opening.remove(pos);
            m.elsewhere.remove(&id);
            match m.open.iter_mut().find(|o| o.id == id) {
                Some(row) => {
                    row.live = true;
                    row.model = model;
                }
                None => m.open.push(OpenRow {
                    id: id.clone(),
                    project: project.clone(),
                    model,
                    live: true,
                    title: None,
                    draft: matches!(&request, OpenSession::New { .. }),
                }),
            }
            m.statuses.entry(id.clone()).or_default();
            if matches!(&request, OpenSession::New { .. }) {
                if m.starting == Some(Starting::Project(project)) {
                    m.starting = None;
                    m.active = Some(id);
                    close_sidebar_drawer(m);
                } else {
                    // The user went elsewhere while it opened: a draft no one sees.
                    m.open.retain(|o| o.id != id);
                    m.statuses.remove(&id);
                    return vec![Effect::Close(id)];
                }
            }
            vec![Effect::SaveState]
        }
        Outcome::OpenFailed { request, error } => open_failed(m, request, &error),
        Outcome::OpenElsewhere { request, holder } => {
            let OpenSession::Resume { id, .. } = &request else {
                let error = format!(
                    "this session is open in another LOW process ({holder}); close it there first"
                );
                return open_failed(m, request, &error);
            };
            // The chat area says so while it stays selected, with Try again (6.11).
            let id = id.clone();
            m.elsewhere.insert(id.clone(), holder);
            m.opening.retain(|r| *r != request);
            m.open.retain(|o| o.id != id || o.live);
            vec![Effect::SaveState]
        }
        Outcome::ProjectAdded(Ok(p)) => {
            let id = p.id.clone();
            let name = p.name.clone();
            let new = !m.projects.iter().any(|x| x.id == id);
            let broad = p.broad.filter(|_| !m.broad.answered.contains(&id));
            m.projects.retain(|x| x.id != id);
            m.projects.insert(0, p);
            if m.route == Route::Onboarding(Step::Project) {
                m.onboarding.project.existing = Some(id.clone());
                m.onboarding.project.path = None;
            }
            let mut fx = vec![Effect::LoadSessions(id.clone())];
            match m.after_add.take() {
                Some(AfterAdd::NewSession) => {
                    // A very broad folder asks before its session; one added only now
                    // goes again unless the answer is "Work here".
                    if new && broad.is_some() {
                        m.broad.added = Some(id.clone());
                    }
                    fx.extend(new_session(m, id))
                }
                Some(AfterAdd::Toast) if let Some(kind) = broad => {
                    super::broad::ask_added(m, id, kind, new);
                }
                Some(AfterAdd::Toast) => {
                    m.toast_with(
                        Level::Info,
                        format!("Added {name}"),
                        Some(ToastAction {
                            label: "New session".into(),
                            then: UiAction::NewSession(Some(id)),
                        }),
                    );
                }
                None => {}
            }
            fx
        }
        Outcome::ProjectAdded(Err(e)) => {
            m.after_add = None;
            if matches!(m.starting, Some(Starting::Folder(_))) {
                m.starting = None;
            }
            m.toast(Level::Error, format!("Could not add the folder: {e}"));
            Vec::new()
        }
        Outcome::FolderPicked(None) => {
            if m.after_add == Some(AfterAdd::Toast) {
                m.after_add = None;
            }
            Vec::new()
        }
        Outcome::ModelFilePicked(None) => Vec::new(),
        Outcome::FolderPicked(Some(path)) => match m.route {
            Route::Onboarding(_) => {
                m.onboarding.project.path = Some(path);
                m.onboarding.project.existing = None;
                Vec::new()
            }
            _ if m.after_add == Some(AfterAdd::Toast) => vec![Effect::AddProject(path)],
            _ => add_folder_then_start(m, path),
        },
        Outcome::ModelFilePicked(Some(path)) => {
            m.onboarding.local.adding = true;
            m.onboarding.local.error = None;
            vec![Effect::AddLocalModel(path)]
        }
        o @ (Outcome::Local(_)
        | Outcome::KeyFound { .. }
        | Outcome::AccountFound { .. }
        | Outcome::LocalAdded(_)
        | Outcome::DefaultModelSet(_)
        | Outcome::ServerBinaryPicked(_)
        | Outcome::ServerBinarySet(_)
        | Outcome::DefaultModeSet(_)) => {
            // The model manager keeps the default, and lists a model file added while its
            // overview is shown once the overview is read again.
            if let Outcome::DefaultModelSet(Ok(model)) = &o {
                m.models.default_model = Some(model.clone());
            }
            let reload = matches!(o, Outcome::LocalAdded(Ok(_))) && m.models.overview.is_some();
            let mut fx = onboarding::outcome(m, o);
            if reload {
                fx.push(Effect::LoadModels);
            }
            fx
        }
        Outcome::JobStarted { id, purpose } => {
            match &purpose {
                JobPurpose::Download { model } => {
                    m.models.started(&pull_spec(model.clone(), None), id)
                }
                JobPurpose::Pull(spec) => m.models.started(spec, id),
                _ => {}
            }
            if let JobPurpose::Download { model } = &purpose
                && let Some(d) = m.onboarding.local.download.as_mut()
                && d.model == *model
            {
                d.job = Some(id);
            }
            let mut fx = onboarding::started(m, id, &purpose);
            m.jobs.insert(id, purpose);
            // It may have finished already.
            if let Some(event) = m.early.remove(&id) {
                fx.extend(job_event(m, id, event));
            }
            fx
        }
        // Settled like a job that finished with an error.
        Outcome::JobFailed { purpose, error } => onboarding::job_failed(m, purpose, error),
        Outcome::KeyStored(r) | Outcome::ProviderAdded(r) => {
            if let Err(e) = r {
                m.onboarding.error = Some(e);
            }
            Vec::new()
        }
        Outcome::Changed {
            what,
            project,
            result,
        } => {
            // Opens that waited for a trust answer, or "Work here", to be written go now,
            // written or not.
            let mut fx = super::trust::written(m, &project);
            fx.extend(super::broad::written(m, &project));
            if let Err(e) = result {
                m.toast(Level::Error, change_failed(what, &e));
                // Back to the lists as the host has them.
                fx.extend([Effect::LoadProjects, Effect::LoadSessions(project)]);
            }
            fx
        }
        Outcome::Models {
            overview,
            default_model,
            models_dir,
        } => {
            let s = &mut m.models;
            s.loading = false;
            s.default_model = default_model;
            s.models_dir = Some(models_dir);
            match overview {
                Ok(o) => {
                    s.overview = Some(*o);
                    s.error = None;
                }
                Err(e) => s.error = Some(e),
            }
            Vec::new()
        }
        Outcome::ModelRows(rows) => super::models::rows_loaded(m, rows),
        Outcome::Forked { from, result } => match result {
            Ok(meta) => {
                let Some(project) = m.project_of(&from).cloned() else {
                    return Vec::new();
                };
                let list = m.sessions.entry(project.clone()).or_default();
                list.retain(|s| s.id != meta.id);
                let id = meta.id.clone();
                list.insert(0, meta);
                select(m, project, id)
            }
            Err(e) => {
                m.toast(Level::Error, format!("Could not fork the session: {e}"));
                Vec::new()
            }
        },
        Outcome::Skills { project, skills } => {
            m.skills = skills;
            m.skills_project = project;
            Vec::new()
        }
        Outcome::ModelPlan { model, ctx, plan } => {
            m.model_plan = Some(super::model::ModelPlan { model, ctx, plan });
            Vec::new()
        }
        Outcome::Scratch(Ok(project)) => {
            let id = project.id.clone();
            m.projects.retain(|p| p.id != id);
            m.projects.insert(0, project);
            new_session(m, id)
        }
        Outcome::Scratch(Err(e)) => {
            m.toast(
                Level::Error,
                format!("Could not make a scratch folder: {e}"),
            );
            Vec::new()
        }
        Outcome::Unfinished(list) => {
            m.models.unfinished(&list);
            Vec::new()
        }
        Outcome::Server {
            model,
            started,
            result,
        } => {
            let s = &mut m.models;
            match result {
                Ok(()) => {
                    s.servers.remove(&model);
                }
                Err(e) if started => {
                    s.servers.insert(model, ServerOp::Failed(e));
                }
                Err(e) => {
                    s.servers.remove(&model);
                    m.toast(Level::Error, format!("Could not stop {model}: {e}"));
                }
            }
            vec![Effect::LoadModels]
        }
        Outcome::Files { key, result } => {
            let list = match result {
                Ok(f) => FileList::Ready(f),
                Err(e) => FileList::Failed(e),
            };
            m.models.files.insert(key, list);
            Vec::new()
        }
        Outcome::Settings(o) => super::settings::done(m, o),
        Outcome::Mcp(o) => super::mcp::done(m, o),
        Outcome::Permissions(o) => super::permissions::done(m, o),
        Outcome::Usage(o) => super::usage::done(m, o),
        // Where values come from, read again (a write to a project's file failed, or the
        // terminal asked); the rest is the terminal's own state.
        Outcome::Terminal(TerminalOutcome::Layers(l)) => {
            m.settings.layers = *l;
            Vec::new()
        }
        Outcome::Terminal(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        ModelsView, OpenRef, RowState, SavedState, SessionFacts, SettingsSection, SidebarFilter,
        SidebarState, ViewMode,
    };
    use low_types::{Project, SessionMeta};
    use std::path::PathBuf;

    fn pid(s: &str) -> ProjectId {
        ProjectId(s.into())
    }
    fn sid(s: &str) -> SessionId {
        SessionId(s.into())
    }
    fn project(id: &str, name: &str) -> Project {
        Project {
            scratch: false,
            broad: None,
            id: pid(id),
            path: PathBuf::from(format!("/work/{name}")),
            name: name.into(),
            last_opened: 0,
            pinned: false,
            trusted: false,
            trust_pending: false,
            missing: false,
        }
    }
    fn meta(id: &str, title: &str) -> SessionMeta {
        SessionMeta {
            forked_from: None,
            profile: None,
            id: sid(id),
            title: title.into(),
            model: "mock/demo".into(),
            turns: 1,
            updated: 0,
            cost_usd: 0.0,
        }
    }
    fn ui(m: &mut AppModel, a: UiAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(a))
    }
    fn done(m: &mut AppModel, o: Outcome) -> Vec<Effect> {
        reduce(m, AppAction::Done(o))
    }
    fn host(m: &mut AppModel, e: AppEvent) -> Vec<Effect> {
        reduce(m, AppAction::Host(e))
    }
    fn new_req(p: &str) -> OpenSession {
        OpenSession::New {
            profile: None,
            project: pid(p),
            model: None,
        }
    }
    fn resume_req(p: &str, s: &str) -> OpenSession {
        OpenSession::Resume {
            project: pid(p),
            id: sid(s),
        }
    }

    /// A workspace with projects a (sessions a1, a2) and b (b1).
    fn workspace() -> AppModel {
        let mut m = AppModel::new(true);
        let fx = m.start(&SavedState::default());
        assert_eq!(fx, [Effect::LoadProjects, Effect::LoadModelRows]);
        let fx = done(
            &mut m,
            Outcome::Projects(vec![project("a", "alpha"), project("b", "beta")]),
        );
        assert_eq!(
            fx,
            [
                Effect::LoadSessions(pid("a")),
                Effect::LoadSessions(pid("b"))
            ]
        );
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("a"),
                list: vec![meta("a2", "add retry"), meta("a1", "fix parser")],
            },
        );
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("b"),
                list: vec![meta("b1", "draft changelog")],
            },
        );
        m
    }

    /// Open a saved session the way a click does, and let the host answer.
    fn open(m: &mut AppModel, p: &str, s: &str) {
        let fx = ui(
            m,
            UiAction::SelectSession {
                project: pid(p),
                id: sid(s),
            },
        );
        assert_eq!(fx, [Effect::Open(resume_req(p, s)), Effect::SaveState]);
        done(
            m,
            Outcome::Opened {
                request: resume_req(p, s),
                id: sid(s),
                project: pid(p),
                model: "mock/demo".into(),
            },
        );
    }

    #[test]
    fn starts_on_onboarding_without_a_model() {
        assert_eq!(AppModel::new(false).route, Route::Onboarding(Step::Welcome));
        assert_eq!(AppModel::new(true).route, Route::Workspace);
    }

    #[test]
    fn restores_open_sessions_but_resumes_only_the_active_one() {
        let mut m = AppModel::new(true);
        let saved = SavedState {
            active: Some(sid("b1")),
            sidebar: SidebarState {
                width: 300.0,
                visible: true,
            },
            open: vec![
                OpenRef {
                    project: pid("a"),
                    id: sid("a1"),
                },
                OpenRef {
                    project: pid("b"),
                    id: sid("b1"),
                },
            ],
            ..Default::default()
        };
        let fx = m.start(&saved);
        assert_eq!(
            fx,
            [
                Effect::LoadProjects,
                Effect::LoadModelRows,
                Effect::Open(resume_req("b", "b1"))
            ]
        );
        assert_eq!(m.open.len(), 2);
        assert!(m.open.iter().all(|o| !o.live));
        assert_eq!(m.layout.sidebar.width, 300.0);
        assert_eq!(m.saved(), SavedState { ..saved });
    }

    #[test]
    fn selecting_a_session_resumes_it_once() {
        let mut m = workspace();
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(fx, [Effect::Open(resume_req("a", "a1")), Effect::SaveState]);
        assert_eq!(m.active, Some(sid("a1")));
        // A second click while it opens does not open it again.
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        done(
            &mut m,
            Outcome::Opened {
                request: resume_req("a", "a1"),
                id: sid("a1"),
                project: pid("a"),
                model: "mock/demo".into(),
            },
        );
        assert!(m.is_live(&sid("a1")));
        assert_eq!(m.heading(), Some(("alpha".into(), "fix parser".into())));
    }

    #[test]
    fn a_new_session_becomes_active_when_it_opens() {
        let mut m = workspace();
        let fx = ui(&mut m, UiAction::NewSession(Some(pid("b"))));
        assert_eq!(fx, [Effect::Open(new_req("b"))]);
        assert_eq!(m.starting, Some(Starting::Project(pid("b"))));
        // Clicking again while it starts does not start a second one.
        assert!(ui(&mut m, UiAction::NewSession(Some(pid("b")))).is_empty());
        let fx = done(
            &mut m,
            Outcome::Opened {
                request: new_req("b"),
                id: sid("new1"),
                project: pid("b"),
                model: "mock/demo".into(),
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        assert_eq!(m.active, Some(sid("new1")));
        assert_eq!(m.starting, None);
        assert_eq!(m.title(&sid("new1")), "New session");
        host(
            &mut m,
            AppEvent::Titled {
                id: sid("new1"),
                title: "fix the build".into(),
            },
        );
        assert_eq!(m.title(&sid("new1")), "fix the build");
        // Unsaved open sessions are listed first in their project.
        let side = m.sidebar();
        assert_eq!(side[1].sessions[0].id, sid("new1"));
        assert!(side[1].sessions[0].active);
    }

    /// Opens a new session in `p` as `id`, which becomes active, and returns its effects.
    fn opened(m: &mut AppModel, p: &str, id: &str) -> Vec<Effect> {
        let mut fx = ui(m, UiAction::NewSession(Some(pid(p))));
        fx.extend(done(
            m,
            Outcome::Opened {
                request: new_req(p),
                id: sid(id),
                project: pid(p),
                model: "mock/demo".into(),
            },
        ));
        fx
    }

    fn talked(m: &mut AppModel, id: &str) -> Vec<Effect> {
        reduce(
            m,
            AppAction::SessionFacts {
                id: sid(id),
                facts: SessionFacts {
                    talked: true,
                    ..Default::default()
                },
            },
        )
    }

    #[test]
    fn a_new_session_is_a_draft_until_something_is_said_and_leaving_discards_it() {
        let mut m = workspace();
        opened(&mut m, "a", "new1");
        assert!(m.is_draft(&sid("new1")));
        assert_eq!(m.active, Some(sid("new1")));
        // New session again only shows it: no second draft.
        assert!(ui(&mut m, UiAction::NewSession(Some(pid("a")))).is_empty());
        assert_eq!(m.open.iter().filter(|o| o.draft).count(), 1);
        // Choosing a mode says nothing; quitting keeps nothing of it.
        reduce(
            &mut m,
            AppAction::SessionFacts {
                id: sid("new1"),
                facts: SessionFacts {
                    mode: low_types::PermissionMode::Plan,
                    ..Default::default()
                },
            },
        );
        assert!(m.is_draft(&sid("new1")));
        let saved = m.saved();
        assert!(saved.open.iter().all(|o| o.id != sid("new1")));
        assert_eq!(saved.active, None);
        // Leaving it for another session discards it.
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(fx[0], Effect::Close(sid("new1")));
        assert!(m.open_row(&sid("new1")).is_none());
        assert!(
            m.sidebar()
                .iter()
                .all(|p| p.sessions.iter().all(|s| s.id != sid("new1")))
        );
        // So does New session in another project.
        opened(&mut m, "a", "new2");
        let fx = ui(&mut m, UiAction::NewSession(Some(pid("b"))));
        assert_eq!(fx, [Effect::Close(sid("new2")), Effect::Open(new_req("b"))]);
        // The first message makes it a session: kept, and left like any other.
        done(
            &mut m,
            Outcome::Opened {
                request: new_req("b"),
                id: sid("new3"),
                project: pid("b"),
                model: "mock/demo".into(),
            },
        );
        assert_eq!(talked(&mut m, "new3"), [Effect::SaveState]);
        assert!(!m.is_draft(&sid("new3")));
        assert!(m.saved().open.iter().any(|o| o.id == sid("new3")));
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert!(!fx.contains(&Effect::Close(sid("new3"))));
        assert!(m.open_row(&sid("new3")).is_some());
        // Closing a draft stops it too.
        opened(&mut m, "a", "new4");
        let fx = ui(&mut m, UiAction::CloseSession(sid("new4")));
        assert!(fx.contains(&Effect::Close(sid("new4"))));
    }

    #[test]
    fn a_draft_that_opens_after_the_user_left_is_closed() {
        let mut m = workspace();
        ui(&mut m, UiAction::NewSession(Some(pid("a"))));
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("b"),
                id: sid("b1"),
            },
        );
        let fx = done(
            &mut m,
            Outcome::Opened {
                request: new_req("a"),
                id: sid("late"),
                project: pid("a"),
                model: "mock/demo".into(),
            },
        );
        assert_eq!(fx, [Effect::Close(sid("late"))]);
        assert!(m.open_row(&sid("late")).is_none());
        assert_eq!(m.active, Some(sid("b1")));
    }

    #[test]
    fn a_fork_opens_when_made_and_a_scratch_folder_starts_a_session() {
        let mut m = workspace();
        // Fork: the host makes it, then it is listed first and selected.
        let fx = ui(
            &mut m,
            UiAction::ForkSession {
                id: sid("a1"),
                at: Some(low_types::ItemId(4)),
            },
        );
        assert_eq!(
            fx,
            [Effect::Fork {
                project: pid("a"),
                id: sid("a1"),
                at: Some(low_types::ItemId(4)),
            }]
        );
        let fx = done(
            &mut m,
            Outcome::Forked {
                from: sid("a1"),
                result: Ok(meta("a1-fork", "Fork of a1")),
            },
        );
        assert_eq!(m.sessions[&pid("a")][0].id, sid("a1-fork"));
        assert!(!fx.is_empty(), "the fork opens");
        let fx = done(
            &mut m,
            Outcome::Forked {
                from: sid("a1"),
                result: Err("no such item".into()),
            },
        );
        assert!(fx.is_empty());
        assert!(m.toasts.iter().any(|t| t.text.contains("Could not fork")));
        // A scratch folder becomes a project, and a session starts there.
        assert_eq!(ui(&mut m, UiAction::NewScratchSession), [Effect::Scratch]);
        let fx = done(&mut m, Outcome::Scratch(Ok(project("s1", "Scratch 1"))));
        assert_eq!(m.projects[0].id, pid("s1"));
        assert!(matches!(
            fx.as_slice(),
            [Effect::Open(OpenSession::New { .. })]
        ));
    }

    #[test]
    fn new_session_goes_to_the_current_project_or_asks_for_a_folder() {
        let mut m = AppModel::new(true);
        assert_eq!(ui(&mut m, UiAction::NewSession(None)), [Effect::PickFolder]);
        let fx = done(
            &mut m,
            Outcome::FolderPicked(Some(PathBuf::from("/work/gamma"))),
        );
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/gamma"))]);
        assert!(matches!(m.starting, Some(Starting::Folder(_))));
        let fx = done(&mut m, Outcome::ProjectAdded(Ok(project("g", "gamma"))));
        assert_eq!(
            fx,
            [Effect::LoadSessions(pid("g")), Effect::Open(new_req("g"))]
        );
        let mut m = workspace();
        open(&mut m, "b", "b1");
        assert_eq!(
            ui(&mut m, UiAction::NewSession(None)),
            [Effect::Open(new_req("b"))]
        );
    }

    #[test]
    fn failed_opens_are_reported_and_forgotten() {
        let mut m = workspace();
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        let fx = done(
            &mut m,
            Outcome::OpenFailed {
                request: resume_req("a", "a1"),
                error: "this session is open in another LOW process".into(),
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        assert!(m.open.is_empty());
        assert_eq!(m.active, None);
        assert!(m.toasts[0].text.contains("another LOW process"));
        assert_eq!(m.toasts[0].until, None, "errors stay until dismissed");
        ui(&mut m, UiAction::NewSession(Some(pid("a"))));
        done(
            &mut m,
            Outcome::OpenFailed {
                request: new_req("a"),
                error: "no model".into(),
            },
        );
        assert_eq!(m.starting, None);
    }

    #[test]
    fn a_session_open_elsewhere_is_remembered_until_it_opens() {
        let mut m = workspace();
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        let holder = low_types::Holder {
            pid: 4242,
            app: Some("terminal".into()),
        };
        let fx = done(
            &mut m,
            Outcome::OpenElsewhere {
                request: resume_req("a", "a1"),
                holder: holder.clone(),
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        assert_eq!(m.elsewhere.get(&sid("a1")), Some(&holder));
        assert!(m.open.is_empty());
        // It stays selected: the chat area says where it is open, no toast.
        assert_eq!(m.active, Some(sid("a1")));
        assert!(m.toasts.is_empty());
        assert_eq!(
            m.open_elsewhere(),
            Some((
                "This session is open elsewhere",
                "It is in use by low in a terminal (process 4242).".to_string()
            ))
        );
        // The words of 12.5, the same in both apps.
        for (app, program) in [
            (Some("interactive"), "low in a terminal"),
            (Some("headless"), "low in a terminal"),
            (Some("app"), "the LOW app"),
            (Some("something-new"), "another LOW process"),
            (None, "another LOW process"),
        ] {
            let other = low_types::Holder {
                pid: 7,
                app: app.map(str::to_string),
            };
            m.elsewhere.insert(sid("a1"), other);
            assert_eq!(
                m.open_elsewhere().map(|(_, text)| text),
                Some(format!("It is in use by {program} (process 7)."))
            );
        }
        m.elsewhere.insert(sid("a1"), holder);
        // Try again, once the other process let it go.
        open(&mut m, "a", "a1");
        assert!(m.elsewhere.is_empty());
    }

    #[test]
    fn a_memory_remedy_changes_the_local_model_and_starts_it_again() {
        let mut m = workspace();
        let change = crate::app::LocalModelChange::Context(32_768);
        let fx = ui(
            &mut m,
            UiAction::ChangeLocalModel {
                model: "bonsai".into(),
                change: change.clone(),
            },
        );
        assert_eq!(
            fx,
            [Effect::ChangeLocalModel {
                model: "bonsai".into(),
                change
            }]
        );
        let fx = done(
            &mut m,
            Outcome::LocalModelChanged {
                model: "bonsai".into(),
                result: Ok(()),
            },
        );
        assert_eq!(fx, [Effect::RunModel("bonsai".into())]);
        let fx = done(
            &mut m,
            Outcome::LocalModelChanged {
                model: "bonsai".into(),
                result: Err("there is no local model bonsai".into()),
            },
        );
        assert!(fx.is_empty());
        assert_eq!(
            m.toasts[0].text,
            "Could not change bonsai: there is no local model bonsai"
        );
    }

    /// "Show archived" lists a project's archived sessions after its others, marked, with
    /// their titles; "Most recent first" is one list by last activity across projects, and
    /// the order the keys move in follows it.
    #[test]
    fn the_sidebar_lists_archived_sessions_and_most_recent_first() {
        let mut m = workspace();
        let at = |id: &str, title: &str, updated: i64| SessionMeta {
            updated,
            ..meta(id, title)
        };
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("a"),
                list: vec![at("a2", "add retry", 300), at("a1", "fix parser", 100)],
            },
        );
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("b"),
                list: vec![at("b1", "draft changelog", 200)],
            },
        );
        let filter = |recent_first, show_archived| SidebarFilter {
            recent_first,
            show_archived,
        };
        ui(&mut m, UiAction::SetSidebarFilter(filter(false, true)));
        done(
            &mut m,
            Outcome::Archived {
                project: pid("a"),
                list: vec![at("a0", "old work", 400)],
            },
        );
        let titles = |m: &AppModel| -> Vec<(String, bool)> {
            m.sidebar()
                .iter()
                .flat_map(|p| p.sessions.iter().map(|s| (s.title.clone(), s.archived)))
                .collect()
        };
        assert_eq!(
            titles(&m),
            [
                ("add retry".into(), false),
                ("fix parser".into(), false),
                ("old work".into(), true),
                ("draft changelog".into(), false),
            ]
        );
        assert_eq!(m.project_of(&sid("a0")), Some(&pid("a")));
        assert_eq!(
            m.sidebar_filter_words(),
            "Grouped by project, archived shown"
        );

        ui(&mut m, UiAction::SetSidebarFilter(filter(true, true)));
        let recent: Vec<&str> = ["a0", "a2", "b1", "a1"].into();
        let got: Vec<String> = m
            .sidebar_recent()
            .iter()
            .map(|(_, s)| s.id.0.clone())
            .collect();
        assert_eq!(got, recent);
        let order: Vec<String> = m.sidebar_order().iter().map(|(_, s)| s.0.clone()).collect();
        assert_eq!(order, recent);
        assert_eq!(
            m.sidebar_filter_words(),
            "Most recent first, archived shown"
        );

        ui(&mut m, UiAction::SetSidebarFilter(filter(true, false)));
        assert!(titles(&m).iter().all(|(_, archived)| !archived));
        assert_eq!(m.sidebar_filter_words(), "Most recent first");
    }

    #[test]
    fn show_archived_reads_each_project_s_archived_sessions() {
        let mut m = workspace();
        let shown = SidebarFilter {
            show_archived: true,
            ..Default::default()
        };
        let fx = ui(&mut m, UiAction::SetSidebarFilter(shown));
        assert_eq!(
            fx,
            [
                Effect::LoadArchived(pid("a")),
                Effect::LoadArchived(pid("b"))
            ]
        );
        done(
            &mut m,
            Outcome::Archived {
                project: pid("a"),
                list: vec![meta("a0", "old work")],
            },
        );
        assert_eq!(m.archived[&pid("a")][0].id, sid("a0"));
        // The lists follow the host's changes.
        let fx = host(&mut m, AppEvent::SessionsChanged { project: pid("a") });
        assert_eq!(
            fx,
            [
                Effect::LoadSessions(pid("a")),
                Effect::LoadArchived(pid("a"))
            ]
        );
        // Grouping changes nothing to read.
        let recent = SidebarFilter {
            recent_first: true,
            ..shown
        };
        assert!(ui(&mut m, UiAction::SetSidebarFilter(recent)).is_empty());
        assert_eq!(m.sidebar_filter, recent);
        // Hidden again: forgotten, and a late answer is not kept.
        assert!(ui(&mut m, UiAction::SetSidebarFilter(SidebarFilter::default())).is_empty());
        assert!(m.archived.is_empty());
        done(
            &mut m,
            Outcome::Archived {
                project: pid("b"),
                list: vec![meta("b0", "older")],
            },
        );
        assert!(m.archived.is_empty());
        let fx = host(&mut m, AppEvent::SessionsChanged { project: pid("a") });
        assert_eq!(fx, [Effect::LoadSessions(pid("a"))]);
    }

    #[test]
    fn locating_a_moved_project_goes_to_the_host() {
        let mut m = workspace();
        // "Locate…" asks where it is; a cancelled dialog does nothing.
        let fx = ui(&mut m, UiAction::LocateProject(pid("a")));
        assert_eq!(fx, [Effect::PickProjectFolder(pid("a"))]);
        let none = Outcome::ProjectFolderPicked {
            project: pid("a"),
            path: None,
        };
        assert!(done(&mut m, none).is_empty());
        let picked = Outcome::ProjectFolderPicked {
            project: pid("a"),
            path: Some(PathBuf::from("/work/alpha")),
        };
        assert_eq!(
            done(&mut m, picked),
            [Effect::RelocateProject {
                project: pid("a"),
                path: PathBuf::from("/work/alpha"),
            }]
        );
        let fx = ui(
            &mut m,
            UiAction::RelocateProject {
                project: pid("a"),
                path: PathBuf::from("/work/alpha"),
            },
        );
        assert_eq!(
            fx,
            [Effect::RelocateProject {
                project: pid("a"),
                path: PathBuf::from("/work/alpha"),
            }]
        );
        done(
            &mut m,
            Outcome::Changed {
                what: HostChange::Relocate,
                project: pid("a"),
                result: Err(
                    "a session of the project is working; move it once the session is idle".into(),
                ),
            },
        );
        assert_eq!(
            m.toasts[0].text,
            "Could not move the project: a session of the project is working; move it once the session is idle"
        );
    }

    #[test]
    fn closing_moves_to_a_neighbour_and_stops_the_engine() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "a", "a2");
        open(&mut m, "b", "b1");
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a2"),
            },
        );
        let fx = ui(&mut m, UiAction::CloseSession(sid("a2")));
        assert_eq!(fx, [Effect::Close(sid("a2")), Effect::SaveState]);
        assert_eq!(m.active, Some(sid("b1")));
        assert_eq!(m.open.len(), 2);
        // Closing a session that is still opening stops it when it arrives.
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a2"),
            },
        );
        ui(&mut m, UiAction::CloseSession(sid("a2")));
        let fx = done(
            &mut m,
            Outcome::Opened {
                request: resume_req("a", "a2"),
                id: sid("a2"),
                project: pid("a"),
                model: "mock/demo".into(),
            },
        );
        assert_eq!(fx, [Effect::Close(sid("a2"))]);
        assert!(m.open_row(&sid("a2")).is_none());
    }

    #[test]
    fn ctrl_tab_cycles_through_open_sessions() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "b", "b1");
        assert_eq!(m.active, Some(sid("b1")));
        ui(&mut m, UiAction::NextSession);
        assert_eq!(m.active, Some(sid("a1")));
        ui(&mut m, UiAction::NextSession);
        assert_eq!(m.active, Some(sid("b1")));
        ui(&mut m, UiAction::PrevSession);
        assert_eq!(m.active, Some(sid("a1")));
        assert!(ui(&mut AppModel::new(true), UiAction::NextSession).is_empty());
    }

    #[test]
    fn statuses_show_in_the_sidebar_and_finished_clears_when_seen() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "b", "b1");
        let fx = host(
            &mut m,
            AppEvent::Status {
                agents: 0,
                id: sid("a1"),
                status: SessionStatus::NeedsApproval,
                detail: None,
            },
        );
        // LOW is in front: a toast rather than the operating system's notification.
        assert!(fx.is_empty());
        let toast = m.toasts.back().unwrap();
        assert_eq!(toast.title.as_deref(), Some("Approval needed"));
        assert_eq!(
            toast.action.as_ref().map(|a| a.label.as_str()),
            Some("Show")
        );
        let side = m.sidebar();
        let a1 = side[0].sessions.iter().find(|s| s.id == sid("a1")).unwrap();
        assert_eq!(a1.status, SessionStatus::NeedsApproval);
        // A background session that finishes stays marked until it is shown.
        host(
            &mut m,
            AppEvent::Status {
                agents: 0,
                id: sid("a1"),
                status: SessionStatus::Finished,
                detail: None,
            },
        );
        assert_eq!(m.status(&sid("a1")), SessionStatus::Finished);
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(m.status(&sid("a1")), SessionStatus::Idle);
        // The session on screen never shows "unread".
        host(
            &mut m,
            AppEvent::Status {
                agents: 0,
                id: sid("a1"),
                status: SessionStatus::Finished,
                detail: None,
            },
        );
        assert_eq!(m.status(&sid("a1")), SessionStatus::Idle);
        // Repeating a status does not notify again.
        host(
            &mut m,
            AppEvent::Status {
                agents: 0,
                id: sid("b1"),
                status: SessionStatus::Failed,
                detail: None,
            },
        );
        assert!(
            host(
                &mut m,
                AppEvent::Status {
                    agents: 0,
                    id: sid("b1"),
                    status: SessionStatus::Failed,
                    detail: None,
                },
            )
            .is_empty()
        );
        host(&mut m, AppEvent::SessionClosed { id: sid("b1") });
        assert!(!m.is_live(&sid("b1")));
    }

    #[test]
    fn host_changes_reload_lists_and_notices_become_toasts() {
        let mut m = workspace();
        assert_eq!(
            host(&mut m, AppEvent::ProjectsChanged),
            [Effect::LoadProjects]
        );
        assert_eq!(
            host(&mut m, AppEvent::SessionsChanged { project: pid("a") }),
            [Effect::LoadSessions(pid("a"))]
        );
        host(
            &mut m,
            AppEvent::Notice {
                level: Level::Info,
                text: "hello".into(),
            },
        );
        assert_eq!(m.toasts.len(), 1);
        let until = m.toasts[0].until.unwrap();
        reduce(&mut m, AppAction::Tick { now: until - 1.0 });
        assert_eq!(m.toasts.len(), 1);
        assert_eq!(m.next_expiry(), Some(until));
        reduce(&mut m, AppAction::Tick { now: until });
        assert!(m.toasts.is_empty());
    }

    #[test]
    fn search_filters_sessions_and_projects() {
        let mut m = workspace();
        ui(&mut m, UiAction::Search("PARSER".into()));
        let side = m.sidebar();
        assert_eq!(side.len(), 1);
        assert_eq!(side[0].project.name, "alpha");
        assert_eq!(side[0].sessions.len(), 1);
        assert_eq!(side[0].sessions[0].matched, [4, 5, 6, 7, 8, 9]);
        // Sessions are found by their title, letters in order; a project's name is not.
        ui(&mut m, UiAction::Search("bet".into()));
        assert!(m.sidebar().is_empty());
        ui(&mut m, UiAction::Search("drft chng".into()));
        let side = m.sidebar();
        assert_eq!(side.len(), 1);
        assert_eq!(side[0].sessions[0].title, "draft changelog");
        // A folded project with a match is shown open while the search stands.
        ui(&mut m, UiAction::ToggleProject(pid("b")));
        assert!(!m.sidebar()[0].collapsed);
        ui(&mut m, UiAction::Search(String::new()));
        assert!(m.sidebar()[1].collapsed);
        assert_eq!(m.saved().collapsed, [pid("b")]);
    }

    #[test]
    fn layout_changes_are_saved() {
        let mut m = workspace();
        assert_eq!(ui(&mut m, UiAction::ToggleSidebar), [Effect::SaveState]);
        assert!(!m.layout.sidebar.visible);
        assert_eq!(
            ui(&mut m, UiAction::SidebarWidth(320.0)),
            [Effect::SaveState]
        );
        assert!(ui(&mut m, UiAction::SidebarWidth(320.2)).is_empty());
        let fx = ui(
            &mut m,
            UiAction::WindowSize {
                width: 1000.0,
                height: 700.0,
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        let s = m.saved();
        assert_eq!(s.sidebar.width, 320.0);
        assert_eq!(s.window.unwrap().height, 700.0);
    }

    #[test]
    fn copying_the_resume_command() {
        let mut m = workspace();
        let fx = ui(&mut m, UiAction::CopyResumeCommand(sid("a1")));
        assert_eq!(fx, [Effect::Copy("low --resume a1".into())]);
        assert_eq!(m.toasts.back().map(|t| t.text.as_str()), Some("Copied"));
    }

    fn status(m: &mut AppModel, id: &str, status: SessionStatus, detail: Option<&str>) {
        host(
            m,
            AppEvent::Status {
                agents: 0,
                id: sid(id),
                status,
                detail: detail.map(str::to_string),
            },
        );
    }

    fn width(m: &mut AppModel, width: f32) {
        ui(
            m,
            UiAction::WindowSize {
                width,
                height: 800.0,
            },
        );
    }

    /// 5.9 and 5.13: each row knows its state, the host's words, its model and its time.
    #[test]
    fn rows_carry_their_state_words_model_and_time() {
        let mut m = workspace();
        reduce(
            &mut m,
            AppAction::Clock {
                unix: 10_000,
                utc_offset: 0,
            },
        );
        m.sessions.get_mut(&pid("a")).unwrap()[1].updated = 10_000 - 120;
        status(
            &mut m,
            "a2",
            SessionStatus::NeedsApproval,
            Some("edit tests/parser.rs"),
        );
        let side = m.sidebar();
        let a2 = &side[0].sessions[0];
        assert_eq!(a2.state, RowState::NeedsApproval);
        assert_eq!(a2.line2(), "Needs approval · edit tests/parser.rs");
        assert_eq!(a2.time(m.clock), "now", "it just changed");
        let a1 = &side[0].sessions[1];
        assert_eq!(a1.line2(), "1 turn");
        assert_eq!(a1.time(m.clock), "2m");
        assert_eq!(side[0].need_you, 1);
        // The words go when the state has none; a finished session on screen is idle.
        status(&mut m, "a2", SessionStatus::Running, None);
        assert_eq!(m.sidebar()[0].sessions[0].line2(), "Working");
        open(&mut m, "a", "a2");
        status(
            &mut m,
            "a2",
            SessionStatus::Finished,
            Some("6 files changed"),
        );
        assert_eq!(m.status(&sid("a2")), SessionStatus::Idle);
        assert!(!m.details.contains_key(&sid("a2")));
        // While the engine is down every row is disconnected and nothing new starts.
        reduce(
            &mut m,
            AppAction::Engine(EngineState::Restarting { attempt: 2, of: 3 }),
        );
        assert!(
            m.sidebar()
                .iter()
                .flat_map(|p| &p.sessions)
                .all(|s| s.state == RowState::Disconnected)
        );
        assert!(ui(&mut m, UiAction::NewSession(Some(pid("a")))).is_empty());
        reduce(&mut m, AppAction::Engine(EngineState::Running));
        assert_eq!(
            m.toasts.back().map(|t| t.text.as_str()),
            Some("Engine restarted. Your sessions were resumed.")
        );
        assert_eq!(m.window_title(), "LOW");
        status(&mut m, "b1", SessionStatus::Asked, None);
        assert_eq!(m.window_title(), "(1) LOW");
    }

    #[test]
    fn an_open_session_follows_its_switch_of_model() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        assert_eq!(m.open_row(&sid("a1")).unwrap().model, "mock/demo");
        let fx = reduce(
            &mut m,
            AppAction::SessionModel {
                id: sid("a1"),
                model: "local/granite-4.2-3b".into(),
            },
        );
        assert!(fx.is_empty());
        assert_eq!(
            m.open_row(&sid("a1")).unwrap().model,
            "local/granite-4.2-3b"
        );
        let using = crate::app::ModelsState::sessions_using(&m, "granite-4.2-3b");
        assert_eq!(using.len(), 1, "Stop counts it");
        // A session that is not open is not added.
        reduce(
            &mut m,
            AppAction::SessionModel {
                id: sid("zz"),
                model: "local/granite-4.2-3b".into(),
            },
        );
        assert!(m.open_row(&sid("zz")).is_none());
    }

    /// 4.4 and 4.5: the inspector's toggle, the changes chip, and opening once by itself.
    #[test]
    fn the_inspector_toggles_and_opens_once_by_itself() {
        let mut m = workspace();
        width(&mut m, 1280.0);
        open(&mut m, "a", "a1");
        assert_eq!(m.inspector_shown(), None, "closed by default");
        let changed = SessionFacts {
            files: 2,
            added: 42,
            removed: 4,
            ..Default::default()
        };
        // A background session's changes do not open it.
        let fx = reduce(
            &mut m,
            AppAction::SessionFacts {
                id: sid("b1"),
                facts: changed,
            },
        );
        assert!(fx.is_empty());
        let fx = reduce(
            &mut m,
            AppAction::SessionFacts {
                id: sid("a1"),
                facts: changed,
            },
        );
        assert_eq!(fx, [Effect::SaveState]);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Review));
        assert_eq!(
            m.facts(&sid("a1")).changes_spoken(),
            "2 files, 42 added, 4 removed"
        );
        // The chip closes it when it is already on Changes, and opens it there otherwise.
        ui(&mut m, UiAction::ShowReview);
        assert_eq!(m.inspector_shown(), None);
        ui(&mut m, UiAction::InspectorTab(InspectorTab::Plan));
        ui(&mut m, UiAction::ToggleInspector);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Plan));
        ui(&mut m, UiAction::ShowInspector(InspectorTab::Context));
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Context));
        ui(&mut m, UiAction::ShowInspector(InspectorTab::Plan));
        assert_eq!(
            m.inspector_shown(),
            Some(InspectorTab::Plan),
            "shown, not toggled"
        );
        ui(&mut m, UiAction::ShowReview);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Review));
        ui(&mut m, UiAction::ToggleInspector);
        assert_eq!(m.inspector_shown(), None);
        // The sub-agents chip keeps the Review chip's rule: it opens Agents, and closes
        // the inspector when Agents is already showing.
        ui(&mut m, UiAction::ShowAgents);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Agents));
        ui(&mut m, UiAction::ShowAgents);
        assert_eq!(m.inspector_shown(), None);
        ui(&mut m, UiAction::ShowInspector(InspectorTab::Plan));
        ui(&mut m, UiAction::ShowAgents);
        assert_eq!(
            m.inspector_shown(),
            Some(InspectorTab::Agents),
            "from another tab"
        );
        ui(&mut m, UiAction::ToggleInspector);
        // Once the user closed it, a plan in a fresh session does not open it again.
        open(&mut m, "a", "a2");
        reduce(
            &mut m,
            AppAction::SessionFacts {
                id: sid("a2"),
                facts: SessionFacts {
                    todos: 5,
                    todos_done: 3,
                    ..Default::default()
                },
            },
        );
        assert_eq!(m.inspector_shown(), None);
        // Widths stay within their limits.
        ui(&mut m, UiAction::InspectorWidth(900.0));
        assert_eq!(m.layout.inspector.width, 640.0);
        ui(&mut m, UiAction::SidebarWidth(10.0));
        assert_eq!(m.layout.sidebar.width, 216.0);
    }

    /// 4.5: narrow windows open drawers, which close on Esc, on choosing a session and
    /// when the window widens; the docked choice is kept meanwhile.
    #[test]
    fn drawers_open_in_narrow_windows_and_close_again() {
        let mut m = workspace();
        width(&mut m, 700.0);
        assert!(
            !m.layout.shown(Pane::Sidebar),
            "a narrow window starts with none"
        );
        assert!(
            ui(&mut m, UiAction::ToggleSidebar).is_empty(),
            "nothing to keep"
        );
        assert_eq!(m.layout.drawer, Some(Pane::Sidebar));
        ui(&mut m, UiAction::CloseDrawer);
        assert_eq!(m.layout.drawer, None);
        ui(&mut m, UiAction::ToggleSidebar);
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(m.layout.drawer, None, "choosing a session closes it");
        ui(&mut m, UiAction::ToggleInspector);
        assert_eq!(m.layout.drawer, Some(Pane::Inspector));
        width(&mut m, 1280.0);
        assert_eq!(m.layout.drawer, None);
        assert!(m.layout.sidebar.visible && m.layout.shown(Pane::Sidebar));
    }

    /// 6.2: each session has its view, F2 switches the one on screen, and it is kept.
    #[test]
    fn each_session_keeps_its_view() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "b", "b1");
        assert_eq!(ui(&mut m, UiAction::ToggleView), [Effect::SaveState]);
        assert_eq!(m.view(&sid("b1")), ViewMode::Terminal);
        assert_eq!(m.view(&sid("a1")), ViewMode::Rich);
        let saved = m.saved();
        assert_eq!(saved.views.get(&sid("b1")), Some(&ViewMode::Terminal));
        assert!(!saved.views.contains_key(&sid("a1")));
        let mut next = AppModel::new(true);
        next.start(&saved);
        assert_eq!(next.view(&sid("b1")), ViewMode::Terminal);
        ui(
            &mut m,
            UiAction::SetView {
                id: sid("b1"),
                view: ViewMode::Rich,
            },
        );
        assert!(m.saved().views.is_empty());
    }

    /// Renaming, archiving (with Undo), pinning and removing go to the host.
    #[test]
    fn rename_archive_pin_and_remove_go_through_the_host() {
        let mut m = workspace();
        let fx = ui(
            &mut m,
            UiAction::RenameSession {
                id: sid("a1"),
                title: "  fix   the parser ".into(),
            },
        );
        assert_eq!(
            fx,
            [Effect::RenameSession {
                project: pid("a"),
                id: sid("a1"),
                title: "fix the parser".into(),
            }]
        );
        assert_eq!(m.title(&sid("a1")), "fix the parser", "shown at once");
        assert!(
            ui(
                &mut m,
                UiAction::RenameSession {
                    id: sid("a1"),
                    title: " ".into()
                }
            )
            .is_empty()
        );
        let fx = done(
            &mut m,
            Outcome::Changed {
                what: HostChange::Rename,
                project: pid("a"),
                result: Err("the disk is full".into()),
            },
        );
        assert_eq!(fx, [Effect::LoadProjects, Effect::LoadSessions(pid("a"))]);
        assert_eq!(
            m.toasts.back().map(|t| t.text.as_str()),
            Some("Could not rename the session: the disk is full")
        );

        // Archiving an open session stops it; the toast's Undo brings it back.
        open(&mut m, "a", "a2");
        let fx = ui(&mut m, UiAction::ArchiveSession(sid("a2")));
        assert_eq!(
            fx,
            [
                Effect::Close(sid("a2")),
                Effect::SaveState,
                Effect::ArchiveSession {
                    project: pid("a"),
                    id: sid("a2"),
                    archived: true
                }
            ]
        );
        assert!(m.open_row(&sid("a2")).is_none());
        assert!(m.sidebar()[0].sessions.iter().all(|s| s.id != sid("a2")));
        let toast = m.toasts.back().unwrap().clone();
        assert_eq!(toast.text, "Session archived");
        assert_eq!(toast.action.as_ref().unwrap().label, "Undo");
        let fx = ui(&mut m, UiAction::ToastAction(toast.id));
        assert_eq!(
            fx,
            [Effect::ArchiveSession {
                project: pid("a"),
                id: sid("a2"),
                archived: false
            }]
        );
        assert!(m.toasts.iter().all(|t| t.id != toast.id));

        let fx = ui(
            &mut m,
            UiAction::PinProject {
                project: pid("b"),
                pinned: true,
            },
        );
        assert_eq!(
            fx,
            [Effect::SetProjectFlags {
                project: pid("b"),
                flags: ProjectFlags {
                    pinned: Some(true),
                    ..Default::default()
                },
            }]
        );
        assert_eq!(
            ui(&mut m, UiAction::CopyPath(pid("b"))),
            [Effect::Copy("/work/beta".into())]
        );
        assert_eq!(
            ui(&mut m, UiAction::RevealProject(pid("b"))),
            [Effect::Reveal(PathBuf::from("/work/beta"))]
        );
        open(&mut m, "b", "b1");
        let fx = ui(&mut m, UiAction::RemoveProject(pid("b")));
        assert_eq!(
            fx,
            [
                Effect::Close(sid("b1")),
                Effect::RemoveProject(pid("b")),
                Effect::SaveState
            ]
        );
        assert!(m.project(&pid("b")).is_none());
    }

    /// 5.15: a toast stays 5 s (errors until closed), three at most, and longer while the
    /// pointer is on it.
    #[test]
    fn toasts_last_five_seconds_and_stay_while_hovered() {
        let mut m = workspace();
        for text in ["one", "two", "three", "four"] {
            m.toast(Level::Info, text);
        }
        let texts: Vec<&str> = m.toasts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            texts,
            ["two", "three", "four"],
            "a fourth removes the oldest"
        );
        assert_eq!(m.toasts[0].until, Some(5.0));
        let held = m.toasts[0].id;
        ui(&mut m, UiAction::HoverToast(Some(held)));
        assert_eq!(m.next_expiry(), Some(5.0), "the others still go");
        reduce(&mut m, AppAction::Tick { now: 6.0 });
        assert_eq!(m.toasts.len(), 1, "the one under the pointer stays");
        ui(&mut m, UiAction::HoverToast(None));
        reduce(&mut m, AppAction::Tick { now: 6.1 });
        assert!(m.toasts.is_empty());
    }

    /// 4.2: the model manager and settings are routes; Esc and choosing a session leave.
    #[test]
    fn routes_open_and_are_left() {
        let mut m = workspace();
        ui(&mut m, UiAction::OpenSettings(SettingsSection::Keybindings));
        assert_eq!(m.route, Route::Settings(SettingsSection::Keybindings));
        ui(&mut m, UiAction::LeaveRoute);
        assert_eq!(m.route, Route::Workspace);
        ui(&mut m, UiAction::OpenModels(ModelsView::Library));
        assert_eq!(m.route, Route::Models(ModelsView::Library));
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a1"),
            },
        );
        assert_eq!(m.route, Route::Workspace);
        let mut m = AppModel::new(false);
        ui(&mut m, UiAction::OpenSettings(SettingsSection::General));
        assert_eq!(
            m.route,
            Route::Onboarding(Step::Welcome),
            "not during setup"
        );
    }

    /// 7.4: adding a project says so and offers a session there.
    #[test]
    fn adding_a_project_offers_a_session() {
        let mut m = workspace();
        assert_eq!(ui(&mut m, UiAction::AddProject), [Effect::PickFolder]);
        let fx = done(
            &mut m,
            Outcome::FolderPicked(Some(PathBuf::from("/work/gamma"))),
        );
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/gamma"))]);
        assert_eq!(m.starting, None, "no session starts");
        let fx = done(&mut m, Outcome::ProjectAdded(Ok(project("g", "gamma"))));
        assert_eq!(fx, [Effect::LoadSessions(pid("g"))]);
        let toast = m.toasts.back().unwrap().clone();
        assert_eq!(toast.text, "Added gamma");
        let fx = ui(&mut m, UiAction::ToastAction(toast.id));
        assert_eq!(fx, [Effect::Open(new_req("g"))]);
    }

    #[test]
    fn low_memory_mode_is_told_once_ever() {
        let mut m = workspace();
        assert_eq!(m.tell_low_memory(), [Effect::SaveState]);
        assert_eq!(
            m.toasts.back().map(|t| t.text.as_str()),
            Some(super::super::model::LOW_MEMORY_ON)
        );
        assert!(m.tell_low_memory().is_empty(), "once");
        // And after a restart.
        let saved = m.saved();
        assert!(saved.low_memory_told);
        let text = toml::to_string(&saved).unwrap();
        let back: SavedState = toml::from_str(&text).unwrap();
        let mut again = AppModel::new(true);
        again.start(&back);
        assert!(again.tell_low_memory().is_empty());
        assert!(
            !toml::to_string(&AppModel::new(true).saved())
                .unwrap()
                .contains("low_memory_told"),
            "left out until told"
        );
    }

    #[test]
    fn the_old_message_goes_into_the_composer_and_a_config_problem_is_kept() {
        let mut m = workspace();
        let fx = ui(
            &mut m,
            UiAction::InsertOldMessage {
                session: SessionId("a1".into()),
                text: "fix the parser".into(),
            },
        );
        assert_eq!(
            fx,
            [Effect::Request(Request::Draft {
                session: SessionId("a1".into()),
                text: "fix the parser".into(),
            })]
        );
        let problem = low_types::ConfigProblem {
            file: "~/.config/low/config.toml".into(),
            line: Some(14),
            message: "expected a string".into(),
        };
        reduce(
            &mut m,
            AppAction::Host(AppEvent::ConfigProblem {
                problem: Some(problem.clone()),
            }),
        );
        assert_eq!(m.config_problem, Some(problem));
        reduce(
            &mut m,
            AppAction::Host(AppEvent::ConfigProblem { problem: None }),
        );
        assert_eq!(m.config_problem, None);
    }
}
