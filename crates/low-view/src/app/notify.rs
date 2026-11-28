//! Notifications (ui-spec.md 6.7): something happened in a session the user is not
//! looking at.
//!
//! The policy, applied when a session's state changes:
//!
//! 1. Never for the session on screen in the focused window.
//! 2. With "Only when LOW is in the background" on (the default), the operating system's
//!    notifications are used only while LOW's window does not have focus; otherwise a toast
//!    (an approval, a question, a failure; a finished turn only marks the sidebar).
//! 3. Once per change of state; a later notification for the same session replaces the
//!    earlier one, and showing the session withdraws it.
//!
//! The operating system's side (posting, replacing by session, withdrawing, the taskbar's
//! attention request) is the frontend's: it receives [`Notification`]s through
//! `Effect::Notify`. The count of sessions that need the user prefixes the window title
//! (`AppModel::window_title`).

use super::action::{Effect, Notification};
use super::model::{AppModel, Route};
use low_types::{Level, SessionId, SessionStatus};
use std::collections::HashMap;

/// `[app.notify]` of `config.toml`: what the user wants to be told, and how. The defaults
/// are those of the config file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotifySettings {
    /// A session finished its turn.
    pub finished: bool,
    /// A session needs an approval or asks a question.
    pub needs_user: bool,
    /// A session stopped with an error.
    pub failed: bool,
    /// A model download finished or failed.
    pub downloads: bool,
    /// The operating system's notifications only while LOW is in the background.
    pub background_only: bool,
    pub sound: bool,
}

impl Default for NotifySettings {
    fn default() -> Self {
        Self {
            finished: true,
            needs_user: true,
            failed: true,
            downloads: true,
            background_only: true,
            sound: false,
        }
    }
}

/// What a notification tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyKind {
    Approval,
    Question,
    Finished,
    Failed,
}

impl NotifyKind {
    fn of(status: SessionStatus) -> Option<NotifyKind> {
        match status {
            SessionStatus::NeedsApproval => Some(NotifyKind::Approval),
            SessionStatus::Asked => Some(NotifyKind::Question),
            SessionStatus::Finished => Some(NotifyKind::Finished),
            SessionStatus::Failed => Some(NotifyKind::Failed),
            _ => None,
        }
    }

    /// The title of the operating system's notification and of the toast.
    pub fn title(self) -> &'static str {
        match self {
            NotifyKind::Approval => "Approval needed",
            NotifyKind::Question => "LOW has a question",
            NotifyKind::Finished => "Finished",
            NotifyKind::Failed => "Session failed",
        }
    }

    fn wanted(self, s: &NotifySettings) -> bool {
        match self {
            NotifyKind::Approval | NotifyKind::Question => s.needs_user,
            NotifyKind::Finished => s.finished,
            NotifyKind::Failed => s.failed,
        }
    }

    /// The toast shown instead while LOW is in front; a finished turn has none (its row is
    /// marked unread).
    fn toast(self) -> Option<Level> {
        match self {
            NotifyKind::Approval | NotifyKind::Question => Some(Level::Warn),
            NotifyKind::Failed => Some(Level::Error),
            NotifyKind::Finished => None,
        }
    }
}

/// What stands for a session: the notification a later one replaces and viewing
/// withdraws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub kind: NotifyKind,
    /// Posted with the operating system (else only a toast).
    pub posted: bool,
    /// Its toast, while shown.
    pub toast: Option<u64>,
}

/// What the notifications keep.
#[derive(Clone, Debug, PartialEq)]
pub struct NotifyState {
    pub settings: NotifySettings,
    /// LOW's window has focus (`UiAction::WindowFocus`).
    pub focused: bool,
    /// The notification standing for each session.
    pub standing: HashMap<SessionId, Standing>,
    /// When each session's turn started, on the app clock, for how long it took.
    started: HashMap<SessionId, f64>,
}

impl Default for NotifyState {
    fn default() -> Self {
        Self {
            settings: NotifySettings::default(),
            focused: true,
            standing: HashMap::new(),
            started: HashMap::new(),
        }
    }
}

/// The first line of a text, at most `n` characters of it.
fn first_chars(text: &str, n: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    line.chars().take(n).collect()
}

/// How long a turn took, as the finished notification says it: "42 s", "4 min" (as the
/// macOS app writes it).
pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s < 60 {
        format!("{s} s")
    } else {
        format!("{} min", (s as f64 / 60.0).round() as u64)
    }
}

