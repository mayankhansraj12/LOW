//! Allow everything (plan 3.1.3, ui-spec 6.15): the confirmation asked the first time in a
//! project, and Settings › Permissions' "Forget confirmations".
//!
//! Seam S1 gives the flow; lane EGUI draws the dialog and the indication. Choosing the mode
//! for a session ([`PermissionsAction::Choose`], from the mode picker, the palette,
//! `/mode allow-all`) asks the host what the dialog would say ([`PermissionsEffect::Info`]).
//! A project with its confirmation already switches at once; otherwise the dialog asks
//! ([`PermissionsModel::asking`] with the host's [`AllowAllInfo`]). Its "Allow everything"
//! records the confirmation ([`PermissionsEffect::Ack`]) and then switches; Cancel (the
//! default, also Esc) changes nothing. The switch is the session's own `/mode allow-all`
//! (`Request::Slash`), which the engine takes only for a confirmed project.

use super::action::{Effect, Request};
use super::model::AppModel;
use low_types::{AllowAllInfo, ProjectId, SessionId};

/// The command that switches a session to Allow everything once it is confirmed.
pub const MODE_LINE: &str = "/mode allow-all";
/// The command the header's Allow everything chip sends: back to Ask.
pub const STOP_LINE: &str = "/mode ask";

/// What Allow everything shows ([`AppModel::permissions`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PermissionsModel {
    /// The dialog, or the question to the host before it.
    pub asking: Option<AllowAllAsk>,
    /// "Forget confirmations" is under way.
    pub forgetting: bool,
    /// Why the last call to the host failed, for a line in the dialog or the page.
    pub error: Option<String>,
}

/// The session whose mode is being changed, and what the dialog says.
#[derive(Clone, Debug, PartialEq)]
pub struct AllowAllAsk {
    pub session: SessionId,
    pub project: ProjectId,
    /// What the host said; `None` while it is asked (no dialog yet).
    pub info: Option<AllowAllInfo>,
    /// The dialog's "Allow everything" was pressed: the confirmation is being written.
    pub confirming: bool,
}

impl AllowAllAsk {
    /// Whether the dialog is on screen: the host answered and the project needs it.
    pub fn shows_dialog(&self) -> bool {
        self.info.as_ref().is_some_and(|i| !i.acked)
    }
}

/// What the user did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionsAction {
    /// Allow everything was chosen for `session` (mode picker, palette, `/mode allow-all`).
    Choose { session: SessionId },
    /// The dialog's "Allow everything".
    Confirm,
    /// The dialog's Cancel, also Esc. The scrim does not close the dialog.
    Cancel,
    /// Settings › Permissions › "Forget confirmations".
    Forget,
    /// The header's Allow everything chip ("Stop allowing everything"): `session` goes
    /// back to Ask.
    Stop { session: SessionId },
}

/// Work for the frontend: the host's `permissions.*` calls.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PermissionsEffect {
    /// `Host::allow_all_info` / `permissions.allow_all_info`; answered with
    /// [`PermissionsOutcome::Info`].
    Info { project: ProjectId },
    /// `Host::ack_allow_all` / `permissions.ack_allow_all`; answered with
    /// [`PermissionsOutcome::Acked`].
    Ack { project: ProjectId },
    /// `Host::forget_acks` / `permissions.forget_acks`; answered with
    /// [`PermissionsOutcome::Forgot`].
    Forget,
}

/// What came of a [`PermissionsEffect`].
#[derive(Clone, Debug, PartialEq)]
pub enum PermissionsOutcome {
    Info {
        project: ProjectId,
        result: Result<AllowAllInfo, String>,
    },
    Acked {
        project: ProjectId,
        result: Result<(), String>,
    },
    Forgot(Result<(), String>),
}

/// Switch `session` to Allow everything.
fn switch(session: SessionId) -> Effect {
    Effect::Request(Request::Slash {
        session,
        line: MODE_LINE.into(),
    })
}

pub(crate) fn reduce(m: &mut AppModel, a: PermissionsAction) -> Vec<Effect> {
    match a {
        PermissionsAction::Choose { session } => {
            let Some(project) = m.open_row(&session).map(|o| o.project.clone()) else {
                return Vec::new();
            };
            m.permissions.error = None;
            m.permissions.asking = Some(AllowAllAsk {
                session,
                project: project.clone(),
                info: None,
                confirming: false,
            });
            vec![Effect::Permissions(PermissionsEffect::Info { project })]
        }
        PermissionsAction::Confirm => match &mut m.permissions.asking {
            Some(ask) if ask.shows_dialog() && !ask.confirming => {
                ask.confirming = true;
                vec![Effect::Permissions(PermissionsEffect::Ack {
                    project: ask.project.clone(),
                })]
            }
            _ => Vec::new(),
        },
        PermissionsAction::Cancel => {
            m.permissions.asking = None;
            Vec::new()
        }
        PermissionsAction::Forget => {
            if m.permissions.forgetting {
                return Vec::new();
            }
            m.permissions.forgetting = true;
            vec![Effect::Permissions(PermissionsEffect::Forget)]
        }
        PermissionsAction::Stop { session } => vec![Effect::Request(Request::Slash {
            session,
            line: STOP_LINE.into(),
        })],
    }
}

