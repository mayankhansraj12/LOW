//! The command palette and the session switcher in the model (ui-spec.md 6.6): their
//! state, the order sessions were used in, and what running a palette row or an action of
//! the keyboard map does.
//!
//! What the model holds it changes here (sessions, projects, the sidebar, the palette
//! itself); what it does not (the session's own commands, focus, the look, Settings) goes
//! to the frontend as an [`Effect::Request`].

use super::action::{Effect, Request, UiAction};
use super::model::{AppModel, ModelsView, Route, SettingsSection};
use super::{notify, reduce};
use crate::keymap::Action;
use crate::palette::{
    self, Choice, Extra, ProjectInfo, Section, SessionInfo, Sources, Step, Target,
};
use crate::slash::COMMANDS;
use low_types::{PermissionMode, ProjectId, SessionId};

/// How many sessions the order of use remembers.
pub const RECENT_KEPT: usize = 50;

/// What the palette's steps offer that the model does not know: the models and themes
/// there are, and whether the `auto` mode may be chosen. Given by the frontend
/// ([`PaletteAction::Offer`]); without models "Change model" is not listed, and without
/// themes the four built-in ones are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offer {
    pub models: Vec<String>,
    pub themes: Vec<String>,
    pub auto_allowed: bool,
}

/// The command palette.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaletteState {
    pub open: bool,
    /// What is typed in its input.
    pub query: String,
    /// The step of an action that continues with a choice; its chip is in the input.
    pub step: Option<Step>,
    /// The current row: an index into the rows of [`AppModel::palette_results`].
    pub current: usize,
    /// The query before the step, which Backspace gives back.
    pub before_step: String,
    pub offer: Offer,
}

/// What the user did in the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaletteAction {
    /// Mod+K or Mod+Shift+P: open it, or close it when it is open.
    Toggle,
    /// Open it, at a step ("New session in a chosen project" opens it on the projects).
    Open(Option<Step>),
    /// Esc, a click on the scrim.
    Close,
    /// The input's text changed.
    Query(String),
    /// The current row moved (arrow keys, Page Up and Down: the view counts the rows).
    Select(usize),
    /// Enter on the current row, or a click on a row.
    Run(Target),
    /// Backspace in the empty input: out of the step.
    Back,
    Offer(Offer),
}

/// The session switcher: Ctrl+Tab held.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SwitcherState {
    /// The nine most recently used sessions, the one on screen first; empty when closed.
    pub rows: Vec<(ProjectId, SessionId)>,
    /// The row Tab and Shift+Tab moved to.
    pub current: usize,
    /// When Ctrl+Tab was pressed, on the app clock.
    pub since: f64,
}

/// How long Ctrl+Tab is held before the switcher is drawn: a quicker press goes straight
/// to the previous session and draws nothing.
pub const SWITCHER_REVEAL_SECS: f64 = 0.150;

impl SwitcherState {
    pub fn is_open(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Ctrl has been held long enough for the list to be drawn.
    pub fn visible(&self, now: f64) -> bool {
        self.is_open() && now - self.since >= SWITCHER_REVEAL_SECS
    }
}

/// What the user did with the switcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitcherAction {
    /// Ctrl+Tab (`back`: Ctrl+Shift+Tab): open it on the session used before this one (the
    /// last row going back), or move down (up) when it is open, round the ends.
    Tab { back: bool },
    /// Ctrl released: show the current row's session.
    Release,
    /// Esc: close without switching.
    Cancel,
}

impl AppModel {
    /// Every session in the sidebar's order, whatever the search: open ones that are not
    /// saved yet first in their project, then the saved ones.
    fn listed(&self) -> Vec<(&ProjectId, &SessionId, i64)> {
        let mut out = Vec::new();
        for p in &self.projects {
            let saved = self.sessions.get(&p.id).map(Vec::as_slice).unwrap_or(&[]);
            for o in &self.open {
                if o.project == p.id && !saved.iter().any(|m| m.id == o.id) {
                    out.push((&p.id, &o.id, i64::MAX));
                }
            }
            out.extend(saved.iter().map(|m| (&p.id, &m.id, m.updated)));
        }
        out
    }

