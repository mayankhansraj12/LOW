//! A local model's detail panel (plan-frontier 5.4, ui-spec.md 6.5): `model_detail_w`
//! (420) wide over the right of the page, sliding in from the right in `slow_ms` (at once
//! in the reduced tier).
//!
//! It holds the large memory-fit bar; a context-size control that asks the host for a fit
//! plan `plan_debounce_ms` (150) after the last move and redraws the bar and the verdict
//! from the answer (`UiAction::PlanModel`, `AppModel.model_plan`); the KV cache type; the
//! reading and writing speeds seen as two sparklines; the sessions using the model; its
//! server's log; Benchmark; and Remove… for a stopped model.

use super::{ModelsUi, fit_chip, heading, parts, sessions_using, text, wrapped};
use crate::ui::UiCache;
use crate::ui::frame::Ask;
use crate::ui::icons::Icon;
use crate::ui::theme::{Elevation, Type, look};
use crate::ui::widgets::{
    Button, Card, Chip, FitBar, IconButton, Segment, Segmented, SessionRow, SessionState, scroll,
};
use egui::{
    Align, Area, Frame, Id, Layout, Margin, Order, Rect, Role, Sense, Stroke, Ui, WidgetInfo, pos2,
    vec2,
};
use low_types::overview::InstalledModel;
use low_view::app::{AppModel, ModelState, ModelsAction, ModelsState, UiAction, ctx_k};
use low_view::format;
use std::time::Duration;

/// The panel's log is at most 240 high.
const LOG_MAX_H: f32 = 240.0;
/// A sparkline's size.
const SPARK_W: f32 = 120.0;
const SPARK_H: f32 = 24.0;
/// The panel's padding.
const PAD: f32 = 20.0;

fn anim_id() -> Id {
    Id::unique("low-models-detail")
}

/// The panel over `page`, while one is open or it slides away.
pub fn show(
    ui: &mut Ui,
    page: Rect,
    model: &AppModel,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let t = look.tokens();
    let open = cache.get::<ModelsUi>().detail.clone();
    // The model shown while the panel slides away.
    let last_id = anim_id().with("model");
    if let Some(id) = &open {
        ctx.data_mut(|d| d.insert_temp(last_id, id.clone()));
    }
    let shown =
        ctx.animate_bool_with_time(anim_id(), open.is_some(), look.duration(t.motion.slow_ms));
    if shown <= 0.0 {
        return;
    }
    let Some(id) = open.or_else(|| ctx.data(|d| d.get_temp::<String>(last_id))) else {
        return;
    };
    let s = &model.models;
    let Some(m) = s
        .overview
        .as_ref()
        .and_then(|o| o.installed.iter().find(|m| m.id == id))
        .cloned()
    else {
        // Removed while it showed.
        cache.get::<ModelsUi>().detail = None;
        return;
    };
    let w = t.layout.model_detail_w.min(page.width());
    let x = page.right() - w * shown;
    let c = look.colors();
    Area::new(anim_id())
        .order(Order::Middle)
        .fixed_pos(pos2(x, page.top()))
        .show(&ctx, |ui| {
            Frame::new()
                .fill(c.raised)
                .stroke(Stroke::new(t.stroke.hairline, c.border_subtle))
                .shadow(look.shadow(Elevation::Overlay))
                .inner_margin(Margin::same(PAD as i8))
                .show(ui, |ui| {
                    let inner = vec2(w - 2.0 * PAD, page.height() - 2.0 * PAD);
                    ui.set_min_size(inner);
                    ui.set_max_size(inner);
                    crate::ui::widgets::group(ui, &format!("{id} details"), |ui| {
                        panel(ui, model, &m, cache, out);
                    });
                });
        });
}

