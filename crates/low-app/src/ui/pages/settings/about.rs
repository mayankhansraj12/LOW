//! Settings › About (ui-spec.md 6.4): the mark and LOW, the version, "Check for updates"
//! with what it found, the licence, the links, the privacy line and the licences of
//! bundled components.

use super::{Page, gap, lit};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Chip, Disclosure};
use egui::{Sense, Ui, vec2};
use low_view::app::UiAction;
use low_view::app::settings::{
    LICENSE, OPEN_RELEASE, PRIVACY, SettingsAction, updates_line, updates_reason,
};

/// The links, with the pages they open.
pub const LINKS: [(&str, &str); 3] = [
    ("Documentation", low_types::DOCS_URL),
    ("Source", low_types::SOURCE_URL),
    ("Report a problem", low_types::REPORT_URL),
];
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
    lit(ui, p.lit("about.updates"), |ui| {
        ui.horizontal(|ui| {
            let mut b = Button::new("Check for updates").icon(Icon::Refresh);
            if let Some(why) = updates_reason(p.s) {
                b = b.disabled(why);
            }
            if ui.add(b).clicked() {
                p.send(SettingsAction::CheckUpdates);
            }
        });
        update_result(ui, p);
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
            for (link, url) in LINKS {
                let open = ui.add(Button::new(link).ghost().icon(Icon::External));
                if open.clicked() {
                    p.send(SettingsAction::OpenLink(url.into()));
                }
                open.on_hover_text(url);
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

/// What the last "Check for updates" found, under its button (About and General), with
/// "Open the release page" when a newer version exists.
pub fn update_result(ui: &mut Ui, p: &mut Page) {
    let Some((line, page)) = updates_line(p.s) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    ui.horizontal(|ui| {
        ui.add_space(t.space.sp12);
        let w = (ui.available_width() - t.space.sp12).max(120.0);
        super::text(ui, &line, Type::Ui, c.text_muted, w.min(360.0));
        if let Some(url) = page
            && ui
                .add(Button::new(OPEN_RELEASE).ghost().icon(Icon::External))
                .clicked()
        {
            p.out.push(UiAction::OpenUrl(url));
        }
    });
    ui.add_space(t.space.sp8);
}
