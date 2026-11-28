//! The Usage screen's bar chart (ui-spec.md 6.13): at most three flat rectangles a bucket,
//! whole points, no grid, drawn with `painter.rect_filled` alone.
//!
//! The geometry is `low_view::usage::bars`; it is worked out once for a data version,
//! width, height, metric and theme, kept in egui's memory, and only painted after that.
//! The chart is one focus stop: Left and Right move between bars, Enter narrows the range
//! to the bar (as a click does). Its accessible name is the sentence the caller gives; the
//! table carries the numbers.

use super::{focus_ring, state};
use crate::ui::theme::{Look, look};
use egui::{
    Color32, EventFilter, Id, Key, Modifiers, Rect, Response, Role, Sense, Ui, Vec2, WidgetInfo,
    pos2, vec2,
};
use low_types::{SeriesUnit, UsagePoint};
use low_view::usage::{self, BarPart, Bars, ChartMetric};
use std::sync::Arc;

/// What the chart was asked to draw: the key its geometry is cached by.
#[derive(Clone, Copy, Debug, PartialEq)]
struct GeometryKey {
    version: u64,
    width: f32,
    height: f32,
    metric: ChartMetric,
    now: bool,
    /// The three colours the parts take: a change of theme draws anew.
    colors: [Color32; 3],
}

/// The cached rectangles of a chart, with their colours.
#[derive(Clone)]
struct Cached {
    key: GeometryKey,
    bars: Arc<Bars>,
    shapes: Arc<Vec<(Rect, Color32)>>,
}

thread_local! {
    /// How many times a chart's geometry was worked out on this thread: tests read it to
    /// see the cache hold.
    static BUILT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// How many times a chart's geometry has been worked out on this thread.
pub fn geometry_builds() -> u64 {
    BUILT.with(|b| b.get())
}

/// What the user did on the chart this frame.
pub struct BarsResponse {
    pub response: Response,
    /// A bar clicked, or Enter on the focused one.
    pub chosen: Option<usize>,
    /// The bar under the pointer, or the focused one.
    pub hovered: Option<usize>,
}

/// A bar chart of a usage series.
pub struct BarChart<'a> {
    name: &'a str,
    series: &'a [UsagePoint],
    unit: SeriesUnit,
    metric: ChartMetric,
    now: bool,
    version: u64,
    height: f32,
}

impl<'a> BarChart<'a> {
    /// `name` is the chart's sentence (`low_view::usage::chart_name`); `version` changes
    /// whenever `series` does.
    pub fn new(name: &'a str, series: &'a [UsagePoint], unit: SeriesUnit, version: u64) -> Self {
        Self {
            name,
            series,
            unit,
            metric: ChartMetric::Cost,
            now: false,
            version,
            height: 96.0,
        }
    }

    pub fn metric(mut self, metric: ChartMetric) -> Self {
        self.metric = metric;
        self
    }

    /// Costs at today's prices ("Current prices").
    pub fn now(mut self, now: bool) -> Self {
        self.now = now;
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// The colour of a part in this look.
    pub fn color(look: &Look, part: BarPart) -> Color32 {
        let c = look.colors();
        match part {
            BarPart::Cost | BarPart::Fresh => c.accent,
            BarPart::Cached => c.tool,
            BarPart::Written => c.user,
        }
    }

    pub fn show(self, ui: &mut Ui) -> BarsResponse {
        let look = look(ui);
        let width = ui.available_width().floor();
        let size = vec2(width, self.height);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, &name));
        let id = resp.id;
        let cached = self.geometry(ui, id, &look, rect.size());
        let origin = rect.min.to_vec2();

