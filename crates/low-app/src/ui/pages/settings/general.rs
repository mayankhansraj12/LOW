//! Settings › General (ui-spec.md 6.4): its cards under group titles (D2-11). "Start":
//! the default view, what LOW does when it starts, web search and the send key. "Notifications". "Attached files" (plan-attachments
//! 7.12): image detail, PDFs, image details removed, and the store's size with "Clean
//! up…", with the largest file and how long unused files are kept. "Usage history": keep
//! it or not. "The low command" and update checks.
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
pub const GROUPS: [&str; 6] = [
    "Start",
    "Notifications",
    low_view::app::settings::ATTACHED_FILES,
    low_view::words::USAGE_HISTORY,
    "The low command",
    "Skills",
];
/// What the Skills card says with none.
pub const NO_SKILLS: &str = low_view::words::SKILLS_EMPTY;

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
    attached_files(ui, p);
    super::gap(ui);
    subheading(ui, GROUPS[3]);
    table_card(ui, p, rows_of(Section::General, &["usage.record"]));
    super::gap(ui);
    subheading(ui, GROUPS[4]);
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

/// What the attached-files store holds, as the shell last read it (`Host::files_usage`):
/// kept in the context's data, as the page has no host of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Storage {
    pub usage: low_core::attach::StoreUsage,
    /// "Clean up…" was confirmed: the shell sweeps the store and reads it again.
    pub sweep: bool,
    /// The shell has read it since the page opened.
    pub read: bool,
}

impl Storage {
    fn id() -> egui::Id {
        egui::Id::unique("low-settings-storage")
    }

    /// The store's facts as last read.
    pub fn of(ctx: &egui::Context) -> Storage {
        ctx.data(|d| d.get_temp(Self::id())).unwrap_or_default()
    }

    pub fn put(ctx: &egui::Context, s: Storage) {
        ctx.data_mut(|d| d.insert_temp(Self::id(), s));
    }
}

/// "214 MB in 37 files · 12 are in no chat".
pub fn storage_words(u: &low_core::attach::StoreUsage) -> String {
    let fmt = low_view::format::count;
    let files = if u.files == 1 {
        "1 file".to_string()
    } else {
        format!("{} files", fmt(u.files))
    };
    let mut s = format!("{} in {files}", low_view::attach::size(u.bytes));
    if u.unused_files > 0 {
        s += &format!(
            " · {} {} in no chat",
            fmt(u.unused_files),
            if u.unused_files == 1 { "is" } else { "are" }
        );
    }
    s
}

/// "Attached files": image detail, PDFs, removing image details, then the store's size
/// with "Clean up…", which asks first.
fn attached_files(ui: &mut Ui, p: &mut Page) {
    use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
    subheading(ui, GROUPS[2]);
    let rows = rows_of(
        Section::General,
        &[
            "attachments.image_detail",
            "attachments.pdf",
            "attachments.strip_metadata",
            "attachments.max_file_mb",
            "attachments.keep_days",
        ],
    );
    let ctx = ui.ctx().clone();
    let mut st = Storage::of(&ctx);
    let ask_id = egui::Id::unique("low-settings-clean-up");
    Card::new().show(ui, |ui| {
        for row in &rows {
            super::table_row(ui, p, row);
            Card::separator(ui);
        }
        lit(ui, p.lit("attachments.storage"), |ui| {
            let mut desc = SettingsRow::new("Storage");
            if st.read {
                desc = desc.description(storage_words(&st.usage));
            }
            let none = (st.usage.unused_files == 0).then_some("No file is unused.");
            if desc.show(ui, |ui| row_button(ui, "Clean up…", none)) {
                ctx.data_mut(|d| d.insert_temp(ask_id, true));
            }
        });
    });
    if ctx.data(|d| d.get_temp::<bool>(ask_id)).unwrap_or(false) {
        let u = st.usage;
        let question = format!(
            "Remove {} {} that no chat uses ({})?",
            low_view::format::count(u.unused_files),
            if u.unused_files == 1 { "file" } else { "files" },
            low_view::attach::size(u.unused_bytes)
        );
        match Dialog::new("low-clean-up", question)
            .destructive()
            .action(DialogAction::cancel("Cancel"))
            .action(DialogAction::main("Remove"))
            .show(&ctx, |_| ())
        {
            Some(DialogOutcome::Action(_)) => {
                st.sweep = true;
                Storage::put(&ctx, st);
                ctx.data_mut(|d| d.remove::<bool>(ask_id));
            }
            Some(_) => ctx.data_mut(|d| d.remove::<bool>(ask_id)),
            None => {}
        }
    }
}

/// "Skills": each skill LOW found, with where it is from and a toggle; off writes it to
/// `[skills] disabled`.
fn skills(ui: &mut Ui, p: &mut Page) {
    subheading(ui, GROUPS[5]);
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
    small(ui, low_view::words::SKILL_OFF_NOTE);
}
