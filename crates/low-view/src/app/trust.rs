//! Workspace trust: the dialog shown before the first session of a folder that is
//! undecided and has something to trust (`Project::trust_pending`), and the open it holds
//! until the user answers.
//!
//! Every [`Effect::Open`] the reducer returns passes through [`hold`]. One for a pending
//! project is kept back and the dialog asks about it; further opens of pending projects
//! wait behind it, and the rest go at once. The
//! answer, "Trust" or "Don't trust" (the default, also Esc), goes to the host through
//! [`Effect::SetProjectFlags`], and the held opens go out once the host has written it
//! ([`written`], on the change's outcome), so the session starts with the answer applied.

use super::action::Effect;
use super::model::AppModel;
use low_types::{OpenSession, ProjectFlags, ProjectId};

/// The trust dialog's state ([`AppModel::trust`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrustState {
    /// The folder being asked about, with the open that waits for the answer.
    pub asking: Option<TrustAsk>,
    /// Other opens of pending projects, held while the dialog is up, in order.
    pub waiting: Vec<OpenSession>,
    /// Opens of answered folders, sent once the host has written the answer.
    pub writing: Vec<OpenSession>,
    /// Folders answered while the app runs: never asked about twice, whatever a list
    /// that was on its way says.
    pub answered: Vec<ProjectId>,
}

/// A folder the dialog asks about.
#[derive(Clone, Debug, PartialEq)]
pub struct TrustAsk {
    pub project: ProjectId,
    /// What opens once the user has answered.
    pub open: OpenSession,
}

/// What the user did in the trust dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrustAction {
    /// "Trust" (`true`) or "Don't trust" (`false`, the default, also Esc).
    Answer(bool),
}

/// Whether an open of `project` waits for the dialog.
fn needs_answer(m: &AppModel, project: &ProjectId) -> bool {
    !m.trust.answered.contains(project) && m.project(project).is_some_and(|p| p.trust_pending)
}

/// The effects with every open of a pending project held back, the first one asking.
pub(crate) fn hold(m: &mut AppModel, fx: Vec<Effect>) -> Vec<Effect> {
    if !fx.iter().any(|e| matches!(e, Effect::Open(_))) {
        return fx;
    }
    let mut out = Vec::with_capacity(fx.len());
    for e in fx {
        match e {
            Effect::Open(open) if needs_answer(m, open.project()) => {
                if m.trust.asking.is_some() {
                    m.trust.waiting.push(open);
                } else {
                    m.trust.asking = Some(TrustAsk {
                        project: open.project().clone(),
                        open,
                    });
                }
            }
            e => out.push(e),
        }
    }
    out
}

pub(crate) fn reduce(m: &mut AppModel, a: TrustAction) -> Vec<Effect> {
    let TrustAction::Answer(trusted) = a;
    let Some(ask) = m.trust.asking.take() else {
        return Vec::new();
    };
    let project = ask.project;
    if let Some(p) = m.projects.iter_mut().find(|p| p.id == project) {
        p.trusted = trusted;
        p.trust_pending = false;
    }
    m.trust.answered.push(project.clone());
    m.trust.writing.push(ask.open);
    let mut fx = vec![Effect::SetProjectFlags {
        project: project.clone(),
        flags: ProjectFlags {
            trusted: Some(trusted),
            ..Default::default()
        },
    }];
    // The opens that waited behind the dialog: this folder's wait for the answer to be
    // written; another pending folder asks next; the rest go now.
    let waiting = std::mem::take(&mut m.trust.waiting);
    let mut now = Vec::new();
    for open in waiting {
        if *open.project() == project {
            m.trust.writing.push(open);
        } else {
            now.push(Effect::Open(open));
        }
    }
    fx.extend(hold(m, now));
    fx
}

