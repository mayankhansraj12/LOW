//! The Usage screen (ui-spec.md 6.13). A seam: the VIEW lane draws the page (totals card,
//! chart, filters, table, drill-down); until then it is the empty state of 6.13, or the
//! week's totals in one line once the host has them.
//!
//! [`usage_page`] draws [`low_view::app::usage::UsageModel`] and reports what the user did
//! as [`UiAction::Usage`]; it never changes the model. The route that shows it, and the keys
//! that open and leave it, belong to the shell.

use crate::ui::UiCache;
use crate::ui::icons::{self, Icon};
use crate::ui::pages::models::text;
use crate::ui::theme::{Type, look};
use egui::{Frame, Sense, Ui, vec2};
use low_view::app::{AppModel, UiAction};
use low_view::format;

/// The empty state's words (6.13).
pub const EMPTY: &str = "No usage yet";
pub const EMPTY_NOTE: &str = "The tokens and cost of every request appear here.";

/// The page.
pub fn usage_page(ui: &mut Ui, model: &AppModel, _cache: &mut UiCache, _out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    egui::CentralPanel::default()
        .frame(Frame::new().fill(c.background))
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(ui.available_height() / 3.0);
                let (rect, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                icons::paint(ui.painter(), Icon::Usage, rect.center(), 32.0, c.text_muted);
                let requests = model.usage.summary.as_ref().map_or(0, |s| s.total.requests);
                if requests == 0 {
                    text(ui, EMPTY, Type::Subheading, c.text);
                    text(ui, EMPTY_NOTE, Type::Small, c.text_muted);
                } else {
                    let words = format!("{} requests", format::count(requests));
                    text(ui, &words, Type::Ui, c.text);
                }
            });
        });
}
