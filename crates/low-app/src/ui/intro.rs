//! The launch animation (ui-spec.md 6.14, plan-frontier 2.5): the mark's 910 dots spiral
//! in from the corners (`low_view::motion::Intro` on the 2x map), lock into the solid
//! mark, and dock into the sidebar's brand row while the interface fades in beneath.
//!
//! | Phase | Time | What |
//! |---|---|---|
//! | Assemble | 0–1.10 s | The dots leave the window's corners and spiral in, inner first; each grows from 0.4 to 1.0 of its radius and fades in, `text_disabled` to `text_strong` |
//! | Lock | 1.10–1.35 s | The radii grow until the gaps close and the matrix cross-fades to the solid mark; the hole gives one ring pulse in `accent` |
//! | Dock | 1.35–1.85 s | The mark and the wordmark move and scale on `gentle` to the brand row's own place, landing exactly; the interface fades in beneath over 300 ms |
//! | Hand-off | 1.85–2.00 s | The brand row draws its own lockup beneath, and the launch's copy fades out over it |
//!
//! The mark assembles in the middle of the chat area, between the docked panes at the
//! widths they open to ([`note_pane`]), not of the whole window; the dots still come from
//! the window's corners. The dock's target is where the sidebar drew the brand row's mark
//! this frame. With no brand row on screen (the sidebar is closed), the lockup fades where
//! it is.
//! Its first frame is the app's first frame (the host and the session index load behind
//! it). A key, typed text or a click jumps to the docked state and ends it within 120 ms;
//! the key still reaches what has the focus. The reduced tier is a 200 ms fade of the
//! still mark (`low_memory.launch_fade_ms`); low-memory mode has none (the shell drops it).
//! While it runs it registers a transition every frame, so frames come at the display's
//! rate; it ends within `motion.intro_max_ms` and leaves nothing live. It is painted on a
//! layer of its own above everything and adds no accessibility node.

use crate::ui::motion::{self, Motion};
use crate::ui::theme::Look;
use egui::epaint::{Mesh, PathShape, PathStroke, Vertex, WHITE_UV};
use egui::{Color32, Context, Id, LayerId, Order, Painter, Pos2, Rect, Stroke, Vec2, vec2};
use low_core::config::AppConfig;
use low_types::IntroSetting;
use low_view::UiPrefs;
use low_view::brand::{DotMap, MARK, logo_pieces};
use low_view::group::Pane;
use low_view::motion::intro::{self as flight, SEED};
use low_view::motion::{Curve, Settle, Spring, SpringState, Tier};
use std::path::Path;
use std::sync::LazyLock;

/// Whether the launch animation is due when the app starts: `[app] intro` (`always`, the
/// default; `once` per LOW minor version, by `ui.toml`'s `intro_seen`; `never`). The
/// shell leaves it out in low-memory mode; `--self-test` plays it only in its `launch`
/// case.
pub fn due(app: &AppConfig, prefs: &UiPrefs) -> bool {
    prefs.intro_due(app.intro, env!("CARGO_PKG_VERSION"))
}

/// Record that the launch animation played, when `[app] intro` is `once`, so it is not
/// due again until the next minor version. The shell calls it once the intro has ended.
pub fn played(app: &AppConfig, prefs_file: &Path) -> std::io::Result<()> {
    if app.intro == IntroSetting::Once {
        UiPrefs::mark_intro_seen(prefs_file, env!("CARGO_PKG_VERSION"))?;
    }
    Ok(())
}

/// The end of the assemble phase, in seconds.
pub const ASSEMBLE: f32 = 1.10;
/// The end of the lock phase.
pub const LOCK: f32 = 1.35;
/// The end of the dock phase: the lockup has landed on the brand row's.
pub const DOCK: f32 = 1.85;
/// Then the hand-off: the brand row draws its own lockup, and after a frame or two (so it
/// is surely there beneath) the launch's copy fades out over it.
const HANDOFF_DELAY: f32 = 0.03;
const HANDOFF: f32 = 0.12;
/// The end of the hand-off: the animation is over.
pub const END: f32 = DOCK + HANDOFF_DELAY + HANDOFF;
/// The cross-fade from dots to the solid mark, from `LOCK_FADE_AT`.
const LOCK_FADE_AT: f32 = 1.15;
const LOCK_FADE: f32 = 0.20;
/// The interface fades in beneath over this long, from the start of the dock.
const REVEAL: f32 = 0.30;
/// The hole's ring pulse.
const PULSE_AT: f32 = 1.15;
const PULSE: f32 = 0.40;
/// A skip ends the animation this long after the key or click.
pub const SKIP: f32 = 0.12;
/// The map's columns and rows are fitted into the window by these: the pitch is
/// `min(w / 90, h / 40)`, so the mark is at most 0.6 of the window wide.
const FIT_COLS: f32 = 90.0;
const FIT_ROWS: f32 = 40.0;
/// The mark is never wider than this.
const MAX_MARK_W: f32 = 520.0;
/// A landed dot's radius and the radius that closes the gaps, in pitches.
const DOT_R: f32 = 0.36;
const LOCKED_R: f32 = 0.62;
/// The grid the hinted mark (`[grid16]`, the icon's) is drawn on: 16 wide.
const GRID: f32 = 16.0;

