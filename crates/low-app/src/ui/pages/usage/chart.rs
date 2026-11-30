//! The chart card (ui-spec.md 6.13, plan-frontier 5.3, D2-06): its title names the metric
//! the tiles chose ("Cost by day"; the tiles are the one selector), and the stacking (None,
//! Model, Project, Kind); with a stacking, a legend of the series above zero that also
//! filters, and a footnote of those left out; then the bars, `clamp(slot × 0.6, 6, 40)`
//! wide, over three gridlines (0, half, max) in `border_subtle` labelled in `micro`
//! `text_disabled`, and a date under every bar up to 14 bars, every nth beyond. Hover shows a crosshair and a tooltip with every series at that bar, in
//! exact figures (the light theme's lighter slots are below 3:1, so the tooltip and the
//! table carry every number). A drag selects a range, Esc undoes it; a click narrows.

use super::{card, numbers, usage};
use crate::ui::a11y::names;
use crate::ui::pages::models::text;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::Segmented;
use crate::ui::widgets::bars::{self, BarChart, ChartInk, chart_ink};
use egui::{CursorIcon, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::{SeriesBy, SeriesUnit, UsagePoint};
use low_view::app::UiAction;
use low_view::app::usage::{UsageAction, UsageModel};
use low_view::usage::{self as words, BarPart, ChartMetric, Stack};
use std::hash::{Hash, Hasher};

/// The bars' height.
const BARS_H: f32 = 120.0;

/// The stacking's choices, in order.
pub const STACKS: [(Option<SeriesBy>, &str); 4] = [
    (None, names::STACK_NONE),
    (Some(SeriesBy::Model), "Model"),
    (Some(SeriesBy::Project), names::STACK_PROJECT),
    (Some(SeriesBy::Kind), names::STACK_KIND),
];

/// The geometry's key: what the bars depend on besides their size.
fn key(u: &UsageModel) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    u.version.hash(&mut h);
    u.metric.hash(&mut h);
    u.query.reprice.hash(&mut h);
    u.query.series_by.hash(&mut h);
    u.hidden.hash(&mut h);
    h.finish()
}

/// What replays the grow animation: the range shown.
fn range_key(from: &str, to: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    (from, to).hash(&mut h);
    h.finish()
}

pub(super) fn show(ui: &mut Ui, u: &UsageModel, out: &mut Vec<UiAction>) {
    let Some(s) = &u.summary else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let now = u.query.reprice;
    let (series, unit) = words::chart_series(s);
    let stack = Stack {
        groups: &s.series_groups,
        hidden: &u.hidden,
    };
    let stacked = u.query.series_by.is_some()
        && !s.series_groups.is_empty()
        && series.iter().any(|p| !p.groups.is_empty());
    let st = stacked.then_some(&stack);
    let ink = chart_ink(&look);
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        ui.horizontal(|ui| {
            // The title, painted: the chart's image carries its name for assistive
            // technology.
            let title = words::chart_title(u.metric, unit);
            let g = look.layout(ui.ctx(), title, Type::UiStrong, c.text_strong, Fit::Extend);
            let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, c.text_strong);
            crate::ui::widgets::trailing(ui, "usage-stack", |ui| {
                ui.horizontal(|ui| {
                    text(ui, "Stack by", Type::Small, c.text_muted);
                    let current = STACKS
                        .iter()
                        .position(|(b, _)| *b == u.query.series_by)
                        .unwrap_or(0);
                    let mut i = current;
                    ui.add(Segmented::new(
                        names::STACK_BY,
                        &mut i,
                        STACKS.iter().map(|(_, l)| *l),
                    ));
                    if i != current {
                        out.push(usage(UsageAction::Stack(STACKS[i].0)));
                    }
                });
            });
        });
        // The legend (stacked: the series above zero, and it filters) or the parts' key.
        let shown = words::legend(&s.series_groups, u.metric, now);
        ui.horizontal(|ui| {
            if stacked {
                legend(ui, u, &stack, &shown.shown, &ink, out);
            } else {
                parts_key(ui, u.metric, &ink);
            }
        });
        if stacked
            && let Some(foot) = words::stack_noun(u.query.series_by)
                .and_then(|noun| words::legend_foot(&shown, u.metric, noun))
        {
            let w = ui.available_width();
            crate::ui::inspector::text(ui, &foot, Type::Small, c.text_muted, Fit::Wrap(w));
        }
        // The top of the scale and the bars' columns, worked out once for the geometry's
        // key and the width.
        let w = ui.available_width();
        let mem = ui.scope_id().with("usage-chart-geometry");
        let k = (key(u), w.to_bits());
        let (max, slots) = match ui
            .ctx()
            .data(|d| d.get_temp::<((u64, u32), (f64, Vec<(f32, f32)>))>(mem))
        {
            Some((at, v)) if at == k => v,
            _ => {
                let b = words::bars(&series, u.metric, now, st, w, BARS_H);
                let v = (b.max, b.slots);
                ui.ctx().data_mut(|d| d.insert_temp(mem, (k, v.clone())));
                v
            }
        };
        // Three gridlines under the bars: 0, half and the max.
        let area = egui::Rect::from_min_size(ui.cursor().min, vec2(w, BARS_H));
        if max > 0.0 && ui.is_rect_visible(area) {
            let stroke = egui::Stroke::new(look.tokens().stroke.hairline, c.border_subtle);
            for g in words::gridlines(max, u.metric) {
                let y = (area.bottom() - g.at * area.height()).round() - 0.5;
                ui.painter().hline(area.x_range(), y, stroke);
                let gl = look.layout_numbers(
                    ui.ctx(),
                    g.label,
                    Type::Micro,
                    c.text_disabled,
                    Fit::Extend,
                );
                let at = if g.at >= 1.0 {
                    pos2(area.right() - gl.size().x, y + 1.0)
                } else {
                    pos2(area.right() - gl.size().x, y - gl.size().y - 1.0)
                };
                ui.painter().galley(at, gl, c.text_disabled);
            }
        }
        let name = words::chart_name(s, u.metric, now);
        let metric = u.metric;
        let r = BarChart::new(&name, key(u))
            .height(BARS_H)
            .grow(range_key(&s.from, &s.to))
            .drag(unit != SeriesUnit::Hour)
            .show(
                ui,
                |w, h| words::bars(&series, metric, now, st, w, h),
                |i| {
                    series
                        .get(i)
                        .map(|p| words::bucket_spoken(p, unit, metric, now, st))
                        .unwrap_or_default()
                },
            );
        if let Some(i) = r.chosen {
            out.push(usage(UsageAction::Bar(i)));
        }
        if let Some((first, last)) = r.span {
            out.push(usage(UsageAction::Span { first, last }));
        }
        if let Some(p) = r.hovered.and_then(|i| series.get(i))
            && r.response.hovered()
        {
            let resp = r.response.clone();
            resp.on_hover_ui_at_pointer(|ui| tip(ui, p, unit, metric, now, st, &ink));
        }
        // A date under every bar up to 14 bars, every nth beyond ("Mon 23").
        if !series.is_empty() {
            let h = look.line(Type::Micro);
            let (row, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
            let step = words::date_step(series.len()).max(1);
            for (i, p) in series.iter().enumerate().step_by(step) {
                let Some((x, sw)) = slots.get(i) else { break };
                let g = look.layout_numbers(
                    ui.ctx(),
                    words::bar_date(&p.key, unit),
                    Type::Micro,
                    c.text_muted,
                    Fit::Extend,
                );
                let cx = row.left() + x + sw / 2.0;
                let gx = (cx - g.size().x / 2.0)
                    .clamp(row.left(), (row.right() - g.size().x).max(row.left()));
                ui.painter().galley(pos2(gx, row.top()), g, c.text_muted);
            }
        }
    });
}