    /// Sessions by recent use: those put on screen, the most recent first, then the others
    /// by their last write (the sidebar's order between equals).
    pub fn recent_sessions(&self) -> Vec<(&ProjectId, &SessionId)> {
        let listed = self.listed();
        let mut out: Vec<(&ProjectId, &SessionId)> = self
            .recent
            .iter()
            .filter_map(|id| listed.iter().find(|l| l.1 == id).map(|l| (l.0, l.1)))
            .collect();
        let mut rest: Vec<_> = listed
            .iter()
            .filter(|l| !self.recent.contains(l.1))
            .collect();
        rest.sort_by_key(|l| std::cmp::Reverse(l.2));
        out.extend(rest.into_iter().map(|l| (l.0, l.1)));
        out
    }

    /// What the palette searches.
    pub fn palette_sources(&self) -> Sources<'_> {
        let offer = &self.palette.offer;
        let themes = if offer.themes.is_empty() {
            crate::theme::BUILTIN.to_vec()
        } else {
            offer.themes.iter().map(String::as_str).collect()
        };
        Sources {
            sessions: self
                .listed()
                .into_iter()
                .map(|(project, id, _)| SessionInfo {
                    id,
                    project,
                    title: self.title(id),
                    project_name: self.project(project).map_or("", |p| p.name.as_str()),
                    status: self.status(id),
                })
                .collect(),
            recent: self.recent_sessions().into_iter().map(|r| r.1).collect(),
            current: self
                .active
                .as_ref()
                .filter(|_| self.route == Route::Workspace),
            projects: self
                .projects
                .iter()
                .map(|p| ProjectInfo {
                    id: &p.id,
                    name: &p.name,
                    path: p.path.display().to_string(),
                })
                .collect(),
            keymap: &self.keymap,
            commands: COMMANDS,
            // The session on screen's own commands, after the built-in ones.
            user_commands: self
                .active
                .as_ref()
                .filter(|_| self.route == Route::Workspace)
                .and_then(|id| self.user_commands.get(id))
                .map(|c| c.iter().map(|(n, d)| (n.as_str(), d.as_str())).collect())
                .unwrap_or_default(),
            models: offer.models.iter().map(String::as_str).collect(),
            efforts: self
                .active
                .as_ref()
                .filter(|_| self.route == Route::Workspace)
                .and_then(|id| self.facts(id).efforts),
            themes,
            auto_allowed: offer.auto_allowed,
        }
    }

    /// The palette's list for its query and step.
    pub fn palette_results(&self) -> palette::Results {
        palette::results(
            &self.palette_sources(),
            &self.palette.query,
            self.palette.step,
        )
    }
}

fn open_palette(m: &mut AppModel, step: Option<Step>) {
    m.switcher = SwitcherState::default();
    let offer = std::mem::take(&mut m.palette.offer);
    m.palette = PaletteState {
        open: true,
        step,
        offer,
        ..Default::default()
    };
}

fn close_palette(m: &mut AppModel) {
    let offer = std::mem::take(&mut m.palette.offer);
    m.palette = PaletteState {
        offer,
        ..Default::default()
    };
}

pub(crate) fn palette(m: &mut AppModel, a: PaletteAction) -> Vec<Effect> {
    let p = &mut m.palette;
    match a {
        PaletteAction::Toggle if p.open => close_palette(m),
        PaletteAction::Toggle => open_palette(m, None),
        PaletteAction::Open(step) => open_palette(m, step),
        PaletteAction::Close => close_palette(m),
        PaletteAction::Query(q) => {
            if p.query != q {
                p.query = q;
                p.current = 0;
            }
        }
        PaletteAction::Select(i) => p.current = i,
        PaletteAction::Back => {
            if p.step.take().is_some() {
                p.query = std::mem::take(&mut p.before_step);
                p.current = 0;
            }
        }
        PaletteAction::Offer(offer) => p.offer = offer,
        PaletteAction::Run(target) => return run(m, target),
    }
    Vec::new()
}

fn request(r: Request) -> Vec<Effect> {
    vec![Effect::Request(r)]
}

/// The session on screen, for what acts on it.
fn on_screen(m: &AppModel) -> Option<SessionId> {
    m.active.clone().filter(|_| m.route == Route::Workspace)
}

