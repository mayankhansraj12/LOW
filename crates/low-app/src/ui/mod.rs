//! The shell's drawing: plain egui, testable without a window.
//!
//! Every function here reads the [`AppModel`] and returns [`UiAction`]s; none changes the
//! model. The session on screen is drawn by its own [`SessionUi`].

pub mod a11y;
pub mod fonts;
pub mod header;
pub mod icons;
pub mod onboarding;
pub mod sidebar;
pub mod theme;
pub mod toasts;
pub mod widgets;

use crate::session_ui::SessionUi;
use crate::spinner::Spinner;
use egui::{Color32, RichText};
use low_types::SessionStatus;
use low_view::app::{AppModel, Route, Starting, UiAction};
use low_view::{Rgb, Theme};

pub(crate) fn color(rgb: Rgb) -> Color32 {
    Color32::from_rgb(rgb.0, rgb.1, rgb.2)
}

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

/// Application shortcuts, taken before any widget sees the keys (a focused composer
/// would otherwise insert the Tab of Ctrl+Tab).
pub fn shortcuts(ctx: &egui::Context) -> Vec<UiAction> {
    use egui::{Key, Modifiers};
    let mut out = Vec::new();
    ctx.input_mut(|i| {
        // Most specific first: Ctrl+Shift+Tab also matches Ctrl+Tab.
        if i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            out.push(UiAction::PrevSession);
        }
        if i.consume_key(Modifiers::CTRL, Key::Tab) {
            out.push(UiAction::NextSession);
        }
        if i.consume_key(Modifiers::COMMAND, Key::N) {
            out.push(UiAction::NewSession(None));
        }
        if i.consume_key(Modifiers::COMMAND, Key::B) {
            out.push(UiAction::ToggleSidebar);
        }
    });
    out
}

/// One frame of the shell. `session` is the view of the session on screen, if it is open.
pub fn frame(
    ui: &mut egui::Ui,
    model: &AppModel,
    theme: &Theme,
    session: Option<&mut SessionUi>,
) -> Vec<UiAction> {
    let mut out = Vec::new();
    toasts::show(ui.ctx(), model, theme, &mut out);
    match model.route {
        Route::Onboarding(step) => onboarding::show(ui, model, step, theme, &mut out),
        Route::Workspace => {
            out.extend(shortcuts(ui.ctx()));
            if model.layout.sidebar.visible {
                sidebar::show(ui, model, theme, &mut out);
            }
            header::show(ui, model, theme, &mut out);
            if !model.has_model {
                no_model_banner(ui, theme, &mut out);
            }
            center(ui, model, theme, session, &mut out);
        }
    }
    out
}

fn no_model_banner(root: &mut egui::Ui, theme: &Theme, out: &mut Vec<UiAction>) {
    egui::Panel::top("no-model").show(root, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("No model is set up yet, so sessions cannot answer.")
                    .color(color(theme.colors.warning)),
            );
            if ui.button("Set up a model").clicked() {
                out.push(UiAction::SetUpModel);
            }
        });
    });
}

fn waiting(ui: &mut egui::Ui, text: String, theme: &Theme) {
    ui.add_space(40.0);
    ui.horizontal(|ui| {
        ui.add(Spinner::new().fps(4.0));
        ui.label(RichText::new(text).color(color(theme.colors.text_muted)));
    });
}

fn center(
    root: &mut egui::Ui,
    model: &AppModel,
    theme: &Theme,
    session: Option<&mut SessionUi>,
    out: &mut Vec<UiAction>,
) {
    if let Some(starting) = &model.starting {
        let what = match starting {
            Starting::Folder(path) => format!(
                "Adding {} and starting a session…",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string())
            ),
            Starting::Project(p) => format!(
                "Starting a new session in {}…",
                model
                    .project(p)
                    .map(|p| p.name.as_str())
                    .unwrap_or("the project")
            ),
        };
        egui::CentralPanel::default().show(root, |ui| waiting(ui, what, theme));
        return;
    }
    match (model.active_row(), session) {
        (Some(row), Some(view)) => {
            // Each session gets its own ids, so scroll positions and panel sizes stay
            // with it.
            root.push_id(("session", row.id.0.as_str()), |ui| view.show(ui));
        }
        (Some(row), None) => {
            let what = format!("Opening {}…", model.title(&row.id));
            egui::CentralPanel::default().show(root, |ui| waiting(ui, what, theme));
        }
        (None, _) => {
            egui::CentralPanel::default().show(root, |ui| empty(ui, model, theme, out));
        }
    }
}

fn empty(ui: &mut egui::Ui, model: &AppModel, theme: &Theme, out: &mut Vec<UiAction>) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new("No session open")
                .size(20.0)
                .color(color(theme.colors.accent)),
        );
        ui.add_space(6.0);
        let hint = if model.projects.is_empty() {
            "Open a folder to start: LOW works on the files in it, asking before it changes anything."
        } else {
            "Pick a session in the sidebar, or start a new one."
        };
        ui.label(RichText::new(hint).color(color(theme.colors.text_muted)));
        ui.add_space(12.0);
        if !model.projects.is_empty() && ui.button("New session").clicked() {
            out.push(UiAction::NewSession(None));
        }
        ui.add_space(4.0);
        if ui.button("Open a folder…").clicked() {
            out.push(UiAction::OpenFolder);
        }
    });
}
