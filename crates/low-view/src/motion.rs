//! Motion, the maths both apps share (ui-spec.md 3.8): Bézier curves, springs, timed
//! transitions, the motion tier, the frame scheduler's rule, the working indicator's phase,
//! and the launch animation's dots ([`intro`]).
//!
//! Everything here is pure: no clock, no egui. The egui app's scheduler
//! (`crates/low-app/src/ui/motion.rs`) feeds it the frame's time and asks
//! [`next_repaint`] what to request; the macOS app uses SwiftUI's springs with the same two
//! numbers and ports [`intro`] (`tests/fixtures/ui/intro-vectors.json`). The springs and
//! curves are pinned by `tests/fixtures/ui/motion-vectors.json`.
//!
//! Facts of egui 0.37 this is built around (research R7): `request_repaint_after` keeps the
//! smallest request; `animate_*` stop asking for frames once they settle; nothing throttles
//! an unfocused window; shadows and gradients are painted every frame. So the scheduler
//! decides every frame on its own, asks for nothing once nothing is live, and stops ambient
//! frames when the window is hidden.

use crate::tokens::Tokens;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::time::Duration;

// ---------------------------------------------------------------------------------------
// Curves

/// A cubic Bézier easing from (0, 0) to (1, 1), with control points `(x1, y1)` and
/// `(x2, y2)`, as CSS and SwiftUI's `timingCurve` take them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Curve {
    pub const LINEAR: Curve = Curve {
        x1: 0.0,
        y1: 0.0,
        x2: 1.0,
        y2: 1.0,
    };

    pub const fn new([x1, y1, x2, y2]: [f32; 4]) -> Curve {
        Curve { x1, y1, x2, y2 }
    }

    /// `[motion.easing] enter`: appearing, revealing.
    pub fn enter() -> Curve {
        Curve::new(Tokens::get().motion.easing.enter)
    }

    /// `[motion.easing] in_out`: moving between two resting places.
    pub fn in_out() -> Curve {
        Curve::new(Tokens::get().motion.easing.in_out)
    }

    /// `[motion.easing] exit`: leaving.
    pub fn exit() -> Curve {
        Curve::new(Tokens::get().motion.easing.exit)
    }

    fn bezier(a: f32, b: f32, u: f32) -> f32 {
        // B(u) for P0 = 0, P1 = a, P2 = b, P3 = 1.
        let v = 1.0 - u;
        3.0 * v * v * u * a + 3.0 * v * u * u * b + u * u * u
    }

    fn slope(a: f32, b: f32, u: f32) -> f32 {
        let v = 1.0 - u;
        3.0 * v * v * a + 6.0 * v * u * (b - a) + 3.0 * u * u * (1.0 - b)
    }

    /// The eased value at `t` in 0..=1 (clamped): solve x(u) = t, then y(u).
    pub fn at(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        if t == 0.0 || t == 1.0 {
            return t;
        }
        // Newton from u = t, then bisection if it wandered.
        let mut u = t;
        for _ in 0..8 {
            let x = Self::bezier(self.x1, self.x2, u) - t;
            if x.abs() < 1e-6 {
                return Self::bezier(self.y1, self.y2, u);
            }
            let d = Self::slope(self.x1, self.x2, u);
            if d.abs() < 1e-6 {
                break;
            }
            u -= x / d;
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        u = t;
        for _ in 0..40 {
            let x = Self::bezier(self.x1, self.x2, u);
            if (x - t).abs() < 1e-6 {
                break;
            }
            if x < t {
                lo = u;
            } else {
                hi = u;
            }
            u = (lo + hi) / 2.0;
        }
        Self::bezier(self.y1, self.y2, u)
    }
}

/// `1 - (1 - t)^3`.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// `1 - 2^(-10 t)`, exactly 1 at 1.
pub fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2f32.powf(-10.0 * t)
    }
}

// ---------------------------------------------------------------------------------------
// Springs

/// A spring by its response (the period of the undamped oscillation, in seconds) and its
/// damping ratio (1 is critical), the two numbers SwiftUI's
/// `.spring(response:dampingFraction:)` takes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spring {
    pub response: f32,
    pub damping: f32,
}

/// The integration step: semi-implicit Euler in sub-steps of this many seconds.
pub const SUBSTEP: f32 = 0.004;
/// The longest frame a spring integrates: a stall does not throw it.
pub const MAX_DT: f32 = 1.0 / 30.0;

impl Spring {
    pub const fn new([response, damping]: [f32; 2]) -> Spring {
        Spring { response, damping }
    }

