//! One local model answers one request at a time: the gate of each llama-server.
//!
//! llama-server keeps one conversation's prompt in its cache (its other slots, with
//! `[agents] local`, are the sub-agents' of the turn that has the model). Two
//! sessions that took turns request by request would each read their whole prompt again
//! every time. So a session's turn takes the model's lease before its first request
//! ([`ModelGate::acquire`]) and keeps it for the whole turn; the host gives it back when
//! the turn finishes ([`ModelGate::release`]). Another session that wants the model
//! meanwhile waits in line, first come first served, and shows as `Queued`.
//!
//! When the holder waits on its user (an approval, a question) for [`LEND_AFTER`] and
//! someone is queued, the lease moves on to the first in line. The holder takes its place
//! in line again with its next request.

use crate::local_hub::UserKey;
use low_providers::CancellationToken;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// How long a holder may wait on its user before a queued session gets the model.
pub const LEND_AFTER: Duration = Duration::from_secs(20);

/// Who has a model and who waits for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateView {
    /// Whose turn has the model now.
    pub holder: Option<UserKey>,
    /// Who waits for it, first in line first.
    pub waiting: Vec<UserKey>,
    /// Who had it last: its prompt is the one in the server's cache.
    pub last_holder: Option<UserKey>,
}

impl GateView {
    /// Nobody has the model and nobody waits for it.
    pub fn is_free(&self) -> bool {
        self.holder.is_none() && self.waiting.is_empty()
    }
}

#[derive(Default)]
struct State {
    holder: Option<UserKey>,
    waiting: VecDeque<UserKey>,
    last_holder: Option<UserKey>,
    /// Since when the holder waits on its user.
    holder_waits: Option<Instant>,
}

impl State {
    fn view(&self) -> GateView {
        GateView {
            holder: self.holder.clone(),
            waiting: self.waiting.iter().cloned().collect(),
            last_holder: self.last_holder.clone(),
        }
    }
}

type OnChange = Box<dyn Fn() + Send + Sync>;

/// The gate of one model's server.
pub struct ModelGate {
    state: Mutex<State>,
    /// How long a holder may wait on its user before the lease moves ([`LEND_AFTER`]).
    lend_after: Duration,
    /// Bumped on every change, for the sessions that wait.
    version: watch::Sender<u64>,
    /// Told after every change (the hub forwards it to the host).
    on_change: Option<OnChange>,
}

impl std::fmt::Debug for ModelGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelGate")
            .field("view", &self.view())
            .field("lend_after", &self.lend_after)
            .finish()
    }
}

impl Default for ModelGate {
    fn default() -> Self {
        Self::build(LEND_AFTER, None)
    }
}

/// A held lease: the model is this user's until it is released.
#[derive(Debug)]
pub struct Lease {
    pub user: UserKey,
}

/// Takes a waiting user out of line when its wait is given up (dropped or cancelled).
struct InLine<'a> {
    gate: &'a ModelGate,
    user: &'a UserKey,
    armed: bool,
}

impl Drop for InLine<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.gate.change(|s| {
                let before = s.waiting.len();
                s.waiting.retain(|w| w != self.user);
                before != s.waiting.len()
            });
        }
    }
}

impl ModelGate {
    pub fn new() -> Arc<ModelGate> {
        Arc::new(ModelGate::default())
    }

    /// A gate that lends the model after `lend_after` and calls `on_change` after each
    /// change of who has it or waits for it.
    pub fn with(lend_after: Duration, on_change: impl Fn() + Send + Sync + 'static) -> Self {
        Self::build(lend_after, Some(Box::new(on_change)))
    }

    fn build(lend_after: Duration, on_change: Option<OnChange>) -> Self {
        Self {
            state: Mutex::new(State::default()),
            lend_after,
            version: watch::channel(0).0,
            on_change,
        }
    }

    /// Change the state; `f` says whether it changed anything, and if so the waiting
    /// sessions and `on_change` are told.
    fn change(&self, f: impl FnOnce(&mut State) -> bool) -> bool {
        let changed = f(&mut self.state.lock().unwrap());
        if changed {
            self.version.send_modify(|v| *v += 1);
            if let Some(f) = &self.on_change {
                f();
            }
        }
        changed
    }

