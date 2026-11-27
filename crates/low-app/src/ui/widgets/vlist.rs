//! A windowed list of rows of one height: only the rows in view are laid out (ui-spec.md
//! 10.1: every list that can grow is windowed). For session lists, logs and catalog files;
//! the transcript, whose blocks differ in height, has its own (`ui/session/transcript.rs`).

use super::scroll;
use egui::Ui;
use std::ops::Range;

/// A windowed list.
pub struct VList {
    id: egui::Id,
    rows: usize,
    row_height: f32,
}

impl VList {
    /// `rows` rows of `row_height` (a size token, e.g. `look.size.row`).
    pub fn new(id_salt: impl egui::AsIdSalt, rows: usize, row_height: f32) -> Self {
        Self {
            id: egui::Id::unique(("low-vlist", id_salt)),
            rows,
            row_height,
        }
    }

    /// Draw the rows in view with `row`; returns the range drawn.
    pub fn show(self, ui: &mut Ui, row: impl FnMut(&mut Ui, usize)) -> Range<usize> {
        let mut row = row;
        let area = scroll::vertical(self.id);
        let rows = self.rows;
        let h = self.row_height;
        scroll::show(ui, area, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let top = ui.min_rect().top();
            let clip = ui.clip_rect();
            let first = (((clip.top() - top) / h).floor().max(0.0) as usize).min(rows);
            let shown = ((clip.height() / h).ceil() as usize + 1).min(rows - first);
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), rows as f32 * h),
                egui::Sense::hover(),
            );
            let mut child =
                ui.new_child(egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                    egui::pos2(rect.left(), rect.top() + first as f32 * h),
                    egui::vec2(rect.width(), shown as f32 * h),
                )));
            child.spacing_mut().item_spacing.y = 0.0;
            for i in first..first + shown {
                row(&mut child, i);
            }
            first..first + shown
        })
    }
}
