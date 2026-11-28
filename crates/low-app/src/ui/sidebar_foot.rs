//! The sidebar's foot (ui-spec.md 6.1.1): the local model and what it is doing, the
//! downloads running, and the way to the model manager, the Usage screen and settings.
//!
//! [`sidebar_foot`] draws from [`low_view::app::ModelsState`] (the models to choose, read
//! at start-up, and the downloads) and reports clicks as [`UiAction`]s. The model row
//! opens the model manager on Running and a download row on Downloads
//! ([`ModelsAction::Open`]); a model that runs or loads has a Stop button, which asks first
//! when sessions use it; "Settings" opens settings. The row of the open
//! route is selected. The sidebar gives it [`height`].

use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Button, IconButton, Keys, NavRow, Popover};
use egui::{Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use low_view::app::usage::UsageAction;
use low_view::app::{
    AppModel, FootLine, ModelDownload, ModelsAction, ModelsState, ModelsTab, Route,
    SettingsSection, UiAction,
};

/// Padding of the foot and the gap between its rows.
const PAD: f32 = 8.0;
const ROW_GAP: f32 = 2.0;
/// The thin bar of a download row.
const BAR: f32 = 2.0;

/// How tall the foot is for this model: its rows, the gaps and the padding.
pub fn height(ui: &Ui, model: &AppModel) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let small = look.line(Type::Small);
    let s = &model.models;
    let mut rows = vec![look.size.row, look.size.row, look.size.row];
    if s.foot().is_some() {
        rows.push(2.0 * t.space.sp6 + look.line(Type::UiMedium) + ROW_GAP + small);
    }
    let (downloads, more) = s.foot_downloads();
    rows.extend(downloads.iter().map(|_| 3.0 * t.space.sp4 + small + BAR));
    if more > 0 {
        rows.push(2.0 * t.space.sp4 + small);
    }
    2.0 * PAD + rows.iter().sum::<f32>() + ROW_GAP * (rows.len() - 1) as f32
}

/// The foot.
pub fn sidebar_foot(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    // The foot reads the models to choose (`models.list`, read at start-up), never the
    // overview: starting the app runs no program and reads no model file.
    let s = &model.models;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let top = ui.cursor().top();
    ui.painter().hline(
        ui.max_rect().x_range(),
        top,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    egui::Frame::new()
        .inner_margin(egui::Margin::same(PAD as i8))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            if let Some(foot) = s.foot() {
                let stop = foot.stop.is_some();
                let row = model_row(ui, &foot.name, foot.line, stop);
                if row.clicked() {
                    out.push(UiAction::Models(ModelsAction::Open(ModelsTab::Running)));
                }
                if let Some(id) = &foot.stop {
                    stop_button(ui, model, row.rect, id, out);
                }
            }
            let (rows, more) = s.foot_downloads();
            for d in rows {
                if download_row(ui, d).clicked() {
                    out.push(UiAction::Models(ModelsAction::Open(ModelsTab::Downloads)));
                }
            }
            if more > 0 {
                let words = if more == 1 {
                    "1 more download".to_string()
                } else {
                    format!("{more} more downloads")
                };
                if more_row(ui, &words).clicked() {
                    out.push(UiAction::Models(ModelsAction::Open(ModelsTab::Downloads)));
                }
            }
            let models = NavRow::new(Icon::Chip, names::LOCAL_MODELS)
                .selected(matches!(model.route, Route::Models(_)));
            if ui.add(models).clicked() {
                out.push(UiAction::Models(ModelsAction::Open(s.tab)));
            }
            let usage = NavRow::new(Icon::Usage, names::USAGE)
                .keycap(Keys::of_os(
                    egui::KeyboardShortcut::new(
                        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
                        egui::Key::U,
                    ),
                    ui.ctx().os(),
                ))
                .selected(model.route == Route::Usage);
            if ui.add(usage).clicked() {
                out.push(UiAction::Usage(UsageAction::Open {
                    range: None,
                    session: None,
                }));
            }
            let keys = Keys::of_os(
                egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma),
                ui.ctx().os(),
            );
            let settings = NavRow::new(Icon::Settings, names::SETTINGS)
                .keycap(keys)
                .selected(matches!(model.route, Route::Settings(_)));
            if ui.add(settings).clicked() {
                out.push(UiAction::OpenSettings(SettingsSection::General));
            }
        });
}

/// The row's background when hovered or pressed.
fn paint_state(ui: &Ui, rect: Rect, resp: &Response) {
    let look = look(ui);
    let c = look.colors();
    let r = theme::corner(look.tokens().radius.sm);
    if resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(rect, r, c.pressed);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, r, c.hover);
    }
    if resp.has_focus() && theme::focus_visible(ui.ctx()) {
        ui.painter().rect_stroke(
            rect.shrink(look.tokens().stroke.focus_offset),
            r,
            Stroke::new(look.tokens().stroke.focus, c.accent),
            egui::StrokeKind::Inside,
        );
    }
}

