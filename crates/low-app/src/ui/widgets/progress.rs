//! The progress bar (ui-spec.md 5.10): 4 high (thin: 2), radius `r.pill`, track `border`,
//! fill `accent`. It shows a known fraction only, filled to whole points. A new value is
//! eased to on the `smooth` spring (plan-frontier 1.7 #16), which stops once it arrives;
//! the first value is drawn at once. Paused: `text_muted`; failed: `error`. In the
//! high-contrast profile the track is an outline.

use super::painter;
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};
use low_view::motion::{Settle, Spring};
use std::borrow::Cow;

/// The thin bar's height (the composer's reading line).
const THIN: f32 = 2.0;

/// A progress bar named by what it measures.
pub struct ProgressBar<'a> {
    name: Cow<'a, str>,
    fraction: f32,
    thin: bool,
    paused: bool,
    failed: bool,
    facts: Option<Cow<'a, str>>,
}

impl<'a> ProgressBar<'a> {
    pub fn new(name: impl Into<Cow<'a, str>>, fraction: f32) -> Self {
        Self {
            name: name.into(),
            fraction: if fraction.is_finite() {
                fraction.clamp(0.0, 1.0)
            } else {
                0.0
            },
            thin: false,
            paused: false,
            failed: false,
            facts: None,
        }
    }

    pub fn thin(mut self) -> Self {
        self.thin = true;
        self
    }

    pub fn paused(mut self, paused: bool) -> Self {
        self.paused = paused;
        self
    }

    pub fn failed(mut self, failed: bool) -> Self {
        self.failed = failed;
        self
    }

    /// The line of facts below the bar: "2.1 of 3.4 GB · 14 MB/s · about 4 min left".
    pub fn facts(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.facts = Some(text.into());
        self
    }
}

impl Widget for ProgressBar<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let bar_h = if self.thin {
            THIN
        } else {
            t.size.fixed.progress
        };
        let facts = self
            .facts
            .as_deref()
            .map(|f| look.layout_numbers(ui.ctx(), f, Type::Small, c.text_muted, Fit::Truncate(w)));
        let facts_h = facts.as_ref().map_or(0.0, |g| t.space.sp4 + g.size().y);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, bar_h + facts_h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let bar = Rect::from_min_size(rect.min, vec2(w, bar_h));
            let r = theme::corner(t.radius.pill);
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
            let fill = if self.failed {
                c.error
            } else if self.paused {
                c.text_muted
            } else {
                c.accent
            };
            let shown = Motion::spring(
                ui.ctx(),
                resp.id.with("low-progress"),
                self.fraction,
                Spring::smooth(),
                Settle::UNIT,
            );
            let filled = super::whole(shown.clamp(0.0, 1.0) * w);
            if filled > 0.0 {
                p.rect_filled(Rect::from_min_size(bar.min, vec2(filled, bar_h)), r, fill);
            }
            if let Some(g) = facts {
                p.galley(
                    pos2(rect.left(), bar.bottom() + t.space.sp4),
                    g,
                    c.text_muted,
                );
            }
        }
        let name = self.name.to_string();
        let percent = f64::from((self.fraction * 100.0).round());
        resp.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            value: Some(percent),
            ..WidgetInfo::new(Role::ProgressIndicator)
        });
        ui.ctx().accesskit_node_builder(resp.id, |n| {
            n.set_min_numeric_value(0.0);
            n.set_max_numeric_value(100.0);
        });
        resp
    }
}