/// A slash command line for the session on screen; one that needs an argument is put in
/// its composer instead.
fn slash(m: &AppModel, line: String) -> Vec<Effect> {
    let Some(session) = on_screen(m) else {
        return Vec::new();
    };
    let needs_argument = COMMANDS
        .iter()
        .any(|(name, args, _)| *name == line && args.starts_with('<'));
    request(if needs_argument {
        Request::Draft {
            session,
            text: format!("{line} "),
        }
    } else {
        Request::Slash { session, line }
    })
}

/// The model's section of Settings for one of the palette's.
fn settings_section(s: Section) -> SettingsSection {
    match s {
        Section::General => SettingsSection::General,
        Section::Appearance => SettingsSection::Appearance,
        Section::Providers => SettingsSection::Providers,
        Section::LocalModels => SettingsSection::LocalModels,
        Section::Permissions => SettingsSection::Permissions,
        Section::Mcp => SettingsSection::Mcp,
        Section::Keybindings => SettingsSection::Keybindings,
        Section::Context => SettingsSection::Context,
        Section::Projects => SettingsSection::Projects,
        Section::Advanced => SettingsSection::Advanced,
        Section::About => SettingsSection::About,
    }
}

/// Run a palette row: a step continues in the palette, anything else closes it first.
pub(crate) fn run(m: &mut AppModel, target: Target) -> Vec<Effect> {
    if let Target::Step(step) = target {
        let p = &mut m.palette;
        p.before_step = std::mem::take(&mut p.query);
        p.step = Some(step);
        p.current = 0;
        p.open = true;
        return Vec::new();
    }
    close_palette(m);
    let session = on_screen(m);
    match target {
        Target::Step(_) => Vec::new(),
        Target::Session { project, id } => reduce::select(m, project, id),
        Target::Project(p) | Target::Choice(Choice::Project(p)) => reduce::new_session(m, p),
        // The session on screen moves to the model in place (D12); without one, a new
        // session starts with it.
        Target::Choice(Choice::Model(model)) => match (&session, m.current_project().cloned()) {
            (Some(_), _) => slash(m, format!("/model {model}")),
            (None, Some(p)) => reduce::new_session_with(m, p, Some(model)),
            (None, None) => Vec::new(),
        },
        Target::Choice(Choice::Effort(level)) => slash(
            m,
            format!("/effort {}", level.map_or("default", |l| l.as_str())),
        ),
        // Allow everything asks first (its dialog, once per project).
        Target::Choice(Choice::Mode(PermissionMode::AllowAll)) => match session {
            Some(session) => reduce::ui(
                m,
                UiAction::Permissions(super::permissions::PermissionsAction::Choose { session }),
            ),
            None => Vec::new(),
        },
        Target::Choice(Choice::Mode(mode)) => slash(m, format!("/mode {}", mode.as_str())),
        Target::Choice(Choice::Theme(name)) => request(Request::Theme(name)),
        Target::Choice(Choice::TextSize(percent)) => request(Request::TextSize(percent)),
        Target::Command(name) => slash(m, name.to_string()),
        Target::UserCommand(name) => slash(m, name),
        // Settings has no way yet to highlight a row: the section opens.
        Target::Setting(s) => reduce::ui(m, UiAction::OpenSettings(settings_section(s.section))),
        Target::Action(a) => invoke(m, a),
        Target::Extra(e) => match (e, session) {
            (Extra::ToggleDensity, _) => request(Request::ToggleDensity),
            (Extra::AddProject, _) => reduce::ui(m, UiAction::AddProject),
            (Extra::Compact, _) => slash(m, "/compact".into()),
            (Extra::Clear, _) => slash(m, "/clear".into()),
            (Extra::CheckForUpdates, _) => request(Request::CheckForUpdates),
            (Extra::RestartEngine, _) => reduce::ui(m, UiAction::RetryEngine),
            (Extra::OpenSettings(section), _) => {
                reduce::ui(m, UiAction::OpenSettings(settings_section(section)))
            }
            (Extra::RewindLastTurn, Some(id)) => request(Request::Rewind(id)),
            (Extra::CopyResumeCommand, Some(id)) => reduce::ui(m, UiAction::CopyResumeCommand(id)),
            (Extra::Rename, Some(id)) => request(Request::Rename(id)),
            (Extra::Archive, Some(id)) => request(Request::Archive(id)),
            (_, None) => Vec::new(),
        },
    }
}

