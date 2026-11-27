//! From the tokio side to the UI thread, and the rules for when the window draws.
//!
//! - Host events and effect results go into one inbox and wake the window. Status changes
//!   of sessions wake it at most 4 times a second.
//! - Each open session's events are held in its own [`Feed`]. Only the session on screen
//!   wakes the window: streamed text at most every 33 ms, anything else at once. A session
//!   in the background keeps running and its events wait, with consecutive text merged,
//!   until it is shown or the window draws for another reason.

use low_core::engine::EngineHandle;
use low_types::{AppEvent, Event, OpenSession, ProjectId, SessionId, Snapshot};
use low_view::app::AppAction;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

/// Streamed text is drawn at most this often.
pub const STREAM_FRAME: Duration = Duration::from_millis(33);
/// Background status changes are drawn at most this often.
pub const STATUS_FRAME: Duration = Duration::from_millis(250);

/// Asks the window for a frame; does nothing until the window exists.
#[derive(Clone, Default)]
pub struct Waker(Arc<OnceLock<egui::Context>>);

impl Waker {
    pub fn set(&self, ctx: &egui::Context) {
        let _ = self.0.set(ctx.clone());
    }

    pub fn now(&self) {
        if let Some(c) = self.0.get() {
            c.request_repaint();
        }
    }

    pub fn after(&self, d: Duration) {
        if let Some(c) = self.0.get() {
            c.request_repaint_after(d);
        }
    }
}

/// A session that finished opening, with what its view needs.
pub struct OpenedView {
    pub request: OpenSession,
    pub id: SessionId,
    pub project: ProjectId,
    pub model: String,
    pub engine: EngineHandle,
    pub snapshot: Snapshot,
    pub events: UnboundedReceiver<Event>,
}

pub enum Inbound {
    Action(AppAction),
    /// Reduced as `Outcome::Opened`, and the view is kept if the session is still wanted.
    Opened(Box<OpenedView>),
}

/// The sending side of the UI thread's inbox.
#[derive(Clone)]
pub struct Bus {
    tx: mpsc::Sender<Inbound>,
    waker: Waker,
}

impl Bus {
    pub fn new() -> (Bus, mpsc::Receiver<Inbound>) {
        let (tx, rx) = mpsc::channel();
        (
            Bus {
                tx,
                waker: Waker::default(),
            },
            rx,
        )
    }

    pub fn waker(&self) -> &Waker {
        &self.waker
    }

    pub fn send(&self, msg: Inbound) {
        if self.tx.send(msg).is_ok() {
            self.waker.now();
        }
    }

    pub fn action(&self, a: AppAction) {
        self.send(Inbound::Action(a));
    }

    /// Forward the host's events into the inbox.
    pub fn forward_host(&self, rt: &tokio::runtime::Handle, mut rx: UnboundedReceiver<AppEvent>) {
        let bus = self.clone();
        rt.spawn(async move {
            while let Some(e) = rx.recv().await {
                let status = matches!(e, AppEvent::Status { .. });
                if bus.tx.send(Inbound::Action(AppAction::Host(e))).is_err() {
                    break;
                }
                if status {
                    bus.waker.after(STATUS_FRAME);
                } else {
                    bus.waker.now();
                }
            }
        });
    }
}

/// Events that are only worth one frame, however many arrive.
pub fn is_delta(ev: &Event) -> bool {
    matches!(
        ev,
        Event::TextDelta { .. }
            | Event::ThinkingDelta { .. }
            | Event::ToolInputDelta { .. }
            | Event::ToolOutput { .. }
            | Event::ReadProgress(_)
    )
}

/// Queue an event, merging it into the previous one when both are pieces of the same
/// stream, so a long turn in the background holds a handful of events, not thousands.
pub fn push_coalesced(queue: &mut Vec<Event>, ev: Event) {
    match (queue.last_mut(), ev) {
        (
            Some(Event::TextDelta { index: a, text }),
            Event::TextDelta {
                index: b,
                text: more,
            },
        ) if *a == b => text.push_str(&more),
        (
            Some(Event::ThinkingDelta { index: a, text }),
            Event::ThinkingDelta {
                index: b,
                text: more,
            },
        ) if *a == b => text.push_str(&more),
        (
            Some(Event::ToolInputDelta { index: a, json }),
            Event::ToolInputDelta {
                index: b,
                json: more,
            },
        ) if *a == b => json.push_str(&more),
        (
            Some(Event::ToolOutput { call: a, chunk }),
            Event::ToolOutput {
                call: b,
                chunk: more,
            },
        ) if *a == b => chunk.push_str(&more),
        (Some(Event::ReadProgress(p)), Event::ReadProgress(q)) => *p = q,
        (_, ev) => queue.push(ev),
    }
}

/// One session's events, waiting for the UI thread.
#[derive(Default)]
pub struct Feed {
    queue: Mutex<Vec<Event>>,
    visible: AtomicBool,
}

impl Feed {
    /// Start forwarding a session's events.
    pub fn start(
        rt: &tokio::runtime::Handle,
        waker: Waker,
        mut rx: UnboundedReceiver<Event>,
    ) -> Arc<Feed> {
        let feed = Arc::new(Feed::default());
        let f = feed.clone();
        rt.spawn(async move {
            while let Some(ev) = rx.recv().await {
                if let Some(delay) = f.push(ev) {
                    if delay.is_zero() {
                        waker.now();
                    } else {
                        waker.after(delay);
                    }
                }
            }
        });
        feed
    }

    /// Queue an event; returns when the window should draw (`None`: not on screen).
    pub fn push(&self, ev: Event) -> Option<Duration> {
        let delta = is_delta(&ev);
        push_coalesced(&mut self.queue.lock().unwrap(), ev);
        self.visible.load(Ordering::Relaxed).then_some(if delta {
            STREAM_FRAME
        } else {
            Duration::ZERO
        })
    }

    pub fn take(&self) -> Vec<Event> {
        std::mem::take(&mut *self.queue.lock().unwrap())
    }

    pub fn set_visible(&self, on: bool) {
        self.visible.store(on, Ordering::Relaxed);
    }

    pub fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(i: u32, t: &str) -> Event {
        Event::TextDelta {
            index: i,
            text: t.into(),
        }
    }

    #[test]
    fn deltas_of_one_block_are_merged() {
        let mut q = Vec::new();
        for t in ["a", "b", "c"] {
            push_coalesced(&mut q, text(0, t));
        }
        push_coalesced(&mut q, text(1, "x"));
        push_coalesced(&mut q, Event::TurnStarted { turn: 2 });
        push_coalesced(&mut q, text(1, "y"));
        assert_eq!(q.len(), 4);
        assert!(matches!(&q[0], Event::TextDelta { text, .. } if text == "abc"));
        for _ in 0..1000 {
            push_coalesced(
                &mut q,
                Event::ToolOutput {
                    call: "c1".into(),
                    chunk: "line\n".into(),
                },
            );
        }
        assert_eq!(q.len(), 5);
    }

    #[test]
    fn only_a_visible_session_asks_for_frames() {
        let f = Feed::default();
        assert_eq!(f.push(text(0, "a")), None, "background: no frame");
        f.set_visible(true);
        assert_eq!(f.push(text(0, "b")), Some(STREAM_FRAME));
        assert_eq!(f.push(Event::TurnStarted { turn: 1 }), Some(Duration::ZERO));
        let got = f.take();
        assert_eq!(got.len(), 2, "the two deltas were merged");
        assert!(f.take().is_empty());
    }
}
