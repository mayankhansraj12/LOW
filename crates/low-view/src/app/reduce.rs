//! [`reduce`]: the only place the app model changes.

use super::action::{ApiKey, AppAction, Effect, HostChange, Outcome, UiAction};
use super::layout::{InspectorTab, WindowSize, clamp_width};
use super::model::{AfterAdd, AppModel, Clock, EngineState, OpenRow, Route, Starting, ToastAction};
use super::onboarding::{
    Check, CloudForm, CloudProvider, Download, JobPurpose, OnboardingAction, ServerForm, Source,
    Step,
};
use super::{notify, overlays};
use crate::group::{Pane, WidthClass};
use low_types::{
    AppEvent, JobEvent, JobId, JobSpec, KeyCheck, KeyCheckResult, Level, ModelList, OpenSession,
    ProjectFlags, ProjectId, PulledModel, SessionId, SessionStatus,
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
            let first =
                before.files == 0 && before.todos == 0 && (facts.files > 0 || facts.todos > 0);
            // It opens once by itself, the first time the session on screen changes a file
            // or makes a plan (ui-spec.md 4.4); it takes no room from the sidebar.
            if first && m.layout.inspector.auto && on_screen(m, &id) {
                let inspector = &mut m.layout.inspector;
                inspector.auto = false;
                inspector.visible = true;
                inspector.tab = if facts.files > 0 {
                    InspectorTab::Changes
                } else {
                    InspectorTab::Plan
                };
                return vec![Effect::SaveState];
            }
            Vec::new()
        }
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
    fx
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
            notify::closed(m, &id)
        }
        AppEvent::Status { id, status, detail } => {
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
            notify::status(m, &id, previous, status, detail.as_deref())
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
        AppEvent::SessionsChanged { project } => vec![Effect::LoadSessions(project)],
        AppEvent::ProjectsChanged => vec![Effect::LoadProjects],
        AppEvent::Notice { level, text } => {
            m.toast(level, text);
            Vec::new()
        }
        AppEvent::Job { id, event } => job_event(m, id, event),
    }
}

fn job_event(m: &mut AppModel, id: JobId, event: JobEvent) -> Vec<Effect> {
    let Some(purpose) = m.jobs.get(&id).cloned() else {
        // A job can finish before the app hears it started; keep the result for then.
        if matches!(event, JobEvent::Finished { .. }) && m.early.len() < EARLY_JOBS {
            m.early.insert(id, event);
        }
        return Vec::new();
    };
    match event {
        JobEvent::Progress { done, total, note } => {
            if let Some(d) = m.onboarding.local.download.as_mut()
                && d.job == Some(id)
            {
                d.done = done;
                d.total = total;
                d.note = note;
            }
            Vec::new()
        }
        JobEvent::Started { .. } | JobEvent::Log { .. } => Vec::new(),
        JobEvent::Finished { message, data, .. } => {
            m.jobs.remove(&id);
            job_finished(m, Some(id), purpose, message, data)
        }
    }
}

fn rejected(p: CloudProvider) -> String {
    format!(
        "{} rejected this key. Check that it was copied whole, or create a new one.",
        p.name()
    )
}

