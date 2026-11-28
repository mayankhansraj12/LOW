//! The trust dialog (ui-spec.md 4.3, workspace trust): "Trust <folder>?" before the first
//! session of a folder that is undecided and has its own settings or commands. "Don't
//! trust" is the default and what Esc does; a click on the scrim does nothing, since the
//! dialog holds the session until it is answered.

use crate::ui::theme::{Fit, Type, look_of};
use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
use egui::{Context, Sense};
use low_view::app::trust::TrustAction;
use low_view::app::{AppModel, UiAction};

/// The dialog's title for a folder.
pub fn title(name: &str) -> String {
    format!("Trust {name}?")
}

/// What the dialog says under its title.
pub const TEXT: &str = "This folder has its own settings or commands for LOW, in .low/ or \
                        imported by LOW.md. They are used only in folders you trust, since \
                        anyone could have written them. You can change this in Settings › \
                        Projects.";
/// The default answer, also Esc.
pub const DONT_TRUST: &str = "Don't trust";
pub const TRUST: &str = "Trust";

/// Draw the dialog while the model asks about a folder; the answer goes to `out` as
/// `UiAction::Trust`.
pub fn dialog(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    let Some(ask) = &model.trust.asking else {
        return;
    };
    let project = model.project(&ask.project);
    let name = project.map_or("this folder", |p| p.name.as_str());
    let salt = ("low-trust", ask.project.0.clone());
    let outcome = Dialog::new(salt.clone(), title(name))
        .text(TEXT)
        .destructive()
        .action(DialogAction::cancel(DONT_TRUST))
        .action(DialogAction::main(TRUST))
        .show(ctx, |ui| {
            let Some(p) = project else {
                return;
            };
            let look = look_of(ctx);
            let c = look.colors();
            let path = p.path.display().to_string();
            let g = look.layout(
                ctx,
                &path,
                Type::CodeSmall,
                c.text_muted,
                Fit::Truncate(ui.available_width()),
            );
            let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(rect.min, g, c.text_muted);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &path));
        });
    let answer = match outcome {
        Some(DialogOutcome::Action(1)) => true,
        Some(_) => false,
        None => return,
    };
    Dialog::reset(ctx, salt);
    out.push(UiAction::Trust(TrustAction::Answer(answer)));
}