/// One run of the launch animation, from the app's first frame.
#[derive(Debug, Default)]
pub struct Intro {
    /// When it started: the motion clock and the input clock, from its first frame.
    started: Option<(f64, f64)>,
    /// A click or a key asked to jump to the end; when (seconds into it).
    skipped: Option<f32>,
    /// [`Intro::skip`] was called: the skip starts on the next frame.
    skip_asked: bool,
    /// The flights of the dots, for the window size they were made for.
    flights: Option<Flights>,
}

#[derive(Debug)]
struct Flights {
    screen: Rect,
    /// The chat area, whose middle the mark assembles in.
    chat: Rect,
    /// Points per dot.
    pitch: f32,
    intro: flight::Intro,
}

impl Flights {
    /// The flights from the corners of `screen` to the mark in the middle of `chat`, the
    /// mark fitted into the chat area.
    fn new(screen: Rect, chat: Rect) -> Flights {
        let pitch = (chat.width() / FIT_COLS)
            .min(chat.height() / FIT_ROWS)
            .min(MAX_MARK_W / DOTS.cols as f32)
            .max(0.5);
        let (w, h) = (screen.width() / pitch, screen.height() / pitch);
        let mid = (chat.center() - screen.min) / pitch;
        let centre = [mid.x, mid.y];
        let targets = flight::targets(&DOTS, centre);
        let corners = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
        Flights {
            screen,
            chat,
            pitch,
            intro: flight::Intro::new(&targets, centre, corners, ASSEMBLE, SEED),
        }
    }

    fn at(&self, p: [f32; 2]) -> Pos2 {
        self.screen.min + vec2(p[0], p[1]) * self.pitch
    }

    /// Where the solid mark sits while it is big: in the middle of the chat area, as wide
    /// as the map.
    fn big(&self) -> Place {
        let scale = DOTS.cols as f32 * self.pitch / GRID;
        let c = self.chat.center();
        Place {
            origin: c - vec2(GRID / 2.0, *MARK_MID_Y) * scale,
            scale,
        }
    }
}

static DOTS: LazyLock<DotMap> = LazyLock::new(DotMap::two);

/// The vertical middle of the hinted mark on its grid.
static MARK_MID_Y: LazyLock<f32> = LazyLock::new(|| {
    let g = &MARK.grid16;
    (g.upper.y0 + g.lower.y1) / 2.0
});

/// Where the lockup is drawn: the top-left of its 16 grid and points per grid unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub origin: Pos2,
    pub scale: f32,
}

impl Place {
    fn lerp(a: Place, b: Place, k: f32) -> Place {
        Place {
            origin: a.origin + (b.origin - a.origin) * k,
            // Scale moves in proportion, so the mark shrinks evenly.
            scale: (a.scale.ln() + (b.scale.ln() - a.scale.ln()) * k).exp(),
        }
    }

    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }
}