    /// Wait for the model, in line; `None` when `cancel` fires first (the place in line is
    /// given up, as it is when the wait is dropped). A user that holds the lease already
    /// gets it again at once.
    pub async fn acquire(&self, user: &UserKey, cancel: &CancellationToken) -> Option<Lease> {
        let mut version = self.version.subscribe();
        let mut line = InLine {
            gate: self,
            user,
            armed: false,
        };
        loop {
            let mut deadline = None;
            let mut got = false;
            self.change(|s| {
                if s.holder.as_ref() == Some(user) {
                    got = true;
                    return false;
                }
                let first = s.waiting.front().is_none_or(|w| w == user);
                let now = Instant::now();
                let lent = s.holder_waits.is_some_and(|t| now >= t + self.lend_after);
                if first && (s.holder.is_none() || lent) {
                    s.waiting.retain(|w| w != user);
                    if let Some(h) = s.holder.take() {
                        // Lent: the holder waits on its user and asks again later.
                        tracing::info!("lending the model of {h} to {user}");
                        s.last_holder = Some(h);
                    }
                    s.holder = Some(user.clone());
                    s.holder_waits = None;
                    got = true;
                    return true;
                }
                if first && let Some(t) = s.holder_waits {
                    deadline = Some(t + self.lend_after);
                }
                if s.waiting.contains(user) {
                    false
                } else {
                    s.waiting.push_back(user.clone());
                    true
                }
            });
            if got {
                line.armed = false;
                return Some(Lease { user: user.clone() });
            }
            line.armed = true;
            tokio::select! {
                _ = version.changed() => {}
                _ = tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {}
                _ = cancel.cancelled() => return None,
            }
        }
    }

    /// Take the model at once if nobody has it or waits for it (a pre-warm); `None`
    /// otherwise. Never waits.
    pub fn try_acquire(&self, user: &UserKey) -> Option<Lease> {
        let mut got = false;
        self.change(|s| {
            if s.holder.as_ref() == Some(user) {
                got = true;
                return false;
            }
            if s.holder.is_some() || !s.waiting.is_empty() {
                return false;
            }
            s.holder = Some(user.clone());
            s.holder_waits = None;
            got = true;
            true
        });
        got.then(|| Lease { user: user.clone() })
    }

    /// Give the model back (the turn finished, failed or was interrupted), or leave the
    /// line; the next in line gets it.
    pub fn release(&self, user: &UserKey) {
        self.change(|s| {
            let mut changed = false;
            if s.holder.as_ref() == Some(user) {
                s.holder = None;
                s.holder_waits = None;
                s.last_holder = Some(user.clone());
                changed = true;
            }
            let before = s.waiting.len();
            s.waiting.retain(|w| w != user);
            changed || before != s.waiting.len()
        });
    }

    /// The holder waits on its user (`true`), or goes on (`false`): while it waits and
    /// someone is queued, the lease moves after the grace period.
    pub fn waiting_on_user(&self, user: &UserKey, waiting: bool) {
        self.change(|s| {
            if s.holder.as_ref() != Some(user) {
                return false;
            }
            let next = match (s.holder_waits, waiting) {
                (Some(t), true) => Some(t),
                (None, true) => Some(Instant::now()),
                (_, false) => None,
            };
            let changed = next != s.holder_waits;
            s.holder_waits = next;
            // Only the sessions in line care; the view does not change.
            if changed {
                self.version.send_modify(|v| *v += 1);
            }
            false
        });
    }

