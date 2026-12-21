//! The frame scheduler (ui-spec.md 3.8; plan-frontier 1.6): one place that decides, at the
//! end of every frame, whether and when the next one is drawn, by
//! [`low_view::motion::next_repaint`].
//!
//! Widgets register what keeps them moving during the frame: a transition or spring that
//! is still moving ([`Motion::transition`]), or the one ambient indicator with the cause
//! that keeps it alive ([`Motion::ambient`]). [`Motion::end_frame`], called once by the
//! shell after everything is drawn, builds [`Live`] from them and asks egui for the next
//! frame: now, after a while, or not at all. Registrations last one frame, so a cause that
//! is gone (the turn ended, the session left the screen, the widget is not drawn) drops by
//! itself; a hidden window asks for nothing; an unfocused one runs its ambient motion at
//! most `ambient_fps_unfocused` times a second (eframe has no such throttle, R7). Nothing
//! registered, nothing is asked: an idle window draws no frames.
//!
//! The values that move are kept here too, by id, so widgets need no state of their own:
//! [`Motion::tween`] (a timed move along a curve), [`Motion::fade`] (0 to 1 and back),
//! [`Motion::spring`] (`low_view::motion` springs) and [`Motion::press`] (a control's hover
//! layer and press scale, 1.7 #1). Each registers a transition while it moves and stops
//! when it arrives. In the reduced tier every value is at its target at once.
//!
//! Outside the shell (a widget drawn alone, the gallery, a test of one component),
//! `end_frame` is never called: a registration then asks egui for its frame itself, so a
//! component still finishes its motion.

use super::theme::{self, Look};
use egui::{Color32, Context, Id, Painter, Rect, Stroke, StrokeKind};
use low_view::Tokens;
use low_view::motion::{
    Cause, Curve, FrameCost, Live, MAX_DT, Repaint, Settle, Spring, SpringState, Tier, Tween,
    ambient_interval, ambient_interval_unfocused, next_repaint,
};
use std::time::Instant;

/// The most time one frame moves a spring: a long stall (a frame that took this long)
/// jumps it no further. It is integrated in [`MAX_DT`] pieces, each in 4 ms sub-steps.
pub const MAX_FRAME: f32 = 0.25;

/// What the frames of one window keep, in the context's memory.
#[derive(Clone, Debug, Default)]
pub struct Motion {
    /// Transitions registered this frame.
    transitions: usize,
    /// Ambient causes registered this frame.
    ambient: Vec<Cause>,
    /// The pass the registrations belong to.
    pass: u64,
    /// When the frame started (`begin_frame`).
    started: Option<Instant>,
    cost: FrameCost,
    /// What the last frame asked for, for tests and the self-test.
    last: Option<Repaint>,
    /// What was live at the end of the last frame.
    last_live: Live,
    /// `end_frame` runs: the shell schedules the frames.
    driven: bool,
    /// The animation clock ([`Motion::clock`]) and the pass it was last moved in.
    clock: f64,
    clock_pass: Option<u64>,
    dt: f32,
}

fn id() -> Id {
    Id::unique("low-motion")
}

impl Motion {
    fn with<R>(ctx: &Context, f: impl FnOnce(&mut Motion) -> R) -> R {
        let pass = ctx.cumulative_pass_nr();
        ctx.data_mut(|d| {
            let m = d.get_temp_mut_or_default::<Motion>(id());
            if m.pass != pass {
                // Registrations of a pass `end_frame` did not end (a sizing pass, a
                // component drawn alone) do not carry over.
                m.pass = pass;
                m.transitions = 0;
                m.ambient.clear();
            }
            f(m)
        })
    }

    /// The animation clock, in seconds: it moves once a pass by the frame's time (egui's
    /// `stable_dt`, or the predicted one when the input's clock stood still), at most
    /// [`MAX_FRAME`]. Every motion here is timed by it, so a transition always ends however
    /// the input's clock behaves.
    pub fn clock(ctx: &Context) -> f64 {
        Self::tick(ctx).0
    }

    /// How far the animation clock moved this pass.
    pub fn dt(ctx: &Context) -> f32 {
        Self::tick(ctx).1
    }

    fn tick(ctx: &Context) -> (f64, f32) {
        let (stable, predicted) = ctx.input(|i| (i.stable_dt, i.predicted_dt));
        Self::with(ctx, |m| {
            if m.clock_pass != Some(m.pass) {
                let dt = if stable > 0.0 { stable } else { predicted };
                m.dt = if m.clock_pass.is_none() {
                    0.0
                } else {
                    dt.clamp(0.0, MAX_FRAME)
                };
                m.clock += f64::from(m.dt);
                m.clock_pass = Some(m.pass);
            }
            (m.clock, m.dt)
        })
    }

