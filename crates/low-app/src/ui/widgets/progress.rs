//! The progress bar (ui-spec.md 5.10): 4 high (thin: 2), radius `r.pill`, track `border`,
//! fill `accent`. It shows a known fraction only, filled to whole points. A new value is
//! eased to on the `smooth` spring (plan-frontier 1.7 #16), which stops once it arrives;
//! the first value is drawn at once. Paused: `text_muted`; failed: `error`. In the
//! high-contrast profile the track is an outline.
//!
//! A download's bar can carry its transfer rate as an area behind it (Activity,
//! plan-frontier 5.4): the last samples, newest at the right, scaled to the fastest.
//!
//! [`ProgressRing`] is the same fraction as a ring: a catalog row's Download button while
//! it downloads, the sidebar foot's transfers row.

use super::painter;
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2};
use low_view::motion::{Settle, Spring};
use std::borrow::Cow;

/// The thin bar's height (the composer's reading line).
const THIN: f32 = 2.0;
/// The rate area's height, the bar included.
const RATE_H: f32 = 16.0;

/// A progress bar named by what it measures.
pub struct ProgressBar<'a> {
    name: Cow<'a, str>,
    fraction: f32,
    thin: bool,
    paused: bool,
    failed: bool,
    facts: Option<Cow<'a, str>>,
    rates: Option<&'a [u64]>,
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
            rates: None,
        }
    }

    /// The transfer rate behind the bar: samples in bytes a second, oldest first. Fewer
    /// than two draw nothing.
    pub fn rates(mut self, samples: &'a [u64]) -> Self {
        self.rates = Some(samples);
        self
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
        let rates = self.rates.filter(|r| r.len() >= 2);
        let area_h = if rates.is_some() { RATE_H - bar_h } else { 0.0 };
        let (rect, resp) =
            ui.allocate_exact_size(vec2(w, area_h + bar_h + facts_h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let bar = Rect::from_min_size(pos2(rect.left(), rect.top() + area_h), vec2(w, bar_h));
            if let Some(samples) = rates {
                // One column a sample across the width, the newest at the right, up to
                // the bar's top.
                let max = samples.iter().copied().max().unwrap_or(0).max(1) as f32;
                let n = samples.len() as f32;
                let col = w / n;
                let ink = c.accent.gamma_multiply(0.18);
                for (i, v) in samples.iter().enumerate() {
                    let hh = super::whole((*v as f32 / max) * (area_h + bar_h));
                    if hh <= 0.0 {
                        continue;
                    }
                    let x = rect.left() + i as f32 * col;
                    p.rect_filled(
                        Rect::from_min_max(pos2(x, bar.bottom() - hh), pos2(x + col, bar.bottom())),
                        0.0,
                        ink,
                    );
                }
            }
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

/// A fraction as a ring: the track in `border`, the done part in `accent` from the top,
/// clockwise. Named by what it measures, its value the percentage.
pub struct ProgressRing<'a> {
    name: Cow<'a, str>,
    fraction: Option<f32>,
    size: f32,
}

impl<'a> ProgressRing<'a> {
    /// `fraction`: `None` while the size is not known (the ring is the track only).
    pub fn new(name: impl Into<Cow<'a, str>>, fraction: Option<f32>) -> Self {
        Self {
            name: name.into(),
            fraction: fraction
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(0.0, 1.0)),
            size: 16.0,
        }
    }

    /// Its diameter (16 by default).
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl ProgressRing<'_> {
    /// Paint a ring of `size` at `center`, `fraction` done, with nothing for assistive
    /// technology (a row that says the same in its own words).
    pub fn paint(ui: &Ui, center: egui::Pos2, size: f32, fraction: Option<f32>) {
        let look = look(ui);
        let c = look.colors();
        let p = painter(ui);
        let width = 2.0;
        let r = size / 2.0 - width / 2.0;
        p.circle_stroke(center, r, Stroke::new(width, c.border));
        let Some(f) = fraction
            .filter(|f| f.is_finite())
            .map(|f| f.clamp(0.0, 1.0))
        else {
            return;
        };
        // Whole degrees, so it repaints only when it moves.
        let shown = (f * 360.0).round() / 360.0;
        if shown <= 0.0 {
            return;
        }
        let steps = ((shown * 48.0).ceil() as usize).max(1);
        let points: Vec<egui::Pos2> = (0..=steps)
            .map(|k| {
                let a = -std::f32::consts::FRAC_PI_2
                    + std::f32::consts::TAU * shown * k as f32 / steps as f32;
                center + r * vec2(a.cos(), a.sin())
            })
            .collect();
        p.add(egui::Shape::line(points, Stroke::new(width, c.accent)));
    }
}

impl Widget for ProgressRing<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(self.size, self.size), Sense::hover());
        if ui.is_rect_visible(rect) {
            ProgressRing::paint(ui, rect.center(), self.size, self.fraction);
        }
        let name = self.name.to_string();
        let percent = self.fraction.map(|f| f64::from((f * 100.0).round()));
        resp.widget_info(|| WidgetInfo {
            label: Some(name.clone()),
            value: percent,
            ..WidgetInfo::new(Role::ProgressIndicator)
        });
        resp
    }
}
