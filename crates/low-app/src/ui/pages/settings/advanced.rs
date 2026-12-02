//! Settings › Advanced (ui-spec.md 6.4): the renderer, the files LOW keeps, the engine,
//! Claude's refusal fallbacks, diagnostics and setup; then "Sub-agents" (`[agents]`) and
//! "Review": the command that opens a file at a line (`[app] editor`).

use super::{Page, gap, lit, row_button, rows_of, subheading, table_card, table_row};
use crate::ui::widgets::{Button, Card, SettingsRow};
use egui::Ui;
use low_view::app::settings::{Section, SettingsAction, row_by_id};
use low_view::words;
use std::path::PathBuf;

/// Why "Restart the engine" cannot run: the engine runs inside the app.
pub const RESTART_REASON: &str = "The engine runs inside LOW; it restarts with LOW.";
/// The credentials file is named but never opened or shown.
pub const CREDENTIALS_REASON: &str = "The credentials file is never opened from here.";

pub fn show(ui: &mut Ui, p: &mut Page) {
    Card::new().show(ui, |ui| {
        table_row(ui, p, row_by_id("advanced.renderer").expect("a row"));
    });
    gap(ui);
    Card::new().show(ui, |ui| {
        lit(ui, p.lit("advanced.files"), |ui| {
            let f = &p.s.facts;
            let files = [
                ("config.toml", f.config_file.clone(), true),
                ("The themes folder", f.themes_dir.clone(), true),
                ("Sessions", f.sessions_dir.clone(), true),
                ("Logs", f.logs_dir.clone(), true),
                ("credentials.toml", f.credentials_file.clone(), false),
            ];
            for (i, (label, path, open)) in files.into_iter().enumerate() {
                if i > 0 {
                    Card::separator(ui);
                }
                let row = SettingsRow::new(label);
                let row = if open {
                    row.description(path.clone())
                } else {
                    row
                };
                row.show(ui, |ui| {
                    let reason = (!open).then_some(CREDENTIALS_REASON);
                    if row_button(ui, "Open", reason) && open {
                        p.send(SettingsAction::Reveal(PathBuf::from(&path)));
                    }
                });
            }
        });
    });
    gap(ui);
    Card::new().show(ui, |ui| {
        lit(ui, p.lit("advanced.engine"), |ui| {
            SettingsRow::new("Engine")
                .description("Running")
                .show(ui, |ui| {
                    row_button(ui, "Restart the engine", Some(RESTART_REASON))
                });
        });
        Card::separator(ui);
        table_row(ui, p, row_by_id("anthropic.fallbacks").expect("a row"));
        Card::separator(ui);
        lit(ui, p.lit("advanced.diagnostics"), |ui| {
            SettingsRow::new("Diagnostics").show(ui, |ui| {
                let busy = p.s.diagnosing;
                let b = Button::new("Copy diagnostics").small().loading(busy);
                if ui.add(b).clicked() && !busy {
                    p.send(SettingsAction::CopyDiagnostics);
                }
            });
        });
        Card::separator(ui);
        lit(ui, p.lit("advanced.setup"), |ui| {
            SettingsRow::new("Setup")
                .description("Opens onboarding.")
                .show(ui, |ui| {
                    if row_button(ui, "Run setup again", None) {
                        p.send(SettingsAction::RunSetupAgain);
                    }
                });
        });
    });
    gap(ui);
    subheading(ui, words::SUB_AGENTS);
    let agents = rows_of(
        Section::Advanced,
        &[
            "agents.enabled",
            "agents.local",
            "agents.parallel",
            "agents.max_steps",
            "agents.timeout_secs",
            "agents.max_tokens",
            "agents.turn_max_tokens",
            "agents.turn_timeout_secs",
            "agents.turn_max_cost_usd",
            "agents.tools",
        ],
    );
    table_card(ui, p, agents);
    gap(ui);
    subheading(ui, words::REVIEW);
    table_card(ui, p, rows_of(Section::Advanced, &["app.editor"]));
}