/// The text under the title: "Fix flaky parser test (api-server): edit tests/parser.rs",
/// "Upgrade dependencies (api-server) · 6 files changed · 4 min".
fn body(
    kind: NotifyKind,
    title: &str,
    project: Option<&str>,
    detail: Option<&str>,
    took: Option<f64>,
) -> String {
    let mut out = match project {
        Some(p) => format!("{title} ({p})"),
        None => title.to_string(),
    };
    let detail = detail.map(str::trim).filter(|d| !d.is_empty());
    match kind {
        NotifyKind::Finished => {
            if let Some(d) = detail {
                out.push_str(&format!(" · {d}"));
            }
            if let Some(secs) = took {
                out.push_str(&format!(" · {}", duration(secs)));
            }
        }
        NotifyKind::Question => {
            if let Some(d) = detail {
                out.push_str(&format!(": {}", first_chars(d, 80)));
            }
        }
        NotifyKind::Approval | NotifyKind::Failed => {
            if let Some(d) = detail {
                out.push_str(&format!(": {}", first_chars(d, usize::MAX)));
            }
        }
    }
    out
}

/// A session is on screen in the focused window.
fn seen(m: &AppModel, id: &SessionId) -> bool {
    m.notify.focused && m.route == Route::Workspace && m.active.as_ref() == Some(id)
}

/// A session's state changed from `previous` to `status`: what to tell the user.
pub(crate) fn status(
    m: &mut AppModel,
    id: &SessionId,
    previous: SessionStatus,
    status: SessionStatus,
    detail: Option<&str>,
) -> Vec<Effect> {
    let took = m.notify.started.get(id).map(|t| m.now - t);
    if !status.is_active() {
        m.notify.started.remove(id);
    } else if !previous.is_active() {
        m.notify.started.insert(id.clone(), m.now);
    }
    // Once per change of state. A turn that ends in a session the host counts as seen (on
    // screen, with the window in the background) ends idle rather than finished.
    let kind = match NotifyKind::of(status) {
        Some(kind) => kind,
        None if status == SessionStatus::Idle && previous == SessionStatus::Running => {
            NotifyKind::Finished
        }
        None => return Vec::new(),
    };
    if previous == status || !kind.wanted(&m.notify.settings) || seen(m, id) {
        return Vec::new();
    }
    let title = m.title(id);
    let project = m
        .project_of(id)
        .and_then(|p| m.project(p))
        .map(|p| p.name.clone());
    let text = body(kind, &title, project.as_deref(), detail, took);
    let n = &m.notify;
    let post = !n.focused || !n.settings.background_only;
    let sound = n.settings.sound;
    // A later notification replaces the earlier one: its toast goes, and the operating
    // system replaces a notification of the same session.
    let earlier = m.notify.standing.remove(id);
    if let Some(t) = earlier.and_then(|e| e.toast) {
        m.toasts.retain(|x| x.id != t);
    }
    let project_id = m.project_of(id).cloned();
    let toast = match (kind.toast(), project_id) {
        (Some(level), Some(project)) if !post => {
            m.session_toast(level, kind.title(), text.clone(), project, id.clone())
        }
        _ => None,
    };
    m.notify.standing.insert(
        id.clone(),
        Standing {
            kind,
            posted: post,
            toast,
        },
    );
    let withdraw = earlier.is_some_and(|e| e.posted) && !post;
    if !post && !withdraw {
        return Vec::new();
    }
    vec![Effect::Notify(Notification {
        title: if post {
            kind.title().into()
        } else {
            String::new()
        },
        body: if post { text } else { String::new() },
        session: Some(id.clone()),
        post,
        withdraw: if withdraw {
            vec![id.clone()]
        } else {
            Vec::new()
        },
        sound: post && sound,
    })]
}

/// The session on screen in the focused window: what stood for it is withdrawn.
pub(crate) fn viewed(m: &mut AppModel) -> Vec<Effect> {
    let Some(id) = m.active.clone() else {
        return Vec::new();
    };
    if !seen(m, &id) {
        return Vec::new();
    }
    let Some(standing) = m.notify.standing.remove(&id) else {
        return Vec::new();
    };
    if let Some(t) = standing.toast {
        m.toasts.retain(|x| x.id != t);
    }
    if !standing.posted {
        return Vec::new();
    }
    vec![Effect::Notify(Notification {
        withdraw: vec![id],
        ..Default::default()
    })]
}

