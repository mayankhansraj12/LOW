//! Settings › Projects (ui-spec.md 6.4): a row per project with its folder, "Trusted" and
//! "Pinned", and a `more` menu; a missing folder shows `alert` and "Locate…". Trusting a
//! project and removing one ask first (4.3). A folder that waits for its trust answer says
//! "Not decided yet" beside "Trusted", until it is answered there or in the dialog.

use super::{Page, lit, row_button};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Button, Card, IconButton, Menu, MenuEntry, MenuItem, TextField, Toggle};
use egui::{Align, Key, Layout, Sense, Ui, pos2, vec2};
use low_types::Project;
use low_view::app::settings::{Draft, SettingsAction};

/// Why "Locate…" cannot run.
pub const LOCATE_REASON: &str = "LOW cannot point a project at another folder yet.";
/// Beside "Trusted" for a folder nobody has answered "Trust this folder?" for yet.
pub const NOT_DECIDED: &str = "Not decided yet";
/// A project row's height.
const ROW_H: f32 = 56.0;

pub fn show(ui: &mut Ui, p: &mut Page) {
    let projects = p.model.projects.clone();
    if !projects.is_empty() {
        Card::new().show(ui, |ui| {
            for (i, project) in projects.iter().enumerate() {
                if i > 0 {
                    Card::separator(ui);
                }
                let id = format!("project.{}", project.id.0);
                lit(ui, p.lit(&id), |ui| project_row(ui, p, project));
            }
        });
        super::gap(ui);
    } else {
        super::small(ui, "No projects yet.");
        super::gap(ui);
    }
    if ui
        .add(Button::new("Add a project…").icon(Icon::Plus))
        .clicked()
    {
        p.send(SettingsAction::AddProject);
    }
}

fn project_row(ui: &mut Ui, p: &mut Page, project: &Project) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let missing = p.s.facts.missing.contains(&project.id);
    let renaming = p.s.renaming.as_ref() == Some(&project.id);
    let w = ui.available_width();
    ui.allocate_ui_with_layout(vec2(w, ROW_H), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_height(ROW_H);
        ui.add_space(t.space.sp12);
        let size = t.size.fixed.icon;
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        let (icon, ink) = if missing {
            (Icon::Alert, c.warning)
        } else {
            (Icon::Folder, c.text_muted)
        };
        icons::paint(ui.painter(), icon, r.center(), size, ink);
        ui.add_space(t.space.sp8);
        ui.vertical(|ui| {
            ui.set_max_width((w - 360.0).max(160.0));
            if renaming {
                let before = p.s.draft(&Draft::Rename).to_string();
                let mut name = before.clone();
                let r = ui.add(TextField::new(&mut name, "Project name").small());
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                if name != before {
                    p.send(SettingsAction::Draft(Draft::Rename, name));
                }
                if r.lost_focus() {
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        p.send(SettingsAction::CancelRename);
                    } else {
                        p.send(SettingsAction::FinishRename);
                    }
                }
            } else {
                let g = look.layout(
                    ui.ctx(),
                    &project.name,
                    Type::UiMedium,
                    c.text,
                    Fit::Truncate(ui.available_width()),
                );
                let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::click());
                ui.painter().galley(rect.min, g, c.text);
                let name = project.name.clone();
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &name));
                if resp.double_clicked() {
                    p.send(SettingsAction::Rename(project.id.clone()));
                }
            }
            let path = project.path.display().to_string();
            let g = look.layout(
                ui.ctx(),
                &path,
                Type::CodeSmall,
                c.text_muted,
                Fit::Truncate(ui.available_width()),
            );
            let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter()
                .galley(pos2(rect.left(), rect.top()), g, c.text_muted);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(t.space.sp12);
            let more =
                ui.add(IconButton::new(Icon::More, format!("More for {}", project.name)).menu());
            let entries = [
                MenuEntry::item("Show in the file manager"),
                MenuEntry::Separator,
                MenuEntry::Item(
                    MenuItem::new("Remove from LOW")
                        .description("The folder and its files are not touched.")
                        .destructive(),
                ),
            ];
            match Menu::new(&entries).show(ui, &more) {
                Some(0) => p.send(SettingsAction::Reveal(project.path.clone())),
                Some(2) => p.send(SettingsAction::RemoveProject(project.id.clone())),
                _ => {}
            }
            let mut pinned = project.pinned;
            if ui.add(Toggle::new(&mut pinned, "Pinned")).changed() {
                p.send(SettingsAction::Pinned(project.id.clone(), pinned));
            }
            let mut trusted = project.trusted;
            if ui.add(Toggle::new(&mut trusted, "Trusted")).changed() {
                p.send(SettingsAction::Trusted(project.id.clone(), trusted));
            }
            if project.trust_pending {
                // Undecided: LOW asks before its first session.
                let g = look.layout(
                    ui.ctx(),
                    NOT_DECIDED,
                    Type::Small,
                    c.text_muted,
                    Fit::Truncate(ui.available_width()),
                );
                let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                ui.painter().galley(rect.min, g, c.text_muted);
                resp.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::Label, true, NOT_DECIDED)
                });
            }
            if missing {
                row_button(ui, "Locate…", Some(LOCATE_REASON));
            }
        });
    });
}