impl Intro {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw this frame of it over the window, after everything else; `false` once it has
    /// ended, when the shell drops it.
    pub fn show(&mut self, ui: &mut egui::Ui, look: &Look) -> bool {
        let ctx = ui.ctx().clone();
        let clock = Motion::clock(&ctx);
        let time = ctx.input(|i| i.time);
        let (c0, t0) = *self.started.get_or_insert((clock, time));
        // Whichever clock ran further: it ends however either behaves.
        let e = (clock - c0).max(time - t0).max(0.0) as f32;
        if self.skipped.is_none() && (self.skip_asked || skip_input(&ctx)) {
            self.skipped = Some(e);
        }
        let screen = ctx.content_rect();
        let chat = chat_area(&ctx, screen);
        if self
            .flights
            .as_ref()
            .is_none_or(|f| f.screen != screen || f.chat != chat)
        {
            self.flights = Some(Flights::new(screen, chat));
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Debug, Id::unique("low-intro")));
        let reduced = look.motion == Tier::Reduced || !look.transitions();
        let step = if reduced {
            self.reduced(&painter, look, e)
        } else {
            self.full(&ctx, &painter, look, e)
        };
        if step == Step::Playing {
            brand_hidden(&ctx);
        }
        let more = step != Step::Over;
        if more {
            if reduced {
                // The reduced tier's scheduler draws no frames for transitions: the fade
                // asks for its own, for its 200 ms.
                ctx.request_repaint();
            } else {
                Motion::transition(&ctx);
            }
        }
        more
    }

    /// The reduced tier: the still mark, centred, fading out with the veil.
    fn reduced(&self, painter: &Painter, look: &Look, e: f32) -> Step {
        let fade = look.tokens().low_memory.launch_fade_ms.max(1) as f32 / 1000.0;
        let a = 1.0 - (e / fade).clamp(0.0, 1.0);
        if a <= 0.0 {
            return Step::Over;
        }
        let c = look.colors();
        let f = self.flights.as_ref().expect("made above");
        painter.rect_filled(f.screen, 0.0, c.background.gamma_multiply(a));
        paint_mark(painter, f.big(), c.text_strong.gamma_multiply(a));
        Step::Playing
    }

    fn full(&self, ctx: &Context, painter: &Painter, look: &Look, e: f32) -> Step {
        let c = look.colors();
        let f = self.flights.as_ref().expect("made above");
        let big = f.big();
        let dock = dock_target(ctx);
        // A skip: from where it is to the docked state in `SKIP`, the veil fading out.
        if let Some(at) = self.skipped {
            let k = ((e - at) / SKIP).clamp(0.0, 1.0);
            if k >= 1.0 {
                return Step::Over;
            }
            let veil = veil(at) * (1.0 - k);
            painter.rect_filled(f.screen, 0.0, c.background.gamma_multiply(veil));
            match dock {
                Some(docked) => {
                    let from = Place::lerp(big, docked, dock_progress(at.min(DOCK) - LOCK));
                    let place = Place::lerp(from, docked, Curve::exit().at(k));
                    paint_lockup(painter, place, c.text_strong, 1.0);
                }
                None => paint_mark(painter, big, c.text_strong.gamma_multiply(veil)),
            }
            return Step::Playing;
        }
        if e >= END {
            return Step::Over;
        }
        // Landed: the brand row draws its own lockup beneath; this copy fades out over it.
        if e >= DOCK {
            if let Some(docked) = dock {
                let a = 1.0 - ((e - DOCK - HANDOFF_DELAY) / HANDOFF).clamp(0.0, 1.0);
                paint_lockup(painter, docked, c.text_strong.gamma_multiply(a), 1.0);
            }
            return Step::HandingOff;
        }
        painter.rect_filled(f.screen, 0.0, c.background.gamma_multiply(veil(e)));
        let solid = ((e - LOCK_FADE_AT) / LOCK_FADE).clamp(0.0, 1.0);
        // The dots, until the solid mark covers them.
        if solid < 1.0 {
            let grow = Curve::enter().at(((e - ASSEMBLE) / (LOCK - ASSEMBLE)).clamp(0.0, 1.0));
            let full_r = f.pitch * (DOT_R + (LOCKED_R - DOT_R) * grow);
            for i in 0..f.intro.dots.len() {
                let s = f.intro.sample(i, e);
                if s.tau <= 0.0 {
                    continue;
                }
                let fade_in = (s.tau / 0.3).min(1.0) * (1.0 - solid);
                let ink = motion::mix(c.text_disabled, c.text_strong, s.tau);
                let r = full_r * (0.4 + 0.6 * s.tau);
                for (k, p) in f.intro.trail(i, e).into_iter().enumerate() {
                    let a = fade_in * if k == 0 { 0.35 } else { 0.18 };
                    painter.circle_filled(f.at(p), r * 0.6, c.text_disabled.gamma_multiply(a));
                }
                painter.circle_filled(f.at(s.pos), r, ink.gamma_multiply(fade_in));
            }
        }
        // The solid mark and, once it docks, the wordmark beside it; with nowhere to dock,
        // it fades where it is, with the veil.
        let (place, fading) = match dock {
            Some(docked) => (Place::lerp(big, docked, dock_progress(e - LOCK)), 1.0),
            None => (big, veil(e)),
        };
        if solid > 0.0 {
            let word = ((e - LOCK) / 0.25).clamp(0.0, 1.0);
            paint_mark(painter, place, c.text_strong.gamma_multiply(solid * fading));
            if word > 0.0 {
                paint_wordmark(painter, place, c.text_strong.gamma_multiply(word * fading));
            }
        }
        // One ring pulse at the hole, in the light's colour.
        let p = (e - PULSE_AT) / PULSE;
        if (0.0..1.0).contains(&p) {
            let h = MARK.grid16.hole;
            let centre = place.at(h.cx, h.cy);
            let r = h.r * place.scale * (1.0 + 1.2 * Curve::enter().at(p));
            let a = (1.0 - p) * (1.0 - p);
            let w = (h.r * place.scale * 0.35).max(1.5);
            painter.circle_stroke(centre, r, Stroke::new(w, c.accent.gamma_multiply(a)));
        }
        Step::Playing
    }

    /// Jump to the docked state (a click or a key, ui-spec.md 6.14).
    pub fn skip(&mut self) {
        self.skip_asked = true;
    }

    /// A click or a key asked it to end.
    pub fn skipped(&self) -> bool {
        self.skip_asked || self.skipped.is_some()
    }

    /// Seconds since its first frame, `None` before it.
    pub fn elapsed(&self, now: f64) -> Option<f64> {
        self.started.map(|(_, t)| (now - t).max(0.0))
    }
}