    /// `[motion.spring] snappy`: toggles, the segmented thumb, the pill, a press.
    pub fn snappy() -> Spring {
        Spring::new(Tokens::get().motion.spring.snappy)
    }

    /// `[motion.spring] smooth`: panes, the follow glide, progress values.
    pub fn smooth() -> Spring {
        Spring::new(Tokens::get().motion.spring.smooth)
    }

    /// `[motion.spring] gentle`: the launch's dock, sheets.
    pub fn gentle() -> Spring {
        Spring::new(Tokens::get().motion.spring.gentle)
    }

    /// `k = (2π / response)²`, per unit mass.
    pub fn stiffness(&self) -> f32 {
        (TAU / self.response).powi(2)
    }

    /// `c = 2 · damping · 2π / response`, per unit mass.
    pub fn friction(&self) -> f32 {
        2.0 * self.damping * TAU / self.response
    }
}

/// When a spring has arrived: within `distance` of its target and slower than `speed` a
/// second, it is snapped to the target and stops asking for frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settle {
    pub distance: f32,
    pub speed: f32,
}

impl Settle {
    /// For positions and sizes in points: half a point, 5 points a second.
    pub const POINTS: Settle = Settle {
        distance: 0.5,
        speed: 5.0,
    };
    /// For opacities, scales and other values of about 0 to 1.
    pub const UNIT: Settle = Settle {
        distance: 0.001,
        speed: 0.01,
    };
}

/// A spring's value and velocity.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpringState {
    pub x: f32,
    pub v: f32,
}

impl SpringState {
    /// At rest at `x`.
    pub fn at(x: f32) -> SpringState {
        SpringState { x, v: 0.0 }
    }

    /// Whether it has arrived at `target`.
    pub fn settled(&self, target: f32, settle: Settle) -> bool {
        (self.x - target).abs() < settle.distance && self.v.abs() < settle.speed
    }

    /// Move towards `target` for `dt` seconds (at most [`MAX_DT`]), in [`SUBSTEP`]s.
    /// Returns `true` once it has arrived; it is then exactly at the target, at rest.
    pub fn step(&mut self, spring: Spring, target: f32, dt: f32, settle: Settle) -> bool {
        let (k, c) = (spring.stiffness(), spring.friction());
        let mut left = dt.clamp(0.0, MAX_DT);
        while left > 0.0 {
            let h = left.min(SUBSTEP);
            self.v += (-k * (self.x - target) - c * self.v) * h;
            self.x += self.v * h;
            left -= h;
        }
        if self.settled(target, settle) {
            *self = SpringState::at(target);
            true
        } else {
            false
        }
    }
}

// ---------------------------------------------------------------------------------------
// Timed transitions

/// A value moving from `from` to `to` over `duration` seconds along a curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    pub from: f32,
    pub to: f32,
    pub duration: f32,
    pub curve: Curve,
}

impl Tween {
    /// The value `elapsed` seconds in; `to` once it is over, and at once for a duration of
    /// 0 (the reduced tier).
    pub fn at(&self, elapsed: f32) -> f32 {
        if self.done(elapsed) {
            return self.to;
        }
        self.from + (self.to - self.from) * self.curve.at(elapsed / self.duration)
    }

    pub fn done(&self, elapsed: f32) -> bool {
        self.duration <= 0.0 || elapsed >= self.duration
    }
}

// ---------------------------------------------------------------------------------------
// The tier

/// `[app] motion`: what the user chose (decision D4: `auto`). Kept in `low_types` so
/// `config.toml`'s schema reads it too.
pub use low_types::MotionSetting;

/// How much moves (ui-spec.md 3.8).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// Transitions at the display's rate, the ambient indicator at 30 a second.
    #[default]
    Full,
    /// This host has a local model loaded: transitions capped at 60 a second, the ambient
    /// indicator at 15.
    Balanced,
    /// No transitions (states change at once), a stepped indicator 4 times a second, 20
    /// stream layouts a second in low-memory mode, no reveal.
    Reduced,
}

impl Tier {
    /// The tier for a setting. The system's "Reduce motion" and low-memory mode always
    /// reduce; otherwise `auto` is balanced while this host has a local model loaded, else
    /// full.
    pub fn choose(
        setting: MotionSetting,
        os_reduce_motion: bool,
        low_memory: bool,
        local_model_loaded: bool,
    ) -> Tier {
        if os_reduce_motion || low_memory {
            return Tier::Reduced;
        }
        match setting {
            MotionSetting::Auto if local_model_loaded => Tier::Balanced,
            MotionSetting::Auto | MotionSetting::Full => Tier::Full,
            MotionSetting::Balanced => Tier::Balanced,
            MotionSetting::Reduced => Tier::Reduced,
        }
    }