/// The model row's Stop: a small icon button at its right. It asks first when sessions
/// use the model.
fn stop_button(ui: &mut Ui, model: &AppModel, row: Rect, id: &str, out: &mut Vec<UiAction>) {
    let side = 24.0;
    let at = Rect::from_center_size(
        pos2(row.right() - PAD - side / 2.0, row.center().y),
        vec2(side, side),
    );
    let resp = ui.put(at, IconButton::new(Icon::Stop, names::STOP_MODEL).small());
    let stop = UiAction::Models(ModelsAction::Stop(id.to_string()));
    match ModelsState::stop_question(ModelsState::sessions_using(model, id).len()) {
        None if resp.clicked() => out.push(stop),
        None => {}
        Some(q) => {
            Popover::new(&resp, "Stop the model").show(ui, |ui| {
                let look = look(ui);
                let c = look.colors();
                let w = ui.available_width();
                let g = look.layout(ui.ctx(), &q, Type::Ui, c.text, Fit::Wrap(w));
                ui.label(g);
                if ui.add(Button::new("Stop").danger().small()).clicked() {
                    out.push(stop);
                    Popover::close(ui.ctx(), resp.id);
                }
            });
        }
    }
}

/// The local model: the `chip` icon, the name in `ui_medium`, and its state below; room
/// at the right for Stop when `stop`.
fn model_row(ui: &mut Ui, name: &str, line: FootLine, stop: bool) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp6;
    let h = pad + look.line(Type::UiMedium) + ROW_GAP + look.line(Type::Small) + pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    paint_state(ui, rect, &resp);
    let p = ui.painter();
    let icon = t.size.fixed.icon;
    let x0 = rect.left() + PAD;
    let y1 = rect.top() + pad + look.line(Type::UiMedium) / 2.0;
    icons::paint(p, Icon::Chip, pos2(x0 + icon / 2.0, y1), icon, c.text_muted);
    let x = x0 + icon + t.space.sp8;
    let right = rect.right() - PAD - if stop { 24.0 + t.space.sp4 } else { 0.0 };
    let w = (right - x).max(0.0);
    let g = look.layout(ui.ctx(), name, Type::UiMedium, c.text, Fit::Truncate(w));
    p.galley(pos2(x, rect.top() + pad), g, c.text);
    let ink = match line {
        FootLine::Failed => c.error,
        FootLine::Missing => c.warning,
        _ => c.text_muted,
    };
    let y2 = rect.top() + pad + look.line(Type::UiMedium) + ROW_GAP;
    let mut tx = x;
    if line == FootLine::Loading {
        let g = t.size.fixed.status_glyph;
        icons::paint(
            p,
            Glyph::HalfRing,
            pos2(tx + g / 2.0, y2 + look.line(Type::Small) / 2.0),
            g,
            c.accent,
        );
        tx += g + t.space.sp4;
    }
    let words = line.text();
    let g = look.layout(
        ui.ctx(),
        &words,
        Type::Small,
        ink,
        Fit::Truncate((right - tx).max(0.0)),
    );
    p.galley(pos2(tx, y2), g, ink);
    let label = names::fill(names::LOCAL_MODEL, &[("name", name)]);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_description(words));
    resp
}

/// A download: the model's name and "62 % · 4 min", over a thin bar.
fn download_row(ui: &mut Ui, d: &ModelDownload) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp4;
    let line = look.line(Type::Small);
    let h = pad + line + t.space.sp4 + BAR + pad;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    paint_state(ui, rect, &resp);
    let p = ui.painter();
    let x = rect.left() + PAD + t.size.fixed.icon + t.space.sp8;
    let right = rect.right() - PAD;
    let short = d.short();
    let sg = look.layout(ui.ctx(), &short, Type::Small, c.text_muted, Fit::Extend);
    let sw = sg.size().x;
    p.galley(pos2(right - sw, rect.top() + pad), sg, c.text_muted);
    let g = look.layout(
        ui.ctx(),
        &d.name,
        Type::Small,
        c.text,
        Fit::Truncate((right - sw - t.space.sp8 - x).max(0.0)),
    );
    p.galley(pos2(x, rect.top() + pad), g, c.text);
    let bar = Rect::from_min_max(
        pos2(x, rect.top() + pad + line + t.space.sp4),
        pos2(right, rect.top() + pad + line + t.space.sp4 + BAR),
    );
    let r = theme::corner(t.radius.pill);
    p.rect_filled(bar, r, c.border);
    let filled = (d.fraction().unwrap_or(0.0) * bar.width()).round();
    if filled > 0.0 {
        p.rect_filled(Rect::from_min_size(bar.min, vec2(filled, BAR)), r, c.accent);
    }
    let label = d.name.clone();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_description(short));
    resp
}

/// "1 more download".
fn more_row(ui: &mut Ui, words: &str) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let h = t.space.sp4 * 2.0 + look.line(Type::Small);
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    paint_state(ui, rect, &resp);
    let x = rect.left() + PAD + t.size.fixed.icon + t.space.sp8;
    let g = look.layout(ui.ctx(), words, Type::Small, c.text_muted, Fit::Extend);
    ui.painter()
        .galley(pos2(x, rect.top() + t.space.sp4), g, c.text_muted);
    let label = words.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    resp
}
