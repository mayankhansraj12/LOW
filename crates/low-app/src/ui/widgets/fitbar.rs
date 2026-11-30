//! The memory-fit bar and the fit chip (ui-spec.md 5.10): what a local model takes of this
//! machine's memory budget, by part.
//!
//! ```text
//! Memory                                                        7.9 of 10.6 GB
//! [==== weights =====================|== KV cache ====|=c=|                  ]
//!  # Weights 5.4 GB   # KV cache 2.1 GB   # Compute 412 MB   # Free 2.7 GB
//! ```
//!
//! The segments ease to new sizes on the `smooth` spring, and the bar pulses once in
//! `error` (`pulse_ms`) when the model goes over the budget (plan-frontier 1.7 #16). The
//! parts are in the ink ramp; a running model's weights are `accent` (3.3 rule 8).
//!
//! [`MemoryRail`] is the machine line's bar: the budget with a part per running model.

use super::chip::Chip;
use super::painter;
use crate::ui::icons::{Glyph, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};
use low_view::format;
use low_view::motion::{Settle, Spring};

/// A model's memory, in MiB, against the budget (GPU memory free minus the headroom).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MemoryParts {
    pub weights: u64,
    pub kv_cache: u64,
    pub compute: u64,
    pub budget: u64,
}

impl MemoryParts {
    pub fn used(&self) -> u64 {
        self.weights + self.kv_cache + self.compute
    }

    pub fn free(&self) -> u64 {
        self.budget.saturating_sub(self.used())
    }

    pub fn over(&self) -> bool {
        self.used() > self.budget
    }

    /// The segment widths of a bar `width` wide: `round(part / budget * width)` each, in
    /// the order weights, KV cache, compute (ui-spec.md 5.10, 12.4 E8).
    pub fn widths(&self, width: f32) -> [f32; 3] {
        let of = |part: u64| {
            if self.budget == 0 {
                0.0
            } else {
                (part as f64 / self.budget as f64 * f64::from(width)).round() as f32
            }
        };
        [of(self.weights), of(self.kv_cache), of(self.compute)]
    }

    /// What a screen reader says: "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1,
    /// compute 0.4, free 2.7".
    pub fn spoken(&self) -> String {
        let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
        format!(
            "{} of {} gigabytes. Weights {}, KV cache {}, compute {}, free {}",
            gb(self.used()),
            gb(self.budget),
            gb(self.weights),
            gb(self.kv_cache),
            gb(self.compute),
            gb(self.free())
        )
    }
}

/// The bar is 8 high with radius 4; the thin plan form 4; over budget its last 8 pt are
/// `error` (ui-spec.md 5.10).
const BAR: f32 = 8.0;
const THIN: f32 = 4.0;
const OVER: f32 = 8.0;
/// Legend squares: 8 x 8, radius 2.
const SQUARE: f32 = 8.0;

/// One pulse of an `error` ring around `bar` over `pulse_ms` when `over` became true.
fn pulse(ui: &Ui, id: egui::Id, bar: Rect, over: bool, color: egui::Color32) {
    let ctx = ui.ctx();
    let key = id.with("low-fit-over");
    let now = Motion::clock(ctx);
    let was: Option<(bool, Option<f64>)> = ctx.data(|d| d.get_temp(key));
    let started = match was {
        // Crossed this frame (not the first time it is drawn).
        Some((false, _)) if over => Some(now),
        Some((_, at)) if over => at,
        _ => None,
    };
    ctx.data_mut(|d| d.insert_temp(key, (over, started)));
    let Some(at) = started else { return };
    let look = look(ui);
    let secs = f64::from(look.tokens().motion.pulse_ms.max(1)) / 1000.0;
    let k = ((now - at) / secs) as f32;
    if !look.transitions() || k >= 1.0 {
        return;
    }
    Motion::transition(ctx);
    let grow = 4.0 * k;
    let r = bar.height() / 2.0 + grow;
    painter(ui).rect_stroke(
        bar.expand(grow),
        theme::corner(r),
        Stroke::new(1.5, color.gamma_multiply((1.0 - k) * (1.0 - k))),
        StrokeKind::Outside,
    );
}

/// The memory-fit bar.
pub struct FitBar<'a> {
    parts: MemoryParts,
    plan: Option<&'a str>,
    live: bool,
    legend: bool,
}

impl<'a> FitBar<'a> {
    /// The full form of a running model: label row, bar (its weights in `accent`) and
    /// legend.
    pub fn new(parts: MemoryParts) -> Self {
        Self {
            parts,
            plan: None,
            live: true,
            legend: true,
        }
    }

    /// The thin form for a model that is not running: segments at 60 %, no legend, one
    /// line of text ("would use 3.1 of 10.6 GB at 64K context").
    pub fn plan(parts: MemoryParts, text: &'a str) -> Self {
        Self {
            parts,
            plan: Some(text),
            live: false,
            legend: false,
        }
    }

