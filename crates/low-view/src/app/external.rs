//! Requests from other LOW processes (`low app PATH`, `low app --resume ID`, `/app` in a
//! terminal): open what they name, or come to the front.
//!
//! The frontend brings its window forward for every request and adopts a handed-over
//! server (`owned_server`) itself; it also adds a named folder as a project before the
//! request arrives here, so the project is known by its path.
//!
//! - A session: shown, and resumed if it is not running. Its project is the one at the
//!   named folder, or else the one whose saved list has it.
//! - A folder only: the session on screen stays if it is in that project; else the
//!   project's most recent open session is shown, or a new session starts there. A folder
//!   that is not a project yet is added first, as "Open folder…" does. During onboarding
//!   it becomes the onboarding's folder.
//! - Nothing named (`Focus`): nothing changes.

use super::action::Effect;
use super::model::{AppModel, Route};
use super::reduce::{add_folder_then_start, new_session, select};
use low_types::{ExternalRequest, Level, ProjectId, SessionId};
use std::path::Path;

/// Apply one request from outside the app.
pub(crate) fn reduce(m: &mut AppModel, request: ExternalRequest) -> Vec<Effect> {
    let ExternalRequest::Open {
        project,
        session,
        at,
        ..
    } = request
    else {
        return Vec::new();
    };
    // `low://session/<id>#6.3`: the session view scrolls to the block once it shows.
    m.reveal = match (&session, at) {
        (Some(id), Some(handle)) => Some((id.clone(), handle)),
        _ => None,
    };
    match (session, project) {
        (Some(id), folder) => open_session(m, folder.as_deref(), id),
        (None, Some(folder)) => open_folder(m, &folder),
        (None, None) => Vec::new(),
    }
}

fn project_at(m: &AppModel, folder: &Path) -> Option<ProjectId> {
    m.projects
        .iter()
        .find(|p| p.path == folder)
        .map(|p| p.id.clone())
}

fn open_session(m: &mut AppModel, folder: Option<&Path>, id: SessionId) -> Vec<Effect> {
    let project = folder
        .and_then(|f| project_at(m, f))
        .or_else(|| m.open_row(&id).map(|r| r.project.clone()))
        .or_else(|| {
            m.sessions
                .iter()
                .find(|(_, list)| list.iter().any(|s| s.id == id))
                .map(|(p, _)| p.clone())
        });
    match project {
        Some(p) => select(m, p, id),
        None => {
            m.toast(
                Level::Error,
                format!("Could not find session {} to open", id.0),
            );
            Vec::new()
        }
    }
}

