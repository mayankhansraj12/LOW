//! The model manager's Running view (ui-spec.md 6.5): for each running model its card,
//! the sessions using it, and the end of its server's log.

use super::{heading, model_card, sessions_using, text};
use crate::ui::icons::Icon;
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Card, EmptyState, SessionRow, SessionState, scroll};
use egui::{Frame, Margin, Ui};
use low_types::overview::InstalledModel;
use low_view::app::{AppModel, ModelsAction, ModelsTab, UiAction};

/// The log card is at most 240 high.
const LOG_MAX_H: f32 = 240.0;

pub fn show(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let s = &model.models;
    let look = look(ui);
    let c = look.colors();
    let Some(o) = s.overview.as_ref().filter(|o| !o.running.is_empty()) else {
        let mut installed = false;
        ui.add(
            EmptyState::new("No model is running")
                .icon(Icon::Chip)
                .text("A local model starts when a session needs it.")
                .secondary("Show installed models", &mut installed),
        );
        if installed {
            out.push(UiAction::Models(ModelsAction::Tab(ModelsTab::Installed)));
        }
        return;
    };
    for r in &o.running {
        // A server for a model that is not configured (started from a terminal with a
        // path) still gets a card.
        let fallback;
        let m = match o.installed.iter().find(|m| m.id == r.model) {
            Some(m) => m,
            None => {
                fallback = InstalledModel {
                    id: r.model.clone(),
                    model: format!("local/{}", r.model),
                    path: String::new(),
                    bytes: 0,
                    source: None,
                    fit: low_types::overview::Fit::Unknown,
                    ctx: r.ctx,
                    plan: None,
                };
                &fallback
            }
        };
        // A running model has no "Remove…".
        let _ = model_card(ui, model, m, Some(r), false, out);

        let users = sessions_using(model, &r.model);
        if !users.is_empty() {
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
                    scroll::show(ui, area, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for line in &r.log_tail {
                            text(ui, line, Type::CodeSmall, c.text_muted);
                        }
                    });
                });
        });
    }
}