/// What a frame of the launch left the brand row to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// The launch draws the brand row's lockup: the row leaves its own out.
    Playing,
    /// The row draws its own lockup beneath the launch's fading copy.
    HandingOff,
    /// It has ended.
    Over,
}

/// How opaque the veil over the interface is `e` seconds in: whole until the dock, then
/// gone over `REVEAL`.
fn veil(e: f32) -> f32 {
    1.0 - Curve::in_out().at(((e - LOCK) / REVEAL).clamp(0.0, 1.0))
}

/// How far the dock has gone `e` seconds into it, 0 to 1: a `gentle` spring from rest.
/// `gentle` has not quite settled when the dock ends (about 0.6 % over); that rest is taken
/// up evenly along the way, so the dock lands exactly on its target, with no jump.
pub fn dock_progress(e: f32) -> f32 {
    let d = DOCK - LOCK;
    if e <= 0.0 {
        return 0.0;
    }
    if e >= d {
        return 1.0;
    }
    let u = e / d;
    spring(e) + (1.0 - spring(d)) * u * u * (3.0 - 2.0 * u)
}

/// The shared `gentle` spring from 0 towards 1 after `e` seconds, never snapped.
fn spring(e: f32) -> f32 {
    let never = Settle {
        distance: 0.0,
        speed: 0.0,
    };
    let mut s = SpringState::at(0.0);
    let mut left = e;
    while left > 0.0 {
        let h = left.min(1.0 / 120.0);
        s.step(Spring::gentle(), 1.0, h, never);
        left -= h;
    }
    s.x
}

/// A key pressed, text typed or pasted, or a button pressed this frame.
fn skip_input(ctx: &Context) -> bool {
    ctx.input(|i| {
        i.events.iter().any(|e| {
            matches!(
                e,
                egui::Event::Key { pressed: true, .. }
                    | egui::Event::Text(_)
                    | egui::Event::Paste(_)
                    | egui::Event::PointerButton { pressed: true, .. }
            )
        })
    })
}

// ---------------------------------------------------------------------------------------
// The brand row's place, shared with the sidebar

fn dock_id() -> Id {
    Id::unique("low-intro-dock")
}

fn hidden_id() -> Id {
    Id::unique("low-intro-brand-hidden")
}

/// The sidebar drew its brand row's mark with this top-left and size this frame.
pub fn set_dock(ctx: &Context, mark_origin: Pos2, mark_width: f32) {
    let pass = ctx.cumulative_pass_nr();
    let place = Place {
        origin: mark_origin,
        scale: mark_width / GRID,
    };
    ctx.data_mut(|d| d.insert_temp(dock_id(), (pass, place)));
}

/// A docked pane's width when it is open, 0 while it is closed or closing, as
/// `panes::slide` remembers it this frame: the launch assembles between the panes.
pub fn note_pane(ctx: &Context, pane: Pane, width: f32) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(pane_id(pane), (pass, width)));
}

/// The chat area of `screen`: between the sidebar and the inspector at the widths they
/// open to, as noted this frame or the one before (a pane not noted is closed).
pub fn chat_area(ctx: &Context, screen: Rect) -> Rect {
    let pass = ctx.cumulative_pass_nr();
    let width = |pane| {
        ctx.data(|d| d.get_temp::<(u64, f32)>(pane_id(pane)))
            .filter(|(p, _)| p + 1 >= pass)
            .map_or(0.0, |(_, w)| w.max(0.0))
    };
    let left = (screen.left() + width(Pane::Sidebar)).min(screen.right());
    let right = (screen.right() - width(Pane::Inspector)).max(left);
    Rect::from_x_y_ranges(left..=right, screen.y_range())
}

fn pane_id(pane: Pane) -> Id {
    match pane {
        Pane::Sidebar => Id::unique("low-intro-sidebar"),
        Pane::Inspector => Id::unique("low-intro-inspector"),
    }
}

/// Where the brand row's mark was drawn this frame or the one before.
pub fn dock_target(ctx: &Context) -> Option<Place> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<(u64, Place)>(dock_id()))
        .filter(|(p, _)| p + 1 >= pass)
        .map(|(_, place)| place)
}

fn brand_hidden(ctx: &Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(hidden_id(), pass));
}

/// The launch animation draws the brand row's mark this frame (it was still running
/// last frame): the sidebar leaves its own out.
pub fn hides_brand(ctx: &Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(hidden_id()))
        .is_some_and(|p| p + 1 >= pass)
}

// ---------------------------------------------------------------------------------------
// The lockup as vectors

/// The mark's convex pieces on the 16 grid, as the icon draws them.
static PIECES: LazyLock<Vec<Vec<[f32; 2]>>> = LazyLock::new(|| logo_pieces(&MARK.grid16));

