//! The sidebar: projects and their sessions with status dots, search, new session and
//! open folder.
//!
//! This is the A1 shell's sidebar, drawn until the shell package (E2) rebuilds it with
//! `widgets::{SessionRow, ProjectRow}` (ui-spec.md 6.1.1).

use super::theme::color;
use egui::{RichText, Sense, Stroke};
use low_types::{ProjectId, SessionStatus};
use low_view::Theme;
use low_view::app::{AppModel, ProjectEntry, SessionEntry, UiAction};

/// Words for a status, as the sidebar shows them under a session's title.
pub fn status_line(s: SessionStatus) -> Option<&'static str> {
    match s {
        SessionStatus::NeedsApproval => Some("needs approval"),
        SessionStatus::Asked => Some("has a question"),
        SessionStatus::Failed => Some("failed"),
        _ => None,
    }
}

/// What a status dot means, for screen readers and tooltips.
pub fn status_name(s: SessionStatus) -> &'static str {
    match s {
        SessionStatus::Idle => "idle",
        SessionStatus::Starting => "starting",
        SessionStatus::Running => "running",
        SessionStatus::NeedsApproval => "needs approval",
        SessionStatus::Asked => "has a question",
        SessionStatus::Failed => "failed",
        SessionStatus::Finished => "finished, not seen yet",
    }
}

pub fn show(root: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    let panel = egui::Panel::left("sidebar")
        .resizable(true)
        .default_size(model.layout.sidebar.width)
        .size_range(180.0..=520.0)
        .show(root, |ui| {
            ui.add_space(6.0);
            let new = ui
                .add_sized(
                    [ui.available_width(), 26.0],
                    egui::Button::new("+ New session"),
                )
                .on_hover_text("A new session in the current project (Ctrl+N)");
            if new.clicked() {
                out.push(UiAction::NewSession(None));
            }
            ui.add_space(4.0);
            let mut q = model.search.clone();
            let search = ui.add(
                egui::TextEdit::singleline(&mut q)
                    .hint_text("Search sessions")
                    .desired_width(f32::INFINITY),
            );
            if search.changed() {
                out.push(UiAction::Search(q));
            }
            ui.add_space(4.0);
            egui::Panel::bottom("sidebar-bottom")
                .show_separator_line(true)
                .show(ui, |ui| {
                    ui.add_space(4.0);
                    let open = ui
                        .add_sized(
                            [ui.available_width(), 24.0],
                            egui::Button::new("Open folder…"),
                        )
                        .on_hover_text("Add a project folder and start a session in it");
                    if open.clicked() {
                        out.push(UiAction::OpenFolder);
                    }
                    ui.add_space(2.0);
                });
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let entries = model.sidebar();
                    if entries.is_empty() {
                        let text = if model.search.trim().is_empty() {
                            "No projects yet. Open a folder to start."
                        } else {
                            "Nothing matches."
                        };
                        ui.label(RichText::new(text).color(color(theme.colors.text_muted)));
                    }
                    for e in &entries {
                        project(ui, e, theme, out);
                    }
                });
        });
    let width = panel.response.rect.width();
    if (width - model.layout.sidebar.width).abs() >= 1.0 {
        out.push(UiAction::SidebarWidth(width.round()));
    }
}

fn project(ui: &mut egui::Ui, e: &ProjectEntry<'_>, theme: &Theme, out: &mut Vec<UiAction>) {
    let p = e.project;
    let header = egui::CollapsingHeader::new(RichText::new(&p.name).strong())
        .id_salt(("project", p.id.0.as_str()))
        .open(Some(!e.collapsed))
        .show(ui, |ui| {
            if e.sessions.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("No sessions yet").color(color(theme.colors.text_muted)),
                    );
                    if ui.small_button("Start one").clicked() {
                        out.push(UiAction::NewSession(Some(p.id.clone())));
                    }
                });
            }
            for s in &e.sessions {
                session(ui, s, &p.id, theme, out);
            }
        });
    let resp = header
        .header_response
        .on_hover_text(p.path.display().to_string());
    if resp.clicked() {
        out.push(UiAction::ToggleProject(p.id.clone()));
    }
    resp.context_menu(|ui| {
        if ui.button(format!("New session in {}", p.name)).clicked() {
            out.push(UiAction::NewSession(Some(p.id.clone())));
            ui.close();
        }
    });
}

/// A small circle: filled while something happens or wants attention, hollow when idle.
fn dot(ui: &mut egui::Ui, s: &SessionEntry, theme: &Theme) {
    let k = &theme.colors;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    let fill = match s.status {
        SessionStatus::Running | SessionStatus::Starting => Some(color(k.accent)),
        SessionStatus::NeedsApproval | SessionStatus::Asked => Some(color(k.warning)),
        SessionStatus::Failed => Some(color(k.error)),
        SessionStatus::Finished => Some(color(k.success)),
        SessionStatus::Idle => None,
    };
    let c = rect.center();
    match fill {
        Some(f) => {
            ui.painter().circle_filled(c, 4.0, f);
        }
        None => {
            let stroke = if s.open {
                color(k.text)
            } else {
                color(k.text_muted)
            };
            ui.painter().circle_stroke(c, 3.5, Stroke::new(1.0, stroke));
        }
    }
    let name = status_name(s.status);
    resp.on_hover_text(name)
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, name));
}

fn session(
    ui: &mut egui::Ui,
    s: &SessionEntry,
    project: &ProjectId,
    theme: &Theme,
    out: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        dot(ui, s, theme);
        let mut text = RichText::new(&s.title);
        if !s.open {
            text = text.color(color(theme.colors.text_muted));
        }
        let r = ui.add(egui::Button::selectable(s.active, text).truncate());
        if r.clicked() {
            out.push(UiAction::SelectSession {
                project: project.clone(),
                id: s.id.clone(),
            });
        }
        r.context_menu(|ui| {
            if s.open && ui.button("Close session").clicked() {
                out.push(UiAction::CloseSession(s.id.clone()));
                ui.close();
            }
            if ui.button("Copy resume command").clicked() {
                out.push(UiAction::CopyResumeCommand(s.id.clone()));
                ui.close();
            }
        });
    });
    if let Some(line) = status_line(s.status) {
        let c = if s.status == SessionStatus::Failed {
            theme.colors.error
        } else {
            theme.colors.warning
        };
        ui.horizontal(|ui| {
            ui.add_space(18.0);
            ui.label(RichText::new(line).small().color(color(c)));
        });
    }
}
