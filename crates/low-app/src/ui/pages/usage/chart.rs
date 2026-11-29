//! The chart card (ui-spec.md 6.13, plan-frontier 5.3): the metric (Cost, Tokens, Cache,
//! Requests) and the stacking (None, Model, Project, Kind); with a stacking, a legend
//! that also filters; then the bars, the max label at top right and the first and last
//! dates below. Hover shows a crosshair and a tooltip with every series at that bar, in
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
            let current = ChartMetric::ALL
                .iter()
                .position(|m| *m == u.metric)
                .unwrap_or(0);
            let mut i = current;
            ui.add(Segmented::new(
                names::CHART,
                &mut i,
                ChartMetric::ALL.iter().map(|m| m.label()),
            ));
            if i != current {
                out.push(usage(UsageAction::Metric(ChartMetric::ALL[i])));
            }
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
        // The legend (stacked: it filters) or the parts' key, then the max label.
        ui.horizontal(|ui| {
            if stacked {
                legend(ui, u, &stack, &ink, out);
            } else {
                parts_key(ui, u.metric, &ink);
            }
            // The top of the scale, worked out once for the geometry's key.
            let mem = ui.scope_id().with("usage-chart-max");
            let k = key(u);
            let max = match ui.ctx().data(|d| d.get_temp::<(u64, f64)>(mem)) {
                Some((at, max)) if at == k => max,
                _ => {
                    let max = words::bars(&series, u.metric, now, st, 1.0, 1.0).max;
                    ui.ctx().data_mut(|d| d.insert_temp(mem, (k, max)));
                    max
                }
            };
            if max > 0.0 {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let max = format!("{} max", words::chart_value(max, u.metric));
                    numbers(ui, &max, Type::Small, c.text_muted);
                });
            }
        });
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
        if let (Some(first), Some(last)) = (series.first(), series.last()) {
            ui.horizontal(|ui| {
                numbers(
                    ui,
                    &words::bucket_label(&first.key, unit),
                    Type::Micro,
                    c.text_muted,
                );
                if series.len() > 1 {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        numbers(
                            ui,
                            &words::bucket_label(&last.key, unit),
                            Type::Micro,
                            c.text_muted,
                        );
                    });
                }
            });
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

/// The legend: one toggle a group, pressed while shown; a click shows or hides it.
fn legend(ui: &mut Ui, u: &UsageModel, stack: &Stack, ink: &ChartInk, out: &mut Vec<UiAction>) {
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