/// The wordmark on the 16 grid: triangles to fill, and outlines to stroke for a smooth edge.
struct Word {
    points: Vec<[f32; 2]>,
    triangles: Vec<u32>,
    outlines: Vec<Vec<[f32; 2]>>,
}

static WORD: LazyLock<Word> = LazyLock::new(word);

/// The wordmark from `mark.toml` (in the mark's unit) moved onto the hinted grid: the
/// mark's width is 16 and its top is the upper bar's.
fn word() -> Word {
    let w = &MARK.wordmark;
    let top = MARK.grid16.upper.y0;
    let g = |p: [f32; 2]| [p[0] * GRID, top + p[1] * GRID];
    let mut out = Word {
        points: Vec::new(),
        triangles: Vec::new(),
        outlines: Vec::new(),
    };
    let add = |out: &mut Word, pts: Vec<[f32; 2]>, tris: Vec<[usize; 3]>| {
        let base = out.points.len() as u32;
        out.triangles
            .extend(tris.iter().flatten().map(|&i| base + i as u32));
        out.points.extend(pts);
    };
    // l: a rectangle.
    let l = vec![
        g([w.l.x0, w.l.y0]),
        g([w.l.x1, w.l.y0]),
        g([w.l.x1, w.l.y1]),
        g([w.l.x0, w.l.y1]),
    ];
    add(&mut out, l.clone(), vec![[0, 1, 2], [0, 2, 3]]);
    out.outlines.push(l);
    // o: the ring between two ellipses, as a strip.
    const STEPS: usize = 64;
    let ellipse = |e: &low_view::brand::Ellipse| -> Vec<[f32; 2]> {
        (0..STEPS)
            .map(|k| {
                let a = std::f32::consts::TAU * k as f32 / STEPS as f32;
                g([e.cx + e.rx * a.cos(), e.cy + e.ry * a.sin()])
            })
            .collect()
    };
    let outer = ellipse(&w.o.outer);
    let inner = ellipse(&w.o.inner);
    let mut ring = outer.clone();
    ring.extend(inner.iter().copied());
    let tris = (0..STEPS)
        .flat_map(|k| {
            let n = (k + 1) % STEPS;
            [[k, n, STEPS + k], [n, STEPS + n, STEPS + k]]
        })
        .collect();
    add(&mut out, ring, tris);
    out.outlines.push(outer);
    out.outlines.push(inner);
    // w: one polygon, not convex: cut into triangles.
    let wp: Vec<[f32; 2]> = w.w.points.iter().map(|p| g(*p)).collect();
    let tris = triangulate(&wp);
    add(&mut out, wp.clone(), tris);
    out.outlines.push(wp);
    out
}

/// Triangles that fill a simple polygon (ear clipping).
pub fn triangulate(pts: &[[f32; 2]]) -> Vec<[usize; 3]> {
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let cross = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
    };
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let mut idx: Vec<usize> = (0..n).collect();
    if area < 0.0 {
        idx.reverse();
    }
    let inside = |p: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        cross(a, b, p) >= 0.0 && cross(b, c, p) >= 0.0 && cross(c, a, p) >= 0.0
    };
    let mut out = Vec::with_capacity(n - 2);
    while idx.len() > 3 {
        let m = idx.len();
        let ear = (0..m).find(|&k| {
            let (a, b, c) = (idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]);
            cross(pts[a], pts[b], pts[c]) > 0.0
                && idx
                    .iter()
                    .filter(|&&j| j != a && j != b && j != c)
                    .all(|&j| !inside(pts[j], pts[a], pts[b], pts[c]))
        });
        let Some(k) = ear else { break };
        out.push([idx[(k + m - 1) % m], idx[k], idx[(k + 1) % m]]);
        idx.remove(k);
    }
    if idx.len() == 3 {
        out.push([idx[0], idx[1], idx[2]]);
    }
    out
}

/// Draw the mark at `place`.
pub fn paint_mark(painter: &Painter, place: Place, color: Color32) {
    if color.a() == 0 {
        return;
    }
    painter.extend(PIECES.iter().map(|piece| {
        let pts = piece.iter().map(|p| place.at(p[0], p[1])).collect();
        PathShape::convex_polygon(pts, color, Stroke::NONE).into()
    }));
}

/// Draw the wordmark "low" beside the mark at `place`, as `mark.toml` places it.
pub fn paint_wordmark(painter: &Painter, place: Place, color: Color32) {
    if color.a() == 0 {
        return;
    }
    let w = &*WORD;
    let mesh = Mesh {
        vertices: w
            .points
            .iter()
            .map(|p| Vertex {
                pos: place.at(p[0], p[1]),
                uv: WHITE_UV,
                color,
            })
            .collect(),
        indices: w.triangles.clone(),
        ..Default::default()
    };
    painter.add(mesh);
    // A hairline along every edge: the fill has no anti-aliasing of its own.
    let hair = 1.0 / painter.pixels_per_point();
    painter.extend(w.outlines.iter().map(|o| {
        let pts = o.iter().map(|p| place.at(p[0], p[1])).collect();
        PathShape::closed_line(pts, PathStroke::new(hair, color)).into()
    }));
}

