//! The Usage screen's bar charts (ui-spec.md 6.13, plan-frontier 5.3): the chart of the
//! range, and a session's waterfall. Flat rectangles in whole points, at most 400 a chart
//! (`low_view::usage::CHART_RECTS`), drawn with `painter.rect_filled` alone; no grid.
//!
//! The geometry is the caller's (`low_view::usage::bars`, `::waterfall`). It is worked out
//! once for a key (the caller's: data version, metric, stacking, hidden groups) and a width
//! and height, kept in egui's memory, and only painted after that; the colours are the
//! theme's chart colours (`[chart.themes.<name>]`), looked up as it is painted.
//!
//! A chart is one focus stop: Left and Right move between bars, Enter narrows the range to
//! the bar (as a click does). A drag over the bars selects a span. Hover shows a crosshair
//! and the column it is on; the caller's tooltip lists every series there. Bars grow from
//! the baseline on first show and when the caller's `grow` key changes (a new range),
//! 12 ms apart and 320 ms in all (plan-frontier 1.7 #18), and not in the reduced tier.

use super::{focus_ring, state};
use crate::ui::theme::{self, Look, look};
use egui::{
    Color32, CornerRadius, EventFilter, Id, Key, Modifiers, Rect, Response, Role, Sense, Stroke,
    Ui, WidgetInfo, pos2, vec2,
};
use low_view::tokens::{Palette, Tokens};
use low_view::usage::{BAR_RADIUS, Bars, Ink};
use std::sync::{Arc, OnceLock};

/// The grow animation: in all, and between neighbouring bars at most.
const GROW_SECS: f64 = 0.32;
const GROW_STAGGER: f64 = 0.012;

thread_local! {
    /// How many times a chart's geometry was worked out on this thread: tests read it to
    /// see the cache hold.
    static BUILT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many rectangles the last chart drawn on this thread painted, overlays included.
    static PAINTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How many times a chart's geometry has been worked out on this thread.
pub fn geometry_builds() -> u64 {
    BUILT.with(|b| b.get())
}

/// How many rectangles the last chart drawn on this thread painted (bars, hover column,
/// crosshair and selection).
pub fn last_painted() -> usize {
    PAINTED.with(|p| p.get())
}

/// The theme's chart colours, as egui colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartInk {
    pub series: [Color32; 5],
    pub other: Color32,
    pub warning: Color32,
}

impl ChartInk {
    pub fn of(&self, ink: Ink) -> Color32 {
        match ink {
            Ink::Series(i) => self.series[usize::from(i).min(4)],
            Ink::Other => self.other,
            Ink::Warning => self.warning,
        }
    }
}

/// The built-in themes' palettes, by name: the look carries a palette, not a name.
fn builtins() -> &'static [(&'static str, Palette)] {
    static B: OnceLock<Vec<(&'static str, Palette)>> = OnceLock::new();
    B.get_or_init(|| {
        low_view::theme::BUILTIN
            .iter()
            .filter_map(|n| Some((*n, Palette::resolve(&low_view::theme::builtin(n)?))))
            .collect()
    })
}

/// The chart colours of `look`: a built-in theme's own, else the roles of `[chart]`.
pub fn chart_ink(look: &Look) -> ChartInk {
    let name = builtins()
        .iter()
        .find(|(_, p)| *p == look.palette)
        .map_or("", |(n, _)| *n);
    let (series, other) = Tokens::get().chart.colors(name, &look.palette);
    let at = |i: usize| {
        theme::color(
            series
                .get(i)
                .copied()
                .unwrap_or(look.palette.base.text_muted),
        )
    };
    ChartInk {
        series: [at(0), at(1), at(2), at(3), at(4)],
        other: theme::color(other),
        warning: look.colors().warning,
    }
}

/// What the user did on a chart this frame.
pub struct BarsResponse {
    pub response: Response,
    /// A bar clicked, or Enter on the focused one.
    pub chosen: Option<usize>,
    /// The bar under the pointer, or the focused one.
    pub hovered: Option<usize>,
    /// A drag from one bar to another, when it ends.
    pub span: Option<(usize, usize)>,
}

/// A bar chart drawn from cached geometry.
pub struct BarChart<'a> {
    name: &'a str,
    key: u64,
    height: f32,
    grow: Option<u64>,
    drag: bool,
}