    /// Mark the start of a frame, so its cost can be measured. The shell calls it first
    /// thing.
    pub fn begin_frame(ctx: &Context) {
        Self::with(ctx, |m| m.started = Some(Instant::now()));
    }

    /// A transition or spring is still moving this frame: draw the next one.
    pub fn transition(ctx: &Context) {
        let driven = Self::with(ctx, |m| {
            m.transitions += 1;
            m.driven
        });
        if !driven {
            ctx.request_repaint();
        }
    }

    /// The ambient indicator moves this frame because of `cause`.
    pub fn ambient(ctx: &Context, cause: Cause) {
        let driven = Self::with(ctx, |m| {
            if !m.ambient.contains(&cause) {
                m.ambient.push(cause);
            }
            m.driven
        });
        if !driven {
            ctx.request_repaint_after(ambient_interval(tier(ctx), 0.0));
        }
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

    /// What was live when the last frame ended: what the self-test reads between frames.
    pub fn last_live(ctx: &Context) -> Live {
        ctx.data(|d| d.get_temp::<Motion>(id()))
            .map(|m| m.last_live)
            .unwrap_or_default()
    }

    /// What the last frame asked for (`None` before the first).
    pub fn last(ctx: &Context) -> Option<Repaint> {
        ctx.data(|d| d.get_temp::<Motion>(id()))
            .and_then(|m| m.last)
    }

    /// End the frame: decide the next one, ask egui for it, and clear this frame's
    /// registrations. Called once a frame by the shell, after everything is drawn.
    pub fn end_frame(ctx: &Context) -> Repaint {
        let live = Self::live(ctx);
        let tier = tier(ctx);
        let focused = ctx.input(|i| i.focused);
        let repaint = Self::with(ctx, |m| {
            if let Some(t) = m.started.take() {
                m.cost.add(t.elapsed().as_secs_f32() * 1000.0);
            }
            let mut r = next_repaint(tier, live, m.cost.ms);
            // An unfocused window's ambient motion: slower, but still moving.
            if let Repaint::After(d) = r
                && !focused
                && live.transitions == 0
            {
                r = Repaint::After(d.max(ambient_interval_unfocused(tier, m.cost.ms)));
            }
            m.transitions = 0;
            m.ambient.clear();
            m.last = Some(r);
            m.last_live = live;
            m.driven = true;
            r
        });
        match repaint {
            Repaint::Idle => {}
            Repaint::Now => ctx.request_repaint(),
            Repaint::After(d) => ctx.request_repaint_after(d),
        }
        repaint
    }

    // -----------------------------------------------------------------------------------
    // Values that move

    /// A value moving to `target` over `ms` along `curve`; from where it is when the target
    /// changes. The first time `id` is seen it is at `target`, unless `from` says where it
    /// starts.
    pub fn tween_from(
        ctx: &Context,
        id: Id,
        from: Option<f32>,
        target: f32,
        ms: u32,
        curve: Curve,
    ) -> f32 {
        let now = Self::clock(ctx);
        let tier = tier(ctx);
        let key = id.with("low-tween");
        let mut st = ctx
            .data(|d| d.get_temp::<TweenState>(key))
            .unwrap_or(TweenState {
                from: from.unwrap_or(target),
                to: target,
                start: now,
                duration: if from.is_some() {
                    tier.duration(ms).as_secs_f32()
                } else {
                    0.0
                },
                curve,
            });
        if st.to != target {
            st.from = st.value(now);
            st.to = target;
            st.start = now;
            st.duration = tier.duration(ms).as_secs_f32();
            st.curve = curve;
        }
        let v = st.value(now);
        let moving = !st.tween().done((now - st.start) as f32);
        ctx.data_mut(|d| d.insert_temp(key, st));
        if moving {
            Self::transition(ctx);
        }
        v
    }

    /// [`Motion::tween_from`], at `target` the first time.
    pub fn tween(ctx: &Context, id: Id, target: f32, ms: u32, curve: Curve) -> f32 {
        Self::tween_from(ctx, id, None, target, ms, curve)
    }

    /// 0 to 1 while `on`, back to 0 when not, over `ms`: `enter` on the way in, `exit` on
    /// the way out.
    pub fn fade(ctx: &Context, id: Id, on: bool, ms: u32) -> f32 {
        let curve = if on { Curve::enter() } else { Curve::exit() };
        Self::tween(ctx, id, f32::from(u8::from(on)), ms, curve)
    }

    /// A value on a spring towards `target`: at `target` the first time, or at `from`.
    pub fn spring_from(
        ctx: &Context,
        id: Id,
        from: Option<f32>,
        target: f32,
        spring: Spring,
        settle: Settle,
    ) -> f32 {
        let key = id.with("low-spring");
        let dt = Self::dt(ctx);
        let pass = ctx.cumulative_pass_nr();
        let mut st = ctx
            .data(|d| d.get_temp::<SpringAnim>(key))
            .unwrap_or(SpringAnim {
                s: SpringState::at(from.unwrap_or(target)),
                pass,
            });
        if !tier(ctx).transitions() {
            st.s = SpringState::at(target);
        } else if st.pass != pass {
            step(&mut st.s, spring, target, dt, settle);
        }
        st.pass = pass;
        let x = st.s.x;
        let moving = st.s != SpringState::at(target);
        ctx.data_mut(|d| d.insert_temp(key, st));
        if moving {
            Self::transition(ctx);
        }
        x
    }

    /// [`Motion::spring_from`], at `target` the first time.
    pub fn spring(ctx: &Context, id: Id, target: f32, spring: Spring, settle: Settle) -> f32 {
        Self::spring_from(ctx, id, None, target, spring, settle)
    }

    /// A control's hover layer (`micro_ms`) and its press scale (0.97 on `snappy`), 1.7 #1.
    pub fn press(ctx: &Context, id: Id, hovered: bool, pressed: bool) -> Press {
        let m = &Tokens::get().motion;
        let hover = Self::fade(ctx, id.with("hover"), hovered, m.micro_ms);
        let press = Self::fade(ctx, id.with("press"), pressed, m.micro_ms);
        let target = if pressed { m.press_scale } else { 1.0 };
        let scale = Self::spring(
            ctx,
            id.with("scale"),
            target,
            Spring::snappy(),
            Settle::UNIT,
        );
        Press {
            hover,
            press,
            scale,
        }
    }
}

/// A control's hover and press, as they move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Press {
    /// The hover layer's strength, 0 to 1.
    pub hover: f32,
    /// The press layer's strength, 0 to 1.
    pub press: f32,
    /// The scale of the control's surface, 0.97 pressed.
    pub scale: f32,
}

