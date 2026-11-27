//! Scrolling regions (ui-spec.md 4.4): scroll bars 8 wide, drawn over the content, with a
//! `border_strong` thumb of radius 4, visible while the pointer is over the region or it is
//! scrolling. The look sets the bars' size and behaviour for every scroll area; [`show`]
//! also gives the thumb its colour and radius, which egui takes from the widget visuals
//! (still those of the A1 shell's stock widgets).

use crate::ui::theme::{self, look};
use egui::{ScrollArea, Ui};

/// The radius of a scroll thumb.
const THUMB_RADIUS: f32 = 4.0;

/// A vertical scroll area that fills its space.
pub fn vertical(id_salt: impl egui::AsIdSalt) -> ScrollArea {
    ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
}

/// Show `area` with LOW's scroll thumb.
pub fn show<R>(ui: &mut Ui, area: ScrollArea, add: impl FnOnce(&mut Ui) -> R) -> R {
    let look = look(ui);
    let c = look.colors();
    let inside = ui.style().clone();
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        for v in [&mut w.inactive, &mut w.hovered, &mut w.active] {
            v.bg_fill = c.border_strong;
            v.corner_radius = theme::corner(THUMB_RADIUS);
        }
        area.show(ui, |ui| {
            ui.set_style(inside);
            add(ui)
        })
        .inner
    })
    .inner
}