    /// Its name in config and reports.
    pub fn name(self) -> &'static str {
        match self {
            Tier::Full => "full",
            Tier::Balanced => "balanced",
            Tier::Reduced => "reduced",
        }
    }

    /// Whether anything is animated.
    pub fn transitions(self) -> bool {
        self != Tier::Reduced
    }

    /// A `[motion]` duration in this tier: 0 when reduced.
    pub fn duration(self, ms: u32) -> Duration {
        if self.transitions() {
            Duration::from_millis(u64::from(ms))
        } else {
            Duration::ZERO
        }
    }

    /// The most frames a second a transition asks for; `None` is the display's rate.
    pub fn transition_fps(self) -> Option<u32> {
        match self {
            Tier::Full => None,
            Tier::Balanced => Some(60),
            Tier::Reduced => Some(0),
        }
    }

    /// Frames a second of the ambient indicator: 30, 15, or the stepped glyph's 4.
    pub fn ambient_fps(self) -> u32 {
        let m = &Tokens::get().motion;
        match self {
            Tier::Full => m.ambient_fps,
            Tier::Balanced => m.ambient_fps_balanced,
            Tier::Reduced => m.spinner_fps_reading,
        }
    }

    /// Text layouts a second while a reply streams: 30, or 20 in low-memory mode.
    pub fn stream_layouts_per_s(self, low_memory: bool) -> u32 {
        let t = Tokens::get();
        if low_memory {
            t.low_memory.stream_fps
        } else {
            t.motion.stream_fps
        }
    }

    /// Whether streamed text gets the ink edge between layouts.
    pub fn stream_reveal(self) -> bool {
        self.transitions()
    }
}

// ---------------------------------------------------------------------------------------
// The frame scheduler's rule

/// What keeps ambient motion alive: the working indicator, and the turning marks of what
/// runs. The scheduler drops a registration when its cause is gone, the window is hidden,
/// or the session leaves the screen.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Cause {
    /// A turn runs in this session, on screen.
    Turn(String),
    /// A running tool or sub-agent is drawn on screen: its mark turns.
    Work,
    /// A model loads, or a page waits for its data.
    Loading,
    /// A skeleton's shimmer.
    Skeleton,
    /// The launch animation.
    Intro,
}

/// What a frame asks for next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repaint {
    /// Nothing is live: ask for no frame at all.
    Idle,
    /// A transition is live: the next frame, at the display's rate.
    Now,
    /// Only ambient motion is live, or the tier caps the rate: a frame after this long.
    After(Duration),
}

/// What is live at the end of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Live {
    /// Transitions and springs still moving.
    pub transitions: usize,
    /// Ambient registrations whose cause is still there.
    pub ambient: usize,
    /// The window is visible (not minimised, not fully covered).
    pub visible: bool,
}

impl Live {
    /// The count `Motion::live()` reports: what will ask for another frame.
    pub fn count(&self) -> usize {
        if self.visible {
            self.transitions + self.ambient
        } else {
            0
        }
    }
}

/// The scheduler's rule, once a frame (ui-spec.md 3.8):
///
/// - hidden, or nothing live: no frame ([`Repaint::Idle`]);
/// - a transition live: the next frame ([`Repaint::Now`]), or every 1/60 s when the tier
///   caps it;
/// - only ambient motion: a frame after [`ambient_interval`]: at the tier's ambient rate,
///   later when frames are dear, but never later than the floor that still reads as motion.
///
/// `frame_ms` is a running average of what a frame costs to build ([`FrameCost`]).
pub fn next_repaint(tier: Tier, live: Live, frame_ms: f32) -> Repaint {
    if live.count() == 0 {
        return Repaint::Idle;
    }
    if live.transitions > 0 && tier.transitions() {
        return match tier.transition_fps() {
            None => Repaint::Now,
            Some(fps) => Repaint::After(Duration::from_secs_f32(1.0 / fps.max(1) as f32)),
        };
    }
    if live.ambient > 0 {
        return Repaint::After(ambient_interval(tier, frame_ms));
    }
    Repaint::Idle
}

