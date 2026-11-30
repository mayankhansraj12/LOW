//! Settings › General (ui-spec.md 6.4): its cards under group titles (D2-11). "Start":
//! the default view, what LOW does when it starts, the profile new sessions start as,
//! web search and the send key. "Notifications". "The low command" and update checks.
//! "Skills": the skills LOW found, each with a toggle (F5-04).

use super::{Page, lit, row_button, rows_of, small, subheading, table_card};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Card, SettingsRow};
use egui::Ui;
use low_types::SkillSource;
use low_view::app::settings::{Section, SettingsAction, row_by_id, updates_reason};
use serde_json::Value;

/// Why "Install…" cannot run.
pub const INSTALL_REASON: &str = "Installing the command is not built into this app yet.";
/// The group titles of the page (D2-11).
pub const GROUPS: [&str; 4] = ["Start", "Notifications", "The low command", "Skills"];
/// What the Skills card says with none.
pub const NO_SKILLS: &str = "No skills yet. A skill is a folder with a SKILL.md in \
     ~/.config/low/skills, or in a trusted project's .low/skills.";

pub fn show(ui: &mut Ui, p: &mut Page) {
    // The skills are read once, the first time the page shows.
    if !p.s.skills_asked {
        p.send(SettingsAction::LoadSkills);
    }
    subheading(ui, GROUPS[0]);
    let start = rows_of(
        Section::General,
        &[
            "app.default_view",
            "app.on_start",
            "profiles.default",
            "tools.web_search",
            "app.send_key",
        ],
    );
    table_card(ui, p, start);
    super::gap(ui);
    subheading(ui, GROUPS[1]);
    let notify = rows_of(
        Section::General,
        &[
            "app.notify.finished",
            "app.notify.needs_user",
            "app.notify.failed",
            "app.notify.downloads",
            "app.notify.background_only",
            "app.notify.sound",
        ],
    );
    table_card(ui, p, notify);
    super::gap(ui);
    subheading(ui, GROUPS[2]);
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
    super::gap(ui);
    skills(ui, p);
}

/// "Skills": each skill LOW found, with where it is from and a toggle; off writes it to
/// `[skills] disabled`.
fn skills(ui: &mut Ui, p: &mut Page) {
    subheading(ui, GROUPS[3]);
    let list = p.model.skills.clone();
    if list.is_empty() {
        let look = look(ui);
        let w = ui.available_width();
        super::text(ui, NO_SKILLS, Type::Small, look.colors().text_muted, w);
        return;
    }
    let off: Vec<String> = match p.s.value("skills.disabled") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        _ => Vec::new(),
    };
    Card::new().show(ui, |ui| {
        for (i, skill) in list.iter().enumerate() {
            if i > 0 {
                Card::separator(ui);
            }
            let from = match skill.source {
                SkillSource::User => "Yours",
                SkillSource::Project => "This project's",
            };
            let line = if skill.description.is_empty() {
                from.to_string()
            } else {
                format!("{from} · {}", skill.description)
            };
            let mut on = !off.contains(&skill.name);
            let r = SettingsRow::new(skill.name.as_str())
                .description(line)
                .toggle(ui, &mut on);
            if r.changed() {
                p.send(SettingsAction::Skill {
                    name: skill.name.clone(),
                    on,
                });
            }
        }
    });
    small(ui, "A skill that is off is left out of new sessions.");
}