fn panel(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let s = &model.models;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let state = s.state_of(&m.id);
    ui.spacing_mut().item_spacing.y = t.space.sp12;
    // The head: the id, its state, and the way out.
    ui.horizontal(|ui| {
        heading(ui, &m.id);
        match &state {
            ModelState::Running => {
                ui.add(Chip::new("Running").ok());
            }
            ModelState::Loading => {
                ui.add(Chip::new("Loading").accent());
            }
            ModelState::Failed(_) => {
                ui.add(Chip::new("Could not load").err());
            }
            ModelState::Stopped => {}
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add(IconButton::new(
                    Icon::Close,
                    crate::ui::a11y::names::CLOSE_DETAILS,
                ))
                .clicked()
            {
                cache.get::<ModelsUi>().detail = None;
            }
        });
    });
    scroll::show(ui, scroll::vertical(("models-detail", &m.id)), |ui| {
        ui.spacing_mut().item_spacing.y = t.space.sp16;
        ui.set_width(ui.available_width());
        memory(ui, model, m, &state, cache, out);
        speeds(ui, s, &m.id);
        users(ui, model, &m.id, out);
        log(ui, s, &m.id);
        // Benchmark; Remove… for a stopped model.
        ui.horizontal(|ui| {
            let benching = s.benching(&m.id);
            let b = Button::new("Benchmark")
                .small()
                .loading(benching)
                .enabled(!benching)
                .tooltip("Measure how fast this model reads and writes on this computer");
            if ui.add(b).clicked() {
                out.push(UiAction::Models(ModelsAction::bench(&m.id)));
            }
            if state == ModelState::Stopped
                && ui
                    .add(Button::new("Remove\u{2026}").ghost().danger().small())
                    .clicked()
            {
                crate::ui::frame::ask(
                    cache,
                    Ask::RemoveModel {
                        id: m.id.clone(),
                        size: format::bytes(m.bytes),
                    },
                );
            }
        });
        text(
            ui,
            &ModelsState::card_meta(m, s.running_server(&m.id)),
            Type::Small,
            c.text_muted,
        );
    });
}

/// The large fit bar at the context chosen, its verdict, the context control and the KV
/// cache type.
fn memory(
    ui: &mut Ui,
    model: &AppModel,
    m: &InstalledModel,
    state: &ModelState,
    cache: &mut UiCache,
    out: &mut Vec<UiAction>,
) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let own = s
        .running_server(&m.id)
        .and_then(|r| r.ctx)
        .or(m.ctx)
        .or(m.plan.as_ref().map(|p| p.ctx));
    let st = cache.get::<ModelsUi>();
    let chosen = st.ctx.map(|(c, _, _)| c).or(own);
    // The plan is asked for 150 ms after the last move.
    if let Some((ctx, at, asked)) = st.ctx
        && !asked
    {
        let wait = f64::from(look.tokens().motion.plan_debounce_ms) / 1000.0;
        let now = ui.input(|i| i.time);
        if now - at >= wait {
            out.push(UiAction::PlanModel {
                model: m.id.clone(),
                ctx: Some(ctx),
            });
            st.ctx = Some((ctx, at, true));
        } else {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64((wait - (now - at)).max(0.0)));
        }
    }
    let asked = model.model_plan.as_ref();
    let waiting = asked.is_none_or(|p| p.ctx != chosen || ModelsState::local_id(&p.model) != m.id)
        && st.ctx.is_some();
    let plan = s.plan_at(asked, &m.id, chosen);
    if let Some(p) = plan {
        let running = *state == ModelState::Running && chosen == own;
        ui.add(FitBar::new(parts(p)).live(running));
        ui.horizontal(|ui| {
            ui.add(fit_chip(ModelsState::plan_fit(p)));
            let mut words = format!("at {} context · KV cache {}", ctx_k(p.ctx), p.kv);
            if waiting {
                words.push_str(" · working it out");
            }
            text(ui, &words, Type::Small, c.text_muted);
        });
    } else if let Some(Err(e)) = asked.map(|p| &p.plan) {
        wrapped(ui, e, Type::Small, c.error);
    }
    // The context control: the sizes it can run at.
    let steps = ModelsState::ctx_steps(own);
    let mut i = chosen
        .and_then(|c| steps.iter().position(|s| *s == c))
        .unwrap_or(steps.len().saturating_sub(1));
    let before = i;
    let segments: Vec<Segment> = steps.iter().map(|s| Segment::new(ctx_k(*s))).collect();
    let name = crate::ui::a11y::names::CONTEXT_SIZE;
    text(ui, name, Type::Small, c.text);
    ui.add(Segmented::new(name, &mut i, segments));
    if i != before
        && let Some(ctx) = steps.get(i)
    {
        let now = ui.input(|inp| inp.time);
        cache.get::<ModelsUi>().ctx = Some((*ctx, now, false));
        ui.ctx().request_repaint();
    }
}