    /// Whether the model runs, so its weights are `accent` (a plan, a load not done yet:
    /// the ink ramp only).
    pub fn live(mut self, live: bool) -> Self {
        self.live = live;
        self
    }

    /// The label row and the bar, without the legend (a Library card).
    pub fn compact(mut self) -> Self {
        self.legend = false;
        self
    }

    /// How tall the bar is drawn, by its form.
    pub fn height(&self, ui: &Ui) -> f32 {
        let look = look(ui);
        let t = look.tokens();
        let small = look.line(Type::Small);
        if self.plan.is_some() {
            return THIN + t.space.sp4 + small;
        }
        let over = if self.parts.over() {
            t.space.sp4 + small
        } else {
            0.0
        };
        let legend = if self.legend {
            let rows = legend_places(ui, &self.parts, ui.available_width()).1;
            t.space.sp8 + rows as f32 * small + (rows - 1) as f32 * t.space.sp4
        } else {
            0.0
        };
        small + t.space.sp4 + BAR + legend + over
    }
}

/// The legend's items: name and MiB.
fn legend_items(parts: &MemoryParts) -> [(&'static str, u64); 4] {
    [
        ("Weights", parts.weights),
        ("KV cache", parts.kv_cache),
        ("Compute", parts.compute),
        ("Free", parts.free()),
    ]
}

/// Where each legend item starts (x from the left, and its row) in `w`, and how many rows
/// it takes: an item that would cross the right edge starts the next row.
fn legend_places(ui: &Ui, parts: &MemoryParts, w: f32) -> ([(f32, usize); 4], usize) {
    let look = look(ui);
    let t = look.tokens();
    let mut places = [(0.0, 0); 4];
    let (mut x, mut row) = (0.0f32, 0usize);
    for (k, (name, mib)) in legend_items(parts).into_iter().enumerate() {
        let iw = SQUARE
            + t.space.sp4
            + look.text_width(ui.ctx(), name, Type::Small)
            + t.space.sp4
            + look.numbers_width(ui.ctx(), &format::memory(mib), Type::Small);
        if x > 0.0 && x + iw > w {
            row += 1;
            x = 0.0;
        }
        places[k] = (x, row);
        x += iw + t.space.sp16;
    }
    (places, row + 1)
}

/// The colours of the three parts: the ink ramp, with a running model's weights in
/// `accent`.
fn part_colors(ui: &Ui, live: bool) -> [egui::Color32; 3] {
    let look = look(ui);
    let c = look.colors();
    let weights = if live { c.accent } else { look.ink_ramp(0) };
    [weights, look.ink_ramp(1), look.ink_ramp(2)]
}

impl Widget for FitBar<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let parts = self.parts;
        let small = look.line(Type::Small);
        let thin = self.plan.is_some();
        let bar_h = if thin { THIN } else { BAR };
        let label_h = if thin { 0.0 } else { small + t.space.sp4 };
        let (places, rows) = if self.legend && !thin {
            legend_places(ui, &parts, w)
        } else {
            ([(0.0, 0); 4], 1)
        };
        let legend_h = if thin || !self.legend {
            0.0
        } else {
            t.space.sp8 + rows as f32 * small + (rows - 1) as f32 * t.space.sp4
        };
        let plan_h = if thin { t.space.sp4 + small } else { 0.0 };
        let over_text = parts.over().then(|| {
            format!(
                "needs {}, {} more than this computer has for models",
                format::memory(parts.used()),
                format::memory(parts.used() - parts.budget)
            )
        });
        let over_h = if over_text.is_some() && !thin {
            t.space.sp4 + small
        } else {
            0.0
        };
        let h = label_h + bar_h + legend_h + plan_h + over_h;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let mut y = rect.top();
            if !thin {
                let g = look.layout(ui.ctx(), "Memory", Type::Small, c.text, Fit::Extend);
                p.galley(pos2(rect.left(), y), g, c.text);
                let total = format::memory_of(parts.used(), parts.budget);
                let g =
                    look.layout_numbers(ui.ctx(), total, Type::Small, c.text_muted, Fit::Extend);
                p.galley(pos2(rect.right() - g.size().x, y), g, c.text_muted);
                y += label_h;
            }
            let bar = Rect::from_min_size(pos2(rect.left(), y), vec2(w, bar_h));
            let r = theme::corner(bar_h / 2.0);
            if look.palette.high_contrast {
                p.rect_stroke(
                    bar,
                    r,
                    Stroke::new(t.stroke.hairline, c.border),
                    StrokeKind::Inside,
                );
            } else {
                p.rect_filled(bar, r, c.border);
            }
            let alpha = if thin { 0.6 } else { 1.0 };
            let inks = part_colors(ui, self.live);
            let colors = inks.map(|col| col.gamma_multiply(alpha));
            let gap = t.stroke.hairline;
            // Rounded only at the bar's ends.
            let rr = (bar_h / 2.0).round() as u8;
            let left = egui::CornerRadius {
                nw: rr,
                sw: rr,
                ne: 0,
                se: 0,
            };
            let right = egui::CornerRadius {
                nw: 0,
                sw: 0,
                ne: rr,
                se: rr,
            };
            if parts.over() {
                let solid = Rect::from_min_size(bar.min, vec2((w - OVER).max(0.0), bar_h));
                p.rect_filled(solid, left, colors[0]);
                let tail = Rect::from_min_max(pos2(bar.right() - OVER, bar.top()), bar.max);
                p.rect_filled(tail, right, c.error);
            } else {
                let mut x = bar.left();
                let mut first = true;
                let widths = parts.widths(w);
                let eased = [0, 1, 2].map(|k| {
                    let id = resp.id.with(("low-fit", k));
                    Motion::spring(ui.ctx(), id, widths[k], Spring::smooth(), Settle::POINTS)
                        .round()
                });
                for (sw, col) in eased.into_iter().zip(colors) {
                    // Rounded parts and the gaps between them can add up to a little more
                    // than the track when the model nearly fills the budget.
                    let sw = sw.min(bar.right() - x);
                    if sw <= 0.0 {
                        continue;
                    }
                    let seg = Rect::from_min_size(pos2(x, bar.top()), vec2(sw, bar_h));
                    let mut corners = if first {
                        left
                    } else {
                        egui::CornerRadius::ZERO
                    };
                    if seg.right() >= bar.right() - 0.5 {
                        corners.ne = rr;
                        corners.se = rr;
                    }
                    p.rect_filled(seg, corners, col);
                    first = false;
                    x += sw + gap;
                }
            }
            pulse(ui, resp.id, bar, parts.over(), c.error);
            y += bar_h;
            if let Some(text) = self.plan {
                let g = look.layout(ui.ctx(), text, Type::Small, c.text_muted, Fit::Truncate(w));
                p.galley(pos2(rect.left(), y + t.space.sp4), g, c.text_muted);
            } else if self.legend {
                y += t.space.sp8;
                let inks4 = [inks[0], inks[1], inks[2], c.border];
                for (k, (name, mib)) in legend_items(&parts).into_iter().enumerate() {
                    let col = inks4[k];
                    let (dx, row) = places[k];
                    let mut x = rect.left() + dx;
                    let y = y + row as f32 * (small + t.space.sp4);
                    let sq = Rect::from_min_size(
                        pos2(x, y + (small - SQUARE) / 2.0),
                        vec2(SQUARE, SQUARE),
                    );
                    p.rect_filled(sq, theme::corner(2.0), col);
                    x += SQUARE + t.space.sp4;
                    let g = look.layout(ui.ctx(), name, Type::Small, c.text_muted, Fit::Extend);
                    let gw = g.size().x;
                    p.galley(pos2(x, y), g, c.text_muted);
                    x += gw + t.space.sp4;
                    let g = look.layout_numbers(
                        ui.ctx(),
                        format::memory(mib),
                        Type::Small,
                        c.text,
                        Fit::Extend,
                    );
                    p.galley(pos2(x, y), g, c.text);
                }
                y += rows as f32 * small + (rows - 1) as f32 * t.space.sp4;
                if let Some(text) = &over_text {
                    let g = look.layout(
                        ui.ctx(),
                        text.as_str(),
                        Type::Small,
                        c.error,
                        Fit::Truncate(w),
                    );
                    p.galley(pos2(rect.left(), y + t.space.sp4), g, c.error);
                }
            } else if let Some(text) = &over_text {
                let g = look.layout(
                    ui.ctx(),
                    text.as_str(),
                    Type::Small,
                    c.error,
                    Fit::Truncate(w),
                );
                p.galley(pos2(rect.left(), y + t.space.sp4), g, c.error);
            }
        }
        let spoken = parts.spoken();
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Memory"));
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(spoken));
        resp
    }
}