    /// Who has the model and who waits, now.
    pub fn view(&self) -> GateView {
        self.state.lock().unwrap().view()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::SessionId;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn s(id: &str) -> UserKey {
        SessionId(id.into())
    }

    #[tokio::test]
    async fn the_first_in_line_gets_the_model_when_it_is_given_back() {
        let changes = Arc::new(AtomicUsize::new(0));
        let c = changes.clone();
        let gate = Arc::new(ModelGate::with(LEND_AFTER, move || {
            c.fetch_add(1, Ordering::SeqCst);
        }));
        let never = CancellationToken::new();
        assert!(gate.acquire(&s("a"), &never).await.is_some());
        assert!(
            gate.acquire(&s("a"), &never).await.is_some(),
            "held already"
        );
        let (g, n) = (gate.clone(), never.clone());
        let b = tokio::spawn(async move { g.acquire(&s("b"), &n).await.map(|l| l.user) });
        let (g, n) = (gate.clone(), never.clone());
        tokio::task::yield_now().await;
        while gate.view().waiting.is_empty() {
            tokio::task::yield_now().await;
        }
        let c = tokio::spawn(async move { g.acquire(&s("c"), &n).await.map(|l| l.user) });
        while gate.view().waiting.len() < 2 {
            tokio::task::yield_now().await;
        }
        assert_eq!(
            gate.view(),
            GateView {
                holder: Some(s("a")),
                waiting: vec![s("b"), s("c")],
                last_holder: None
            }
        );
        assert!(
            gate.try_acquire(&s("d")).is_none(),
            "a pre-warm never cuts in"
        );
        gate.release(&s("a"));
        assert_eq!(b.await.unwrap(), Some(s("b")));
        assert_eq!(gate.view().holder, Some(s("b")));
        assert_eq!(gate.view().last_holder, Some(s("a")));
        gate.release(&s("b"));
        assert_eq!(c.await.unwrap(), Some(s("c")));
        gate.release(&s("c"));
        assert!(gate.view().is_free());
        assert!(changes.load(Ordering::SeqCst) >= 6);
        assert!(gate.try_acquire(&s("d")).is_some());
    }

    #[tokio::test]
    async fn a_cancelled_or_dropped_wait_leaves_the_line() {
        let gate = Arc::new(ModelGate::default());
        let never = CancellationToken::new();
        gate.acquire(&s("a"), &never).await.unwrap();
        let cancel = CancellationToken::new();
        let (g, c) = (gate.clone(), cancel.clone());
        let b = tokio::spawn(async move { g.acquire(&s("b"), &c).await.is_some() });
        while gate.view().waiting.is_empty() {
            tokio::task::yield_now().await;
        }
        cancel.cancel();
        assert!(!b.await.unwrap());
        assert!(gate.view().waiting.is_empty());

        let g = gate.clone();
        let n = never.clone();
        let c = tokio::spawn(async move { g.acquire(&s("c"), &n).await.is_some() });
        while gate.view().waiting.is_empty() {
            tokio::task::yield_now().await;
        }
        c.abort();
        let _ = c.await;
        assert!(gate.view().waiting.is_empty(), "dropped");
    }

    /// A grace period short enough for a test.
    const LEND: Duration = Duration::from_millis(300);

    #[tokio::test]
    async fn the_lease_moves_when_the_holder_waits_on_its_user_too_long() {
        let gate = Arc::new(ModelGate::with(LEND, || {}));
        let never = CancellationToken::new();
        gate.acquire(&s("a"), &never).await.unwrap();
        gate.waiting_on_user(&s("a"), true);
        let (g, n) = (gate.clone(), never.clone());
        let b = tokio::spawn(async move { g.acquire(&s("b"), &n).await.is_some() });
        tokio::time::sleep(LEND / 3).await;
        assert_eq!(gate.view().holder, Some(s("a")), "not yet");
        assert!(tokio::time::timeout(LEND * 5, b).await.unwrap().unwrap());
        let v = gate.view();
        assert_eq!((v.holder, v.last_holder), (Some(s("b")), Some(s("a"))));

        // The holder that got its answer asks again: it waits in line.
        let (g, n) = (gate.clone(), never.clone());
        let a = tokio::spawn(async move { g.acquire(&s("a"), &n).await.is_some() });
        tokio::time::sleep(LEND * 2).await;
        assert_eq!(gate.view().waiting, [s("a")]);
        gate.release(&s("b"));
        assert!(a.await.unwrap());
    }

    #[tokio::test]
    async fn a_holder_that_goes_on_keeps_the_model() {
        let gate = Arc::new(ModelGate::with(LEND, || {}));
        let never = CancellationToken::new();
        gate.acquire(&s("a"), &never).await.unwrap();
        gate.waiting_on_user(&s("a"), true);
        let (g, n) = (gate.clone(), never.clone());
        let b = tokio::spawn(async move { g.acquire(&s("b"), &n).await.is_some() });
        tokio::time::sleep(LEND / 3).await;
        gate.waiting_on_user(&s("a"), false);
        tokio::time::sleep(LEND * 3).await;
        assert_eq!(gate.view().holder, Some(s("a")));
        assert!(!b.is_finished());
        gate.release(&s("a"));
        assert!(b.await.unwrap());
    }
}