/// Reading and writing speeds seen, as two sparklines; "—" until there are enough.
fn speeds(ui: &mut Ui, s: &ModelsState, id: &str) {
    let look = look(ui);
    let c = look.colors();
    let samples = s.speed_samples.get(ModelsState::local_id(id));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = look.tokens().space.sp24;
        for (label, values) in [
            ("Reading", samples.map(|x| &x.reads)),
            ("Writing", samples.map(|x| &x.writes)),
        ] {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                text(ui, label, Type::Micro, c.text_muted);
                let list: Vec<f32> = values
                    .map(|v| v.iter().copied().collect())
                    .unwrap_or_default();
                let shown: Vec<Option<f64>> = list.iter().map(|v| Some(f64::from(*v))).collect();
                let last = list.last().map(|v| format::speed(*v));
                text(
                    ui,
                    last.as_deref().unwrap_or(format::UNKNOWN),
                    Type::UiMedium,
                    c.text,
                );
                if low_view::usage::spark_shown(&shown) {
                    sparkline(ui, label, &list);
                }
            });
        }
    });
}

/// A sparkline of `values`, oldest first: a line in `ink`, the last point in `accent`.
fn sparkline(ui: &mut Ui, name: &str, values: &[f32]) {
    let look = look(ui);
    let c = look.colors();
    let (rect, resp) = ui.allocate_exact_size(vec2(SPARK_W, SPARK_H), Sense::hover());
    let (lo, hi) = values
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let span = (hi - lo).max(f32::EPSILON);
    let n = (values.len().max(2) - 1) as f32;
    let points: Vec<egui::Pos2> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            pos2(
                rect.left() + rect.width() * i as f32 / n,
                rect.bottom() - 2.0 - (rect.height() - 4.0) * (v - lo) / span,
            )
        })
        .collect();
    if let Some(last) = points.last().copied() {
        ui.painter()
            .add(egui::Shape::line(points, Stroke::new(1.5, c.ink)));
        ui.painter().circle_filled(last, 2.5, c.accent);
    }
    let words = format!("{name}, last {} turns", values.len());
    resp.widget_info(|| WidgetInfo::labeled(Role::Image, true, &words));
}

/// The open sessions on the model, each opening its session.
fn users(ui: &mut Ui, model: &AppModel, id: &str, out: &mut Vec<UiAction>) {
    let users = sessions_using(model, id);
    if users.is_empty() {
        return;
    }
    heading(ui, "Sessions using this model");
    Card::new().show(ui, |ui| {
        for (i, row) in users.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            let project = model
                .project(&row.project)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            let state = SessionState::from(model.status(&row.id));
            let resp = ui.add(
                SessionRow::new(model.title(&row.id), state, project.clone(), "")
                    .project(project)
                    .selected(model.active.as_ref() == Some(&row.id)),
            );
            if resp.clicked() {
                out.push(UiAction::SelectSession {
                    project: row.project.clone(),
                    id: row.id.clone(),
                });
            }
        }
    });
}

/// The end of the running server's log.
fn log(ui: &mut Ui, s: &ModelsState, id: &str) {
    let Some(r) = s.running_server(id) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    heading(ui, "Server log");
    Card::new().show(ui, |ui| {
        Frame::new()
            .inner_margin(Margin::same(look.size.card_pad as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if let Some(path) = &r.log {
                    let path = low_core::config::Paths::pretty(std::path::Path::new(path));
                    text(ui, &path, Type::Small, c.text_muted);
                }
                let area = scroll::vertical(("server-log", &r.model))
                    .auto_shrink([false, true])
                    .max_height(LOG_MAX_H)
                    .stick_to_bottom(true);
                if r.log_tail.is_empty() {
                    text(ui, "Nothing in the log yet.", Type::Small, c.text_muted);
                    return;
                }
                scroll::show(ui, area, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for line in &r.log_tail {
                        text(ui, line, Type::CodeSmall, c.text_muted);
                    }
                });
            });
    });
}
