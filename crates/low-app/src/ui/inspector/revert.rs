//! Reverting files (ui-spec.md 6.9): the popover that asks before one file goes back to its
//! content before the session, and the dialog that asks before every file does. Both send
//! `Op::RevertFile`, one per file; during a turn the engine waits for it to end.
//!
//! The words are those of the macOS app (`InspectorPrompts.swift`), so both apps ask the
//! same.

use super::files_word;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::rows::FileChange;
use crate::ui::widgets::{Button, Dialog, DialogAction, DialogOutcome, FileRow, scroll};
use egui::{Context, Layout, Role, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::FileChangeSummary;

/// The id of the "Revert all…" dialog.
pub(super) const ALL_DIALOG: &str = "inspector-revert-all";
/// A file row is 32 high (ui-spec.md 5.13).
pub(super) const ROW_H: f32 = 32.0;
/// The rows the "Revert all…" dialog lists before its list scrolls.
const ALL_ROWS: usize = 8;
/// How faint the rows are that a rewind leaves as they are ("Files stay as they are",
/// 6.10). `FileRow` has no `text_disabled` form; this stands in for it.
pub(super) const STAYS_OPACITY: f32 = 0.5;

/// The question for one file: "Revert src/lexer.rs?", or for a file the session created
/// "Delete tests/lexer_peek.rs?".
pub fn title(file: &FileChangeSummary) -> String {
    if file.created {
        format!("Delete {}?", file.path)
    } else {
        format!("Revert {}?", file.path)
    }
}

/// What follows the question; during a turn it adds that the revert waits for it.
pub fn message(file: &FileChangeSummary, busy: bool) -> String {
    let mut text = if file.created {
        "This session created it.".to_string()
    } else {
        "It goes back to its content before this session. LOW tells the model.".to_string()
    };
    if busy {
        text.push_str(" It is reverted when the current turn ends.");
    }
    text
}

/// The popover's main button: "Revert", or "Delete file" (danger).
pub fn action(file: &FileChangeSummary) -> &'static str {
    if file.created {
        "Delete file"
    } else {
        "Revert"
    }
}

/// What reverting does to a file: "restored", or "deleted" for one the session created.
pub fn outcome(file: &FileChangeSummary) -> &'static str {
    if file.created { "deleted" } else { "restored" }
}

/// The dialog's question for every file: "Revert 2 files?".
pub fn all_title(n: usize) -> String {
    format!("{}?", all_action(n))
}

/// The dialog's main button: "Revert 2 files", a solid danger button.
pub fn all_action(n: usize) -> String {
    format!("Revert {}", files_word(n))
}

/// The popover's contents: the question in `ui`, then "Cancel" and the main button at the
/// right. Cancel comes first, so the focus that moves into the popover lands on it: a
/// revert destroys the session's work on the file. `Some(true)` when the user said yes,
/// `Some(false)` on Cancel.
pub(super) fn prompt(ui: &mut Ui, file: &FileChangeSummary, busy: bool) -> Option<bool> {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let question = format!("{} {}", title(file), message(file, busy));
    super::text(ui, &question, Type::Ui, c.text, Fit::Wrap(w));
    ui.add_space(t.space.sp12);
    let cancel = Button::new("Cancel").small();
    let main = Button::new(action(file)).small();
    let main = if file.created {
        main.danger()
    } else {
        main.primary()
    };
    let gap = t.space.sp8;
    let row_w = cancel.width(ui) + gap + main.width(ui);
    let mut answer = None;
    ui.allocate_ui_with_layout(
        vec2(w, 24.0),
        Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = gap;
            ui.add_space((w - row_w).max(0.0));
            if ui.add(cancel).clicked() {
                answer = Some(false);
            }
            if ui.add(main).clicked() {
                answer = Some(true);
            }
        },
    );
    answer
}

/// The "Revert all…" dialog: the files and what happens to each, "Cancel" (the default) and
/// a solid danger "Revert 2 files". `None` while it stays open.
pub(super) fn all_dialog(ctx: &Context, files: &[FileChangeSummary]) -> Option<DialogOutcome> {
    let n = files.len();
    Dialog::new(ALL_DIALOG, all_title(n))
        .destructive()
        .action(DialogAction::cancel("Cancel"))
        .action(DialogAction::main(all_action(n)))
        .show(ctx, |ui| {
            outcome_rows(ui, "inspector-revert-all-files", files, ALL_ROWS, false)
        })
}

/// Files and what an action does to each, as file rows that cannot be used (they say, they
/// do not do): the kind mark, the path, the counts the action takes back (the lines it
/// removes as added, those it puts back as removed) and the outcome at the right. At most
/// `visible` rows, then the list scrolls. `stays`: the files are left as they are, so the
/// rows are faint.
pub(super) fn outcome_rows(
    ui: &mut Ui,
    id_salt: &str,
    files: &[FileChangeSummary],
    visible: usize,
    stays: bool,
) {
    let h = files.len().min(visible) as f32 * ROW_H;
    let area = scroll::vertical(id_salt).max_height(h);
    ui.allocate_ui(vec2(ui.available_width(), h), |ui| {
        scroll::show(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for f in files {
                outcome_row(ui, f, stays);
            }
        });
    });
}

fn outcome_row(ui: &mut Ui, file: &FileChangeSummary, stays: bool) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let color = if stays { c.text_disabled } else { c.text_muted };
    let word = outcome(file);
    let g = look.layout(ui.ctx(), word, Type::Small, color, Fit::Extend);
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, ROW_H));
    let word_w = g.size().x + t.space.sp8;
    let row = egui::Rect::from_min_max(rect.min, pos2(rect.right() - word_w, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(row));
    child.disable();
    if stays {
        child.multiply_opacity(STAYS_OPACITY);
    }
    let kind = if file.created {
        FileChange::Created
    } else {
        FileChange::Changed
    };
    child.add(FileRow::new(
        file.path.as_str(),
        kind,
        file.removed,
        file.added,
    ));
    let at = pos2(row.right(), rect.center().y - g.size().y / 2.0);
    let word_rect = egui::Rect::from_min_size(at, g.size());
    if ui.is_rect_visible(word_rect) {
        ui.painter().galley(at, g, color);
    }
    let resp = ui.interact(
        word_rect,
        ui.scope_id().with(("outcome", &file.path)),
        egui::Sense::hover(),
    );
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, word));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, created: bool) -> FileChangeSummary {
        FileChangeSummary {
            path: path.into(),
            created,
            added: 18,
            removed: 4,
            edits: 1,
        }
    }

    /// The words of 6.9, as the macOS app has them.
    #[test]
    fn the_prompts_follow_section_6_9() {
        let lexer = file("src/lexer.rs", false);
        let peek = file("tests/lexer_peek.rs", true);
        assert_eq!(title(&lexer), "Revert src/lexer.rs?");
        assert_eq!(
            message(&lexer, false),
            "It goes back to its content before this session. LOW tells the model."
        );
        assert_eq!(
            message(&lexer, true),
            "It goes back to its content before this session. LOW tells the model. It is reverted when the current turn ends."
        );
        assert_eq!(action(&lexer), "Revert");
        assert_eq!(title(&peek), "Delete tests/lexer_peek.rs?");
        assert_eq!(message(&peek, false), "This session created it.");
        assert_eq!(action(&peek), "Delete file");
        assert_eq!((outcome(&lexer), outcome(&peek)), ("restored", "deleted"));
        assert_eq!(all_title(2), "Revert 2 files?");
        assert_eq!(all_action(2), "Revert 2 files");
        assert_eq!(all_action(1), "Revert 1 file");
    }
}
