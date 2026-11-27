//! Cards: radius `r.md`, `surface`, a 1 pt `border_subtle` outline; padded by `card_pad`, or
//! holding rows (settings rows, list rows) separated by `border_subtle` lines.

use crate::ui::theme::{self, look};
use egui::{InnerResponse, Margin, Sense, Stroke, Ui, vec2};

/// A card.
#[derive(Clone, Copy, Debug, Default)]
pub struct Card {
    padded: bool,
}

impl Card {
    /// A card for rows: no padding.
    pub fn new() -> Self {
        Self::default()
    }

    /// Padded by `card_pad` (12 [8]).
    pub fn padded(mut self) -> Self {
        self.padded = true;
        self
    }

    pub fn show<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> InnerResponse<R> {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let pad = if self.padded { look.size.card_pad } else { 0.0 };
        egui::Frame::new()
            .fill(c.surface)
            .stroke(Stroke::new(t.stroke.hairline, c.border_subtle))
            .corner_radius(theme::corner(t.radius.md))
            .inner_margin(Margin::same(pad as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                add(ui)
            })
    }

    /// The line between two rows of a card.
    pub fn separator(ui: &mut Ui) {
        let look = look(ui);
        let t = look.tokens();
        let (rect, _) = ui.allocate_exact_size(
            vec2(ui.available_width(), t.stroke.hairline),
            Sense::hover(),
        );
        ui.painter().hline(
            rect.x_range(),
            rect.center().y,
            Stroke::new(t.stroke.hairline, look.colors().border_subtle),
        );
    }
}