/// The sessions of the open projects in the sidebar, top to bottom.
fn sidebar_order(m: &AppModel) -> Vec<(ProjectId, SessionId)> {
    m.sidebar_order()
}

fn show(m: &mut AppModel, row: Option<(ProjectId, SessionId)>) -> Vec<Effect> {
    match row {
        Some((project, id)) if m.active.as_ref() != Some(&id) => reduce::select(m, project, id),
        _ => Vec::new(),
    }
}

/// Do what an action of the keyboard map does, from a key or the palette. Those the model
/// cannot do go to the frontend.
pub(crate) fn invoke(m: &mut AppModel, a: Action) -> Vec<Effect> {
    match a {
        Action::Palette => palette(m, PaletteAction::Toggle),
        Action::NewSession => reduce::ui(m, UiAction::NewSession(None)),
        Action::NewSessionIn if m.projects.is_empty() => reduce::ui(m, UiAction::OpenFolder),
        Action::NewSessionIn => {
            open_palette(m, Some(Step::Project));
            Vec::new()
        }
        // Fork the session on screen at its end (F5-08).
        Action::ForkSession => match m.active.clone() {
            Some(id) => reduce::ui(m, UiAction::ForkSession { id, at: None }),
            None => Vec::new(),
        },
        Action::ViewSidebar => reduce::ui(m, UiAction::ToggleSidebar),
        Action::ViewInspector => reduce::ui(m, UiAction::ToggleInspector),
        Action::InspectorChanges => reduce::ui(m, UiAction::ShowReview),
        Action::ShowAgents => reduce::ui(m, UiAction::ShowAgents),
        Action::ViewTerminal => reduce::ui(m, UiAction::ToggleView),
        Action::Models => reduce::ui(m, UiAction::OpenModels(ModelsView::Library)),
        Action::Usage => reduce::ui(
            m,
            UiAction::Usage(super::usage::UsageAction::Open {
                range: None,
                session: None,
            }),
        ),
        Action::Settings => reduce::ui(m, UiAction::OpenSettings(SettingsSection::General)),
        Action::Shortcuts => reduce::ui(m, UiAction::OpenSettings(SettingsSection::Keybindings)),
        // From the palette, where Ctrl is not held: the session used before this one.
        Action::Switcher => {
            let previous = m
                .recent_sessions()
                .into_iter()
                .find(|r| Some(r.1) != m.active.as_ref())
                .map(|(p, id)| (p.clone(), id.clone()));
            show(m, previous)
        }
        Action::SessionAbove | Action::SessionBelow => {
            let rows = sidebar_order(m);
            let at = m
                .active
                .as_ref()
                .and_then(|a| rows.iter().position(|r| &r.1 == a));
            let next = match (at, a == Action::SessionBelow) {
                (Some(i), true) => rows.get(i + 1),
                (Some(i), false) => i.checked_sub(1).and_then(|i| rows.get(i)),
                (None, true) => rows.first(),
                (None, false) => rows.last(),
            };
            show(m, next.cloned())
        }
        Action::NextAttention => {
            let rows = sidebar_order(m);
            let at = m
                .active
                .as_ref()
                .and_then(|a| rows.iter().position(|r| &r.1 == a));
            let start = at.map_or(0, |i| i + 1);
            let next = (0..rows.len())
                .map(|k| &rows[(start + k) % rows.len()])
                .find(|r| Some(&r.1) != m.active.as_ref() && m.status(&r.1).needs_user())
                .cloned();
            show(m, next)
        }
        _ => request(Request::Action(a)),
    }
}

pub(crate) fn switcher(m: &mut AppModel, a: SwitcherAction) -> Vec<Effect> {
    match a {
        SwitcherAction::Tab { back } if m.switcher.is_open() => {
            let s = &mut m.switcher;
            s.current = palette::moved(s.current, s.rows.len(), if back { -1 } else { 1 }, true);
            Vec::new()
        }
        SwitcherAction::Tab { back } => {
            let limit = crate::tokens::Tokens::get().limits.switcher_sessions;
            let current = m.active.clone();
            let mut rows: Vec<(ProjectId, SessionId)> = m
                .recent_sessions()
                .into_iter()
                .map(|(p, id)| (p.clone(), id.clone()))
                .collect();
            // The one on screen leads.
            if let Some(i) = rows.iter().position(|r| Some(&r.1) == current.as_ref()) {
                let first = rows.remove(i);
                rows.insert(0, first);
            }
            rows.truncate(limit);
            if rows.is_empty() {
                return Vec::new();
            }
            let on_screen = current.is_some_and(|c| rows[0].1 == c);
            let start = if back {
                rows.len() - 1
            } else if on_screen && rows.len() > 1 {
                1
            } else {
                0
            };
            close_palette(m);
            m.switcher = SwitcherState {
                rows,
                current: start,
                since: m.now,
            };
            Vec::new()
        }
        SwitcherAction::Release => {
            let s = std::mem::take(&mut m.switcher);
            show(m, s.rows.get(s.current).cloned())
        }
        SwitcherAction::Cancel => {
            m.switcher = SwitcherState::default();
            Vec::new()
        }
    }
}