impl<'a> BarChart<'a> {
    /// `name` is the chart's sentence (its accessible name); `key` changes whenever the
    /// geometry would (data, metric, stacking, hidden groups).
    pub fn new(name: &'a str, key: u64) -> Self {
        Self {
            name,
            key,
            height: 96.0,
            grow: None,
            drag: false,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Bars grow from the baseline when this changes (and on first show).
    pub fn grow(mut self, key: u64) -> Self {
        self.grow = Some(key);
        self
    }

    /// A drag selects a span of bars.
    pub fn drag(mut self, on: bool) -> Self {
        self.drag = on;
        self
    }

    /// Draw it: `build` makes the geometry for a width and height when it is not cached;
    /// `spoken` says a bar for the chart's value while it has focus.
    pub fn show(
        self,
        ui: &mut Ui,
        build: impl FnOnce(f32, f32) -> Bars,
        spoken: impl Fn(usize) -> String,
    ) -> BarsResponse {
        let look = look(ui);
        let width = ui.available_width().floor();
        let size = vec2(width, self.height);
        let sense = if self.drag {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        let id = resp.id;
        let bars = geometry(ui, id, self.key, rect.width(), rect.height(), build);
        let n = bars.slots.len();

        // Keyboard: Left and Right move, Enter narrows.
        let focus_id = id.with("focus");
        let mut focus: Option<usize> = ui.ctx().data(|d| d.get_temp::<usize>(focus_id));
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
        let name = self.name.to_string();
        let value = focus.filter(|_| resp.has_focus()).map(&spoken);
        resp.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Image, true, &name);
            info.current_text_value = value.clone();
            info
        });

        // The pointer: a click picks its bar; a drag from one bar to another, a span.
        let at = |x: f32| slot_at(&bars, x - rect.left());
        let drag_id = id.with("drag");
        let mut span = None;
        let mut dragging: Option<(usize, usize)> = None;
        if self.drag {
            if resp.drag_started()
                && let Some(i) = ui
                    .input(|i| i.pointer.press_origin())
                    .or(resp.interact_pointer_pos())
                    .and_then(|p| at(p.x))
            {
                ui.ctx().data_mut(|d| d.insert_temp::<usize>(drag_id, i));
            }
            let start: Option<usize> = ui.ctx().data(|d| d.get_temp(drag_id));
            let now = resp
                .interact_pointer_pos()
                .and_then(|p| at(p.x.clamp(rect.left(), rect.right() - 1.0)));
            if let (Some(a), Some(b)) = (start, now) {
                dragging = Some((a.min(b), a.max(b)));
            }
            if resp.drag_stopped() {
                ui.ctx().data_mut(|d| d.remove::<usize>(drag_id));
                if let Some((a, b)) = dragging {
                    if a != b {
                        span = Some((a, b));
                    } else {
                        chosen = Some(a);
                    }
                }
                dragging = None;
            }
        }
        if resp.clicked()
            && !enter
            && let Some(i) = resp.interact_pointer_pos().and_then(|p| at(p.x))
        {
            chosen = Some(i);
        }
        let hovered = resp
            .hover_pos()
            .and_then(|p| at(p.x))
            .or(focus.filter(|_| resp.has_focus()));

        // Paint: the selection or the hover column, the bars, the crosshair.
        let painter = ui.painter_at(rect);
        let c = look.colors();
        let mut painted = 0;
        let column = |i: usize| {
            bars.slots.get(i).map(|(x, w)| {
                Rect::from_min_size(pos2(rect.left() + x, rect.top()), vec2(*w, rect.height()))
            })
        };
        if let Some((a, b)) = dragging
            && let (Some(ra), Some(rb)) = (column(a), column(b))
        {
            painter.rect_filled(ra.union(rb), 0.0, c.accent_soft);
            painted += 1;
        } else if let Some(r) = hovered.and_then(column) {
            painter.rect_filled(r, 0.0, c.hover);
            painted += 1;
        }
        let ink = chart_ink(&look);
        let grow = self.grow.map(|k| grow_at(ui, id, k, n, &look));
        let bottom = rect.top() + rect.height().floor();
        for r in &bars.rects {
            let mut rr =
                Rect::from_min_size(pos2(rect.left() + r.x, rect.top() + r.y), vec2(r.w, r.h));
            if let Some(Some(g)) = &grow {
                let f = g(r.bucket);
                if f <= 0.0 {
                    continue;
                }
                rr = Rect::from_min_max(
                    pos2(rr.left(), bottom - (bottom - rr.top()) * f),
                    pos2(rr.right(), bottom - (bottom - rr.bottom()) * f),
                );
            }
            let radius = if r.top {
                let k = BAR_RADIUS.min(r.w / 2.0).min(r.h).floor() as u8;
                CornerRadius {
                    nw: k,
                    ne: k,
                    sw: 0,
                    se: 0,
                }
            } else {
                CornerRadius::ZERO
            };
            painter.rect_filled(rr, radius, ink.of(r.part.ink()));
            painted += 1;
        }
        if dragging.is_none()
            && let Some(r) = hovered.and_then(column)
            && resp.hovered()
        {
            let x = (r.center().x).floor() + 0.5;
            painter.vline(
                x,
                rect.y_range(),
                Stroke::new(look.tokens().stroke.hairline, c.border_strong),
            );
            painted += 1;
        }
        PAINTED.with(|p| p.set(painted));
        let st = state(ui, &resp, true, None);
        if st.ring {
            match focus.and_then(column) {
                Some(r) => focus_ring(ui.painter(), r, 0.0, &look),
                None => focus_ring(ui.painter(), rect, 0.0, &look),
            }
        }
        BarsResponse {
            response: resp,
            chosen,
            hovered,
            span,
        }
    }
}