/// The host has written a change to `project` (or failed to): the opens that waited for
/// its trust answer go out.
pub(crate) fn written(m: &mut AppModel, project: &ProjectId) -> Vec<Effect> {
    let (go, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut m.trust.writing)
        .into_iter()
        .partition(|o| o.project() == project);
    m.trust.writing = keep;
    go.into_iter().map(Effect::Open).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::action::{AppAction, Outcome, UiAction};
    use crate::app::{HostChange, reduce};
    use low_types::{Project, SessionId};

    fn project(id: &str, pending: bool) -> Project {
        Project {
            scratch: false,
            broad: None,
            id: ProjectId(id.into()),
            path: format!("/w/{id}").into(),
            name: id.into(),
            last_opened: 0,
            pinned: false,
            trusted: false,
            trust_pending: pending,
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

    fn new_session(m: &mut AppModel, p: &str) -> Vec<Effect> {
        reduce(m, AppAction::Ui(UiAction::NewSession(Some(pid(p)))))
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
    fn a_folder_that_needs_no_answer_opens_at_once() {
        let mut m = model(vec![project("a", false)]);
        let fx = new_session(&mut m, "a");
        assert_eq!(opens(&fx).len(), 1);
        assert!(m.trust.asking.is_none());
    }

    #[test]
    fn the_open_is_held_until_the_answer_is_written() {
        let mut m = model(vec![project("w", true)]);
        let fx = new_session(&mut m, "w");
        assert!(opens(&fx).is_empty(), "held");
        let ask = m.trust.asking.clone().expect("asking");
        assert_eq!(ask.project, pid("w"));
        assert!(m.opening.contains(&ask.open), "still shown as opening");

        let fx = reduce(
            &mut m,
            AppAction::Ui(UiAction::Trust(TrustAction::Answer(false))),
        );
        assert_eq!(
            fx,
            [Effect::SetProjectFlags {
                project: pid("w"),
                flags: ProjectFlags {
                    trusted: Some(false),
                    ..Default::default()
                },
            }]
        );
        assert!(m.trust.asking.is_none());
        let p = m.project(&pid("w")).unwrap();
        assert!(!p.trusted && !p.trust_pending);
        // A list read before the answer arrives late: the folder is not asked again.
        reduce(
            &mut m,
            AppAction::Done(Outcome::Projects(vec![project("w", true)])),
        );
        assert!(opens(&written_ok(&mut m, "other")).is_empty());
        let fx = written_ok(&mut m, "w");
        assert_eq!(opens(&fx), [ask.open]);
        assert!(m.trust.asking.is_none() && m.trust.writing.is_empty());
        // Another session of the folder opens at once.
        let fx = hold(
            &mut m,
            vec![Effect::Open(OpenSession::New {
                profile: None,
                project: pid("w"),
                model: Some("m".into()),
            })],
        );
        assert_eq!(opens(&fx).len(), 1);
    }

    #[test]
    fn trusting_and_a_failed_write_still_open() {
        let mut m = model(vec![project("w", true)]);
        new_session(&mut m, "w");
        let fx = reduce(
            &mut m,
            AppAction::Ui(UiAction::Trust(TrustAction::Answer(true))),
        );
        assert!(matches!(
            &fx[..],
            [Effect::SetProjectFlags { flags, .. }] if flags.trusted == Some(true)
        ));
        assert!(m.project(&pid("w")).unwrap().trusted);
        let fx = reduce(
            &mut m,
            AppAction::Done(Outcome::Changed {
                what: HostChange::Pin,
                project: pid("w"),
                result: Err("disk full".into()),
            }),
        );
        assert_eq!(opens(&fx).len(), 1, "the session opens; the toast says why");
    }

    #[test]
    fn opens_behind_the_dialog_wait_their_turn() {
        let mut m = model(vec![
            project("w", true),
            project("x", true),
            project("plain", false),
        ]);
        new_session(&mut m, "w");
        let resume = OpenSession::Resume {
            project: pid("w"),
            id: SessionId("s1".into()),
        };
        let fx = hold(&mut m, vec![Effect::Open(resume.clone())]);
        assert!(fx.is_empty());
        assert!(opens(&new_session(&mut m, "x")).is_empty());
        assert_eq!(opens(&new_session(&mut m, "plain")).len(), 1, "not held");
        assert_eq!(m.trust.waiting.len(), 2);

        let fx = reduce(
            &mut m,
            AppAction::Ui(UiAction::Trust(TrustAction::Answer(true))),
        );
        // "x" asks next, and both of "w"'s wait for the write.
        assert!(opens(&fx).is_empty());
        assert_eq!(m.trust.asking.as_ref().unwrap().project, pid("x"));
        assert_eq!(opens(&written_ok(&mut m, "w")).len(), 2);
        assert!(m.trust.writing.is_empty());
        assert!(
            m.trust.waiting.is_empty(),
            "x's own open is the one it asks about"
        );
    }
}
