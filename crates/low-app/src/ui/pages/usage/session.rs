//! A session's drill-down, in place of the totals, chart and table (ui-spec.md 6.13): the
//! back row "‹ Usage"; the title, project, models and the session's totals; "Open session"
//! (disabled with why when its log is gone) and "Copy resume command"; the waterfall (a bar
//! a request, cached, uncached input, cache writes and output, a miss marked); then one row
//! per request, newest first, named by its kind and model, with its exact figures in
//! `low_view::usage::REQUEST_COLUMNS` (time, kind, model, input, cached and its share,
//! output, reasoning, took, first token, speed, retries, cost), 100 a page with "Show
//! earlier".

use super::{card, usage};
use crate::ui::pages::models::{text, wrapped};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::bars::{StackedBar, StackedPart};
use crate::ui::widgets::{Button, Skeleton};
use egui::{Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::{ProjectId, UsageRecord, UsageRow};
use low_view::app::usage::UsageAction;
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as words};

pub const BACK: &str = "\u{2039} Usage";
pub const OPEN_SESSION: &str = "Open session";
pub const COPY_RESUME: &str = "Copy resume command";
pub const LOG_GONE: &str = "This session's log is no longer on this computer";
pub const REQUESTS: &str = "Requests";
const ROW_H: f32 = 32.0;

/// The widths of the request columns (`low_view::usage::REQUEST_COLUMNS`, in order). The
/// model takes what is left.
const COL_W: [f32; 12] = [
    44.0, 84.0, 0.0, 68.0, 100.0, 60.0, 64.0, 52.0, 68.0, 64.0, 52.0, 60.0,
];
/// The model column is at least this wide (D2-06), shown without its vendor prefix.
const MODEL_MIN_W: f32 = 120.0;
/// A row's stacked bar of its tokens: 120 wide (`STACK_ROW_W`), at the row's right.
const ROW_BAR_W: f32 = crate::ui::widgets::bars::STACK_ROW_W;
/// The waterfall's bars.
const WATERFALL_H: f32 = 72.0;

pub(super) fn show(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    let Some(id) = &u.session else {
        return;
    };
    if ui.add(Button::new(BACK).small().ghost()).clicked() {
        out.push(usage(UsageAction::Back));
    }
    let Some(page) = &u.records else {
        ui.add(Skeleton::lines(4));
        return;
    };
    let look = look(ui);
    let c = look.colors();
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        let title = page
            .session
            .as_ref()
            .map(|s| s.label.clone())
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| id.to_string());
        let h = text(ui, &title, Type::Subheading, c.text_strong);
        h.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &title));
        if let Some(s) = &page.session {
            let mut facts = Vec::new();
            if let Some(p) = &s.project {
                facts.push(p.clone());
            }
            if let Some(m) = &s.models {
                facts.push(m.join(", "));
            }
            if !facts.is_empty() {
                wrapped(ui, &facts.join(" · "), Type::Small, c.text_muted);
            }
            wrapped(ui, &totals_line(s), Type::Small, c.text);
        }
        ui.horizontal(|ui| {
            let project = page.session.as_ref().and_then(|s| project_of(model, s));
            let has_log = page
                .session
                .as_ref()
                .is_none_or(|s| s.has_log.unwrap_or(true));
            let open = match &project {
                Some(_) if has_log => Button::new(OPEN_SESSION).small(),
                _ => Button::new(OPEN_SESSION).small().disabled(LOG_GONE),
            };
            if ui.add(open).clicked()
                && let Some(p) = project
            {
                out.push(UiAction::SelectSession {
                    project: p,
                    id: id.clone(),
                });
            }
            // The same shape as "Open session" (D2-06).
            if ui.add(Button::new(COPY_RESUME).small()).clicked() {
                out.push(UiAction::CopyResumeCommand(id.clone()));
            }
        });
    });
    waterfall(ui, model, &page.records);
    requests(ui, model, &page.records, out);
    if page.more {
        let b = Button::new("Show earlier")
            .small()
            .ghost()
            .loading(u.records_loading);
        if ui.add(b).clicked() {
            out.push(usage(UsageAction::ShowEarlier));
        }
    }
}

/// "24 requests · 586K input · 62 % cached · 9.1K output · 3 min · $0.743".
fn totals_line(s: &UsageRow) -> String {
    words::session_totals(&s.totals, s.billing)
}

/// The project a session row is in, by its id or else its folder.
fn project_of(model: &AppModel, s: &UsageRow) -> Option<ProjectId> {
    if let Some(id) = &s.project_id {
        return Some(ProjectId(id.clone()));
    }
    let path = s.project.as_deref()?;
    model
        .projects
        .iter()
        .find(|p| p.path.to_string_lossy() == path)
        .map(|p| p.id.clone())
}