impl Press {
    /// `rect` scaled about its centre.
    pub fn rect(&self, rect: Rect) -> Rect {
        if (self.scale - 1.0).abs() < 1e-4 {
            rect
        } else {
            Rect::from_center_size(rect.center(), rect.size() * self.scale)
        }
    }
}

/// Step a spring by a frame of `dt` seconds (at most [`MAX_FRAME`]), in [`MAX_DT`] pieces.
/// Returns whether it arrived.
pub fn step(s: &mut SpringState, spring: Spring, target: f32, dt: f32, settle: Settle) -> bool {
    let mut left = dt.clamp(0.0, MAX_FRAME);
    loop {
        let h = left.min(MAX_DT);
        if s.step(spring, target, h, settle) {
            return true;
        }
        left -= h;
        if left <= 0.0 {
            return false;
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct TweenState {
    from: f32,
    to: f32,
    start: f64,
    duration: f32,
    curve: Curve,
}

impl TweenState {
    fn tween(&self) -> Tween {
        Tween {
            from: self.from,
            to: self.to,
            duration: self.duration,
            curve: self.curve,
        }
    }

    fn value(&self, now: f64) -> f32 {
        self.tween().at((now - self.start).max(0.0) as f32)
    }
}

#[derive(Clone, Copy, Debug)]
struct SpringAnim {
    s: SpringState,
    pass: u64,
}

/// The motion tier of the look in use.
pub fn tier(ctx: &Context) -> Tier {
    theme::look_of(ctx).motion
}

/// Whether the window is on screen: not minimised, not fully covered.
fn visible(ctx: &Context) -> bool {
    ctx.input(|i| {
        let vp = i.viewport();
        vp.minimized != Some(true) && vp.occluded != Some(true)
    })
}

/// The focus ring that grows in (1.7 #2): 0 to 2 pt with its opacity over `fast_ms` when
/// `on`, the way out in the same time. Geometry as `widgets::focus_ring` (ui-spec.md 3.6):
/// 1 pt outside the element, at its radius plus 3.
pub fn focus_ring(painter: &Painter, id: Id, rect: Rect, radius: f32, look: &Look, on: bool) {
    let ctx = painter.ctx();
    let t = look.tokens();
    let p = Motion::fade(ctx, id.with("low-ring"), on, t.motion.fast_ms);
    if p <= 0.0 {
        return;
    }
    let w = t.stroke.focus * p;
    let half = w / 2.0;
    let color = theme::color(look.palette.base.accent).gamma_multiply(p);
    painter.rect_stroke(
        rect.expand(t.stroke.focus_offset + half),
        theme::corner(radius + t.stroke.focus_offset + half),
        Stroke::new(w, color),
        StrokeKind::Middle,
    );
}

/// `a` towards `b` by `t` (0 to 1), in gamma space as egui's own fades.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    if t <= 0.0 {
        a
    } else if t >= 1.0 {
        b
    } else {
        a.lerp_to_gamma(b, t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::theme::low_dark;
    use std::time::Duration;

    fn frame(ctx: &Context, mut f: impl FnMut(&Context)) -> Repaint {
        let mut r = Repaint::Idle;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            Motion::begin_frame(ui.ctx());
            f(ui.ctx());
            r = Motion::end_frame(ui.ctx());
        });
        out.textures_delta.clear();
        r
    }

    fn ctx_with(tier: Tier) -> Context {
        let ctx = Context::default();
        let mut look = Look::new(&low_dark());
        look.motion = tier;
        theme::apply(&ctx, look);
        ctx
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

    #[test]
    fn a_tween_moves_then_stops_asking_for_frames() {
        let ctx = ctx_with(Tier::Full);
        let id = Id::unique("t");
        // First seen: at its target, still.
        assert_eq!(
            frame(&ctx, |c| {
                Motion::tween(c, id, 0.0, 140, Curve::enter());
            }),
            Repaint::Idle
        );
        let mut frames = 0;
        let mut last = 0.0;
        loop {
            let mut v = 0.0;
            let r = frame(&ctx, |c| v = Motion::tween(c, id, 1.0, 140, Curve::enter()));
            assert!(v >= last, "it only moves towards its target");
            last = v;
            if r == Repaint::Idle {
                break;
            }
            frames += 1;
            assert!(frames < 30, "it ends");
        }
        assert_eq!(last, 1.0);
        assert!(frames >= 3, "{frames} frames at 60 a second");
    }

    #[test]
    fn a_spring_settles_and_the_reduced_tier_moves_nothing() {
        let ctx = ctx_with(Tier::Full);
        let id = Id::unique("s");
        let mut frames = 0;
        let mut x = 0.0;
        while frame(&ctx, |c| {
            x = Motion::spring_from(c, id, Some(0.0), 100.0, Spring::snappy(), Settle::POINTS)
        }) != Repaint::Idle
        {
            frames += 1;
            assert!(frames < 120, "it settles");
        }
        assert_eq!(x, 100.0);
        assert!(frames > 5, "{frames}");

        let ctx = ctx_with(Tier::Reduced);
        let r = frame(&ctx, |c| {
            x = Motion::spring_from(c, id, Some(0.0), 100.0, Spring::snappy(), Settle::POINTS);
            let t = Motion::tween_from(c, id, Some(0.0), 1.0, 200, Curve::enter());
            assert_eq!(t, 1.0);
        });
        assert_eq!((x, r), (100.0, Repaint::Idle));
    }

    #[test]
    fn a_long_frame_moves_a_spring_by_at_most_a_quarter_second() {
        let mut a = SpringState::at(0.0);
        step(&mut a, Spring::smooth(), 100.0, 5.0, Settle::POINTS);
        let mut b = SpringState::at(0.0);
        step(&mut b, Spring::smooth(), 100.0, MAX_FRAME, Settle::POINTS);
        assert_eq!(a, b);
        assert!(a.x > 50.0 && a.x < 100.0, "{a:?}");
    }

    #[test]
    fn an_unfocused_window_runs_its_indicator_slowly_and_a_hidden_one_not_at_all() {
        let ctx = Context::default();
        let run = |input: egui::RawInput| {
            let mut r = Repaint::Idle;
            let mut out = ctx.run_ui(input, |ui| {
                Motion::ambient(ui.ctx(), Cause::Turn("s".into()));
                r = Motion::end_frame(ui.ctx());
            });
            out.textures_delta.clear();
            r
        };
        let focused = run(egui::RawInput::default());
        let unfocused = run(egui::RawInput {
            focused: false,
            ..Default::default()
        });
        let (Repaint::After(a), Repaint::After(b)) = (focused, unfocused) else {
            panic!("{focused:?} {unfocused:?}");
        };
        assert!(a <= Duration::from_millis(34), "{a:?}");
        // 12 a second: slower, and still not a still picture.
        assert!(b > a && b <= Duration::from_millis(84), "{b:?}");
        let mut hidden = egui::RawInput::default();
        hidden
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .minimized = Some(true);
        assert_eq!(run(hidden), Repaint::Idle);
    }
}
