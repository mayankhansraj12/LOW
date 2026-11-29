//! The frame scheduler (ui-spec.md 3.8; plan-frontier 1.6): one place that decides, at the
//! end of every frame, whether and when the next one is drawn, by
//! [`low_view::motion::next_repaint`].
//!
//! Widgets register what keeps them moving during the frame: a transition or spring that
//! is still moving ([`Motion::transition`]), or the one ambient indicator with the cause
//! that keeps it alive ([`Motion::ambient`]). [`Motion::end_frame`], called once by the
//! shell after everything is drawn, drops ambient registrations whose cause is gone or
//! whose window is hidden, builds [`Live`], and asks egui for the next frame: now, after a
//! while, or not at all. Nothing registered, nothing is asked: an idle window draws no
//! frames.
//!
//! Seam S1 stub: the registrations, the frame cost and `end_frame` exist and are called;
//! no widget registers yet, so `end_frame` asks for nothing and today's own
//! `request_repaint` calls still drive every animation. Lane EGUI moves the widgets onto
//! it (the spinner first: "ambient frames stop when the turn ends").

use super::theme;
use egui::{Context, Id};
use low_view::motion::{Cause, FrameCost, Live, Repaint, next_repaint};
use std::time::Instant;

/// What the frames of one window keep, in the context's memory.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// Transitions registered this frame.
    transitions: usize,
    /// Ambient causes registered this frame.
    ambient: Vec<Cause>,
    /// When the frame started (the first registration, or `begin_frame`).
    started: Option<Instant>,
    cost: FrameCost,
    /// What the last frame asked for, for tests and the self-test.
    last: Option<Repaint>,
}

fn id() -> Id {
    Id::unique("low-motion")
}

impl Motion {
    fn with<R>(ctx: &Context, f: impl FnOnce(&mut Motion) -> R) -> R {
        ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Motion>(id())))
    }

    /// Mark the start of a frame, so its cost can be measured. Optional: the shell calls
    /// it first thing.
    pub fn begin_frame(ctx: &Context) {
        Self::with(ctx, |m| m.started = Some(Instant::now()));
    }

    /// A transition or spring is still moving this frame: draw the next one.
    pub fn transition(ctx: &Context) {
        Self::with(ctx, |m| m.transitions += 1);
    }

    /// The ambient indicator moves this frame because of `cause`.
    pub fn ambient(ctx: &Context, cause: Cause) {
        Self::with(ctx, |m| {
            if !m.ambient.contains(&cause) {
                m.ambient.push(cause);
            }
        });
    }

    /// What is live now: [`Live::count`] is `Motion::live()` in the spec.
    pub fn live(ctx: &Context) -> Live {
        let visible = visible(ctx);
        Self::with(ctx, |m| Live {
            transitions: m.transitions,
            ambient: m.ambient.len(),
            visible,
        })
    }

    /// What the last frame asked for (`None` before the first).
    pub fn last(ctx: &Context) -> Option<Repaint> {
        Self::with(ctx, |m| m.last)
    }

    /// End the frame: decide the next one, ask egui for it, and clear this frame's
    /// registrations. Called once a frame by the shell, after everything is drawn.
    pub fn end_frame(ctx: &Context) -> Repaint {
        let live = Self::live(ctx);
        let tier = theme::look_of(ctx).motion;
        let repaint = Self::with(ctx, |m| {
            if let Some(t) = m.started.take() {
                m.cost.add(t.elapsed().as_secs_f32() * 1000.0);
            }
            let r = next_repaint(tier, live, m.cost.ms);
            m.transitions = 0;
            m.ambient.clear();
            m.last = Some(r);
            r
        });
        match repaint {
            Repaint::Idle => {}
            Repaint::Now => ctx.request_repaint(),
            Repaint::After(d) => ctx.request_repaint_after(d),
        }
        repaint
    }
}

/// Whether the window is on screen: not minimised, not fully covered.
fn visible(ctx: &Context) -> bool {
    ctx.input(|i| {
        let vp = i.viewport();
        vp.minimized != Some(true) && vp.occluded != Some(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ctx: &Context, f: impl Fn(&Context)) -> Repaint {
        let mut r = Repaint::Idle;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            Motion::begin_frame(ui.ctx());
            f(ui.ctx());
            r = Motion::end_frame(ui.ctx());
        });
        out.textures_delta.clear();
        r
    }

    #[test]
    fn nothing_registered_asks_for_no_frame() {
        let ctx = Context::default();
        assert_eq!(frame(&ctx, |_| {}), Repaint::Idle);
        assert_eq!(Motion::last(&ctx), Some(Repaint::Idle));
    }

    #[test]
    fn a_transition_asks_for_the_next_frame_and_ambient_for_a_later_one() {
        let ctx = Context::default();
        assert_eq!(frame(&ctx, Motion::transition), Repaint::Now);
        let r = frame(&ctx, |c| Motion::ambient(c, Cause::Loading));
        assert!(matches!(r, Repaint::After(_)), "{r:?}");
        // Registrations last one frame.
        assert_eq!(frame(&ctx, |_| {}), Repaint::Idle);
    }
}
