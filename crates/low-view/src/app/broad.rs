//! A very broad folder (`Project::broad`: the home folder, `/`, the top-level Desktop,
//! ...; docs/trust.md): no chat works in one without asking.
//!
//! - "New session" without a project named, when the current or most recent project is
//!   broad, starts in a new scratch folder instead (`Effect::Scratch`), with nothing
//!   asked: the new-session view says where it works and offers "Choose a folder…".
//! - A new session in a broad project the user named (its "New session here", a folder
//!   picked, dropped or sent by `low app PATH`) is held, and the dialog asks: "This is
//!   your home folder. LOW can read everything in it." with "Use a scratch folder" (the
//!   default), "Work here" and "Cancel".
//! - "Work here" goes to the host (`ProjectFlags::work_here`, kept in `acks.toml`), and
//!   the held open goes out once the host has written it ([`written`]), as trust's do.
//! - "Use a scratch folder" starts a session in a new scratch folder instead; "Cancel"
//!   starts none. A folder that was added only just now, for this, is removed again.
//!
//! Every [`Effect::Open`] passes through [`hold`] before trust's own hold, so a broad
//! folder that also waits for trust asks both questions, this one first. Resuming a saved
//! session is never held: it already works there.

use super::action::Effect;
use super::model::{AppModel, Starting};
use low_types::{Broad, Level, OpenSession, ProjectFlags, ProjectId};

/// The question's state ([`AppModel::broad`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BroadState {
    /// The folder being asked about.
    pub asking: Option<BroadAsk>,
    /// Other new sessions of broad folders, held while the dialog is up, in order.
    pub waiting: Vec<OpenSession>,
    /// New sessions of folders answered "Work here", sent once the host has written it.
    pub writing: Vec<OpenSession>,
    /// Folders answered "Work here" while the app runs: never asked about twice, whatever
    /// a list on its way says.
    pub answered: Vec<ProjectId>,
    /// The project the add being answered made, so the dialog can remove it again. Lives
    /// through one pass of the reducer.
    pub(crate) added: Option<ProjectId>,
}

/// A folder the dialog asks about.
#[derive(Clone, Debug, PartialEq)]
pub struct BroadAsk {
    pub project: ProjectId,
    pub kind: Broad,
    /// The new session that opens on "Work here"; `None` for a folder only added ("Add a
    /// project…").
    pub open: Option<OpenSession>,
    /// The folder became a project just now, for this: removed again unless "Work here".
    pub added: bool,
}

/// What the user chose in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BroadAction {
    /// "Use a scratch folder": the default, also Enter.
    Scratch,
    /// "Work here": remembered for the folder.
    WorkHere,
    /// "Cancel", also Esc.
    Cancel,
}

/// The dialog's title for a kind of folder.
pub fn title(kind: Broad) -> &'static str {
    match kind {
        Broad::Home => crate::words::BROAD_HOME,
        Broad::Wide => crate::words::BROAD_WIDE,
    }
}

/// Whether a new chat in `project` asks first.
pub(crate) fn needs_answer(m: &AppModel, project: &ProjectId) -> Option<Broad> {
    if m.broad.answered.contains(project) {
        return None;
    }
    m.project(project).and_then(|p| p.broad)
}

/// Whether "New session" without a project named goes to a scratch folder: the project it
/// would use is broad.
pub(crate) fn implicit_goes_to_scratch(m: &AppModel, project: &ProjectId) -> bool {
    needs_answer(m, project).is_some()
}

