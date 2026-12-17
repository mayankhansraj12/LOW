//! Settings › Context (ui-spec.md 6.4): automatic compaction, its thresholds, how long a
//! tool result may be, the largest cloud window, the memory files and their budgets.

use super::permissions::list_row;
use super::{Page, gap, lit, rows_of, table_card};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Card, TextField};
use egui::{Key, Ui, vec2};
use low_view::app::settings::{Draft, Section, SettingsAction};

pub fn show(ui: &mut Ui, p: &mut Page) {
    table_card(
        ui,
        p,
        rows_of(
            Section::Context,
            &[
                "context.auto_compact",
                "context.warn_pct",
                "context.compact_pct_local",
                "context.compact_pct_cloud",
                "context.max_read_secs_per_result",
                "context.cloud_result_cap",
                "context.cloud_max_tokens",
            ],
        ),
    );
    gap(ui);
    let look = look(ui);
    let t = look.tokens();
    lit(ui, p.lit("memory.files"), |ui| {
        Card::new().show(ui, |ui| {
            ui.add_space(t.space.sp8);
            ui.horizontal(|ui| {
                ui.add_space(t.space.sp12);
                super::text(
                    ui,
                    "Memory files",
                    Type::UiMedium,
                    look.colors().text,
                    300.0,
                );
            });
            ui.add_space(t.space.sp4);
            for name in p.s.list("memory.files") {
                Card::separator(ui);
                if list_row(ui, &name, Type::CodeSmall, &format!("Remove {name}")) {
                    p.send(SettingsAction::RemoveMemoryFile(name.clone()));
                }
            }
            Card::separator(ui);
            ui.add_space(t.space.sp8);
            let before = p.s.draft(&Draft::MemoryFile).to_string();
            let mut text = before.clone();
            let mut add = false;
            ui.horizontal(|ui| {
                ui.add_space(t.space.sp12);
                let w = ui.available_width() - t.space.sp12 - 72.0;
                ui.allocate_ui(vec2(w, look.size.input), |ui| {
                    let r = ui.add(TextField::new(&mut text, "New memory file"));
                    add = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
                if ui.add(Button::new("Add").small()).clicked() {
                    add = true;
                }
            });
            ui.add_space(t.space.sp8);
            if text != before {
                p.send(SettingsAction::Draft(Draft::MemoryFile, text));
            }
            if add {
                p.send(SettingsAction::AddMemoryFile);
            }
        });
    });
    gap(ui);
    table_card(
        ui,
        p,
        rows_of(
            Section::Context,
            &["memory.budget_local", "memory.budget_cloud"],
        ),
    );
    gap(ui);
    table_card(
        ui,
        p,
        rows_of(
            Section::Context,
            &[
                "cache.stable_ttl",
                "cache.tail_ttl",
                "agent.narrate",
                "agent.max_steps",
            ],
        ),
    );
}