/// A session's engine stopped: what stood for it goes.
pub(crate) fn closed(m: &mut AppModel, id: &SessionId) -> Vec<Effect> {
    m.notify.started.remove(id);
    let Some(standing) = m.notify.standing.remove(id) else {
        return Vec::new();
    };
    if let Some(t) = standing.toast {
        m.toasts.retain(|x| x.id != t);
    }
    if !standing.posted {
        return Vec::new();
    }
    vec![Effect::Notify(Notification {
        withdraw: vec![id.clone()],
        ..Default::default()
    })]
}

/// The window gained or lost focus.
pub(crate) fn focus(m: &mut AppModel, focused: bool) -> Vec<Effect> {
    m.notify.focused = focused;
    if focused { viewed(m) } else { Vec::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::overlays::fixture::{
        host, open, pid, sid, status as set_status, ui, workspace,
    };
    use crate::app::{AppAction, UiAction, reduce};
    use low_types::AppEvent;

    fn posted(fx: &[Effect]) -> Vec<&Notification> {
        fx.iter()
            .filter_map(|e| match e {
                Effect::Notify(n) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// The session a toast's "Show" opens.
    fn shows(t: &crate::app::Toast) -> Option<SessionId> {
        match t.action.as_ref().map(|a| (&a.label[..], &a.then)) {
            Some(("Show", UiAction::SelectSession { id, .. })) => Some(id.clone()),
            _ => None,
        }
    }

    fn focus(m: &mut AppModel, on: bool) -> Vec<Effect> {
        ui(m, UiAction::WindowFocus(on))
    }

    /// a1 on screen, a2 and b1 open in the background.
    fn three_open() -> AppModel {
        let mut m = workspace();
        open(&mut m, "a", "a2");
        open(&mut m, "b", "b1");
        open(&mut m, "a", "a1");
        m
    }

    #[test]
    fn once_per_change_of_state() {
        let mut m = three_open();
        focus(&mut m, false);
        let fx = set_status(
            &mut m,
            "a2",
            SessionStatus::NeedsApproval,
            Some("edit tests/parser.rs"),
        );
        assert_eq!(
            posted(&fx),
            [&Notification {
                title: "Approval needed".into(),
                body: "add retry (alpha): edit tests/parser.rs".into(),
                session: Some(sid("a2")),
                post: true,
                withdraw: vec![],
                sound: false,
            }]
        );
        // The same state again, with other words, is not a change.
        assert!(
            set_status(
                &mut m,
                "a2",
                SessionStatus::NeedsApproval,
                Some("edit src/lib.rs")
            )
            .is_empty()
        );
        assert!(set_status(&mut m, "a2", SessionStatus::Running, None).is_empty());
        let fx = set_status(&mut m, "a2", SessionStatus::NeedsApproval, None);
        assert_eq!(posted(&fx)[0].body, "add retry (alpha)");
        assert_eq!(m.need_you(), 1);
        assert_eq!(m.window_title(), "(1) LOW");
    }

    #[test]
    fn never_for_the_session_on_screen_in_the_focused_window() {
        let mut m = three_open();
        let toasts = m.toasts.len();
        assert!(set_status(&mut m, "a1", SessionStatus::NeedsApproval, None).is_empty());
        assert!(set_status(&mut m, "a1", SessionStatus::Failed, Some("out of memory")).is_empty());
        assert_eq!(m.toasts.len(), toasts);
        assert!(m.notify.standing.is_empty());
        // On screen, but LOW is in the background: the operating system tells.
        focus(&mut m, false);
        let fx = set_status(
            &mut m,
            "a1",
            SessionStatus::Asked,
            Some("Which test runner?"),
        );
        let n = posted(&fx);
        assert_eq!(n[0].title, "LOW has a question");
        assert_eq!(n[0].body, "fix parser (alpha): Which test runner?");
        // A turn the host counts as seen ends idle: it is still a finished turn.
        set_status(&mut m, "a1", SessionStatus::Running, None);
        let fx = set_status(&mut m, "a1", SessionStatus::Idle, None);
        assert_eq!(posted(&fx)[0].title, "Finished");
    }

    #[test]
    fn in_front_a_toast_is_used_unless_the_setting_is_off() {
        let mut m = three_open();
        let fx = set_status(
            &mut m,
            "b1",
            SessionStatus::Failed,
            Some("model ran out of memory\nmore"),
        );
        assert!(fx.is_empty());
        let t = m.toasts.back().unwrap();
        assert_eq!(t.level, Level::Error);
        assert_eq!(t.title.as_deref(), Some("Session failed"));
        assert_eq!(t.text, "draft changelog (beta): model ran out of memory");
        assert_eq!(shows(t), Some(sid("b1")));
        // A finished turn only marks the sidebar.
        let before = m.toasts.len();
        assert!(set_status(&mut m, "a2", SessionStatus::Finished, None).is_empty());
        assert_eq!(m.toasts.len(), before);
        // With "Only when LOW is in the background" off, the system tells in front too.
        m.notify.settings.background_only = false;
        m.notify.settings.sound = true;
        let fx = set_status(&mut m, "a2", SessionStatus::NeedsApproval, None);
        assert!(posted(&fx)[0].post && posted(&fx)[0].sound);
        // A kind turned off says nothing.
        m.notify.settings.failed = false;
        assert!(set_status(&mut m, "a2", SessionStatus::Failed, None).is_empty());
    }

    #[test]
    fn a_later_notification_replaces_the_earlier_and_viewing_withdraws_it() {
        let mut m = three_open();
        set_status(&mut m, "a2", SessionStatus::NeedsApproval, None);
        set_status(&mut m, "a2", SessionStatus::Failed, None);
        let for_a2: Vec<_> = m
            .toasts
            .iter()
            .filter(|t| shows(t) == Some(sid("a2")))
            .collect();
        assert_eq!(for_a2.len(), 1);
        assert_eq!(for_a2[0].title.as_deref(), Some("Session failed"));
        // Showing it takes the toast away.
        ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("a"),
                id: sid("a2"),
            },
        );
        assert!(m.toasts.iter().all(|t| shows(t) != Some(sid("a2"))));
        // Posted in the background: coming back to it withdraws it from the system.
        focus(&mut m, false);
        set_status(&mut m, "b1", SessionStatus::NeedsApproval, None);
        // LOW in front again, a2 on screen: b1's notification stays.
        assert!(posted(&focus(&mut m, true)).is_empty());
        // In front, b1 asks: the toast replaces the system's notification.
        let fx = set_status(&mut m, "b1", SessionStatus::Asked, None);
        assert_eq!(posted(&fx)[0].withdraw, [sid("b1")]);
        assert!(!posted(&fx)[0].post);
        focus(&mut m, false);
        set_status(&mut m, "b1", SessionStatus::Failed, None);
        let fx = ui(
            &mut m,
            UiAction::SelectSession {
                project: pid("b"),
                id: sid("b1"),
            },
        );
        // Not seen yet: the window has no focus. Focus brings it on screen for real.
        assert!(posted(&fx).is_empty());
        let fx = focus(&mut m, true);
        assert_eq!(posted(&fx)[0].withdraw, [sid("b1")]);
        assert!(m.notify.standing.is_empty());
    }

    #[test]
    fn a_finished_turn_says_how_it_ended_and_how_long_it_took() {
        let mut m = three_open();
        focus(&mut m, false);
        reduce(&mut m, AppAction::Tick { now: 100.0 });
        set_status(&mut m, "a2", SessionStatus::Running, None);
        reduce(&mut m, AppAction::Tick { now: 340.0 });
        let fx = set_status(
            &mut m,
            "a2",
            SessionStatus::Finished,
            Some("6 files changed"),
        );
        assert_eq!(
            posted(&fx)[0].body,
            "add retry (alpha) · 6 files changed · 4 min"
        );
        assert_eq!(duration(42.4), "42 s");
        assert_eq!(duration(150.0), "3 min");
        // A question is cut at 80 characters.
        let long = "x".repeat(100);
        let fx = set_status(&mut m, "b1", SessionStatus::Asked, Some(&long));
        assert_eq!(
            posted(&fx)[0].body,
            format!("draft changelog (beta): {}", "x".repeat(80))
        );
        // Closing a session takes back what stood for it.
        let fx = host(&mut m, AppEvent::SessionClosed { id: sid("b1") });
        assert_eq!(posted(&fx)[0].withdraw, [sid("b1")]);
    }

    #[test]
    fn the_window_title_counts_the_sessions_that_need_the_user() {
        let mut m = three_open();
        assert_eq!(m.window_title(), "LOW");
        set_status(&mut m, "a2", SessionStatus::NeedsApproval, None);
        set_status(&mut m, "b1", SessionStatus::Asked, None);
        assert_eq!(m.window_title(), "(2) LOW");
        let mut empty = AppModel::new(true);
        assert_eq!(empty.window_title(), "LOW");
        empty.statuses.insert(sid("x"), SessionStatus::Asked);
        assert_eq!(empty.window_title(), "(1) LOW");
    }
}
