//! The skeleton (ui-spec.md 5.16): a still placeholder for content on its way. Rectangles
//! 12 high with radius `r.xs` in the `hover` layer, shaped like the lines they stand for
//! (60 %, 85 % and 40 % of the width); no shimmer. It appears only once loading has taken
//! 150 ms. In low-memory mode the word "Loading" replaces it.

use super::painter;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};

/// A skeleton line is 12 high; the lines cycle through these widths (ui-spec.md 5.16).
const LINE: f32 = 12.0;
const WIDTHS: [f32; 3] = [0.6, 0.85, 0.4];
/// How long loading may take before the skeleton shows.
const DELAY_S: f64 = 0.15;

/// A skeleton of some lines.
pub struct Skeleton {
    lines: usize,
    since: Option<f64>,
}

impl Skeleton {
    pub fn lines(lines: usize) -> Self {
        Self { lines, since: None }
    }

    /// Loading started at `time` (egui input time): nothing shows until 150 ms later.
    pub fn after(mut self, time: f64) -> Self {
        self.since = Some(time);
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
                for i in 0..n {
                    let y = rect.top() + i as f32 * (LINE + gap);
                    let lw = (w * WIDTHS[i % WIDTHS.len()]).round();
                    let r = Rect::from_min_size(pos2(rect.left(), y), vec2(lw, LINE));
                    p.rect_filled(r, theme::corner(t.radius.xs), c.hover);
                }
            }
        }
        resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, "Loading"));
        resp
    }
}