/// After any action: a session that came on screen moves to the front of the order of use,
/// and what was notified about it is withdrawn.
pub(crate) fn shown(m: &mut AppModel) -> Vec<Effect> {
    let Some(id) = m.active.clone() else {
        return Vec::new();
    };
    m.recent.retain(|r| *r != id);
    m.recent.insert(0, id);
    m.recent.truncate(RECENT_KEPT);
    notify::viewed(m)
}

/// A small workspace for the tests of the palette, the switcher and notifications.
#[cfg(test)]
pub(crate) mod fixture {
    use crate::app::{AppAction, AppModel, Effect, Outcome, SavedState, UiAction, reduce};
    use low_types::SessionStatus;
    use low_types::{AppEvent, OpenSession, Project, ProjectId, SessionId, SessionMeta};
    use std::path::PathBuf;

    pub fn pid(s: &str) -> ProjectId {
        ProjectId(s.into())
    }
    pub fn sid(s: &str) -> SessionId {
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

    fn meta(id: &str, title: &str, updated: i64) -> SessionMeta {
        SessionMeta {
            forked_from: None,
            profile: None,
            id: sid(id),
            title: title.into(),
            model: "mock/demo".into(),
            turns: 1,
            updated,
            cost_usd: 0.0,
        }
    }

    pub fn ui(m: &mut AppModel, a: UiAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(a))
    }

    pub fn host(m: &mut AppModel, e: AppEvent) -> Vec<Effect> {
        reduce(m, AppAction::Host(e))
    }

    pub fn status(
        m: &mut AppModel,
        id: &str,
        status: SessionStatus,
        detail: Option<&str>,
    ) -> Vec<Effect> {
        host(
            m,
            AppEvent::Status {
                agents: 0,
                id: sid(id),
                status,
                detail: detail.map(str::to_string),
            },
        )
    }