pub(crate) fn done(m: &mut AppModel, o: PermissionsOutcome) -> Vec<Effect> {
    let asked = |m: &AppModel, project: &ProjectId| {
        m.permissions
            .asking
            .as_ref()
            .is_some_and(|a| a.project == *project)
    };
    match o {
        PermissionsOutcome::Info { project, result } => {
            if !asked(m, &project) {
                return Vec::new();
            }
            match result {
                Ok(info) if info.acked => {
                    let ask = m.permissions.asking.take().expect("asked");
                    vec![switch(ask.session)]
                }
                Ok(info) => {
                    if let Some(ask) = &mut m.permissions.asking {
                        ask.info = Some(info);
                    }
                    Vec::new()
                }
                Err(e) => {
                    m.permissions.asking = None;
                    m.permissions.error = Some(e);
                    Vec::new()
                }
            }
        }
        PermissionsOutcome::Acked { project, result } => {
            if !asked(m, &project) {
                return Vec::new();
            }
            match result {
                Ok(()) => {
                    let ask = m.permissions.asking.take().expect("asked");
                    vec![switch(ask.session)]
                }
                Err(e) => {
                    if let Some(ask) = &mut m.permissions.asking {
                        ask.confirming = false;
                    }
                    m.permissions.error = Some(e);
                    Vec::new()
                }
            }
        }
        PermissionsOutcome::Forgot(result) => {
            m.permissions.forgetting = false;
            m.permissions.error = result.err();
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::action::{AppAction, Outcome, UiAction};
    use crate::app::reduce;
    use low_types::{OpenSession, Project};

    fn opened() -> (AppModel, SessionId) {
        let mut m = AppModel::new(true);
        let project = Project {
            scratch: false,
            broad: None,
            id: ProjectId("api".into()),
            path: "/w/api".into(),
            name: "api-server".into(),
            last_opened: 0,
            pinned: false,
            trusted: true,
            trust_pending: false,
            missing: false,
        };
        reduce(&mut m, AppAction::Done(Outcome::Projects(vec![project])));
        let fx = reduce(
            &mut m,
            AppAction::Ui(UiAction::NewSession(Some(ProjectId("api".into())))),
        );
        assert!(fx.iter().any(|e| matches!(e, Effect::Open(_))));
        let id = SessionId("s1".into());
        reduce(
            &mut m,
            AppAction::Done(Outcome::Opened {
                request: OpenSession::New {
                    profile: None,
                    project: ProjectId("api".into()),
                    model: None,
                },
                id: id.clone(),
                project: ProjectId("api".into()),
                model: "mock/demo".into(),
            }),
        );
        (m, id)
    }

    fn ui(m: &mut AppModel, a: PermissionsAction) -> Vec<Effect> {
        reduce(m, AppAction::Ui(UiAction::Permissions(a)))
    }

    fn done(m: &mut AppModel, o: PermissionsOutcome) -> Vec<Effect> {
        reduce(m, AppAction::Done(Outcome::Permissions(o)))
    }

    fn info(acked: bool) -> PermissionsOutcome {
        PermissionsOutcome::Info {
            project: ProjectId("api".into()),
            result: Ok(AllowAllInfo {
                acked,
                ..Default::default()
            }),
        }
    }

    #[test]
    fn the_header_chip_returns_to_ask() {
        let (mut m, id) = opened();
        assert_eq!(
            ui(
                &mut m,
                PermissionsAction::Stop {
                    session: id.clone()
                }
            ),
            [Effect::Request(Request::Slash {
                session: id,
                line: STOP_LINE.into()
            })]
        );
    }

    #[test]
    fn a_confirmed_project_switches_at_once() {
        let (mut m, id) = opened();
        let fx = ui(
            &mut m,
            PermissionsAction::Choose {
                session: id.clone(),
            },
        );
        assert_eq!(
            fx,
            [Effect::Permissions(PermissionsEffect::Info {
                project: ProjectId("api".into())
            })]
        );
        assert!(!m.permissions.asking.as_ref().unwrap().shows_dialog());
        assert_eq!(done(&mut m, info(true)), [switch(id)]);
        assert!(m.permissions.asking.is_none());
    }

    #[test]
    fn the_dialog_confirms_then_switches_and_cancel_changes_nothing() {
        let (mut m, id) = opened();
        ui(
            &mut m,
            PermissionsAction::Choose {
                session: id.clone(),
            },
        );
        assert!(done(&mut m, info(false)).is_empty());
        assert!(m.permissions.asking.as_ref().unwrap().shows_dialog());
        assert!(ui(&mut m, PermissionsAction::Cancel).is_empty());
        assert!(m.permissions.asking.is_none());

        ui(
            &mut m,
            PermissionsAction::Choose {
                session: id.clone(),
            },
        );
        done(&mut m, info(false));
        let fx = ui(&mut m, PermissionsAction::Confirm);
        assert_eq!(
            fx,
            [Effect::Permissions(PermissionsEffect::Ack {
                project: ProjectId("api".into())
            })]
        );
        assert!(ui(&mut m, PermissionsAction::Confirm).is_empty(), "once");
        let fx = done(
            &mut m,
            PermissionsOutcome::Acked {
                project: ProjectId("api".into()),
                result: Ok(()),
            },
        );
        assert_eq!(fx, [switch(id)]);
    }

    #[test]
    fn forgetting_runs_once_at_a_time() {
        let (mut m, _) = opened();
        assert_eq!(
            ui(&mut m, PermissionsAction::Forget),
            [Effect::Permissions(PermissionsEffect::Forget)]
        );
        assert!(ui(&mut m, PermissionsAction::Forget).is_empty());
        done(&mut m, PermissionsOutcome::Forgot(Err("read-only".into())));
        assert!(!m.permissions.forgetting);
        assert_eq!(m.permissions.error.as_deref(), Some("read-only"));
    }
}