        // Keyboard: Left and Right move, Enter narrows.
        let focus_id = id.with("focus");
        let mut focus: Option<usize> = ui.ctx().data(|d| d.get_temp::<usize>(focus_id));
        let n = self.series.len();
        let mut chosen = None;
        let mut enter = false;
        if resp.has_focus() && n > 0 {
            // The arrows are the chart's while it has focus, not focus moves.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    id,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (left, right) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                )
            });
            enter = ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
            let cur = focus.unwrap_or(n - 1).min(n - 1);
            let next = if left {
                Some(cur.saturating_sub(1))
            } else if right {
                Some((cur + 1).min(n - 1))
            } else {
                focus.map(|_| cur)
            };
            if next != focus {
                focus = next;
                if let Some(f) = focus {
                    ui.ctx().data_mut(|d| d.insert_temp::<usize>(focus_id, f));
                }
            }
            if enter {
                chosen = Some(cur);
            }
        }
        let hovered_at = resp
            .hover_pos()
            .and_then(|p| slot_at(&cached.bars, p.x - rect.left()));
        if resp.clicked()
            && !enter
            && let Some(i) = resp
                .interact_pointer_pos()
                .and_then(|p| slot_at(&cached.bars, p.x - rect.left()))
        {
            chosen = Some(i);
        }
        let hovered = hovered_at.or(focus.filter(|_| resp.has_focus()));

        let painter = ui.painter_at(rect);
        let c = look.colors();
        if let Some(i) = hovered
            && let Some((x, w)) = cached.bars.slots.get(i)
        {
            let r = Rect::from_min_size(pos2(rect.left() + x, rect.top()), vec2(*w, rect.height()));
            painter.rect_filled(r, 0.0, c.hover);
        }
        for (r, color) in cached.shapes.iter() {
            painter.rect_filled(r.translate(origin), 0.0, *color);
        }
        let st = state(ui, &resp, true, None);
        if st.ring {
            match focus.and_then(|i| cached.bars.slots.get(i)) {
                Some((x, w)) => {
                    let r = Rect::from_min_size(
                        pos2(rect.left() + x, rect.top()),
                        vec2(*w, rect.height()),
                    );
                    focus_ring(ui.painter(), r, 0.0, &look);
                }
                None => focus_ring(ui.painter(), rect, 0.0, &look),
            }
        }
        let resp = match hovered.and_then(|i| self.series.get(i)) {
            Some(p) => {
                let tip = format!(
                    "{} · {}",
                    usage::bucket_label(&p.key, self.unit),
                    usage::chart_value(usage::point_value(p, self.metric, self.now), self.metric)
                );
                resp.on_hover_text_at_pointer(tip)
            }
            None => resp,
        };
        BarsResponse {
            response: resp,
            chosen,
            hovered,
        }
    }

    /// The rectangles for this frame: from memory when nothing they depend on changed.
    fn geometry(&self, ui: &Ui, id: Id, look: &Look, size: Vec2) -> Cached {
        let key = GeometryKey {
            version: self.version,
            width: size.x,
            height: size.y,
            metric: self.metric,
            now: self.now,
            colors: [
                Self::color(look, BarPart::Cost),
                Self::color(look, BarPart::Cached),
                Self::color(look, BarPart::Written),
            ],
        };
        let mem = id.with("geometry");
        if let Some(c) = ui.ctx().data(|d| d.get_temp::<Cached>(mem))
            && c.key == key
        {
            return c;
        }
        BUILT.with(|b| b.set(b.get() + 1));
        let bars = usage::bars(self.series, self.metric, self.now, size.x, size.y);
        let shapes = bars
            .rects
            .iter()
            .map(|r| {
                (
                    Rect::from_min_size(pos2(r.x, r.y), vec2(r.w, r.h)),
                    Self::color(look, r.part),
                )
            })
            .collect();
        let c = Cached {
            key,
            bars: Arc::new(bars),
            shapes: Arc::new(shapes),
        };
        ui.ctx().data_mut(|d| d.insert_temp(mem, c.clone()));
        c
    }
}

/// The bucket whose column holds `x` (from the chart's left), the gaps going to the bar
/// before them.
fn slot_at(bars: &Bars, x: f32) -> Option<usize> {
    if bars.slots.is_empty() || x < 0.0 {
        return None;
    }
    let i = bars.slots.iter().rposition(|(sx, _)| *sx <= x).unwrap_or(0);
    let (sx, w) = bars.slots[i];
    let last = bars.slots.len() - 1;
    (i < last || x <= sx + w).then_some(i)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_falls_in_its_bars_column() {
        let bars = Bars {
            slots: vec![(0.0, 10.0), (18.0, 10.0), (36.0, 10.0)],
            ..Default::default()
        };
        assert_eq!(slot_at(&bars, 5.0), Some(0));
        assert_eq!(slot_at(&bars, 14.0), Some(0));
        assert_eq!(slot_at(&bars, 18.0), Some(1));
        assert_eq!(slot_at(&bars, 45.0), Some(2));
        assert_eq!(slot_at(&bars, 47.0), None);
        assert_eq!(slot_at(&bars, -1.0), None);
    }
}
