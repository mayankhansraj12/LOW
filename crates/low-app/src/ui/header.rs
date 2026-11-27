//! The bar across the top: the sidebar toggle and "project › session".
//!
//! This is the A1 shell's header, drawn until the shell package (E2) rebuilds it
//! (ui-spec.md 6.1.2).

use super::theme::color;
use egui::RichText;
use low_view::Theme;
use low_view::app::{AppModel, UiAction};

pub fn show(root: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let k = &theme.colors;
    egui::Panel::top("header").show(root, |ui| {
        let heading = model.heading();
        let active = model.active.clone();
        let (left, right) = egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                let mut out = Vec::new();
                ui.label(
                    RichText::new("LOW")
                        .strong()
                        .color(color(k.accent))
                        .size(16.0),
                );
                let toggle = sidebar_toggle(ui).on_hover_text("Show or hide the sidebar (Ctrl+B)");
                if toggle.clicked() {
                    out.push(UiAction::ToggleSidebar);
                }
                if let Some((project, title)) = &heading {
                    ui.label(RichText::new(project).color(color(k.text_muted)));
                    ui.label(RichText::new("›").color(color(k.text_muted)));
                    ui.label(RichText::new(title).strong());
                }
                out
            },
            |ui| {
                let mut out = Vec::new();
                let Some(id) = active.filter(|_| heading.is_some()) else {
                    return out;
                };
                if ui
                    .button("Close session")
                    .on_hover_text("Stop this session; it stays in the sidebar")
                    .clicked()
                {
                    out.push(UiAction::CloseSession(id.clone()));
                }
                if ui
                    .button("Copy resume command")
                    .on_hover_text("The command that continues this session in a terminal")
                    .clicked()
                {
                    out.push(UiAction::CopyResumeCommand(id));
                }
                out
            },
        );
        out.extend(left);
        out.extend(right);
    });
}

/// Three short lines, drawn rather than taken from a font (no font is sure to have "☰").
fn sidebar_toggle(ui: &mut egui::Ui) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(22.0, 18.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact(&resp);
        if resp.hovered() {
            ui.painter().rect_filled(rect, 3.0, v.bg_fill);
        }
        for i in 0..3 {
            let y = rect.top() + 4.5 + i as f32 * 4.5;
            ui.painter().line_segment(
                [
                    egui::pos2(rect.left() + 5.0, y),
                    egui::pos2(rect.right() - 5.0, y),
                ],
                egui::Stroke::new(1.5, v.fg_stroke.color),
            );
        }
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Toggle sidebar"));
    resp
}