/// A bucket's tooltip: its date, then each series with a line key, the value first and
/// strong, the name after it, and the total.
fn tip(
    ui: &mut Ui,
    p: &UsagePoint,
    unit: SeriesUnit,
    metric: ChartMetric,
    now: bool,
    stack: Option<&Stack>,
    ink: &ChartInk,
) {
    let look = look(ui);
    let c = look.colors();
    let (head, lines) = words::bucket_tip(p, unit, metric, now, stack);
    ui.spacing_mut().item_spacing.y = 2.0;
    text(ui, &head, Type::SmallStrong, c.text_strong);
    for l in lines {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match l.ink {
                Some(i) => bars::line_key(ui, ink.of(i)),
                None => {
                    ui.add_space(12.0);
                }
            }
            if !l.value.is_empty() {
                numbers(ui, &l.value, Type::SmallStrong, c.text_strong);
            }
            text(ui, &l.name, Type::Small, c.text_muted);
        });
    }
}

/// The parts of an unstacked bar of several, keyed (painted; the tooltip names them too).
fn parts_key(ui: &mut Ui, metric: ChartMetric, ink: &ChartInk) {
    let parts: &[BarPart] = match metric {
        ChartMetric::Tokens => &[
            BarPart::Cached,
            BarPart::Fresh,
            BarPart::CacheWrite,
            BarPart::Output,
        ],
        ChartMetric::Cache => &[BarPart::Cached, BarPart::Missed],
        _ => &[],
    };
    let look = look(ui);
    let c = look.colors();
    for p in parts {
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
        bars::swatch(ui, r.center(), ink.of(p.ink()));
        text(ui, p.label(), Type::Small, c.text_muted);
    }
}

/// The legend: one toggle a group above zero in the metric (`listed`), pressed while shown;
/// a click shows or hides it.
fn legend(
    ui: &mut Ui,
    u: &UsageModel,
    stack: &Stack,
    listed: &[usize],
    ink: &ChartInk,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::List)
            .accessibility_label(names::LEGEND),
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (i, g) in stack.groups.iter().enumerate() {
                    if !listed.contains(&i) {
                        continue;
                    }
                    let shown = !u.hidden.contains(&g.key);
                    let label = if g.key == low_types::OTHER_GROUP {
                        "Other"
                    } else {
                        g.label.as_str()
                    };
                    let w = 14.0 + look.text_width(ui.ctx(), label, Type::Small);
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::click());
                    let name = label.to_string();
                    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, shown, &name));
                    let ink_c = if shown {
                        ink.of(stack.part(i).ink())
                    } else {
                        c.border_subtle
                    };
                    bars::swatch(ui, pos2(r.left() + 4.0, r.center().y), ink_c);
                    let tc = if !shown {
                        c.text_disabled
                    } else if resp.hovered() {
                        c.text
                    } else {
                        c.text_muted
                    };
                    let gl = look.layout(ui.ctx(), label, Type::Small, tc, Fit::Extend);
                    ui.painter().galley(
                        pos2(r.left() + 14.0, r.center().y - gl.size().y / 2.0),
                        gl,
                        tc,
                    );
                    if crate::ui::widgets::state(ui, &resp, true, None).ring {
                        crate::ui::widgets::focus_ring(ui.painter(), r, 2.0, &look);
                    }
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    if resp.clicked() {
                        out.push(usage(UsageAction::Series(g.key.clone())));
                    }
                }
            });
        },
    );
}
