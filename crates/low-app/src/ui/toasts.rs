//! Short messages in the bottom-right corner. Errors stay until dismissed.
//!
//! This is the A1 shell's toasts, drawn until the shell package (E2) rebuilds them with
//! `widgets::Toast` (ui-spec.md 5.15).

use super::theme::color;
use egui::RichText;
use low_types::Level;
use low_view::Theme;
use low_view::app::{AppModel, UiAction};

pub fn show(ctx: &egui::Context, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    if model.toasts.is_empty() {
        return;
    }
    let k = &theme.colors;
    egui::Area::new(egui::Id::unique("low-toasts"))
        .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -12.0])
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(420.0);
            for t in &model.toasts {
                let accent = match t.level {
                    Level::Info => k.accent,
                    Level::Warn => k.warning,
                    Level::Error => k.error,
                };
                egui::Frame::popup(ui.style())
                    .stroke(egui::Stroke::new(1.0, color(accent)))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(RichText::new(&t.text)).wrap());
                            let close = ui.small_button("×");
                            close.widget_info(|| {
                                egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss")
                            });
                            if close.clicked() {
                                out.push(UiAction::DismissToast(t.id));
                            }
                        });
                    });
                ui.add_space(6.0);
            }
        });
}