fn requests(ui: &mut Ui, model: &AppModel, records: &[UsageRecord], _out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let offset = model.clock.utc_offset;
    ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::List)
            .accessibility_label(REQUESTS),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            // Narrow: Retries, then Took, go first.
            let shown: Vec<(&str, f32)> = words::REQUEST_COLUMNS
                .into_iter()
                .zip(COL_W)
                .filter(|(n, _)| match *n {
                    "Retries" => w >= 1000.0,
                    "Reasoning" => w >= 820.0,
                    "Speed" => w >= 760.0,
                    "First token" => w >= 700.0,
                    "Took" => w >= 640.0,
                    _ => true,
                })
                .collect();
            let fixed: f32 = shown.iter().map(|(_, w)| w).sum();
            let model_w = (w - fixed - 24.0 - ROW_BAR_W - 8.0).max(MODEL_MIN_W);
            let lay = |r: Rect| -> Vec<(&str, Rect)> {
                let mut x = r.left() + 12.0;
                shown
                    .iter()
                    .map(|(n, cw)| {
                        let cw = if *cw == 0.0 { model_w } else { *cw };
                        let cr = Rect::from_min_size(pos2(x, r.top()), vec2(cw - 8.0, r.height()));
                        x += cw;
                        (*n, cr)
                    })
                    .collect()
            };
            let (hr, _) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
            for (n, cr) in lay(hr) {
                let g = look.layout(ui.ctx(), n, Type::SmallStrong, c.text_muted, Fit::Extend);
                ui.painter().galley(
                    pos2(cr.left(), cr.center().y - g.size().y / 2.0),
                    g,
                    c.text_muted,
                );
            }
            for r in records {
                let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
                let rc = words::request_cells(r, offset);
                let cells = rc.by_column();
                let name = words::request_name(r);
                // Every figure is read, the columns a narrow window drops too.
                let value = rc.spoken();
                resp.widget_info(|| {
                    let mut info = WidgetInfo::labeled(Role::Row, true, &name);
                    info.current_text_value = Some(value.clone());
                    info
                });
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                // The request's tokens as one 120 pt stacked bar inside its row: cached,
                // uncached input, cache writes and output, no segment under 2 pt.
                let u = &r.usage;
                let parts = [
                    StackedPart::new("Cached", u.cache_read as f64, ""),
                    StackedPart::new("Input", u.input as f64, ""),
                    StackedPart::new("Cache writes", u.cache_write as f64, ""),
                    StackedPart::new("Output", u.output as f64, ""),
                ];
                let bar = Rect::from_min_size(
                    pos2(rect.right() - 12.0 - ROW_BAR_W, rect.top()),
                    vec2(ROW_BAR_W, rect.height()),
                );
                ui.new_child(
                    UiBuilder::new()
                        .max_rect(bar)
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                )
                .add(StackedBar::new(&parts).row());
                for (n, cr) in lay(rect) {
                    let Some(&(_, v)) = cells.iter().find(|(k, _)| *k == n) else {
                        continue;
                    };
                    // The model without its vendor prefix ("claude-opus-5-5").
                    let v = if n == "Model" {
                        v.split_once('/').map_or(v, |(_, m)| m)
                    } else {
                        v
                    };
                    let (ty, ink) = match n {
                        "Kind" | "Cost" | "Speed" | "First token" | "Took" => {
                            (Type::Small, c.text_muted)
                        }
                        "Model" => (Type::CodeSmall, c.text),
                        _ => (Type::Small, c.text),
                    };
                    let g = look.layout_numbers(ui.ctx(), v, ty, ink, Fit::Truncate(cr.width()));
                    ui.painter()
                        .galley(pos2(cr.left(), cr.center().y - g.size().y / 2.0), g, ink);
                }
                ui.painter().hline(
                    rect.x_range(),
                    rect.bottom() - 0.5,
                    Stroke::new(t.stroke.hairline, c.border_subtle),
                );
            }
        },
    );
}

/// The waterfall: a bar a request on the session's order of requests, split into cached,
/// uncached input, cache writes and output, a miss marked above its bar; the hover lists a
/// request's figures, the line under it names the misses.
fn waterfall(ui: &mut Ui, model: &AppModel, records: &[UsageRecord]) {
    use crate::ui::a11y::names;
    use crate::ui::widgets::bars::{self, BarChart, chart_ink};
    use std::hash::{Hash, Hasher};
    if records.is_empty() {
        return;
    }
    let look = look(ui);
    let c = look.colors();
    let ink = chart_ink(&look);
    let mut h = std::hash::DefaultHasher::new();
    (model.usage.version, records.len()).hash(&mut h);
    for r in records.iter().take(2) {
        (r.at_ms, r.seq).hash(&mut h);
    }
    let key = h.finish();
    let shown = words::waterfall_records(records);
    let offset = model.clock.utc_offset;
    card(ui, 16.0, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        text(
            ui,
            &words::waterfall_title(records.len()),
            Type::SmallStrong,
            c.text_muted,
        );
        let spoken = words::waterfall_spoken(records);
        let r = BarChart::new(names::WATERFALL, key)
            .height(WATERFALL_H)
            .show(
                ui,
                |w, h| words::waterfall(records, w, h),
                |i| {
                    shown
                        .get(i)
                        .map(|r| {
                            let (head, lines) = words::request_tip(r, i + 1, offset);
                            let body: Vec<String> = lines
                                .iter()
                                .map(|l| format!("{} {}", l.name, l.value))
                                .collect();
                            format!("{head}: {}", body.join(", "))
                        })
                        .unwrap_or_else(|| spoken.clone())
                },
            );
        if !r.response.has_focus() {
            let v = spoken.clone();
            ui.ctx()
                .accesskit_node_builder(r.response.id, |n| n.set_value(v));
        }
        if let Some((i, rec)) = r.hovered.and_then(|i| shown.get(i).map(|x| (i, *x)))
            && r.response.hovered()
        {
            r.response.clone().on_hover_ui_at_pointer(|ui| {
                let (head, lines) = words::request_tip(rec, i + 1, offset);
                ui.spacing_mut().item_spacing.y = 2.0;
                text(ui, &head, Type::SmallStrong, c.text_strong);
                for l in lines {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(k) = l.ink {
                            bars::line_key(ui, ink.of(k));
                        }
                        super::numbers(ui, &l.value, Type::SmallStrong, c.text_strong);
                        text(ui, &l.name, Type::Small, c.text_muted);
                    });
                }
            });
        }
        wrapped(ui, &spoken, Type::Small, c.text_muted);
    });
}