/// A job's result: what the page that started it should show. `id` is `None` for a job
/// that could not be started.
fn job_finished(
    m: &mut AppModel,
    id: Option<JobId>,
    purpose: JobPurpose,
    message: String,
    data: Option<serde_json::Value>,
) -> Vec<Effect> {
    let o = &mut m.onboarding;
    match purpose {
        JobPurpose::KeyCheck(p) => {
            let c = &mut o.cloud;
            if c.provider != p || !c.check.is_running() {
                return Vec::new();
            }
            let result = data.and_then(|d| serde_json::from_value::<KeyCheckResult>(d).ok());
            let Some(r) = result else {
                c.check = Check::Failed(message);
                return Vec::new();
            };
            match r.check {
                KeyCheck::Rejected => {
                    c.check = Check::Failed(rejected(p));
                    return Vec::new();
                }
                KeyCheck::Works => {
                    c.check = Check::Done {
                        verified: true,
                        note: None,
                    }
                }
                KeyCheck::Unknown => {
                    c.check = Check::Done {
                        verified: false,
                        note: Some(format!(
                            "Could not check the key right now ({message}). You can still continue."
                        )),
                    }
                }
            }
            if r.models.is_empty() {
                // OpenRouter checks the key without listing models; offline, a list may
                // still be known. Ask for it.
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
                    let ids: Vec<String> = list.models.into_iter().map(|m| m.id).collect();
                    c.model = list.default.or(Some(0)).and_then(|i| ids.get(i).cloned());
                    c.models = ids;
                }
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
                        note: ids
                            .is_empty()
                            .then(|| "The server answered but lists no models.".to_string()),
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
        JobPurpose::Download { .. } => {
            let l = &mut o.local;
            if l.download.as_ref().is_some_and(|d| d.job == id) {
                l.download = None;
            }
            let pulled = data.and_then(|d| serde_json::from_value::<PulledModel>(d).ok());
            match pulled.and_then(|p| p.model) {
                Some(model) => {
                    let id = model.strip_prefix("local/").unwrap_or(&model).to_string();
                    let info = l.info.get_or_insert_with(Default::default);
                    if !info.models.contains(&id) {
                        info.models.push(id.clone());
                    }
                    l.model = Some(id);
                    l.error = None;
                }
                None if message.contains("cancel") => {}
                None => l.error = Some(message),
            }
            Vec::new()
        }
    }
}

/// Choosing a session closes the sidebar's drawer (ui-spec.md 4.5).
fn close_sidebar_drawer(m: &mut AppModel) {
    if m.layout.drawer == Some(Pane::Sidebar) {
        m.layout.drawer = None;
    }
}

/// Put a session on screen, resuming it if no engine runs for it.
pub(super) fn select(m: &mut AppModel, project: ProjectId, id: SessionId) -> Vec<Effect> {
    m.starting = None;
    if m.open_row(&id).is_none() {
        m.open.push(OpenRow {
            id: id.clone(),
            project: project.clone(),
            model: String::new(),
            live: false,
            title: None,
        });
    }
    m.active = Some(id.clone());
    if !matches!(m.route, Route::Onboarding(_)) {
        m.route = Route::Workspace;
    }
    close_sidebar_drawer(m);
    mark_seen(m, &id);
    let mut fx = m.resume(&project, &id);
    fx.push(Effect::SaveState);
    fx
}

fn new_session(m: &mut AppModel, project: ProjectId) -> Vec<Effect> {
    let model = m.new_session_model.clone();
    new_session_with(m, project, model)
}

/// A new session in a project, with a model of its own (`None`: the default).
pub(super) fn new_session_with(
    m: &mut AppModel,
    project: ProjectId,
    model: Option<String>,
) -> Vec<Effect> {
    if m.engine.is_down() {
        // "New session" is disabled while the engine is down (ui-spec.md 6.11).
        return Vec::new();
    }
    m.starting = Some(Starting::Project(project.clone()));
    if !matches!(m.route, Route::Onboarding(_)) {
        m.route = Route::Workspace;
    }
    let busy = m
        .opening
        .iter()
        .any(|r| matches!(r, OpenSession::New { project: p, .. } if *p == project));
    if busy {
        return Vec::new();
    }
    let req = OpenSession::New { project, model };
    m.opening.push(req.clone());
    vec![Effect::Open(req)]
}

fn add_folder_then_start(m: &mut AppModel, path: std::path::PathBuf) -> Vec<Effect> {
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
    m.facts.remove(&id);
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
        UiAction::NewSession(project) => match project.or_else(|| m.current_project().cloned()) {
            Some(p) => new_session(m, p),
            None => vec![Effect::PickFolder],
        },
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
        UiAction::ShowChanges => {
            m.layout.inspector.auto = false;
            if m.inspector_shown() == Some(InspectorTab::Changes) {
                m.layout.set_shown(Pane::Inspector, false);
            } else {
                m.layout.inspector.tab = InspectorTab::Changes;
                m.layout.set_shown(Pane::Inspector, true);
            }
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
        UiAction::OpenModels(view) => {
            if !matches!(m.route, Route::Onboarding(_)) {
                m.route = Route::Models(view);
            }
            Vec::new()
        }
        UiAction::OpenSettings(section) => {
            if !matches!(m.route, Route::Onboarding(_)) {
                m.route = Route::Settings(section);
                m.layout.drawer = None;
            }
            Vec::new()
        }
        UiAction::LeaveRoute => {
            if matches!(m.route, Route::Models(_) | Route::Settings(_)) {
                m.route = Route::Workspace;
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
    }
}

/// What the model page needs loaded for the current choice.
fn models_page_effects(m: &AppModel) -> Vec<Effect> {
    match m.onboarding.source {
        Source::Local if m.onboarding.local.info.is_none() => vec![Effect::LoadLocal],
        Source::Cloud => vec![Effect::FindKey(m.onboarding.cloud.provider)],
        _ => Vec::new(),
    }
}

fn onboarding(m: &mut AppModel, a: OnboardingAction) -> Vec<Effect> {
    let o = &mut m.onboarding;
    match a {
        OnboardingAction::Start => {
            m.route = Route::Onboarding(Step::Models);
            models_page_effects(m)
        }
        OnboardingAction::Skip => {
            m.route = Route::Workspace;
            match m.active_row().cloned() {
                Some(row) => m.resume(&row.project, &row.id),
                None => Vec::new(),
            }
        }
        OnboardingAction::Back => {
            if let Route::Onboarding(step) = m.route {
                m.route = Route::Onboarding(match step {
                    Step::Welcome | Step::Models => Step::Welcome,
                    Step::Project => Step::Models,
                });
            }
            Vec::new()
        }
        OnboardingAction::Continue => {
            let Some(model) = o.chosen_model() else {
                return Vec::new();
            };
            if o.saving {
                return Vec::new();
            }
            o.saving = true;
            o.error = None;
            let mut fx = Vec::new();
            match o.source {
                Source::Cloud => {
                    if !o.cloud.key.is_blank() {
                        fx.push(Effect::StoreKey {
                            provider: o.cloud.provider.id().to_string(),
                            key: ApiKey::new(o.cloud.key.trimmed()),
                        });
                    }
                }
                Source::Server => fx.push(Effect::AddProvider {
                    name: o.server.name.trim().to_string(),
                    base_url: o.server.base_url.clone().unwrap_or_default(),
                    key: (!o.server.key.is_blank()).then(|| ApiKey::new(o.server.key.trimmed())),
                }),
                Source::Local => {}
            }
            fx.push(Effect::SetDefaultModel(model));
            fx
        }
        OnboardingAction::Source(s) => {
            o.source = s;
            o.error = None;
            models_page_effects(m)
        }
        OnboardingAction::Provider(p) => {
            if o.cloud.provider == p {
                return Vec::new();
            }
            o.cloud = CloudForm {
                provider: p,
                ..Default::default()
            };
            vec![Effect::FindKey(p)]
        }
        OnboardingAction::Key(k) => {
            let c = &mut o.cloud;
            c.key = k;
            c.check = Check::Idle;
            c.listing = false;
            c.models.clear();
            c.model = None;
            Vec::new()
        }
        OnboardingAction::TestKey => {
            let c = &mut o.cloud;
            if !c.has_key() {
                c.check = Check::Failed("Paste a key first.".into());
                return Vec::new();
            }
            c.check = Check::Running;
            c.listing = false;
            let key = (!c.key.is_blank()).then(|| ApiKey::new(c.key.trimmed()));
            vec![Effect::CheckKey {
                provider: c.provider,
                key,
            }]
        }
        OnboardingAction::CloudModel(id) => {
            o.cloud.model = Some(id);
            Vec::new()
        }
        OnboardingAction::ServerUrl(url) => {
            let s = &mut o.server;
            let suggested = ServerForm::suggest_name(&s.url).unwrap_or("lmstudio");
            if s.name.trim().is_empty() || s.name == suggested {
                s.name = ServerForm::suggest_name(&url)
                    .unwrap_or(suggested)
                    .to_string();
            }
            s.url = url;
            s.check = Check::Idle;
            s.base_url = None;
            s.models.clear();
            s.model = None;
            Vec::new()
        }
        OnboardingAction::ServerKey(k) => {
            o.server.key = k;
            Vec::new()
        }
        OnboardingAction::ServerName(n) => {
            o.server.name = n;
            Vec::new()
        }
        OnboardingAction::TestServer => {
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
        OnboardingAction::ServerModel(id) => {
            o.server.model = Some(id);
            Vec::new()
        }
        OnboardingAction::LocalModel(id) => {
            o.local.model = Some(id);
            Vec::new()
        }
        OnboardingAction::AddModelFile => vec![Effect::PickModelFile],
        OnboardingAction::Download(model) => {
            if o.local.download.is_some() {
                return Vec::new();
            }
            o.local.error = None;
            o.local.download = Some(Download {
                model: model.clone(),
                ..Default::default()
            });
            vec![Effect::StartJob {
                spec: JobSpec::Pull {
                    spec: model.clone(),
                    file: None,
                },
                purpose: JobPurpose::Download { model },
            }]
        }
        OnboardingAction::CancelDownload => match o.local.download.as_ref().and_then(|d| d.job) {
            Some(job) => vec![Effect::CancelJob(job)],
            None => Vec::new(),
        },
        OnboardingAction::PickFolder => vec![Effect::PickFolder],
        OnboardingAction::ChooseProject(id) => {
            o.project.existing = Some(id);
            o.project.path = None;
            Vec::new()
        }
        OnboardingAction::Finish => {
            if let Some(id) = o.project.existing.clone() {
                m.route = Route::Workspace;
                new_session(m, id)
            } else if let Some(path) = o.project.path.clone() {
                m.route = Route::Workspace;
                add_folder_then_start(m, path)
            } else {
                Vec::new()
            }
        }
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
                }),
            }
            m.statuses.entry(id.clone()).or_default();
            if matches!(&request, OpenSession::New { .. })
                && m.starting == Some(Starting::Project(project))
            {
                m.starting = None;
                m.active = Some(id);
                close_sidebar_drawer(m);
            }
            vec![Effect::SaveState]
        }
        Outcome::OpenFailed { request, error } => {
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
        Outcome::ProjectAdded(Ok(p)) => {
            let id = p.id.clone();
            let name = p.name.clone();
            m.projects.retain(|x| x.id != id);
            m.projects.insert(0, p);
            if m.route == Route::Onboarding(Step::Project) {
                m.onboarding.project.existing = Some(id.clone());
                m.onboarding.project.path = None;
            }
            let mut fx = vec![Effect::LoadSessions(id.clone())];
            match m.after_add.take() {
                Some(AfterAdd::NewSession) => fx.extend(new_session(m, id)),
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
        Outcome::Local(info) => {
            let local = &mut m.onboarding.local;
            if local.model.is_none() {
                local.model = info.models.first().cloned();
            }
            local.info = Some(info);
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
        Outcome::JobStarted { id, purpose } => {
            if let JobPurpose::Download { model } = &purpose
                && let Some(d) = m.onboarding.local.download.as_mut()
                && d.model == *model
            {
                d.job = Some(id);
            }
            m.jobs.insert(id, purpose);
            // It may have finished already.
            match m.early.remove(&id) {
                Some(event) => job_event(m, id, event),
                None => Vec::new(),
            }
        }
        // Settled like a job that finished with an error.
        Outcome::JobFailed { purpose, error } => job_finished(m, None, purpose, error, None),
        Outcome::LocalAdded(result) => {
            let local = &mut m.onboarding.local;
            local.adding = false;
            match result {
                Ok(id) => {
                    let info = local.info.get_or_insert_with(Default::default);
                    if !info.models.contains(&id) {
                        info.models.push(id.clone());
                    }
                    local.model = Some(id);
                }
                Err(e) => local.error = Some(e),
            }
            Vec::new()
        }
        Outcome::KeyStored(r) | Outcome::ProviderAdded(r) => {
            if let Err(e) = r {
                m.onboarding.error = Some(e);
            }
            Vec::new()
        }
        Outcome::DefaultModelSet(result) => {
            let o = &mut m.onboarding;
            o.saving = false;
            match result {
                Ok(model) => {
                    m.has_model = true;
                    if o.error.is_none() && m.route == Route::Onboarding(Step::Models) {
                        m.route = Route::Onboarding(Step::Project);
                    } else if m.route == Route::Workspace {
                        m.toast(Level::Info, format!("Default model: {model}"));
                    }
                }
                Err(e) => o.error = Some(e),
            }
            Vec::new()
        }
        Outcome::Changed {
            what,
            project,
            result,
        } => {
            if let Err(e) = result {
                m.toast(Level::Error, change_failed(what, &e));
                // Back to the lists as the host has them.
                return vec![Effect::LoadProjects, Effect::LoadSessions(project)];
            }
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{
        LocalInfo, ModelsView, OpenRef, RowState, SavedState, SessionFacts, SettingsSection,
        SidebarState, ViewMode,
    };
    use low_types::{ListedModel, Project, SessionMeta};
    use serde_json::json;
    use std::path::PathBuf;

    /// The host's answer to a job: started, then finished with `data`.
    fn finish(m: &mut AppModel, id: u64, ok: bool, message: &str, data: serde_json::Value) {
        host(
            m,
            AppEvent::Job {
                id: JobId(id),
                event: JobEvent::Finished {
                    ok,
                    message: message.into(),
                    data: (!data.is_null()).then_some(data),
                },
            },
        );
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

    fn listed(provider: &str, base_url: Option<&str>, ids: &[&str]) -> serde_json::Value {
        serde_json::to_value(ModelList {
            provider: provider.into(),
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

    fn pid(s: &str) -> ProjectId {
        ProjectId(s.into())
    }
    fn sid(s: &str) -> SessionId {
        SessionId(s.into())
    }
    fn project(id: &str, name: &str) -> Project {
        Project {
            id: pid(id),
            path: PathBuf::from(format!("/work/{name}")),
            name: name.into(),
            last_opened: 0,
            pinned: false,
            trusted: false,
        }
    }
    fn meta(id: &str, title: &str) -> SessionMeta {
        SessionMeta {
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
    fn ob(m: &mut AppModel, a: OnboardingAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(UiAction::Onboarding(a)))
    }
    fn done(m: &mut AppModel, o: Outcome) -> Vec<Effect> {
        reduce(m, AppAction::Done(o))
    }
    fn host(m: &mut AppModel, e: AppEvent) -> Vec<Effect> {
        reduce(m, AppAction::Host(e))
    }
    fn new_req(p: &str) -> OpenSession {
        OpenSession::New {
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
        assert_eq!(fx, [Effect::LoadProjects]);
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
            [Effect::LoadProjects, Effect::Open(resume_req("b", "b1"))]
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
                id: sid("b1"),
                status: SessionStatus::Failed,
                detail: None,
            },
        );
        assert!(
            host(
                &mut m,
                AppEvent::Status {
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
    fn onboarding_cloud_path_stores_the_key_then_the_default_model() {
        let mut m = AppModel::new(false);
        let fx = ob(&mut m, OnboardingAction::Start);
        assert_eq!(m.route, Route::Onboarding(Step::Models));
        assert_eq!(fx, [Effect::LoadLocal]);
        let fx = ob(&mut m, OnboardingAction::Source(Source::Cloud));
        assert_eq!(fx, [Effect::FindKey(CloudProvider::Anthropic)]);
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
        assert!(m.onboarding.cloud.check.is_running());
        assert!(!m.onboarding.can_continue());
        started(&mut m, 1, JobPurpose::KeyCheck(CloudProvider::Anthropic));
        finish(
            &mut m,
            1,
            true,
            "the key works",
            json!({"provider": "anthropic", "check": "works",
                   "models": ["claude-haiku-5-5", "claude-opus-5-5"]}),
        );
        let c = &m.onboarding.cloud;
        assert_eq!(
            c.check,
            Check::Done {
                verified: true,
                note: None
            }
        );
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
        // The key never shows up in logs.
        assert!(!format!("{fx:?}").contains("sk-ant"));
        assert!(ob(&mut m, OnboardingAction::Continue).is_empty(), "saving");
        done(&mut m, Outcome::KeyStored(Ok(())));
        done(
            &mut m,
            Outcome::DefaultModelSet(Ok("anthropic/claude-opus-5-5".into())),
        );
        assert!(m.has_model);
        assert_eq!(m.route, Route::Onboarding(Step::Project));

        // Project step: pick a folder, then open the first session there.
        assert_eq!(
            ob(&mut m, OnboardingAction::PickFolder),
            [Effect::PickFolder]
        );
        done(
            &mut m,
            Outcome::FolderPicked(Some(PathBuf::from("/work/first"))),
        );
        let fx = ob(&mut m, OnboardingAction::Finish);
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/first"))]);
        assert_eq!(m.route, Route::Workspace);
        let fx = done(&mut m, Outcome::ProjectAdded(Ok(project("f", "first"))));
        assert_eq!(
            fx,
            [Effect::LoadSessions(pid("f")), Effect::Open(new_req("f"))]
        );
        done(
            &mut m,
            Outcome::Opened {
                request: new_req("f"),
                id: sid("s1"),
                project: pid("f"),
                model: "anthropic/claude-opus-5-5".into(),
            },
        );
        assert_eq!(m.active, Some(sid("s1")));
    }

    #[test]
    fn a_rejected_key_or_failed_save_keeps_the_user_on_the_page() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(Source::Cloud));
        ob(&mut m, OnboardingAction::Provider(CloudProvider::OpenAi));
        assert_eq!(
            ob(&mut m, OnboardingAction::TestKey),
            [],
            "no key, no request"
        );
        assert!(matches!(m.onboarding.cloud.check, Check::Failed(_)));
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-bad")));
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 4, JobPurpose::KeyCheck(CloudProvider::OpenAi));
        finish(
            &mut m,
            4,
            false,
            "openai rejected this key",
            json!({"provider": "openai", "check": "rejected", "models": []}),
        );
        assert!(
            matches!(&m.onboarding.cloud.check, Check::Failed(e) if e.contains("OpenAI rejected"))
        );
        assert!(!m.onboarding.can_continue());

        // A key saved earlier (here in the environment) is enough to test and continue.
        done(
            &mut m,
            Outcome::KeyFound {
                provider: CloudProvider::OpenAi,
                source: Some("$OPENAI_API_KEY".into()),
                suggested: None,
            },
        );
        ob(&mut m, OnboardingAction::Key(ApiKey::default()));
        let fx = ob(&mut m, OnboardingAction::TestKey);
        assert_eq!(
            fx,
            [Effect::CheckKey {
                provider: CloudProvider::OpenAi,
                key: None
            }]
        );
        // The job can finish before the app hears it started.
        finish(
            &mut m,
            5,
            true,
            "the key works",
            json!({"provider": "openai", "check": "works", "models": ["gpt-6", "gpt-5"]}),
        );
        assert!(m.onboarding.cloud.check.is_running());
        started(&mut m, 5, JobPurpose::KeyCheck(CloudProvider::OpenAi));
        assert_eq!(m.onboarding.cloud.model.as_deref(), Some("gpt-6"));
        let fx = ob(&mut m, OnboardingAction::Continue);
        assert_eq!(fx, [Effect::SetDefaultModel("openai/gpt-6".into())]);
        done(&mut m, Outcome::DefaultModelSet(Err("disk full".into())));
        assert_eq!(m.route, Route::Onboarding(Step::Models));
        assert_eq!(m.onboarding.error.as_deref(), Some("disk full"));
        assert!(m.onboarding.can_continue(), "can try again");

        // No key anywhere: the check cannot start.
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(Source::Cloud));
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk")));
        ob(&mut m, OnboardingAction::TestKey);
        done(
            &mut m,
            Outcome::JobFailed {
                purpose: JobPurpose::KeyCheck(CloudProvider::Anthropic),
                error: "no key".into(),
            },
        );
        assert_eq!(m.onboarding.cloud.check, Check::Failed("no key".into()));
    }

    #[test]
    fn a_key_check_without_models_asks_for_the_list() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(Source::Cloud));
        ob(
            &mut m,
            OnboardingAction::Provider(CloudProvider::OpenRouter),
        );
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-or-1")));
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 2, JobPurpose::KeyCheck(CloudProvider::OpenRouter));
        let p = CloudProvider::OpenRouter;
        // OpenRouter checks a key without listing models, so the list is asked for next.
        let fx = host(
            &mut m,
            AppEvent::Job {
                id: JobId(2),
                event: JobEvent::Finished {
                    ok: true,
                    message: "the key works".into(),
                    data: Some(json!({"provider": "openrouter", "check": "works"})),
                },
            },
        );
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::ListModels {
                    provider: "openrouter".into()
                },
                purpose: JobPurpose::CloudModels(p),
            }]
        );
        assert!(m.onboarding.cloud.listing);
        assert_eq!(
            m.onboarding.cloud.check,
            Check::Done {
                verified: true,
                note: None
            }
        );
        started(&mut m, 3, JobPurpose::CloudModels(p));
        finish(
            &mut m,
            3,
            true,
            "2 models",
            listed("openrouter", None, &["a/one", "b/two"]),
        );
        assert!(!m.onboarding.cloud.listing);
        assert_eq!(m.onboarding.cloud.models, ["a/one", "b/two"]);
        assert_eq!(
            m.onboarding.chosen_model().as_deref(),
            Some("openrouter/a/one")
        );
    }

    #[test]
    fn the_list_job_is_asked_for_when_a_check_lists_nothing() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(Source::Cloud));
        ob(&mut m, OnboardingAction::Key(ApiKey::new("sk-ant")));
        ob(&mut m, OnboardingAction::TestKey);
        started(&mut m, 7, JobPurpose::KeyCheck(CloudProvider::Anthropic));
        let fx = host(
            &mut m,
            AppEvent::Job {
                id: JobId(7),
                event: JobEvent::Finished {
                    ok: false,
                    message: "could not check the key right now (offline)".into(),
                    data: Some(json!({"provider": "anthropic", "check": "unknown"})),
                },
            },
        );
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::ListModels {
                    provider: "anthropic".into()
                },
                purpose: JobPurpose::CloudModels(CloudProvider::Anthropic),
            }]
        );
        assert!(matches!(
            &m.onboarding.cloud.check,
            Check::Done { verified: false, note: Some(n) } if n.contains("offline")
        ));
    }

    #[test]
    fn onboarding_server_path_adds_the_provider() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        ob(&mut m, OnboardingAction::Source(Source::Server));
        ob(
            &mut m,
            OnboardingAction::ServerUrl("http://127.0.0.1:11434/".into()),
        );
        assert_eq!(m.onboarding.server.name, "ollama-server");
        ob(&mut m, OnboardingAction::ServerKey(ApiKey::new("tok")));
        let url = "http://127.0.0.1:11434".to_string();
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
        started(&mut m, 1, JobPurpose::ServerModels { url: url.clone() });
        finish(
            &mut m,
            1,
            true,
            "1 model",
            listed(&url, Some("http://127.0.0.1:11434/v1"), &["qwen3:8b"]),
        );
        let fx = ob(&mut m, OnboardingAction::Continue);
        assert_eq!(
            fx,
            [
                Effect::AddProvider {
                    name: "ollama-server".into(),
                    base_url: "http://127.0.0.1:11434/v1".into(),
                    key: Some(ApiKey::new("tok")),
                },
                Effect::SetDefaultModel("ollama-server/qwen3:8b".into()),
            ]
        );
        // A reserved name cannot be saved.
        let mut m2 = AppModel::new(false);
        m2.onboarding = m.onboarding.clone();
        m2.onboarding.saving = false;
        ob(&mut m2, OnboardingAction::ServerName("openai".into()));
        assert!(ob(&mut m2, OnboardingAction::Continue).is_empty());

        // A server that does not answer.
        let mut m3 = AppModel::new(false);
        ob(&mut m3, OnboardingAction::Source(Source::Server));
        ob(&mut m3, OnboardingAction::TestServer);
        let url = m3.onboarding.server.url.clone();
        started(&mut m3, 2, JobPurpose::ServerModels { url });
        finish(&mut m3, 2, false, "no model list at it", json!(null));
        assert!(matches!(m3.onboarding.server.check, Check::Failed(_)));
        assert!(!m3.onboarding.can_continue());
    }

    #[test]
    fn onboarding_local_path_uses_a_model_adds_a_file_or_downloads_one() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        done(
            &mut m,
            Outcome::Local(LocalInfo {
                models: vec!["granite-8b".into()],
                install_hint: "brew install llama.cpp".into(),
                ..Default::default()
            }),
        );
        assert_eq!(m.onboarding.local.model.as_deref(), Some("granite-8b"));
        assert_eq!(
            ob(&mut m, OnboardingAction::AddModelFile),
            [Effect::PickModelFile]
        );
        let fx = done(
            &mut m,
            Outcome::ModelFilePicked(Some(PathBuf::from("/models/q.gguf"))),
        );
        assert_eq!(fx, [Effect::AddLocalModel(PathBuf::from("/models/q.gguf"))]);
        done(&mut m, Outcome::LocalAdded(Ok("q".into())));
        assert_eq!(
            ob(&mut m, OnboardingAction::Continue),
            [Effect::SetDefaultModel("local/q".into())]
        );

        // Downloading a suggested model, with progress, cancel and the result.
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Start);
        let fx = ob(&mut m, OnboardingAction::Download("qwen3.5-4b".into()));
        let purpose = JobPurpose::Download {
            model: "qwen3.5-4b".into(),
        };
        assert_eq!(
            fx,
            [Effect::StartJob {
                spec: JobSpec::Pull {
                    spec: "qwen3.5-4b".into(),
                    file: None
                },
                purpose: purpose.clone(),
            }]
        );
        assert!(
            ob(&mut m, OnboardingAction::Download("other".into())).is_empty(),
            "one at a time"
        );
        started(&mut m, 8, purpose);
        host(
            &mut m,
            AppEvent::Job {
                id: JobId(8),
                event: JobEvent::Progress {
                    done: 50,
                    total: 200,
                    note: "Qwen3.5-4B-Q4_K_M.gguf".into(),
                },
            },
        );
        let d = m.onboarding.local.download.clone().unwrap();
        assert_eq!((d.done, d.total), (50, 200));
        assert_eq!(
            ob(&mut m, OnboardingAction::CancelDownload),
            [Effect::CancelJob(JobId(8))]
        );
        finish(
            &mut m,
            8,
            true,
            "downloaded",
            json!({"model": "local/qwen3.5-4b", "path": "/models/q.gguf", "bytes": 200,
                   "fetched": 150, "source": "https://huggingface.co/x"}),
        );
        assert!(m.onboarding.local.download.is_none());
        assert_eq!(m.onboarding.local.model.as_deref(), Some("qwen3.5-4b"));
        assert_eq!(
            m.onboarding.chosen_model().as_deref(),
            Some("local/qwen3.5-4b")
        );
    }

    #[test]
    fn skipping_onboarding_goes_to_the_workspace_with_no_model() {
        let mut m = AppModel::new(false);
        ob(&mut m, OnboardingAction::Skip);
        assert_eq!(m.route, Route::Workspace);
        assert!(!m.has_model);
        let fx = ui(&mut m, UiAction::SetUpModel);
        assert_eq!(m.route, Route::Onboarding(Step::Models));
        assert_eq!(fx, [Effect::LoadLocal]);
        ob(&mut m, OnboardingAction::Back);
        assert_eq!(m.route, Route::Onboarding(Step::Welcome));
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
        assert_eq!(a1.line2(), "demo · 1 turn");
        assert_eq!(a1.time(m.clock), "2m");
        assert_eq!(side[0].need_you, 1);
        // The words go when the state has none; a finished session on screen is idle.
        status(&mut m, "a2", SessionStatus::Running, None);
        assert_eq!(m.sidebar()[0].sessions[0].line2(), "Working · demo");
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
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Changes));
        assert_eq!(
            m.facts(&sid("a1")).changes_spoken(),
            "2 files, 42 added, 4 removed"
        );
        // The chip closes it when it is already on Changes, and opens it there otherwise.
        ui(&mut m, UiAction::ShowChanges);
        assert_eq!(m.inspector_shown(), None);
        ui(&mut m, UiAction::InspectorTab(InspectorTab::Plan));
        ui(&mut m, UiAction::ToggleInspector);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Plan));
        ui(&mut m, UiAction::ShowChanges);
        assert_eq!(m.inspector_shown(), Some(InspectorTab::Changes));
        ui(&mut m, UiAction::ToggleInspector);
        assert_eq!(m.inspector_shown(), None);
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
        ui(&mut m, UiAction::OpenModels(ModelsView::Running));
        assert_eq!(m.route, Route::Models(ModelsView::Running));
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
}
