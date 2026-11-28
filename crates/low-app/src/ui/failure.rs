//! When LOW's engine keeps stopping (ui-spec.md 6.11): the chat area and pages are
//! replaced by an error state with the last 50 lines the engine printed, in a code block
//! at most 240 high, and the buttons "Try again", "Copy details" and "Open the logs
//! folder". Sessions are saved meanwhile; rows show "Disconnected".

use super::UiCache;
use super::icons::Icon;
use super::theme::{self, Fit, Type, look};
use super::widgets::{Button, EmptyState};
use egui::{Align, Frame, Layout, Margin, Ui, vec2};
use low_view::app::{AppModel, EngineState, UiAction};

/// The lines of the engine's output shown.
const LOG_LINES: usize = 50;
/// The tallest the code block gets.
const LOG_MAX_H: f32 = 240.0;

/// Whether the failure state replaces the chat area and pages.
pub fn shown(model: &AppModel) -> bool {
    matches!(model.engine, EngineState::Stopped { .. })
}

/// Draw the error state into `ui`, the chat area or a page.
pub fn show(ui: &mut Ui, model: &AppModel, _cache: &mut UiCache, out: &mut Vec<UiAction>) {
    let EngineState::Stopped { log } = &model.engine else {
        return;
    };
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width().min(t.layout.new_session_w);
    ui.with_layout(Layout::top_down(Align::Center), |ui| {
        ui.add_space(t.space.sp48);
        ui.set_max_width(w);
        ui.add(
            EmptyState::new("The engine keeps stopping")
                .icon(Icon::Error)
                .text("Your sessions are saved. They resume when it runs again."),
        );
        ui.add_space(t.space.sp16);
        let start = log.len().saturating_sub(LOG_LINES);
        let text = log[start..].join("\n");
        if !text.is_empty() {
            Frame::new()
                .fill(c.surface)
                .stroke(egui::Stroke::new(t.stroke.hairline, c.border_subtle))
                .corner_radius(theme::corner(t.radius.md))
                .inner_margin(Margin::same(t.space.sp12 as i8))
                .show(ui, |ui| {
                    ui.set_width(w - 2.0 * t.space.sp12);
                    super::widgets::scroll::show(
                        ui,
                        egui::ScrollArea::vertical()
                            .id_salt("low-engine-log")
                            .max_height(LOG_MAX_H),
                        |ui| {
                            let g = look.layout(
                                ui.ctx(),
                                text.clone(),
                                Type::CodeSmall,
                                c.text_muted,
                                Fit::Wrap(ui.available_width()),
                            );
                            let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
                            ui.painter().galley(r.min, g, c.text_muted);
                        },
                    );
                });
            ui.add_space(t.space.sp16);
        }
        let row_w = Button::new("Try again").primary().width(ui)
            + Button::new("Copy details").width(ui)
            + Button::new("Open the logs folder").width(ui)
            + 2.0 * t.space.sp8;
        ui.allocate_ui_with_layout(
            vec2(row_w, look.size.control),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = t.space.sp8;
                if ui.add(Button::new("Try again").primary()).clicked() {
                    out.push(UiAction::RetryEngine);
                }
                if ui.add(Button::new("Copy details")).clicked() {
                    out.push(UiAction::CopyEngineLog);
                }
                if ui.add(Button::new("Open the logs folder")).clicked() {
                    out.push(UiAction::OpenLogs);
                }
            },
        );
    });
}