/// The effects with every new session of a broad folder held back, the first one asking.
pub(crate) fn hold(m: &mut AppModel, fx: Vec<Effect>) -> Vec<Effect> {
    let added = m.broad.added.take();
    if !fx
        .iter()
        .any(|e| matches!(e, Effect::Open(OpenSession::New { .. })))
    {
        return fx;
    }
    let mut out = Vec::with_capacity(fx.len());
    for e in fx {
        match e {
            Effect::Open(open @ OpenSession::New { .. }) => {
                let Some(kind) = needs_answer(m, open.project()) else {
                    out.push(Effect::Open(open));
                    continue;
                };
                if m.broad.asking.is_some() {
                    m.broad.waiting.push(open);
                } else {
                    let project = open.project().clone();
                    m.broad.asking = Some(BroadAsk {
                        added: added.as_ref() == Some(&project),
                        project,
                        kind,
                        open: Some(open),
                    });
                }
            }
            e => out.push(e),
        }
    }
    out
}

/// Ask about a folder only added ("Add a project…", a drop): no session waits.
pub(crate) fn ask_added(m: &mut AppModel, project: ProjectId, kind: Broad, added: bool) {
    if m.broad.asking.is_none() {
        m.broad.asking = Some(BroadAsk {
            project,
            kind,
            open: None,
            added,
        });
    }
}

/// A held open that will not go out: it leaves the opening list.
fn drop_open(m: &mut AppModel, open: &OpenSession) {
    m.opening.retain(|r| r != open);
    if m.starting == Some(Starting::Project(open.project().clone())) {
        m.starting = None;
    }
}

pub(crate) fn reduce(m: &mut AppModel, a: BroadAction) -> Vec<Effect> {
    let Some(ask) = m.broad.asking.take() else {
        return Vec::new();
    };
    let project = ask.project.clone();
    let mut fx = Vec::new();
    match a {
        BroadAction::WorkHere => {
            if let Some(p) = m.projects.iter_mut().find(|p| p.id == project) {
                p.broad = None;
            }
            m.broad.answered.push(project.clone());
            fx.push(Effect::SetProjectFlags {
                project: project.clone(),
                flags: ProjectFlags {
                    work_here: Some(true),
                    ..Default::default()
                },
            });
            match ask.open {
                Some(open) => m.broad.writing.push(open),
                None => {
                    let name = m.project(&project).map(|p| p.name.clone());
                    m.toast_with(
                        Level::Info,
                        format!("Added {}", name.unwrap_or_default()),
                        Some(super::model::ToastAction {
                            label: "New session".into(),
                            then: super::action::UiAction::NewSession(Some(project.clone())),
                        }),
                    );
                }
            }
        }
        BroadAction::Scratch | BroadAction::Cancel => {
            if let Some(open) = &ask.open {
                drop_open(m, open);
            }
            if ask.added {
                m.projects.retain(|p| p.id != project);
                m.sessions.remove(&project);
                fx.push(Effect::RemoveProject(project.clone()));
            }
            if a == BroadAction::Scratch && !m.engine.is_down() {
                fx.push(Effect::Scratch);
            }
        }
    }
    // The opens that waited behind the dialog: this folder's follow the answer; another
    // broad folder asks next; the rest go now.
    let waiting = std::mem::take(&mut m.broad.waiting);
    let mut now = Vec::new();
    for open in waiting {
        if *open.project() != project {
            now.push(Effect::Open(open));
        } else if a == BroadAction::WorkHere {
            m.broad.writing.push(open);
        } else {
            drop_open(m, &open);
        }
    }
    fx.extend(hold(m, now));
    fx
}