/// The mark and the wordmark at `place`, the wordmark at `word` of the colour's strength.
pub fn paint_lockup(painter: &Painter, place: Place, color: Color32, word: f32) {
    paint_mark(painter, place, color);
    paint_wordmark(painter, place, color.gamma_multiply(word));
}

/// The lockup's width over the mark's: where the wordmark ends.
pub fn lockup_width(mark_width: f32) -> f32 {
    MARK.wordmark.bounds[2] * mark_width
}

/// The light in the mark's hole at `place`, when it is lit.
pub fn paint_light(painter: &Painter, place: Place, color: Color32) {
    let h = MARK.grid16.hole;
    painter.circle_filled(place.at(h.cx, h.cy), h.r * place.scale, color);
}

/// The pitch of the dots, points per dot, in a window of `size`.
pub fn pitch_for(size: Vec2) -> f32 {
    let window = Rect::from_min_size(Pos2::ZERO, size);
    Flights::new(window, window).pitch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_fits_the_window_and_is_at_most_520_wide() {
        // A large window: the 520 pt cap.
        let p = pitch_for(vec2(1440.0, 900.0));
        assert!((54.0 * p - 520.0).abs() < 1e-3, "{p}");
        // A small one: w / 90.
        assert!((pitch_for(vec2(600.0, 300.0)) - 600.0 / 90.0).abs() < 1e-4);
        // A short one: h / 40.
        assert!((pitch_for(vec2(900.0, 200.0)) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn the_wordmark_is_cut_into_triangles_that_cover_it() {
        let w = &*WORD;
        assert_eq!(w.triangles.len() % 3, 0);
        // The w's 14 points give 12 triangles.
        let wp: Vec<[f32; 2]> = MARK.wordmark.w.points.clone();
        assert_eq!(triangulate(&wp).len(), wp.len() - 2);
        let area = |p: &[[f32; 2]]| {
            (0..p.len())
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    a[0] * b[1] - b[0] * a[1]
                })
                .sum::<f32>()
                .abs()
                / 2.0
        };
        let tri_area: f32 = triangulate(&wp)
            .iter()
            .map(|t| area(&[wp[t[0]], wp[t[1]], wp[t[2]]]))
            .sum();
        assert!((tri_area - area(&wp)).abs() < 1e-5, "{tri_area}");
    }

    #[test]
    fn the_dock_springs_from_rest_to_its_place_and_stops() {
        assert_eq!(dock_progress(0.0), 0.0);
        assert_eq!(dock_progress(DOCK - LOCK), 1.0);
        let mut last = 0.0;
        for k in 1..50 {
            let v = dock_progress(k as f32 * 0.01);
            assert!(v >= last - 0.01, "it only moves on");
            last = v;
        }
        assert!(dock_progress(0.45) > 0.97, "{}", dock_progress(0.45));
    }

    #[test]
    fn the_veil_is_whole_until_the_dock_then_gone_in_300_ms() {
        assert_eq!(veil(0.0), 1.0);
        assert_eq!(veil(LOCK), 1.0);
        assert_eq!(veil(LOCK + REVEAL), 0.0);
        assert!(END * 1000.0 <= low_view::Tokens::get().motion.intro_ms as f32);
    }

    #[test]
    fn the_dock_lands_exactly_with_no_jump() {
        let d = DOCK - LOCK;
        assert_eq!(dock_progress(d), 1.0);
        assert!(
            (spring(d) - 1.0).abs() > 1e-4,
            "gentle has not settled: the rest is taken up"
        );
        let mut last = 0.0f32;
        for n in 1..=240 {
            let k = dock_progress(n as f32 / 240.0 * d);
            assert!((k - last).abs() < 0.03, "step {n}: {last} to {k}");
            assert!(k <= 1.01, "{k}");
            last = k;
        }
        let before = dock_progress(d - 1.0 / 120.0);
        assert!(
            (1.0 - before).abs() < 0.002,
            "the last frame's step: {before}"
        );
    }

    use crate::ui::theme;
    use egui::pos2;
    use low_view::theme::low_dark;

    fn ctx_with(tier: Tier) -> Context {
        let ctx = Context::default();
        let mut look = Look::new(&low_dark());
        look.motion = tier;
        theme::apply(&ctx, look);
        ctx
    }

    /// One frame at 60 a second, as the shell draws it: what `show` said, and what was
    /// live at its end.
    fn frame(ctx: &Context, intro: &mut Intro, n: u32, events: Vec<egui::Event>) -> (bool, usize) {
        let input = egui::RawInput {
            time: Some(f64::from(n) / 60.0),
            predicted_dt: 1.0 / 60.0,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
            events,
            ..Default::default()
        };
        let mut more = false;
        let mut live = 0;
        let mut out = ctx.run_ui(input, |ui| {
            Motion::begin_frame(ui.ctx());
            let look = theme::look(ui);
            more = intro.show(ui, &look);
            Motion::end_frame(ui.ctx());
            live = Motion::last_live(ui.ctx()).count();
        });
        out.textures_delta.clear();
        (more, live)
    }

    /// Frames until it ends, at most `max`.
    fn run(ctx: &Context, intro: &mut Intro, from: u32, max: u32) -> u32 {
        for n in from..from + max {
            let (more, live) = frame(ctx, intro, n, Vec::new());
            if !more {
                assert_eq!(live, 0, "nothing is left live when it ends");
                return n - from;
            }
            assert!(live > 0, "it keeps the frames coming while it runs");
        }
        panic!("it did not end in {max} frames");
    }

    #[test]
    fn the_launch_runs_at_the_display_rate_and_ends_within_its_budget() {
        let ctx = ctx_with(Tier::Full);
        let mut intro = Intro::new();
        let frames = run(&ctx, &mut intro, 0, 200);
        let max = low_view::selftest::LAUNCH_MAX_MS / 1000.0 * 60.0;
        assert!(f64::from(frames) <= max, "{frames} frames");
        assert!(
            frames as f32 >= DOCK * 60.0 - 2.0,
            "{frames} frames: it plays whole"
        );
        // Once over, the next frame asks for nothing.
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            Motion::begin_frame(ui.ctx());
            assert_eq!(Motion::end_frame(ui.ctx()), low_view::motion::Repaint::Idle);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_key_or_a_click_ends_it_within_120_ms() {
        let ctx = ctx_with(Tier::Full);
        let mut intro = Intro::new();
        for n in 0..20 {
            assert!(frame(&ctx, &mut intro, n, Vec::new()).0);
        }
        let key = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(frame(&ctx, &mut intro, 20, vec![key]).0);
        assert!(intro.skipped());
        let left = run(&ctx, &mut intro, 21, 30);
        assert!(
            left as f32 <= SKIP * 60.0 + 1.0,
            "{left} frames after the key"
        );

        let mut intro = Intro::new();
        frame(&ctx, &mut intro, 100, Vec::new());
        intro.skip();
        let left = run(&ctx, &mut intro, 101, 30);
        assert!(
            left as f32 <= SKIP * 60.0 + 1.0,
            "{left} frames after skip()"
        );
    }

    /// The mark assembles in the middle of the chat area, between the panes at the widths
    /// they open to, not of the window; the dots still leave the window's corners.
    #[test]
    fn the_mark_is_centred_on_the_chat_area() {
        let window = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0));
        for (sidebar, inspector) in [(0.0, 0.0), (260.0, 0.0), (0.0, 360.0), (260.0, 360.0)] {
            let ctx = ctx_with(Tier::Full);
            let mut intro = Intro::new();
            let input = egui::RawInput {
                screen_rect: Some(window),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                // As the frame notes the panes before the launch draws over it.
                note_pane(ui.ctx(), Pane::Sidebar, sidebar);
                note_pane(ui.ctx(), Pane::Inspector, inspector);
                let look = theme::look(ui);
                intro.show(ui, &look);
            });
            out.textures_delta.clear();
            let chat = Rect::from_x_y_ranges(sidebar..=1280.0 - inspector, 0.0..=800.0);
            let f = intro.flights.as_ref().unwrap();
            assert_eq!(f.chat, chat);
            let big = f.big();
            let mid = big.at(GRID / 2.0, *MARK_MID_Y);
            assert!((mid - chat.center()).length() < 0.01, "{mid:?} {chat:?}");
            // The flights' centre too, and their corners are the window's.
            let start = f.intro.centre;
            assert!((f.at(start) - chat.center()).length() < 0.01);
            assert_eq!(f.screen, window);
            // Inside the chat area, as wide as at most 0.6 of it.
            let w = DOTS.cols as f32 * f.pitch;
            assert!(w <= chat.width() * 0.6 + 0.01, "{w} in {chat:?}");
        }
    }

    #[test]
    fn the_reduced_tier_is_a_short_fade_of_the_still_mark() {
        let ctx = ctx_with(Tier::Reduced);
        let mut intro = Intro::new();
        let fade = low_view::Tokens::get().low_memory.launch_fade_ms as f32 / 1000.0;
        let frames = run_reduced(&ctx, &mut intro);
        assert!(frames as f32 <= fade * 60.0 + 1.0, "{frames} frames");
    }

    fn run_reduced(ctx: &Context, intro: &mut Intro) -> u32 {
        for n in 0..100 {
            let (more, live) = frame(ctx, intro, n, Vec::new());
            // The reduced tier registers no transition: nothing moves but the fade.
            assert_eq!(live, 0);
            if !more {
                return n;
            }
        }
        panic!("the fade did not end");
    }

    /// The filled shapes' bounds in a frame's output: the mark's pieces (the wordmark's
    /// fill is a mesh, its edges hairlines).
    fn filled_bounds(shapes: &[egui::epaint::ClippedShape]) -> Rect {
        let mut r = Rect::NOTHING;
        for s in shapes {
            if let egui::Shape::Path(p) = &s.shape
                && p.fill != Color32::TRANSPARENT
            {
                r = r.union(s.shape.visual_bounding_rect());
            }
        }
        r
    }

    /// Where the sidebar's brand row draws its mark (as `sidebar::brand_row` does), its
    /// bounds as the icon paints it.
    fn brand_mark(ctx: &Context, centre: Pos2) -> Rect {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p = ui.ctx().layer_painter(LayerId::background());
            crate::ui::icons::paint(
                &p,
                crate::ui::icons::Icon::Logo,
                centre,
                20.0,
                Color32::WHITE,
            );
        });
        out.textures_delta.clear();
        filled_bounds(&out.shapes)
    }

    #[test]
    fn the_mark_lands_on_the_brand_row_s_within_half_a_point_and_hands_over() {
        let ctx = ctx_with(Tier::Full);
        let centre = pos2(22.0, 58.0);
        let want = brand_mark(&ctx, centre);
        assert!(want.width() > 19.0 && want.width() <= 20.5, "{want:?}");
        let origin = pos2(centre.x - 10.0, centre.y - 10.0);
        let mut intro = Intro::new();
        let mut landed = None;
        let mut hidden_after = Vec::new();
        for n in 0..200u32 {
            let input = egui::RawInput {
                time: Some(f64::from(n) / 60.0),
                predicted_dt: 1.0 / 60.0,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let mut more = false;
            let mut hides = false;
            let mut out = ctx.run_ui(input, |ui| {
                Motion::begin_frame(ui.ctx());
                // The sidebar comes first in a frame.
                hides = hides_brand(ui.ctx());
                set_dock(ui.ctx(), origin, 20.0);
                let look = theme::look(ui);
                more = intro.show(ui, &look);
                Motion::end_frame(ui.ctx());
            });
            out.textures_delta.clear();
            let e = n as f32 / 60.0;
            if e >= DOCK && landed.is_none() {
                landed = Some(filled_bounds(&out.shapes));
            }
            if e >= DOCK {
                hidden_after.push(hides);
            }
            if !more {
                break;
            }
        }
        let got = landed.expect("it reached the dock's end");
        for (a, b) in [(got.min, want.min), (got.max, want.max)] {
            assert!(
                (a - b).length() <= 0.5,
                "landed {got:?}, the row's {want:?}"
            );
        }
        // The first frame of the hand-off still hides the row's mark (it was hidden the
        // frame before); after it the row draws its own beneath the fading copy.
        assert_eq!(hidden_after.first(), Some(&true));
        assert!(hidden_after.len() > 2 && hidden_after[1..].iter().all(|h| !h));
    }

    #[test]
    fn without_a_brand_row_it_fades_where_it_is() {
        let ctx = ctx_with(Tier::Full);
        let mut intro = Intro::new();
        let mut last = Rect::NOTHING;
        for n in 0..200u32 {
            let input = egui::RawInput {
                time: Some(f64::from(n) / 60.0),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 800.0))),
                ..Default::default()
            };
            let mut more = false;
            let mut out = ctx.run_ui(input, |ui| {
                let look = theme::look(ui);
                more = intro.show(ui, &look);
            });
            out.textures_delta.clear();
            let b = filled_bounds(&out.shapes);
            if n as f32 / 60.0 > LOCK + 0.1 && b.is_positive() {
                assert!(b.width() > 100.0, "it stays big: {b:?}");
                assert!((b.center() - pos2(640.0, 400.0)).length() < 60.0, "{b:?}");
                last = b;
            }
            if !more {
                break;
            }
        }
        assert!(last.is_positive(), "it was drawn while it faded");
    }

    #[test]
    fn it_docks_into_the_brand_row_and_hides_the_row_s_own_mark_meanwhile() {
        let ctx = ctx_with(Tier::Full);
        let mut intro = Intro::new();
        frame(&ctx, &mut intro, 0, Vec::new());
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(hides_brand(ui.ctx()), "the intro draws the mark");
            set_dock(ui.ctx(), pos2(8.0, 8.0), 20.0);
            assert_eq!(
                dock_target(ui.ctx()),
                Some(Place {
                    origin: pos2(8.0, 8.0),
                    scale: 20.0 / GRID
                })
            );
        });
        out.textures_delta.clear();
        run(&ctx, &mut intro, 2, 200);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!hides_brand(ui.ctx()), "the row draws its mark again");
        });
        out.textures_delta.clear();
    }
}