/// The geometry for this key and size: from memory when nothing it depends on changed.
fn geometry(
    ui: &Ui,
    id: Id,
    key: u64,
    width: f32,
    height: f32,
    build: impl FnOnce(f32, f32) -> Bars,
) -> Arc<Bars> {
    type Cached = (u64, f32, f32, Arc<Bars>);
    let mem = id.with("geometry");
    if let Some((k, w, h, b)) = ui.ctx().data(|d| d.get_temp::<Cached>(mem))
        && k == key
        && w == width
        && h == height
    {
        return b;
    }
    BUILT.with(|b| b.set(b.get() + 1));
    let bars = Arc::new(build(width, height));
    ui.ctx()
        .data_mut(|d| d.insert_temp::<Cached>(mem, (key, width, height, bars.clone())));
    bars
}

/// How far each bar has grown, while the grow animation runs (`None` once it has ended, or
/// in the reduced tier): it starts when `key` is first seen. Asks for frames until it ends.
#[allow(clippy::type_complexity)]
fn grow_at(ui: &Ui, id: Id, key: u64, n: usize, look: &Look) -> Option<Box<dyn Fn(usize) -> f32>> {
    let mem = id.with("grow");
    let now = ui.input(|i| i.time);
    let (k, start) = ui
        .ctx()
        .data(|d| d.get_temp::<(u64, f64)>(mem))
        .unwrap_or((!key, now));
    let start = if k != key {
        ui.ctx().data_mut(|d| d.insert_temp(mem, (key, now)));
        now
    } else {
        start
    };
    let elapsed = now - start;
    if !look.transitions() || elapsed >= GROW_SECS || n == 0 {
        return None;
    }
    ui.ctx().request_repaint();
    let stagger = if n > 1 {
        GROW_STAGGER.min(GROW_SECS / 2.0 / (n - 1) as f64)
    } else {
        0.0
    };
    let each = GROW_SECS - stagger * n.saturating_sub(1) as f64;
    Some(Box::new(move |i: usize| {
        let t = ((elapsed - stagger * i as f64) / each).clamp(0.0, 1.0);
        // Ease out: quick from the baseline, settling at the top.
        (1.0 - (1.0 - t).powi(3)) as f32
    }))
}

/// The bucket whose column holds `x` (from the chart's left).
fn slot_at(bars: &Bars, x: f32) -> Option<usize> {
    if bars.slots.is_empty() || x < 0.0 {
        return None;
    }
    let i = bars.slots.iter().rposition(|(sx, _)| *sx <= x).unwrap_or(0);
    let (sx, w) = bars.slots[i];
    let last = bars.slots.len() - 1;
    (i < last || x < sx + w).then_some(i)
}

/// A swatch of a series, as a legend keys it: 8 x 8, radius 2.
pub fn swatch(ui: &Ui, center: egui::Pos2, color: Color32) {
    let r = Rect::from_center_size(center, vec2(8.0, 8.0));
    ui.painter().rect_filled(r, 2.0, color);
}

/// A tooltip's key of a series: a short stroke of its colour.
pub fn line_key(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(12.0, 12.0), Sense::hover());
    ui.painter().line_segment(
        [pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)],
        Stroke::new(2.0, color),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_falls_in_its_bars_column() {
        let bars = Bars {
            slots: vec![(0.0, 18.0), (18.0, 18.0), (36.0, 10.0)],
            ..Default::default()
        };
        assert_eq!(slot_at(&bars, 5.0), Some(0));
        assert_eq!(slot_at(&bars, 14.0), Some(0));
        assert_eq!(slot_at(&bars, 18.0), Some(1));
        assert_eq!(slot_at(&bars, 45.0), Some(2));
        assert_eq!(slot_at(&bars, 46.0), None);
        assert_eq!(slot_at(&bars, -1.0), None);
    }

    #[test]
    fn each_built_in_theme_paints_its_own_chart_colours() {
        for name in low_view::theme::BUILTIN {
            let look = Look::new(&low_view::theme::builtin(name).unwrap());
            let ink = chart_ink(&look);
            let want = &Tokens::get().chart.themes[*name];
            let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
            assert_eq!(
                ink.series.iter().map(|c| hex(*c)).collect::<Vec<_>>(),
                want.series,
                "{name}"
            );
            assert_eq!(hex(ink.other), want.other, "{name}");
        }
    }
}