/// The machine line's memory rail (plan-frontier 5.4): the budget as one bar with a part
/// per running model, all live, and what they take at its right ("7.9 of 10.6 GB").
pub struct MemoryRail<'a> {
    budget: u64,
    parts: &'a [(String, u64)],
}

impl<'a> MemoryRail<'a> {
    /// `parts`: each running model's id and the MiB it takes.
    pub fn new(budget_mib: u64, parts: &'a [(String, u64)]) -> Self {
        Self {
            budget: budget_mib,
            parts,
        }
    }

    fn used(&self) -> u64 {
        self.parts.iter().map(|(_, m)| m).sum()
    }

    /// What a screen reader says: "7.9 of 10.6 gigabytes. bonsai-2.5-27b 7.9".
    pub fn spoken(&self) -> String {
        let gb = |mib: u64| format!("{:.1}", mib as f64 / 1024.0);
        let mut s = format!("{} of {} gigabytes", gb(self.used()), gb(self.budget));
        for (name, mib) in self.parts {
            s.push_str(&format!(". {name} {}", gb(*mib)));
        }
        s
    }
}

impl Widget for MemoryRail<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let used = self.used();
        let total = format::memory_of(used, self.budget);
        let g = look.layout_numbers(ui.ctx(), total, Type::Small, c.text_muted, Fit::Extend);
        let h = g.size().y.max(BAR);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let gw = g.size().x;
            p.galley(
                pos2(rect.right() - gw, rect.center().y - g.size().y / 2.0),
                g,
                c.text_muted,
            );
            let bw = (w - gw - t.space.sp8).max(0.0);
            let bar = Rect::from_min_size(
                pos2(rect.left(), rect.center().y - BAR / 2.0),
                vec2(bw, BAR),
            );
            let r = theme::corner(BAR / 2.0);
            if look.palette.high_contrast {
                p.rect_stroke(
                    bar,
                    r,
                    Stroke::new(t.stroke.hairline, c.border),
                    StrokeKind::Inside,
                );
            } else {
                p.rect_filled(bar, r, c.border);
            }
            let mut x = bar.left();
            let over = used > self.budget;
            for (k, (_, mib)) in self.parts.iter().enumerate() {
                let share = if self.budget == 0 {
                    0.0
                } else {
                    (*mib as f64 / self.budget as f64 * f64::from(bw)).round() as f32
                };
                let id = resp.id.with(("low-rail", k));
                let sw = Motion::spring(ui.ctx(), id, share, Spring::smooth(), Settle::POINTS)
                    .round()
                    .min(bar.right() - x);
                if sw <= 0.0 {
                    continue;
                }
                let seg = Rect::from_min_size(pos2(x, bar.top()), vec2(sw, BAR));
                p.rect_filled(seg, r, if over { c.error } else { c.accent });
                x += sw + t.stroke.hairline;
            }
        }
        let spoken = self.spoken();
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Memory"));
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_value(spoken));
        resp
    }
}