fn open_folder(m: &mut AppModel, folder: &Path) -> Vec<Effect> {
    if let Route::Onboarding(_) = m.route {
        m.onboarding.project.path = Some(folder.to_path_buf());
        m.onboarding.project.existing = project_at(m, folder);
        return Vec::new();
    }
    let Some(project) = project_at(m, folder) else {
        return add_folder_then_start(m, folder.to_path_buf());
    };
    let in_project = |m: &AppModel, id: &SessionId| {
        m.open_row(id)
            .is_some_and(|r| r.project == project)
            .then(|| id.clone())
    };
    if let Some(active) = m.active.clone()
        && in_project(m, &active).is_some()
        && m.route == Route::Workspace
    {
        return Vec::new();
    }
    let recent = m
        .recent
        .iter()
        .find_map(|id| in_project(m, id))
        .or_else(|| {
            m.open
                .iter()
                .find(|r| r.project == project)
                .map(|r| r.id.clone())
        });
    match recent {
        Some(id) => select(m, project, id),
        None => new_session(m, project),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{AppAction, Outcome, SavedState};
    use low_types::{AppEvent, OpenSession, Project, SessionMeta};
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
    fn meta(id: &str) -> SessionMeta {
        SessionMeta {
            forked_from: None,
            profile: None,
            id: sid(id),
            title: id.into(),
            model: "mock/demo".into(),
            turns: 1,
            updated: 0,
            cost_usd: 0.0,
        }
    }
    fn open(project: Option<&str>, session: Option<&str>) -> AppAction {
        AppAction::External(ExternalRequest::Open {
            at: None,
            project: project.map(PathBuf::from),
            session: session.map(sid),
            owned_server: Some("tiny".into()),
        })
    }

    /// Projects alpha (saved session a1) and beta (saved session b1), nothing open.
    fn workspace() -> AppModel {
        let mut m = AppModel::new(true);
        m.start(&SavedState::default());
        m.apply(AppAction::Done(Outcome::Projects(vec![
            project("a", "alpha"),
            project("b", "beta"),
        ])));
        for (p, s) in [("a", "a1"), ("b", "b1")] {
            m.apply(AppAction::Done(Outcome::Sessions {
                project: pid(p),
                list: vec![meta(s)],
            }));
        }
        m
    }

    fn resumes(fx: &[Effect]) -> Vec<OpenSession> {
        fx.iter()
            .filter_map(|e| match e {
                Effect::Open(r) => Some(r.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_session_opens_in_the_project_at_its_folder_or_the_one_that_lists_it() {
        let mut m = workspace();
        let fx = m.apply(open(Some("/work/beta"), Some("handed-over")));
        assert_eq!(
            resumes(&fx),
            [OpenSession::Resume {
                project: pid("b"),
                id: sid("handed-over"),
            }]
        );
        assert_eq!(m.active, Some(sid("handed-over")));
        assert_eq!(m.route, Route::Workspace);

        // No folder: the project whose list has it.
        let fx = m.apply(open(None, Some("a1")));
        assert_eq!(
            resumes(&fx),
            [OpenSession::Resume {
                project: pid("a"),
                id: sid("a1"),
            }]
        );
        assert_eq!(m.active, Some(sid("a1")));

        // Unknown: said, and nothing opens.
        let fx = m.apply(open(None, Some("nowhere")));
        assert!(resumes(&fx).is_empty());
        assert!(m.toasts.iter().any(|t| t.text.contains("nowhere")));
        assert_eq!(m.active, Some(sid("a1")));
    }

    #[test]
    fn a_folder_shows_its_open_session_or_starts_one() {
        let mut m = workspace();
        // Nothing open in alpha: a new session there.
        let fx = m.apply(open(Some("/work/alpha"), None));
        assert_eq!(
            resumes(&fx),
            [OpenSession::New {
                profile: None,
                project: pid("a"),
                model: None,
            }]
        );
        // With a1 open and beta's b1 on screen, alpha shows a1 again.
        let mut m = workspace();
        m.apply(AppAction::Ui(crate::app::UiAction::SelectSession {
            project: pid("a"),
            id: sid("a1"),
        }));
        m.apply(AppAction::Ui(crate::app::UiAction::SelectSession {
            project: pid("b"),
            id: sid("b1"),
        }));
        m.apply(open(Some("/work/alpha"), None));
        assert_eq!(m.active, Some(sid("a1")));
        // Already on screen: nothing to do.
        assert!(m.apply(open(Some("/work/alpha"), None)).is_empty());
        assert_eq!(m.active, Some(sid("a1")));

        // A folder that is not a project yet is added, then a session starts there.
        let fx = m.apply(open(Some("/work/gamma"), None));
        assert_eq!(fx, [Effect::AddProject(PathBuf::from("/work/gamma"))]);
        let fx = m.apply(AppAction::Done(Outcome::ProjectAdded(Ok(project(
            "g", "gamma",
        )))));
        assert!(resumes(&fx).contains(&OpenSession::New {
            profile: None,
            project: pid("g"),
            model: None,
        }));
    }

    #[test]
    fn a_link_to_a_block_is_kept_until_the_view_has_revealed_it() {
        let mut m = workspace();
        m.apply(AppAction::External(ExternalRequest::Open {
            at: Some("#6.3".into()),
            project: None,
            session: Some(sid("a1")),
            owned_server: None,
        }));
        assert_eq!(m.reveal, Some((sid("a1"), "#6.3".to_string())));
        m.apply(AppAction::Ui(crate::app::UiAction::Revealed));
        assert_eq!(m.reveal, None);
    }

    #[test]
    fn focus_changes_nothing_and_onboarding_takes_the_folder() {
        let mut m = workspace();
        assert!(
            m.apply(AppAction::External(ExternalRequest::Focus))
                .is_empty()
        );
        assert!(m.apply(open(None, None)).is_empty());
        // Host events carry the same request (the Mac host's `host.external`).
        assert!(
            m.apply(AppAction::Host(AppEvent::External(ExternalRequest::Focus)))
                .is_empty()
        );

        let mut m = AppModel::new(false);
        m.start(&SavedState::default());
        assert!(matches!(m.route, Route::Onboarding(_)));
        assert!(m.apply(open(Some("/work/new"), None)).is_empty());
        assert_eq!(
            m.onboarding.project.path.as_deref(),
            Some(Path::new("/work/new"))
        );
    }
}
