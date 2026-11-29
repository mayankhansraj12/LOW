//! "Where it went" (ui-spec.md 6.13): the table's rows as horizontal bars of the chart's
//! metric, largest first, at most eight; the list "Where it went", a button a row named by
//! its label, its value the figure and share ("$2.45, 82 percent"). A click filters, as a
//! table row does. A row is drawn in its group's colour when the chart is stacked by the
//! same grouping (colour follows the entity), else in the first series colour.
//!
//! "When you work" (Year and All): the last 53 weeks of days as a grid, four strengths of
//! one hue; one focus stop, the arrows move a day or a week, Enter (or a click) picks the
//! day. Its cells are cached for the data, metric and width.

use super::{card, numbers, usage};
use crate::ui::a11y::names;
use crate::ui::pages::models::text;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{self, bars::chart_ink};
use egui::{
    Color32, CursorIcon, EventFilter, Key, Modifiers, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};
use low_types::{SeriesBy, UsageGroup, UsageSummary};
use low_view::app::usage::{UsageAction, UsageModel};
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as words, Calendar, ChartMetric};
use std::sync::Arc;

/// At most this many bars.
const WHERE_ROWS: usize = 8;
const ROW_H: f32 = 28.0;
const LABEL_W: f32 = 200.0;
const VALUE_W: f32 = 150.0;

/// The label of a row as the table names it (a project by the sidebar's name for it).
pub(super) fn row_label(model: &AppModel, group: UsageGroup, key: &str, label: &str) -> String {
    if group != UsageGroup::Project {
        return label.to_string();
    }
    let project = model
        .usage
        .summary
        .as_ref()
        .and_then(|s| s.rows.iter().find(|r| r.key == key))
        .and_then(|r| r.project.clone());
    project
        .as_deref()
        .and_then(|p| {
            model
                .projects
                .iter()
                .find(|x| x.path.to_string_lossy() == p)
        })
        .map(|p| p.name.clone())
        .unwrap_or_else(|| label.to_string())
}

pub(super) fn where_it_went(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    let Some(s) = &u.summary else {
        return;
    };
    let rows = words::where_rows(s, u.metric, u.query.reprice, WHERE_ROWS);
    if rows.is_empty() {
        return;
    }
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let ink = chart_ink(&look);
    // Stacked by the grouping: each row in its group's colour.
    let same = matches!(
        (u.query.series_by, s.group),
        (Some(SeriesBy::Model), UsageGroup::Model)
            | (Some(SeriesBy::Project), UsageGroup::Project)
            | (Some(SeriesBy::Kind), UsageGroup::Kind)
    );
    let max = rows.iter().map(|r| r.value).fold(0.0, f64::max);
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        text(ui, names::WHERE_IT_WENT, Type::SmallStrong, c.text_muted);
        ui.add_space(6.0);
        ui.scope_builder(
            UiBuilder::new()
                .accessibility_role(Role::List)
                .accessibility_label(names::WHERE_IT_WENT),
            |ui| {
                for row in &rows {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let label = row_label(model, s.group, &row.key, &row.label);
                    let value = row.spoken();
                    let name = label.clone();
                    resp.widget_info(|| {
                        let mut info = WidgetInfo::labeled(Role::Button, true, &name);
                        info.current_text_value = Some(value.clone());
                        info
                    });
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    if !ui.is_rect_visible(r) {
                        if resp.clicked() {
                            out.push(usage(UsageAction::Row(row.key.clone())));
                        }
                        continue;
                    }
                    let p = ui.painter();
                    if resp.hovered() {
                        p.rect_filled(r, theme::corner(t.radius.xs), c.hover);
                    }
                    let y = r.center().y;
                    let ty = if s.group == UsageGroup::Model {
                        Type::CodeSmall
                    } else {
                        Type::Ui
                    };
                    let g = look.layout(ui.ctx(), label, ty, c.text, Fit::Truncate(LABEL_W - 12.0));
                    p.galley(pos2(r.left() + 4.0, y - g.size().y / 2.0), g, c.text);
                    // The bar: 8 high, its end rounded, from the label column.
                    let room = (r.width() - LABEL_W - VALUE_W).max(0.0);
                    if max > 0.0 && row.value > 0.0 {
                        let w = ((room as f64 * row.value / max).round() as f32).max(2.0);
                        let bar =
                            Rect::from_min_size(pos2(r.left() + LABEL_W, y - 4.0), vec2(w, 8.0));
                        let color = match s.series_groups.iter().position(|g| g.key == row.key) {
                            Some(i) if same => ink.of(low_view::usage::Stack {
                                groups: &s.series_groups,
                                hidden: &u.hidden,
                            }
                            .part(i)
                            .ink()),
                            _ => ink.series[0],
                        };
                        p.rect_filled(
                            bar,
                            egui::CornerRadius {
                                nw: 0,
                                sw: 0,
                                ne: 4,
                                se: 4,
                            },
                            color,
                        );
                    }
                    let words_ = match row.share {
                        Some(pct) => format!("{} · {pct} %", row.words),
                        None => row.words.clone(),
                    };
                    let g = look.layout_numbers(
                        ui.ctx(),
                        words_,
                        Type::Small,
                        c.text_muted,
                        Fit::Truncate(VALUE_W - 8.0),
                    );
                    p.galley(
                        pos2(r.right() - 4.0 - g.size().x, y - g.size().y / 2.0),
                        g,
                        c.text_muted,
                    );
                    if widgets::state(ui, &resp, true, None).ring {
                        widgets::focus_ring_inside(ui.painter(), r, t.radius.xs, &look);
                    }
                    if resp.clicked() {
                        out.push(usage(UsageAction::Row(row.key.clone())));
                    }
                }
            },
        );
    });
}