/// The verdict of the fit planner as a chip (ui-spec.md 5.10).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FitChip {
    Fits,
    Tight,
    TooBig,
    /// While a file's header is read.
    Checking,
    /// With no network.
    Unknown,
}

impl Widget for FitChip {
    fn ui(self, ui: &mut Ui) -> Response {
        let chip = match self {
            FitChip::Fits => Chip::new("Fits").ok().glyph(Glyph::Check),
            FitChip::Tight => Chip::new("Tight").warn().icon(Icon::Alert),
            FitChip::TooBig => Chip::new("Too big").err().glyph(Glyph::Cross),
            FitChip::Checking => Chip::new("Checking").quiet().spinner(),
            FitChip::Unknown => Chip::new("Unknown").quiet(),
        };
        ui.add(chip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_their_share_of_the_budget_rounded() {
        let p = MemoryParts {
            weights: 5530,
            kv_cache: 2150,
            compute: 410,
            budget: 10854,
        };
        assert_eq!(p.widths(400.0), [204.0, 79.0, 15.0]);
        assert!(!p.over());
        assert_eq!(
            p.spoken(),
            "7.9 of 10.6 gigabytes. Weights 5.4, KV cache 2.1, compute 0.4, free 2.7"
        );
        let none = MemoryParts::default();
        assert_eq!(none.widths(100.0), [0.0; 3]);
    }

    #[test]
    fn segments_stay_inside_the_track_when_the_model_nearly_fills_it() {
        let parts = MemoryParts {
            weights: 600,
            kv_cache: 300,
            compute: 99,
            budget: 1000,
        };
        // The rounded parts fill the track; the gaps between them would push past it.
        assert_eq!(parts.widths(400.0).iter().sum::<f32>(), 400.0);
        let ctx = egui::Context::default();
        theme::apply(&ctx, theme::Look::new(&low_view::theme::low_dark()));
        let mut bar = Rect::NOTHING;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            bar = ui
                .allocate_ui(vec2(400.0, 200.0), |ui| ui.add(FitBar::new(parts)))
                .inner
                .rect;
        });
        out.textures_delta.clear();
        let right = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) => Some(r.rect.right()),
                _ => None,
            })
            .fold(f32::MIN, f32::max);
        assert_eq!(bar.width(), 400.0);
        assert!(right <= bar.right() + 0.01, "{right} > {}", bar.right());
    }
}
