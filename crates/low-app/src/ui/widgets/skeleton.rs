//! The skeleton (ui-spec.md 5.16): a still placeholder for content on its way. Rectangles
//! 12 high with radius `r.xs` in the `hover` layer, shaped like the lines they stand for
//! (60 %, 85 % and 40 % of the width). While it shows, a shimmer sweeps across it once every
//! `shimmer_ms` (1.7 #12): an ambient motion with the skeleton as its cause, so it stops when
//! the skeleton goes; it is still in the reduced tier. It appears only once loading has
//! taken 150 ms. In low-memory mode the word "Loading" replaces it.

use super::painter;
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Type, look};
use egui::{
    Color32, Direction, Painter, Rect, Response, Role, Sense, Shape, Ui, Widget, WidgetInfo, pos2,
    vec2,
};
use low_view::motion::{Cause, Curve};

/// A skeleton line is 12 high; the lines cycle through these widths (ui-spec.md 5.16).
const LINE: f32 = 12.0;
const WIDTHS: [f32; 3] = [0.6, 0.85, 0.4];
/// How long loading may take before the skeleton shows.
const DELAY_S: f64 = 0.15;

/// A skeleton of some lines.
pub struct Skeleton {
    lines: usize,
    since: Option<f64>,
    loading: bool,
}

impl Skeleton {
    /// A still skeleton (a picture of one, as the gallery shows it).
    pub fn lines(lines: usize) -> Self {
        Self {
            lines,
            since: None,
            loading: false,
        }
    }

    /// Loading started at `time` (egui input time): nothing shows until 150 ms later, then
    /// it shimmers until it goes.
    pub fn after(mut self, time: f64) -> Self {
        self.since = Some(time);
        self.loading = true;
        self
    }

    /// Something is loading now: it shimmers while it shows.
    pub fn loading(mut self) -> Self {
        self.loading = true;
        self
    }
}

impl Widget for Skeleton {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let gap = t.space.sp8;
        let n = self.lines.max(1);
        let words = look.low_memory && !t.low_memory.skeletons;
        let h = if words {
            look.line(Type::Small)
        } else {
            n as f32 * LINE + (n as f32 - 1.0) * gap
        };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let now = ui.input(|i| i.time);
        let due = self.since.is_none_or(|s| now - s >= DELAY_S);
        if !due && let Some(s) = self.since {
            ui.ctx()
                .request_repaint_after_secs((s + DELAY_S - now) as f32);
        }
        if due && ui.is_rect_visible(rect) {
            let p = painter(ui);
            if words {
                let g = look.layout(ui.ctx(), "Loading", Type::Small, c.text_muted, Fit::Extend);
                p.galley(rect.min, g, c.text_muted);
            } else {
                let shimmer = self.loading && motion::tier(ui.ctx()).transitions();
                let sweep = shimmer.then(|| {
                    Motion::ambient(ui.ctx(), Cause::Skeleton);
                    let period = f64::from(t.motion.shimmer_ms.max(1)) / 1000.0;
                    Curve::in_out().at(((now % period) / period) as f32)
                });
                for i in 0..n {
                    let y = rect.top() + i as f32 * (LINE + gap);
                    let lw = (w * WIDTHS[i % WIDTHS.len()]).round();
                    let r = Rect::from_min_size(pos2(rect.left(), y), vec2(lw, LINE));
                    p.rect_filled(r, theme::corner(t.radius.xs), c.hover);
                    if let Some(at) = sweep {
                        paint_sweep(&p, r, rect, at, c.hover);
                    }
                }
            }
        }
        resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, "Loading"));
        resp
    }
}

/// The shimmer's band over one line `r`: 48 wide, centred `at` of the way across the whole
/// skeleton `all` (starting and ending off it), brighter by one more `hover` layer at its
/// middle, fading to nothing at both edges.
fn paint_sweep(p: &Painter, r: Rect, all: Rect, at: f32, layer: Color32) {
    const BAND: f32 = 48.0;
    let x = all.left() - BAND + (all.width() + 2.0 * BAND) * at;
    let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
    let left = Rect::from_min_max(pos2(x - BAND / 2.0, r.top()), pos2(x, r.bottom()));
    let right = Rect::from_min_max(pos2(x, r.top()), pos2(x + BAND / 2.0, r.bottom()));
    let none = Color32::TRANSPARENT;
    clip.add(Shape::gradient_rect(
        left,
        Direction::LeftToRight,
        [none, layer],
    ));
    clip.add(Shape::gradient_rect(
        right,
        Direction::LeftToRight,
        [layer, none],
    ));
}