    /// Projects alpha (a1 "fix parser", a2 "add retry", a3 "compact the logs") and beta
    /// (b1 "draft changelog"); the newest write is b1's, then a2's.
    pub fn workspace() -> AppModel {
        let mut m = AppModel::new(true);
        m.start(&SavedState::default());
        let done = |m: &mut AppModel, o| reduce(m, AppAction::Done(o));
        done(
            &mut m,
            Outcome::Projects(vec![project("a", "alpha"), project("b", "beta")]),
        );
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("a"),
                list: vec![
                    meta("a2", "add retry", 30),
                    meta("a1", "fix parser", 20),
                    meta("a3", "compact the logs", 10),
                ],
            },
        );
        done(
            &mut m,
            Outcome::Sessions {
                project: pid("b"),
                list: vec![meta("b1", "draft changelog", 40)],
            },
        );
        m
    }

    /// Show a saved session the way a click does, and let the host answer.
    pub fn open(m: &mut AppModel, p: &str, s: &str) {
        ui(
            m,
            UiAction::SelectSession {
                project: pid(p),
                id: sid(s),
            },
        );
        let request = OpenSession::Resume {
            project: pid(p),
            id: sid(s),
        };
        reduce(
            m,
            AppAction::Done(Outcome::Opened {
                request,
                id: sid(s),
                project: pid(p),
                model: "mock/demo".into(),
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::*;
    use super::*;
    use crate::app::{AppAction, Effect, SavedState, reduce};
    use crate::palette::Group;
    use low_types::{OpenSession, SessionStatus};

    fn pal(m: &mut AppModel, a: PaletteAction) -> Vec<Effect> {
        ui(m, UiAction::Palette(a))
    }
    fn sw(m: &mut AppModel, a: SwitcherAction) -> Vec<Effect> {
        ui(m, UiAction::Switcher(a))
    }

    #[test]
    fn the_shortcut_that_opens_the_palette_closes_it() {
        let mut m = workspace();
        pal(&mut m, PaletteAction::Toggle);
        assert!(m.palette.open);
        pal(&mut m, PaletteAction::Query("com".into()));
        pal(&mut m, PaletteAction::Select(2));
        assert_eq!(m.palette.current, 2);
        // A new query starts again on the first row.
        pal(&mut m, PaletteAction::Query("comp".into()));
        assert_eq!(m.palette.current, 0);
        pal(&mut m, PaletteAction::Toggle);
        assert_eq!(m.palette, PaletteState::default());
        // Opening again starts empty; what the frontend offered is kept.
        pal(
            &mut m,
            PaletteAction::Offer(Offer {
                models: vec!["local/granite".into()],
                ..Default::default()
            }),
        );
        pal(&mut m, PaletteAction::Open(None));
        assert_eq!(m.palette.query, "");
        assert_eq!(m.palette.offer.models, ["local/granite"]);
        pal(&mut m, PaletteAction::Close);
        assert!(!m.palette.open);
    }

    #[test]
    fn a_step_continues_in_the_palette_and_backspace_goes_back() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        pal(&mut m, PaletteAction::Open(None));
        pal(&mut m, PaletteAction::Query("set m".into()));
        let r = m.palette_results();
        assert_eq!(r.row(0).unwrap().title, "Set mode");
        assert!(pal(&mut m, PaletteAction::Run(Target::Step(Step::Mode))).is_empty());
        assert!(m.palette.open);
        assert_eq!(m.palette.step, Some(Step::Mode));
        assert_eq!(m.palette.query, "");
        let r = m.palette_results();
        assert_eq!(r.parts[0].group, Group::Choices(Step::Mode));
        assert_eq!(r.parts[0].group.head(), "Mode");
        // Backspace in the empty input: back to the list, the query as it was.
        pal(&mut m, PaletteAction::Back);
        assert_eq!(m.palette.step, None);
        assert_eq!(m.palette.query, "set m");
        // A choice runs in the session on screen and closes the palette.
        pal(&mut m, PaletteAction::Run(Target::Step(Step::Mode)));
        let fx = pal(
            &mut m,
            PaletteAction::Run(Target::Choice(Choice::Mode(PermissionMode::Plan))),
        );
        assert_eq!(
            fx,
            [Effect::Request(Request::Slash {
                session: sid("a1"),
                line: "/mode plan".into()
            })]
        );
        assert!(!m.palette.open);
        // Allow everything is listed, and asks first: the host is asked what its dialog
        // says, and nothing is sent to the session yet.
        pal(&mut m, PaletteAction::Open(None));
        pal(&mut m, PaletteAction::Run(Target::Step(Step::Mode)));
        let r = m.palette_results();
        assert!(
            r.rows()
                .any(|row| row.target == Target::Choice(Choice::Mode(PermissionMode::AllowAll)))
        );
        let fx = pal(
            &mut m,
            PaletteAction::Run(Target::Choice(Choice::Mode(PermissionMode::AllowAll))),
        );
        assert!(
            matches!(
                fx.as_slice(),
                [Effect::Permissions(
                    super::super::permissions::PermissionsEffect::Info { .. }
                )]
            ),
            "{fx:?}"
        );
        assert_eq!(
            m.permissions.asking.as_ref().map(|a| a.session.clone()),
            Some(sid("a1"))
        );
    }

    #[test]
    fn the_palette_lists_the_session_on_screens_own_commands() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        reduce(
            &mut m,
            AppAction::SessionCommands {
                id: sid("a1"),
                commands: vec![("/review".into(), "Review the diff".into())],
            },
        );
        pal(&mut m, PaletteAction::Open(None));
        pal(&mut m, PaletteAction::Query("/rev".into()));
        let r = m.palette_results();
        let row = r.row(0).unwrap();
        assert_eq!(row.target, Target::UserCommand("/review".into()));
        assert_eq!(
            ui(
                &mut m,
                UiAction::Palette(PaletteAction::Run(row.target.clone()))
            ),
            [Effect::Request(Request::Slash {
                session: sid("a1"),
                line: "/review".into()
            })]
        );
        // Closed, the session's commands go with it.
        ui(&mut m, UiAction::CloseSession(sid("a1")));
        assert!(m.user_commands.is_empty());
    }

    #[test]
    fn set_effort_offers_the_session_models_levels() {
        use crate::app::{EffortSet, SessionFacts};
        use low_types::{ReasoningControl, ReasoningLevel::*};
        let mut m = workspace();
        open(&mut m, "a", "a1");
        let titles = |m: &AppModel| -> Vec<String> {
            let r = m.palette_results();
            r.outline()[0].1.iter().map(|t| t.to_string()).collect()
        };
        pal(&mut m, PaletteAction::Open(Some(Step::Effort)));
        assert_eq!(titles(&m).len(), 7, "not known yet: every level");
        let facts = SessionFacts {
            efforts: Some(EffortSet::of(&ReasoningControl::levels([
                Low, Medium, High,
            ]))),
            ..Default::default()
        };
        reduce(
            &mut m,
            AppAction::SessionFacts {
                id: sid("a1"),
                facts,
            },
        );
        assert_eq!(titles(&m), ["Default", "Low", "Medium", "High"]);
    }

    #[test]
    fn rows_run_what_they_name() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        let run = |m: &mut AppModel, t| ui(m, UiAction::Palette(PaletteAction::Run(t)));
        let fx = run(
            &mut m,
            Target::Session {
                project: pid("b"),
                id: sid("b1"),
            },
        );
        assert_eq!(m.active, Some(sid("b1")));
        assert!(fx.contains(&Effect::Open(OpenSession::Resume {
            project: pid("b"),
            id: sid("b1")
        })));
        assert_eq!(
            run(&mut m, Target::Command("/compact")),
            [Effect::Request(Request::Slash {
                session: sid("b1"),
                line: "/compact".into()
            })]
        );
        // A command that needs an argument goes to the composer.
        assert_eq!(
            run(&mut m, Target::Command("/pin")),
            [Effect::Request(Request::Draft {
                session: sid("b1"),
                text: "/pin ".into()
            })]
        );
        assert_eq!(
            run(
                &mut m,
                Target::Choice(Choice::Model("local/granite".into()))
            ),
            [Effect::Request(Request::Slash {
                session: sid("b1"),
                line: "/model local/granite".into()
            })],
            "the session on screen switches in place"
        );
        assert_eq!(
            run(&mut m, Target::Action(Action::CopyReply)),
            [Effect::Request(Request::Action(Action::CopyReply))]
        );
        let fx = run(&mut m, Target::Extra(Extra::CopyResumeCommand));
        assert_eq!(fx, [Effect::Copy("low --resume b1".into())]);
        assert!(!m.palette.open);
        // A setting opens its section of Settings.
        run(&mut m, Target::Setting(palette::SETTINGS[0]));
        assert_eq!(m.route, Route::Settings(SettingsSection::General));
    }

    #[test]
    fn actions_of_the_keyboard_map_that_the_model_holds() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "a", "a2");
        // New session in a chosen project: the palette on the projects.
        ui(&mut m, UiAction::Invoke(Action::NewSessionIn));
        assert_eq!(m.palette.step, Some(Step::Project));
        assert!(m.palette.open);
        ui(&mut m, UiAction::Invoke(Action::Palette));
        assert!(!m.palette.open);
        // The session below a2 in the sidebar is a1; above a1 is a2 again.
        ui(&mut m, UiAction::Invoke(Action::SessionBelow));
        assert_eq!(m.active, Some(sid("a1")));
        ui(&mut m, UiAction::Invoke(Action::SessionAbove));
        assert_eq!(m.active, Some(sid("a2")));
        // The next session that needs the user, after the one on screen, round the end.
        status(&mut m, "a1", SessionStatus::Asked, None);
        ui(&mut m, UiAction::Invoke(Action::NextAttention));
        assert_eq!(m.active, Some(sid("a1")));
        // From the palette the switcher goes to the session used before this one.
        ui(&mut m, UiAction::Invoke(Action::Switcher));
        assert_eq!(m.active, Some(sid("a2")));
        let sidebar = m.layout.sidebar.visible;
        ui(&mut m, UiAction::Invoke(Action::ViewSidebar));
        assert_eq!(m.layout.sidebar.visible, !sidebar);
        assert_eq!(
            ui(&mut m, UiAction::Invoke(Action::FocusComposer)),
            [Effect::Request(Request::Action(Action::FocusComposer))]
        );
    }

    #[test]
    fn the_switcher_orders_by_recent_use() {
        let mut m = workspace();
        // Before any use, sessions follow their last write.
        let order = |m: &AppModel| -> Vec<String> {
            m.recent_sessions().iter().map(|r| r.1.0.clone()).collect()
        };
        assert_eq!(order(&m), ["b1", "a2", "a1", "a3"]);
        open(&mut m, "a", "a3");
        open(&mut m, "a", "a1");
        open(&mut m, "b", "b1");
        assert_eq!(m.recent, [sid("b1"), sid("a1"), sid("a3")]);
        assert_eq!(order(&m), ["b1", "a1", "a3", "a2"]);
        // Ctrl+Tab: the one on screen first, the one used before it current.
        reduce(&mut m, AppAction::Tick { now: 10.0 });
        sw(&mut m, SwitcherAction::Tab { back: false });
        let rows: Vec<&str> = m.switcher.rows.iter().map(|r| r.1.0.as_str()).collect();
        assert_eq!(rows, ["b1", "a1", "a3", "a2"]);
        assert_eq!(m.switcher.current, 1);
        // Drawn only after 150 ms.
        assert!(!m.switcher.visible(10.1));
        assert!(m.switcher.visible(10.2));
        // Tab moves down, Shift+Tab up, round the ends.
        sw(&mut m, SwitcherAction::Tab { back: false });
        sw(&mut m, SwitcherAction::Tab { back: false });
        sw(&mut m, SwitcherAction::Tab { back: false });
        assert_eq!(m.switcher.current, 0);
        sw(&mut m, SwitcherAction::Tab { back: true });
        assert_eq!(m.switcher.current, 3);
        // Releasing Ctrl shows the current one, which moves to the front.
        sw(&mut m, SwitcherAction::Release);
        assert!(!m.switcher.is_open());
        assert_eq!(m.active, Some(sid("a2")));
        assert_eq!(order(&m), ["a2", "b1", "a1", "a3"]);
        // A quick Ctrl+Tab goes straight to the previous session.
        sw(&mut m, SwitcherAction::Tab { back: false });
        sw(&mut m, SwitcherAction::Release);
        assert_eq!(m.active, Some(sid("b1")));
        // Ctrl+Shift+Tab starts on the last row; Esc closes without switching.
        sw(&mut m, SwitcherAction::Tab { back: true });
        assert_eq!(m.switcher.current, 3);
        sw(&mut m, SwitcherAction::Cancel);
        assert_eq!(m.active, Some(sid("b1")));
        // The order of use is kept in app.toml.
        let saved = m.saved();
        assert_eq!(saved.recent, [sid("b1"), sid("a2"), sid("a1"), sid("a3")]);
        let mut again = AppModel::new(true);
        again.start(&SavedState::parse(&saved.to_toml()));
        assert_eq!(again.recent, saved.recent);
    }

    #[test]
    fn the_palette_lists_the_models_sessions_and_projects() {
        let mut m = workspace();
        open(&mut m, "a", "a1");
        open(&mut m, "b", "b1");
        status(&mut m, "a2", SessionStatus::NeedsApproval, None);
        pal(&mut m, PaletteAction::Open(None));
        let r = m.palette_results();
        assert_eq!(
            r.outline()[0],
            (
                Group::Recent,
                vec!["fix parser", "add retry", "compact the logs"]
            )
        );
        assert_eq!(r.outline()[1].1[0], "add retry");
        pal(&mut m, PaletteAction::Query("com".into()));
        let r = m.palette_results();
        assert_eq!(r.outline()[0], (Group::Sessions, vec!["compact the logs"]));
        let logs = r.row(0).unwrap();
        assert_eq!(logs.subtitle.as_deref(), Some("alpha · idle"));
        pal(&mut m, PaletteAction::Query("alp".into()));
        let r = m.palette_results();
        let project = r.parts.iter().find(|p| p.group == Group::Projects).unwrap();
        assert_eq!(project.rows[0].subtitle.as_deref(), Some("/work/alpha"));
    }
}
