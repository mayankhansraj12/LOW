//! Settings › Local models (ui-spec.md 6.4): the llama-server program, how long models stay
//! loaded, when an idle one stops, the port, the memory kept free (all of which apply the
//! next time a model loads), the models folder and the Hugging Face token.

use super::{Page, applies_note, gap, lit, row_button, rows_of};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Card, MenuEntry, MenuItem, NumberField, Picker, SettingsRow};
use egui::Ui;
use low_view::app::settings::{Section, SettingsAction};
use low_view::app::{ModelsView, UiAction};
use serde_json::Value;
use std::path::PathBuf;

pub fn show(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let c = look.colors();
    Card::new().show(ui, |ui| {
        // The program: its path, read-only, with its state under it.
        lit(ui, p.lit("local.server_binary"), |ui| {
            let configured = p.s.str("local.server_binary").map(str::to_string);
            let found = p.s.facts.server_binary.clone();
            let shown = configured.clone().or(found.clone());
            let row = SettingsRow::new("llama-server program");
            let row = match &shown {
                Some(path) => row.description(path.clone()),
                None => row,
            };
            row.show(ui, |ui| {
                if row_button(ui, "Locate…", None) {
                    p.send(SettingsAction::LocateServer);
                }
            });
            if found.is_none() {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    super::text(ui, "not found", Type::Small, c.warning, 200.0);
                });
                ui.add_space(8.0);
            }
        });
        Card::separator(ui);
        for (i, row) in rows_of(
            Section::LocalModels,
            &["local.keep_alive", "local.idle_minutes"],
        )
        .into_iter()
        .enumerate()
        {
            if i > 0 {
                Card::separator(ui);
            }
            super::table_row(ui, p, row);
        }
        Card::separator(ui);
        lit(ui, p.lit("local.port"), |ui| port_row(ui, p));
        Card::separator(ui);
        for row in rows_of(Section::LocalModels, &["local.gpu_headroom_mib"]) {
            super::table_row(ui, p, row);
        }
    });
    applies_note(
        ui,
        &rows_of(
            Section::LocalModels,
            &[
                "local.server_binary",
                "local.keep_alive",
                "local.idle_minutes",
                "local.port",
                "local.gpu_headroom_mib",
            ],
        ),
    );
    gap(ui);
    Card::new().show(ui, |ui| {
        lit(ui, p.lit("local.models_folder"), |ui| {
            SettingsRow::new("Models folder")
                .description(p.s.facts.models_dir.clone())
                .show(ui, |ui| {
                    if row_button(ui, "Open", None) {
                        p.send(SettingsAction::Reveal(PathBuf::from(&p.s.facts.models_dir)));
                    }
                });
        });
        Card::separator(ui);
        lit(ui, p.lit("local.hf_token"), |ui| {
            let fact = if p.s.facts.hf_token {
                "HF_TOKEN is set in your environment"
            } else {
                "Not set. Only gated repositories need it."
            };
            SettingsRow::new("Hugging Face token")
                .description(fact)
                .show(ui, |_| ());
        });
    });
    gap(ui);
    if ui.add(Button::new("Open the model manager")).clicked() {
        p.out.push(UiAction::OpenModels(ModelsView::Library));
    }
}

/// "Port": Automatic or Fixed; with Fixed, a number field.
fn port_row(ui: &mut Ui, p: &mut Page) {
    let fixed = p.s.port_is_fixed();
    let auto_reason = p.s.port_automatic_reason();
    let entries = [
        MenuEntry::Item(match auto_reason {
            Some(why) => MenuItem::new("Automatic").disabled(why),
            None => MenuItem::new("Automatic"),
        }),
        MenuEntry::item("Fixed"),
    ];
    let before = usize::from(fixed);
    let mut i = before;
    let label = if fixed { "Fixed" } else { "Automatic" };
    let r = SettingsRow::new("Port").show(ui, |ui| {
        ui.add(Picker::new("Port", label, &entries, &mut i).outlined())
    });
    if r.changed() && i != before {
        p.send(SettingsAction::PortFixed(i == 1));
    }
    if fixed {
        let before = p.s.int("local.port").unwrap_or(0);
        let mut v = before;
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.set_max_width(180.0);
            ui.add(
                NumberField::new(&mut v, "Port number")
                    .range(1..=65_535)
                    .small(),
            );
        });
        ui.add_space(8.0);
        if v != before && (1..=65_535).contains(&v) {
            p.set("local.port", Value::from(v));
        }
    }
}