/// The host has written a change to `project` (or failed to): the new sessions that
/// waited for its "Work here" go out.
pub(crate) fn written(m: &mut AppModel, project: &ProjectId) -> Vec<Effect> {
    let (go, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut m.broad.writing)
        .into_iter()
        .partition(|o| o.project() == project);
    m.broad.writing = keep;
    go.into_iter().map(Effect::Open).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::action::{AppAction, Outcome, UiAction};
    use crate::app::{HostChange, reduce};
    use low_types::{Project, SessionId};
    use std::path::PathBuf;

    fn project(id: &str, broad: Option<Broad>) -> Project {
        Project {
            scratch: false,
            broad,
            id: ProjectId(id.into()),
            path: format!("/Users/{id}").into(),
            name: id.into(),
            last_opened: 0,
            pinned: false,
            trusted: true,
            trust_pending: false,
            missing: false,
        }
    }

    fn model(projects: Vec<Project>) -> AppModel {
        let mut m = AppModel::new(true);
        reduce(&mut m, AppAction::Done(Outcome::Projects(projects)));
        m
    }

    fn pid(s: &str) -> ProjectId {
        ProjectId(s.into())
    }

    fn ui(m: &mut AppModel, a: UiAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(a))
    }

    fn answer(m: &mut AppModel, a: BroadAction) -> Vec<Effect> {
        ui(m, UiAction::Broad(a))
    }

    fn opens(fx: &[Effect]) -> Vec<OpenSession> {
        fx.iter()
            .filter_map(|e| match e {
                Effect::Open(o) => Some(o.clone()),
                _ => None,
            })
            .collect()
    }

    fn written_ok(m: &mut AppModel, p: &str) -> Vec<Effect> {
        reduce(
            m,
            AppAction::Done(Outcome::Changed {
                what: HostChange::Pin,
                project: pid(p),
                result: Ok(()),
            }),
        )
    }

    #[test]
    fn new_session_with_a_broad_last_project_starts_in_a_scratch_folder() {
        // The home folder is the most recent project, as when an earlier version added it.
        let mut m = model(vec![project("me", Some(Broad::Home)), project("api", None)]);
        let fx = ui(&mut m, UiAction::NewSession(None));
        assert_eq!(fx, [Effect::Scratch], "nothing asked, no session in ~");
        assert!(m.broad.asking.is_none());
        // The scratch folder becomes a project and the session starts there.
        let scratch = Project {
            scratch: true,
            ..project("s1", None)
        };
        let fx = reduce(&mut m, AppAction::Done(Outcome::Scratch(Ok(scratch))));
        assert!(matches!(&opens(&fx)[..], [o] if *o.project() == pid("s1")));
        // A project that is not broad is used as before.
        let mut m = model(vec![project("api", None), project("me", Some(Broad::Home))]);
        let fx = ui(&mut m, UiAction::NewSession(None));
        assert!(matches!(&opens(&fx)[..], [o] if *o.project() == pid("api")));
    }

    #[test]
    fn a_broad_project_named_asks_and_work_here_is_remembered() {
        let mut m = model(vec![project("me", Some(Broad::Home))]);
        let fx = ui(&mut m, UiAction::NewSession(Some(pid("me"))));
        assert!(opens(&fx).is_empty(), "held");
        let ask = m.broad.asking.clone().expect("asking");
        assert_eq!((ask.kind, ask.added), (Broad::Home, false));
        assert_eq!(title(ask.kind), "This is your home folder.");

        let fx = answer(&mut m, BroadAction::WorkHere);
        assert_eq!(
            fx,
            [Effect::SetProjectFlags {
                project: pid("me"),
                flags: ProjectFlags {
                    work_here: Some(true),
                    ..Default::default()
                },
            }]
        );
        assert_eq!(m.project(&pid("me")).unwrap().broad, None);
        // A list read before the answer arrives late: not asked again.
        reduce(
            &mut m,
            AppAction::Done(Outcome::Projects(vec![project("me", Some(Broad::Home))])),
        );
        let fx = written_ok(&mut m, "me");
        assert_eq!(opens(&fx), [ask.open.unwrap()]);
        let fx = ui(&mut m, UiAction::NewSession(Some(pid("me"))));
        assert!(m.broad.asking.is_none());
        assert!(fx.is_empty() || !opens(&fx).is_empty());
    }

    #[test]
    fn scratch_and_cancel_start_no_session_in_the_folder() {
        let mut m = model(vec![project("me", Some(Broad::Home))]);
        ui(&mut m, UiAction::NewSession(Some(pid("me"))));
        let fx = answer(&mut m, BroadAction::Scratch);
        assert_eq!(fx, [Effect::Scratch]);
        assert!(m.opening.is_empty() && m.starting.is_none());
        assert!(m.project(&pid("me")).is_some(), "the project is kept");

        ui(&mut m, UiAction::NewSession(Some(pid("me"))));
        assert!(
            m.broad.asking.is_some(),
            "asked again: nothing was remembered"
        );
        let fx = answer(&mut m, BroadAction::Cancel);
        assert!(fx.is_empty(), "{fx:?}");
        assert!(m.opening.is_empty() && m.broad.asking.is_none());
        // Resuming a saved session there is never held.
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("me"),
                id: SessionId("s1".into()),
            },
        );
        assert!(m.broad.asking.is_none(), "{fx:?}");
    }

    #[test]
    fn adding_the_home_folder_asks_and_removes_it_unless_work_here() {
        let mut m = model(vec![project("api", None)]);
        let path = PathBuf::from("/Users/me");
        let fx = ui(&mut m, UiAction::OpenFolder);
        assert_eq!(fx, [Effect::PickFolder]);
        let fx = reduce(
            &mut m,
            AppAction::Done(Outcome::FolderPicked(Some(path.clone()))),
        );
        assert_eq!(fx, [Effect::AddProject(path.clone())]);
        let fx = reduce(
            &mut m,
            AppAction::Done(Outcome::ProjectAdded(Ok(project("me", Some(Broad::Home))))),
        );
        assert!(opens(&fx).is_empty());
        assert!(m.broad.asking.as_ref().is_some_and(|a| a.added));
        let fx = answer(&mut m, BroadAction::Cancel);
        assert_eq!(fx, [Effect::RemoveProject(pid("me"))]);
        assert!(m.project(&pid("me")).is_none());

        // "Add a project…" (no session) asks too; "Work here" keeps it.
        ui(&mut m, UiAction::AddProject);
        reduce(&mut m, AppAction::Done(Outcome::FolderPicked(Some(path))));
        let fx = reduce(
            &mut m,
            AppAction::Done(Outcome::ProjectAdded(Ok(project("me", Some(Broad::Wide))))),
        );
        assert!(fx.iter().all(|e| !matches!(e, Effect::Open(_))));
        let ask = m.broad.asking.clone().expect("asking");
        assert!(ask.added && ask.open.is_none() && ask.kind == Broad::Wide);
        let fx = answer(&mut m, BroadAction::WorkHere);
        assert!(matches!(&fx[..], [Effect::SetProjectFlags { .. }]));
        assert!(m.project(&pid("me")).is_some());

        // A folder that was a project already is kept whatever the answer.
        let mut m = model(vec![project("me", Some(Broad::Home))]);
        ui(&mut m, UiAction::OpenFolder);
        reduce(
            &mut m,
            AppAction::Done(Outcome::FolderPicked(Some("/Users/me".into()))),
        );
        reduce(
            &mut m,
            AppAction::Done(Outcome::ProjectAdded(Ok(project("me", Some(Broad::Home))))),
        );
        assert!(m.broad.asking.as_ref().is_some_and(|a| !a.added));
        let fx = answer(&mut m, BroadAction::Scratch);
        assert_eq!(fx, [Effect::Scratch]);
        assert!(m.project(&pid("me")).is_some());
    }

    #[test]
    fn a_broad_folder_waiting_for_trust_asks_this_first_then_trust() {
        let mut m = model(vec![Project {
            trusted: false,
            trust_pending: true,
            ..project("me", Some(Broad::Home))
        }]);
        ui(&mut m, UiAction::NewSession(Some(pid("me"))));
        assert!(m.broad.asking.is_some() && m.trust.asking.is_none());
        answer(&mut m, BroadAction::WorkHere);
        let fx = written_ok(&mut m, "me");
        assert!(opens(&fx).is_empty(), "now held by trust");
        assert!(m.trust.asking.is_some());
    }
}
