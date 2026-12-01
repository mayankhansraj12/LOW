//! The question before a chat works in a very broad folder (docs/trust.md;
//! `low_view::app::broad`): "This is your home folder." (or "This is a very broad
//! folder."), "LOW can read everything in it.", the folder's path, and "Cancel", "Work
//! here" and "Use a scratch folder", the default (Enter). Esc cancels; a click on the scrim
//! does nothing, since the dialog holds the session until it is answered.

use crate::ui::theme::{Fit, Type, look_of};
use crate::ui::widgets::{Dialog, DialogAction, DialogOutcome};
use egui::{Context, Sense};
use low_view::app::broad::{BroadAction, title};
use low_view::app::{AppModel, UiAction};
use low_view::words;

/// Draw the dialog while the model asks about a folder; the choice goes to `out` as
/// `UiAction::Broad`.
pub fn dialog(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    let Some(ask) = &model.broad.asking else {
        return;
    };
    let path = model
        .project(&ask.project)
        .map(|p| low_core::config::Paths::pretty(&p.path));
    let salt = ("low-broad", ask.project.0.clone());
    let outcome = Dialog::new(salt.clone(), title(ask.kind))
        .text(words::BROAD_DETAIL)
        .scrim_keeps_open()
        .action(DialogAction::cancel(words::CANCEL))
        .action(DialogAction::other(words::WORK_HERE))
        .action(DialogAction::main(words::USE_SCRATCH))
        .show(ctx, |ui| {
            let Some(path) = &path else {
                return;
            };
            let look = look_of(ctx);
            let c = look.colors();
            let g = look.layout(
                ctx,
                path,
                Type::CodeSmall,
                c.text_muted,
                Fit::Truncate(ui.available_width()),
            );
            let (rect, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(rect.min, g, c.text_muted);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, path));
        });
    let choice = match outcome {
        Some(DialogOutcome::Action(2)) => BroadAction::Scratch,
        Some(DialogOutcome::Action(1)) => BroadAction::WorkHere,
        Some(_) => BroadAction::Cancel,
        None => return,
    };
    Dialog::reset(ctx, salt);
    out.push(UiAction::Broad(choice));
}