/// How long between two ambient frames: `1 / ambient_fps`; longer when a frame is dear, so
/// they keep to `ambient_duty_pct` of one core (`frame_ms × 100 / ambient_duty_pct`); but
/// never longer than `1 / ambient_floor_fps` (the tier's own rate when that is lower), so
/// what works still moves on a long transcript. In the reduced tier this is the stepped
/// glyph's rate.
pub fn ambient_interval(tier: Tier, frame_ms: f32) -> Duration {
    let m = &Tokens::get().motion;
    let fps = tier.ambient_fps().max(1);
    let rate = 1.0 / fps as f32;
    let floor = 1.0 / m.ambient_floor_fps.clamp(1, fps) as f32;
    let budget = frame_ms.max(0.0) / 1000.0 * 100.0 / m.ambient_duty_pct.max(1) as f32;
    Duration::from_secs_f32(budget.clamp(rate, floor))
}

/// [`ambient_interval`] in a window that is visible but not focused: at most
/// `ambient_fps_unfocused` frames a second, still enough to read as motion.
pub fn ambient_interval_unfocused(tier: Tier, frame_ms: f32) -> Duration {
    let fps = Tokens::get().motion.ambient_fps_unfocused.max(1);
    ambient_interval(tier, frame_ms).max(Duration::from_secs_f32(1.0 / fps as f32))
}

/// A running average of the time a frame takes to build, in milliseconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameCost {
    pub ms: f32,
    /// The weight of the newest frame.
    pub weight: f32,
}

impl Default for FrameCost {
    fn default() -> Self {
        FrameCost {
            ms: 0.0,
            weight: 0.1,
        }
    }
}

impl FrameCost {
    pub fn add(&mut self, ms: f32) {
        self.ms = if self.ms == 0.0 {
            ms
        } else {
            self.ms + (ms - self.ms) * self.weight
        };
    }
}

/// Where the working indicator's dot is along the lower bar, 0 at the left end to 1 at the
/// hole and back, `elapsed` seconds after the turn started: `in_out` each way over
/// `working_ms`. In the reduced tier the position steps 4 times a second (no
/// interpolation between the steps).
pub fn working_phase(tier: Tier, elapsed: f32) -> f32 {
    let m = &Tokens::get().motion;
    let period = m.working_ms as f32 / 1000.0;
    let mut t = elapsed.max(0.0);
    if tier == Tier::Reduced {
        let step = 1.0 / m.spinner_fps_reading.max(1) as f32;
        t = (t / step).floor() * step;
    }
    let p = (t % period) / period * 2.0;
    let there = if p <= 1.0 { p } else { 2.0 - p };
    Curve::in_out().at(there)
}

/// The working indicator's light `elapsed` seconds after the turn started: where the dot
/// is ([`working_phase`]) and where its trail begins, where the dot was `working_trail_ms`
/// before. In the reduced tier there is no trail (both are the dot), and when `still` (the
/// user asked for reduced motion) the light rests at the hole, 1.
pub fn working_light(tier: Tier, elapsed: f32, still: bool) -> (f32, f32) {
    if still {
        return (1.0, 1.0);
    }
    let at = working_phase(tier, elapsed);
    if tier == Tier::Reduced {
        return (at, at);
    }
    let trail = Tokens::get().motion.working_trail_ms as f32 / 1000.0;
    (at, working_phase(tier, (elapsed - trail).max(0.0)))
}

// ---------------------------------------------------------------------------------------
// The launch animation

/// The launch's dots (ui-spec.md 6.14): each lit dot of a map leaves a corner of the screen
/// and spirals clockwise into its place, inner dots first. Pure, shared by the terminal
/// (`crates/low-tui/src/intro.rs`), the egui app (`ui/intro.rs`) and, ported, the macOS app;
/// `tests/fixtures/ui/intro-vectors.json` pins it.
///
/// Dot space is square: in the terminal one dot is two columns by one row. Angles are in
/// screen space (y down), so increasing angle is clockwise.
pub mod intro {
    use super::{ease_out_cubic, ease_out_expo};
    use std::f32::consts::{PI, TAU};

    /// The seed of every launch: the same spiral each time.
    pub const SEED: u64 = 0x4c4f_5721;
    /// How far a dot's start is jittered from its corner, in dots.
    pub const JITTER: f32 = 3.0;
    /// The share of the assemble time over which the dots' starts are spread by rank.
    pub const STAGGER: f32 = 0.45;
    /// The share of the assemble time one dot travels.
    pub const TRAVEL: f32 = 0.55;