/// The calendar is shown for Year and All, when the summary is by the day.
pub(super) fn has_calendar(u: &UsageModel) -> bool {
    matches!(
        u.range(),
        Some(low_types::UsageRange::Year | low_types::UsageRange::All)
    ) && u
        .summary
        .as_ref()
        .is_some_and(|s| s.series_unit == low_types::SeriesUnit::Day)
}

/// The calendar's cells, cached for the data, metric and prices.
fn cached_calendar(ui: &Ui, u: &UsageModel, s: &UsageSummary) -> Option<Arc<Calendar>> {
    let id = ui.scope_id().with("usage-calendar");
    let key = (u.version, u.metric, u.query.reprice);
    type C = ((u64, ChartMetric, bool), Option<Arc<Calendar>>);
    if let Some((k, v)) = ui.ctx().data(|d| d.get_temp::<C>(id))
        && k == key
    {
        return v;
    }
    let v = words::calendar(s, u.metric, u.query.reprice).map(Arc::new);
    ui.ctx()
        .data_mut(|d| d.insert_temp::<C>(id, (key, v.clone())));
    v
}

pub(super) fn when_you_work(ui: &mut Ui, u: &UsageModel, out: &mut Vec<UiAction>) {
    let Some(s) = &u.summary else {
        return;
    };
    let Some(cal) = cached_calendar(ui, u, s) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let ink = chart_ink(&look);
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        text(ui, names::WHEN_YOU_WORK, Type::SmallStrong, c.text_muted);
        let label_w = 28.0;
        let w = ui.available_width();
        let pitch = ((w - label_w) / f32::from(cal.weeks))
            .floor()
            .clamp(4.0, 16.0);
        let cell = (pitch - 2.0).max(2.0);
        let top = 16.0;
        let size = vec2(w, top + 7.0 * pitch);
        let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
        let origin = pos2(rect.left() + label_w, rect.top() + top);
        let at = |d: &words::CalendarDay| {
            Rect::from_min_size(
                pos2(
                    origin.x + f32::from(d.col) * pitch,
                    origin.y + f32::from(d.row) * pitch,
                ),
                vec2(cell, cell),
            )
        };
        // Keys: Left and Right a week, Up and Down a day, Enter picks it.
        let focus_id = resp.id.with("day");
        let mut focus: Option<usize> = ui.ctx().data(|d| d.get_temp(focus_id));
        let n = cal.days.len();
        let mut picked = None;
        if resp.has_focus() && n > 0 {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let cur = focus.unwrap_or(cal.busiest.unwrap_or(n - 1)).min(n - 1);
            let (l, r_, up, down, enter) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.key_pressed(Key::Enter) || i.key_pressed(Key::Space),
                )
            });
            let next = if l {
                cur.saturating_sub(7)
            } else if r_ {
                (cur + 7).min(n - 1)
            } else if up {
                cur.saturating_sub(1)
            } else if down {
                (cur + 1).min(n - 1)
            } else {
                cur
            };
            if focus != Some(next) {
                focus = Some(next);
                ui.ctx().data_mut(|d| d.insert_temp(focus_id, next));
            }
            if enter {
                picked = Some(next);
            }
        }
        let hovered = resp
            .hover_pos()
            .and_then(|p| cal.days.iter().position(|d| at(d).expand(1.0).contains(p)));
        if resp.clicked()
            && let Some(i) = resp
                .interact_pointer_pos()
                .and_then(|p| cal.days.iter().position(|d| at(d).expand(1.0).contains(p)))
        {
            picked = Some(i);
        }
        let spoken = words::calendar_spoken(&cal, u.metric);
        let value = match focus
            .filter(|_| resp.has_focus())
            .and_then(|i| cal.days.get(i))
        {
            Some(d) => format!(
                "{}, {}",
                words::date_weekday(&d.day),
                words::exact_value(d.value, u.metric)
            ),
            None => spoken,
        };
        resp.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Image, true, names::WHEN_YOU_WORK);
            info.current_text_value = Some(value.clone());
            info
        });
        let p = ui.painter_at(rect);
        // Four strengths of the first series' hue over the surface; none is a hairline grey.
        let steps: [Color32; 5] = [
            c.border_subtle,
            mix(c.surface, ink.series[0], 0.3),
            mix(c.surface, ink.series[0], 0.55),
            mix(c.surface, ink.series[0], 0.8),
            ink.series[0],
        ];
        for d in cal.days.iter() {
            p.rect_filled(at(d), 2.0, steps[usize::from(d.level.min(4))]);
        }
        for (col, m) in &cal.months {
            let g = look.layout(ui.ctx(), *m, Type::Micro, c.text_muted, Fit::Extend);
            p.galley(
                pos2(origin.x + f32::from(*col) * pitch, rect.top()),
                g,
                c.text_muted,
            );
        }
        for (row, d) in [(0u8, "Mon"), (2, "Wed"), (4, "Fri")] {
            let g = look.layout(ui.ctx(), d, Type::Micro, c.text_muted, Fit::Extend);
            let y = origin.y + f32::from(row) * pitch + cell / 2.0 - g.size().y / 2.0;
            p.galley(pos2(rect.left(), y), g, c.text_muted);
        }
        let mark = hovered.or(focus.filter(|_| resp.has_focus()));
        if let Some(d) = mark.and_then(|i| cal.days.get(i)) {
            widgets::focus_ring(ui.painter(), at(d), 2.0, &look);
        } else if widgets::state(ui, &resp, true, None).ring {
            widgets::focus_ring(ui.painter(), rect, 0.0, &look);
        }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if let Some(d) = hovered.and_then(|i| cal.days.get(i)) {
            let tip = format!(
                "{} · {}",
                words::date_weekday(&d.day),
                words::exact_value(d.value, u.metric)
            );
            resp.on_hover_text_at_pointer(tip);
        }
        if let Some(d) = picked.and_then(|i| cal.days.get(i)) {
            out.push(usage(UsageAction::Day(d.day.clone())));
        }
        ui.horizontal(|ui| {
            numbers(
                ui,
                &words::calendar_spoken(&cal, u.metric),
                Type::Small,
                c.text_muted,
            );
        });
    });
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
