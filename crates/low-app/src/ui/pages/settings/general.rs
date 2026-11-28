//! Settings › General (ui-spec.md 6.4): the default view, what LOW does when it starts,
//! the send key, notifications, the `low` command and update checks.

use super::{Page, lit, row_button, rows_of, table_card};
use crate::ui::widgets::{Card, SettingsRow};
use egui::Ui;
use low_view::app::settings::{Section, SettingsAction, row_by_id, updates_reason};

/// Why "Install…" cannot run.
pub const INSTALL_REASON: &str = "Installing the command is not built into this app yet.";

pub fn show(ui: &mut Ui, p: &mut Page) {
    let rows = rows_of(
        Section::General,
        &[
            "app.default_view",
            "app.on_start",
            "app.send_key",
            "app.notify.finished",
            "app.notify.needs_user",
            "app.notify.failed",
            "app.notify.downloads",
            "app.notify.background_only",
            "app.notify.sound",
        ],
    );
    table_card(ui, p, rows);
    super::gap(ui);
    Card::new().show(ui, |ui| {
        let installed = p.s.facts.low_command.clone();
        lit(ui, p.lit("general.low_command"), |ui| {
            let row = SettingsRow::new("The low command");
            let row = match &installed {
                Some(at) => row.description(format!("Installed at {at}")),
                None => row,
            };
            row.show(ui, |ui| {
                if installed.is_none() {
                    row_button(ui, "Install…", Some(INSTALL_REASON));
                }
            });
        });
        Card::separator(ui);
        lit(ui, p.lit("app.check_updates"), |ui| {
            let row = row_by_id("app.check_updates").expect("a row");
            let reason = updates_reason(p.s);
            let mut desc = SettingsRow::new(row.label);
            if let Some(help) = row.detail {
                desc = desc.description(help);
            }
            let clicked = desc.show(ui, |ui| row_button(ui, "Check now", reason));
            if clicked {
                p.send(SettingsAction::CheckUpdates);
            }
            super::about::update_result(ui, p);
        });
    });
}