    /// A deterministic xorshift64 stream: `unit` gives values in `[0, 1)`.
    #[derive(Clone, Copy, Debug)]
    pub struct XorShift(pub u64);

    impl XorShift {
        pub fn unit(&mut self) -> f32 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            ((x >> 11) as f64 / (1u64 << 53) as f64) as f32
        }
    }

    /// One dot's flight.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Dot {
        /// Where it lands.
        pub target: [f32; 2],
        /// Where it leaves from: its corner, jittered.
        pub start: [f32; 2],
        /// Polar form about the centre: start and target radius and angle.
        pub r0: f32,
        pub a0: f32,
        pub r1: f32,
        pub a1: f32,
        /// The clockwise angle it travels: `a1 - a0` into (-π, π], plus one whole turn, so
        /// it leaves its corner and lands on its target.
        pub sweep: f32,
        /// Its random number in `[0, 1)`, for what varies per dot (a glyph's flicker).
        pub u: f32,
        /// Its place in landing order, inner first, from 0.
        pub rank: usize,
    }

    /// How far along a dot is.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Glyph {
        /// `·`, below half way.
        Faint,
        /// `•`, below 0.9.
        Mid,
        /// `●`, after.
        Full,
    }

    impl Glyph {
        pub fn of(tau: f32) -> Glyph {
            if tau < 0.5 {
                Glyph::Faint
            } else if tau < 0.9 {
                Glyph::Mid
            } else {
                Glyph::Full
            }
        }

        /// The terminal's character.
        pub fn char(self) -> char {
            match self {
                Glyph::Faint => '·',
                Glyph::Mid => '•',
                Glyph::Full => '●',
            }
        }
    }

    /// A dot at one moment.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Sample {
        pub pos: [f32; 2],
        /// Its own progress, 0 to 1.
        pub tau: f32,
        /// Its glyph, which also picks its colour: `text_disabled`, `text_muted`, `text`.
        pub glyph: Glyph,
    }

    /// The flights of a map's dots.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Intro {
        pub centre: [f32; 2],
        /// The assemble phase, in seconds.
        pub assemble: f32,
        pub dots: Vec<Dot>,
    }

    fn normalise(a: f32) -> f32 {
        // Into (-π, π].
        let mut a = a % TAU;
        if a <= -PI {
            a += TAU;
        } else if a > PI {
            a -= TAU;
        }
        a
    }

    impl Intro {
        /// The flights of dots landing on `targets` (in dot space), about `centre`, each
        /// leaving corner `i mod 4` of `corners` (top-left, top-right, bottom-right,
        /// bottom-left). The stream gives, per dot in order: `u`, then the x and y jitter.
        pub fn new(
            targets: &[[f32; 2]],
            centre: [f32; 2],
            corners: [[f32; 2]; 4],
            assemble: f32,
            seed: u64,
        ) -> Intro {
            let mut rng = XorShift(seed.max(1));
            let polar = |p: [f32; 2]| {
                let (dx, dy) = (p[0] - centre[0], p[1] - centre[1]);
                (dx.hypot(dy), dy.atan2(dx))
            };
            let mut dots: Vec<Dot> = targets
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let u = rng.unit();
                    let jx = (rng.unit() * 2.0 - 1.0) * JITTER;
                    let jy = (rng.unit() * 2.0 - 1.0) * JITTER;
                    let c = corners[i % 4];
                    let start = [c[0] + jx, c[1] + jy];
                    let (r0, a0) = polar(start);
                    let (r1, a1) = polar(*t);
                    Dot {
                        target: *t,
                        start,
                        r0,
                        a0,
                        r1,
                        a1,
                        sweep: normalise(a1 - a0) + TAU,
                        u,
                        rank: 0,
                    }
                })
                .collect();
            let mut order: Vec<usize> = (0..dots.len()).collect();
            order.sort_by(|a, b| dots[*a].r1.total_cmp(&dots[*b].r1).then(a.cmp(b)));
            for (rank, i) in order.into_iter().enumerate() {
                dots[i].rank = rank;
            }
            Intro {
                centre,
                assemble,
                dots,
            }
        }

        /// Dot `i`'s own progress at `t` seconds.
        pub fn tau(&self, i: usize, t: f32) -> f32 {
            let n = self.dots.len().max(1) as f32;
            let d = &self.dots[i];
            let delay = STAGGER * self.assemble * d.rank as f32 / n;
            ((t - delay) / (TRAVEL * self.assemble)).clamp(0.0, 1.0)
        }

        /// Dot `i` at progress `tau`.
        pub fn at_tau(&self, i: usize, tau: f32) -> [f32; 2] {
            let d = &self.dots[i];
            if tau >= 1.0 {
                return d.target;
            }
            let r = d.r0 + (d.r1 - d.r0) * ease_out_expo(tau);
            let a = d.a1 - d.sweep * (1.0 - ease_out_cubic(tau));
            [self.centre[0] + r * a.cos(), self.centre[1] + r * a.sin()]
        }

        /// Dot `i` at `t` seconds.
        pub fn sample(&self, i: usize, t: f32) -> Sample {
            let tau = self.tau(i, t);
            Sample {
                pos: self.at_tau(i, tau),
                tau,
                glyph: Glyph::of(tau),
            }
        }

        /// The two trailing `·` behind dot `i`: where it was at `tau - 0.04` and
        /// `tau - 0.08`, while it moves.
        pub fn trail(&self, i: usize, t: f32) -> Vec<[f32; 2]> {
            let tau = self.tau(i, t);
            if tau <= 0.0 || tau >= 1.0 {
                return Vec::new();
            }
            [0.04, 0.08]
                .iter()
                .filter(|d| tau - **d > 0.0)
                .map(|d| self.at_tau(i, tau - d))
                .collect()
        }

        /// Every dot has landed.
        pub fn done(&self, t: f32) -> bool {
            t >= self.assemble
        }
    }

    /// The targets of a dot map's lit dots, centred on `centre` in dot space.
    pub fn targets(map: &crate::brand::DotMap, centre: [f32; 2]) -> Vec<[f32; 2]> {
        let (w, h) = (map.cols as f32, map.rows as f32);
        map.lit()
            .into_iter()
            .map(|(c, r)| {
                [
                    centre[0] + c as f32 + 0.5 - w / 2.0,
                    centre[1] + r as f32 + 0.5 - h / 2.0,
                ]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_run_from_zero_to_one_and_match_their_tokens() {
        for c in [
            Curve::enter(),
            Curve::in_out(),
            Curve::exit(),
            Curve::LINEAR,
        ] {
            assert_eq!(c.at(0.0), 0.0);
            assert_eq!(c.at(1.0), 1.0);
            let mut last = 0.0;
            for i in 1..100 {
                let y = c.at(i as f32 / 100.0);
                assert!(y >= last - 1e-4, "{c:?} goes back at {i}");
                last = y;
            }
        }
        assert!((Curve::LINEAR.at(0.3) - 0.3).abs() < 1e-5);
        // enter starts fast, exit starts slow, in_out is symmetric.
        assert!(Curve::enter().at(0.2) > 0.5 && Curve::exit().at(0.2) < 0.1);
        let io = Curve::in_out();
        assert!((io.at(0.5) - 0.5).abs() < 1e-3);
        assert!((io.at(0.25) + io.at(0.75) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn springs_arrive_and_snap_to_their_target() {
        for spring in [Spring::snappy(), Spring::smooth(), Spring::gentle()] {
            let mut s = SpringState::at(0.0);
            let mut frames = 0;
            while !s.step(spring, 100.0, 1.0 / 60.0, Settle::POINTS) {
                frames += 1;
                assert!(frames < 240, "{spring:?} never settles");
            }
            assert_eq!(s, SpringState::at(100.0));
            // About its response, a little more for the softer ones.
            let secs = frames as f32 / 60.0;
            assert!(
                secs > spring.response * 0.8 && secs < spring.response * 4.0,
                "{secs}"
            );
        }
        // Critical damping never overshoots; the gentle spring does a little.
        let mut s = SpringState::at(0.0);
        let mut over = 0.0f32;
        while !s.step(Spring::smooth(), 1.0, 1.0 / 120.0, Settle::UNIT) {
            over = over.max(s.x - 1.0);
        }
        assert!(over < 1e-3, "{over}");
        let mut s = SpringState::at(0.0);
        let mut over = 0.0f32;
        while !s.step(Spring::gentle(), 1.0, 1.0 / 120.0, Settle::UNIT) {
            over = over.max(s.x - 1.0);
        }
        assert!(over > 0.0 && over < 0.1, "{over}");
    }

    #[test]
    fn a_long_frame_is_clamped() {
        let (mut a, mut b) = (SpringState::at(0.0), SpringState::at(0.0));
        a.step(Spring::snappy(), 10.0, 5.0, Settle::POINTS);
        b.step(Spring::snappy(), 10.0, MAX_DT, Settle::POINTS);
        assert_eq!(a, b);
    }

    #[test]
    fn tweens_end_on_their_target_and_at_once_when_reduced() {
        let t = Tween {
            from: 0.0,
            to: 8.0,
            duration: 0.2,
            curve: Curve::enter(),
        };
        assert_eq!(t.at(0.0), 0.0);
        assert_eq!(t.at(0.2), 8.0);
        assert!(t.at(0.1) > 4.0 && !t.done(0.1) && t.done(0.25));
        let now = Tween { duration: 0.0, ..t };
        assert_eq!(now.at(0.0), 8.0);
        assert_eq!(Tier::Reduced.duration(200), Duration::ZERO);
        assert_eq!(Tier::Full.duration(200), Duration::from_millis(200));
    }

    #[test]
    fn the_tier_follows_the_setting_the_system_and_the_machine() {
        use MotionSetting::*;
        assert_eq!(Tier::choose(Auto, false, false, false), Tier::Full);
        assert_eq!(Tier::choose(Auto, false, false, true), Tier::Balanced);
        assert_eq!(Tier::choose(Auto, true, false, false), Tier::Reduced);
        assert_eq!(Tier::choose(Auto, false, true, false), Tier::Reduced);
        assert_eq!(Tier::choose(Full, false, false, true), Tier::Full);
        assert_eq!(Tier::choose(Full, true, false, false), Tier::Reduced);
        assert_eq!(Tier::choose(Reduced, false, false, false), Tier::Reduced);
        assert_eq!(Tier::choose(Balanced, false, false, false), Tier::Balanced);
        assert_eq!(
            (Tier::Full.ambient_fps(), Tier::Balanced.ambient_fps()),
            (30, 15)
        );
        assert_eq!(Tier::Reduced.ambient_fps(), 4);
        assert_eq!(Tier::Full.stream_layouts_per_s(true), 20);
        assert!(!Tier::Reduced.stream_reveal() && Tier::Balanced.stream_reveal());
        let json = serde_json::to_string(&MotionSetting::Auto).unwrap();
        assert_eq!(json, "\"auto\"");
    }

    #[test]
    fn nothing_live_asks_for_no_frame() {
        let live = |transitions, ambient, visible| Live {
            transitions,
            ambient,
            visible,
        };
        assert_eq!(
            next_repaint(Tier::Full, live(0, 0, true), 3.0),
            Repaint::Idle
        );
        assert_eq!(
            next_repaint(Tier::Full, live(2, 1, true), 3.0),
            Repaint::Now
        );
        // Hidden: nothing, whatever is live.
        assert_eq!(
            next_repaint(Tier::Full, live(2, 1, false), 3.0),
            Repaint::Idle
        );
        assert_eq!(live(2, 1, false).count(), 0);
        // Balanced caps transitions at 60 a second.
        let sixty = Repaint::After(Duration::from_secs_f32(1.0 / 60.0));
        assert_eq!(next_repaint(Tier::Balanced, live(1, 0, true), 3.0), sixty);
        // Reduced: transitions end at once, so only the stepped indicator asks.
        assert_eq!(
            next_repaint(Tier::Reduced, live(1, 0, true), 3.0),
            Repaint::Idle
        );
        let four = Repaint::After(Duration::from_secs_f32(0.25));
        assert_eq!(next_repaint(Tier::Reduced, live(0, 1, true), 3.0), four);
    }

    #[test]
    fn ambient_frames_keep_to_their_share_of_a_core() {
        let ms = |d: Duration| d.as_secs_f32() * 1000.0;
        // Cheap frames: 30 a second.
        let fast = ambient_interval(Tier::Full, 1.0);
        assert!((fast.as_secs_f32() - 1.0 / 30.0).abs() < 1e-4);
        // A 3 ms frame at 8 % of a core: one every 37.5 ms, 26.7 a second.
        let mid = ambient_interval(Tier::Full, 3.0);
        assert!((ms(mid) - 37.5).abs() < 1e-2, "{mid:?}");
        // Dearer frames stop at the floor: 20 a second. Before the floor a 6 ms frame
        // gave one every 75 ms (13.3 a second) and a 30 ms frame, a long transcript, one
        // every 375 ms (2.7 a second), which reads as a still picture.
        for frame in [6.0, 30.0, 120.0] {
            let d = ambient_interval(Tier::Full, frame);
            assert!((ms(d) - 50.0).abs() < 1e-2, "{frame} ms: {d:?}");
        }
        // Balanced: 15 a second at most, and at least.
        let fifteen = 1000.0 / 15.0;
        assert!((ms(ambient_interval(Tier::Balanced, 1.0)) - fifteen).abs() < 1e-2);
        assert!((ms(ambient_interval(Tier::Balanced, 30.0)) - fifteen).abs() < 1e-2);
        // Reduced: the stepped glyph's 4 a second, whatever a frame costs.
        assert!((ms(ambient_interval(Tier::Reduced, 30.0)) - 250.0).abs() < 1e-2);
        // An unfocused window: 12 a second, never the 4 that looked frozen.
        let away = ambient_interval_unfocused(Tier::Full, 1.0);
        assert!((ms(away) - 1000.0 / 12.0).abs() < 1e-2, "{away:?}");
        assert_eq!(
            ambient_interval_unfocused(Tier::Reduced, 1.0),
            ambient_interval(Tier::Reduced, 1.0)
        );
        assert!(ambient_interval(Tier::Balanced, 1.0) > fast);
        let mut cost = FrameCost::default();
        cost.add(4.0);
        assert_eq!(cost.ms, 4.0);
        cost.add(14.0);
        assert!((cost.ms - 5.0).abs() < 1e-4);
    }

    #[test]
    fn the_working_light_trails_and_rests_when_still() {
        // Going out, the trail is behind the dot; coming back, ahead of it in phase.
        let (at, from) = working_light(Tier::Full, 0.4, false);
        assert!(from < at, "{from} {at}");
        let (at, from) = working_light(Tier::Full, 1.2, false);
        assert!(from > at, "{from} {at}");
        // Reduced: no trail. Still: at the hole.
        let (at, from) = working_light(Tier::Reduced, 0.4, false);
        assert_eq!(at, from);
        assert_eq!(working_light(Tier::Full, 0.4, true), (1.0, 1.0));
        assert_eq!(working_light(Tier::Reduced, 0.9, true), (1.0, 1.0));
    }

    #[test]
    fn the_working_dot_glides_there_and_back() {
        assert_eq!(working_phase(Tier::Full, 0.0), 0.0);
        assert!((working_phase(Tier::Full, 0.8) - 1.0).abs() < 1e-4);
        assert!(working_phase(Tier::Full, 1.6) < 1e-3);
        let a = working_phase(Tier::Full, 0.3);
        assert!(a > 0.0 && a < 1.0);
        // Reduced: steps, 4 a second.
        assert_eq!(
            working_phase(Tier::Reduced, 0.3),
            working_phase(Tier::Reduced, 0.26)
        );
        assert_ne!(
            working_phase(Tier::Reduced, 0.3),
            working_phase(Tier::Reduced, 0.55)
        );
    }

    #[test]
    fn the_intro_spirals_every_dot_into_place_inner_first() {
        use crate::brand::DotMap;
        let map = DotMap::one();
        let centre = [40.0, 12.0];
        let targets = intro::targets(&map, centre);
        assert_eq!(targets.len(), map.count());
        let corners = [[0.0, 0.0], [80.0, 0.0], [80.0, 24.0], [0.0, 24.0]];
        let it = intro::Intro::new(&targets, centre, corners, 1.2, intro::SEED);
        assert_eq!(
            it,
            intro::Intro::new(&targets, centre, corners, 1.2, intro::SEED)
        );
        for i in 0..targets.len() {
            let s0 = it.sample(i, 0.0);
            let start = it.dots[i].start;
            assert!((s0.pos[0] - start[0]).abs() < 1e-3 && (s0.pos[1] - start[1]).abs() < 1e-3);
            assert_eq!(s0.glyph, intro::Glyph::Faint);
            let end = it.sample(i, 1.2);
            assert_eq!(end.pos, targets[i]);
            assert_eq!((end.tau, end.glyph), (1.0, intro::Glyph::Full));
            assert!(it.dots[i].sweep > 0.0, "clockwise");
            assert!(it.trail(i, 1.2).is_empty());
        }
        // Inner dots start first.
        let inner = (0..targets.len()).min_by_key(|i| it.dots[*i].rank).unwrap();
        let outer = (0..targets.len()).max_by_key(|i| it.dots[*i].rank).unwrap();
        assert!(it.tau(inner, 0.3) > it.tau(outer, 0.3));
        assert_eq!(it.tau(outer, 0.3), 0.0);
        assert!(it.done(1.2) && !it.done(1.0));
        assert_eq!(intro::Glyph::of(0.6).char(), '•');
    }
}
