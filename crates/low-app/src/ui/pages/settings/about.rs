//! Settings › About (ui-spec.md 6.4): the mark and LOW, the version, the licence, the
//! links, the privacy line and the licences of bundled components.

use super::{Page, gap, lit};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Chip, Disclosure};
use egui::{Sense, Ui, vec2};
use low_view::app::settings::{LICENSE, PRIVACY};

/// The links, which have no address yet: Cargo.toml waits for the public repository.
pub const LINKS: [&str; 3] = ["Documentation", "Source", "Report a problem"];
pub const LINK_REASON: &str = "LOW has no public address yet.";
/// What the disclosure holds.
pub const LICENCES_NOTE: &str = "The licences of the components bundled with LOW are not \
     listed here yet; each crate's licence is in its own repository.";

pub fn show(ui: &mut Ui, p: &mut Page) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    ui.horizontal(|ui| {
        let size = t.size.fixed.icon * 2.0;
        let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
        icons::paint(ui.painter(), Icon::Logo, r.center(), size, c.accent);
        super::text(ui, "LOW", Type::Title, c.text_strong, 120.0);
    });
    ui.add_space(t.space.sp8);
    lit(ui, p.lit("about.version"), |ui| {
        let w = ui.available_width();
        super::text(
            ui,
            &format!("Version {}", p.s.facts.version),
            Type::Ui,
            c.text_muted,
            w,
        );
    });
    ui.add_space(t.space.sp8);
    lit(ui, p.lit("about.license"), |ui| {
        ui.horizontal(|ui| {
            ui.add(Chip::new(LICENSE).quiet());
        });
    });
    gap(ui);
    lit(ui, p.lit("about.links"), |ui| {
        ui.horizontal(|ui| {
            for link in LINKS {
                ui.add(
                    Button::new(link)
                        .ghost()
                        .icon(Icon::External)
                        .disabled(LINK_REASON),
                );
            }
        });
    });
    gap(ui);
    lit(ui, p.lit("about.privacy"), |ui| {
        let w = ui.available_width();
        super::text(ui, PRIVACY, Type::Ui, c.text_muted, w);
    });
    gap(ui);
    lit(ui, p.lit("about.licences"), |ui| {
        let id = egui::Id::unique("settings-about-licences");
        let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
        Disclosure::new("Licences of bundled components", &mut open).show(ui, |ui| {
            let w = ui.available_width();
            super::text(ui, LICENCES_NOTE, Type::Small, c.text_muted, w);
        });
        ui.data_mut(|d| d.insert_temp(id, open));
    });
}
