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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;

/// Streamed text is drawn at most this often: 30 times a second (`motion.stream_fps`).
pub const STREAM_FRAME: Duration = Duration::from_micros(1_000_000 / 30 + 1);
/// Background status changes are drawn at most this often.
pub const STATUS_FRAME: Duration = Duration::from_millis(250);

/// How far a local model has read the prompt is drawn at most this often: 4 times a
/// second (`motion.spinner_fps_reading`, ui-spec.md 10.2).
pub fn read_frame() -> Duration {
    let fps = low_view::Tokens::get().motion.spinner_fps_reading.max(1);
    Duration::from_micros(1_000_000 / u64::from(fps) + 1)
}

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
    frames: Mutex<Frames>,
    /// Streamed text's frame in microseconds; 0: [`STREAM_FRAME`].
    stream_frame_us: AtomicU64,
}

/// When the window last took the events (a frame), and the frame asked for since.
#[derive(Default)]
struct Frames {
    taken: Option<Instant>,
    asked: Option<Instant>,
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

    /// Draw streamed text at most `fps` times a second: 30, or 20 in low-memory mode
    /// (ui-spec.md 10.3).
    pub fn set_stream_fps(&self, fps: u32) {
        let us = 1_000_000 / u64::from(fps.max(1)) + 1;
        self.stream_frame_us.store(us, Ordering::Relaxed);
    }

    /// How often streamed text is drawn at most.
    pub fn stream_frame(&self) -> Duration {
        match self.stream_frame_us.load(Ordering::Relaxed) {
            0 => STREAM_FRAME,
            us => Duration::from_micros(us),
        }
    }

    /// Queue an event; returns when the window should draw (`None`: not on screen, or a
    /// frame is asked for already).
    pub fn push(&self, ev: Event) -> Option<Duration> {
        self.push_at(ev, Instant::now())
    }

    /// [`Feed::push`] at a given time. Anything but streamed text is drawn at once.
    /// Streamed text is drawn no sooner than [`Feed::stream_frame`] after the last frame
    /// (ui-spec.md 7.6), counted from that frame rather than from the text, and one request
    /// covers all the text that arrives before the frame it asked for.
    pub fn push_at(&self, ev: Event, now: Instant) -> Option<Duration> {
        let delta = is_delta(&ev);
        let reading = matches!(ev, Event::ReadProgress(_));
        push_coalesced(&mut self.queue.lock().unwrap(), ev);
        if !self.visible.load(Ordering::Relaxed) {
            return None;
        }
        if !delta {
            return Some(Duration::ZERO);
        }
        // How far a model has read is drawn as often as the reading spinner steps.
        let frame = if reading {
            read_frame()
        } else {
            self.stream_frame()
        };
        let mut f = self.frames.lock().unwrap();
        let due = match f.taken {
            Some(t) => (t + frame).max(now),
            None => now + frame,
        };
        if f.asked.is_some_and(|a| a <= due) {
            return None;
        }
        f.asked = Some(due);
        Some(due - now)
    }

    pub fn take(&self) -> Vec<Event> {
        self.take_at(Instant::now())
    }

    /// [`Feed::take`] at a given time: the window draws a frame now.
    pub fn take_at(&self, now: Instant) -> Vec<Event> {
        let mut f = self.frames.lock().unwrap();
        f.taken = Some(now);
        if f.asked.is_some_and(|a| a <= now) {
            f.asked = None;
        }
        drop(f);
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

    /// Text that streams every 5 ms is drawn at most 30 times a second, however its
    /// pieces fall between frames, when the window draws each frame that was asked for
    /// (as eframe does, also for a request made before the frame before).
    #[test]
    fn streamed_text_asks_for_at_most_30_frames_a_second() {
        let f = Feed::default();
        f.set_visible(true);
        let start = Instant::now();
        let ms = |n: u64| start + Duration::from_millis(n);
        let mut asked: Vec<Instant> = Vec::new();
        let mut frames: Vec<Instant> = Vec::new();
        f.take_at(start);
        for t in 0..2000u64 {
            let now = ms(t);
            if t % 5 == 0
                && let Some(d) = f.push_at(text(0, "x"), now)
            {
                asked.push(now + d);
            }
            if asked.iter().any(|a| *a <= now) {
                asked.retain(|a| *a > now);
                f.take_at(now);
                frames.push(now);
            }
        }
        for w in frames.windows(2) {
            assert!(w[1] - w[0] >= STREAM_FRAME, "{:?} apart", w[1] - w[0]);
        }
        let per_second = frames.len() as f64 / 2.0;
        assert!(per_second <= 30.5, "{per_second} frames a second");
        assert!(
            per_second >= 25.0,
            "and the text keeps coming: {per_second}"
        );
    }

    /// Reading progress that arrives every 10 ms is drawn at most 4 times a second.
    #[test]
    fn reading_progress_asks_for_at_most_4_frames_a_second() {
        let f = Feed::default();
        f.set_visible(true);
        let start = Instant::now();
        let mut asked: Vec<Instant> = Vec::new();
        let mut frames = 0u32;
        f.take_at(start);
        for t in 0..2000u64 {
            let now = start + Duration::from_millis(t);
            let read = Event::ReadProgress(low_types::ReadProgressInfo {
                processed: t as u32,
                total: 2000,
                cached: 0,
                tok_per_s: 100.0,
            });
            if t % 10 == 0
                && let Some(d) = f.push_at(read, now)
            {
                asked.push(now + d);
            }
            if asked.iter().any(|a| *a <= now) {
                asked.retain(|a| *a > now);
                f.take_at(now);
                frames += 1;
            }
        }
        assert!(frames <= 8, "{frames} frames in 2 s");
        assert!(frames >= 7, "and the progress keeps showing: {frames}");
    }

    #[test]
    fn low_memory_mode_draws_streamed_text_20_times_a_second() {
        let f = Feed::default();
        f.set_visible(true);
        f.set_stream_fps(20);
        assert_eq!(f.stream_frame(), Duration::from_micros(50_001));
        let t0 = Instant::now();
        f.take_at(t0);
        let due = f.push_at(text(0, "a"), t0).unwrap();
        assert_eq!(due, Duration::from_micros(50_001));
    }
}
