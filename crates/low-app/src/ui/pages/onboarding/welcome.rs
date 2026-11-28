//! Onboarding's welcome (ui-spec.md 6.3, mockup F): the mark at 40 in `accent`, "Welcome
//! to LOW", two lines about LOW, a card of three promises and "Get started". The block is
//! centred vertically in the window below the top band; there is no bottom band.

use super::{A, column_width, send, text};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{Button, Card};
use egui::{Role, Sense, Ui, Vec2, WidgetInfo, vec2};
use low_view::app::UiAction;

pub const TITLE: &str = "Welcome to LOW";
pub const LEAD: [&str; 2] = [
    "An agent that reads, edits and runs code in your project.",
    "Built for ordinary computers.",
];
/// The card's rows: an icon and a sentence.
pub const POINTS: [(Icon, &str); 3] = [
    (
        Icon::Laptop,
        "Runs models on this computer, or in the cloud with your own key",
    ),
    (Icon::Shield, "Asks before it edits files or runs commands"),
    (
        Icon::EyeOff,
        "No telemetry. Requests go only to the providers you set up.",
    ),
];
/// The rows of the card are 40 high (mockup F).
const ROW_H: f32 = 40.0;
/// The mark's size.
const MARK: f32 = 40.0;

pub fn page(ui: &mut Ui, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let area = ui.max_rect();
    let col = column_width(area.width(), &look);
    let lead = LEAD.join("\n");
    let lead_h = look
        .layout(
            ui.ctx(),
            lead.as_str(),
            Type::Body,
            c.text_muted,
            Fit::Wrap(col),
        )
        .size()
        .y;
    let text_x = t.space.sp12 + t.size.fixed.icon + 10.0;
    let rows_h: f32 = POINTS
        .iter()
        .map(|(_, s)| {
            let g = look.layout(
                ui.ctx(),
                *s,
                Type::Ui,
                c.text,
                Fit::Wrap(col - text_x - t.space.sp12),
            );
            (g.size().y + 2.0 * t.space.sp6).max(ROW_H)
        })
        .sum();
    let block = MARK
        + t.space.sp16
        + look.line(Type::Title)
        + t.space.sp8
        + lead_h
        + t.space.sp24
        + rows_h
        + 2.0
        + t.space.sp24
        + look.size.control_lg;
    let top = ((area.height() - block) / 2.0).max(t.space.sp32);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let w = ui.available_width();
            ui.horizontal_top(|ui| {
                ui.add_space(((w - col) / 2.0).max(0.0));
                ui.vertical(|ui| {
                    ui.set_width(col);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(top);
                    let (r, _) = ui.allocate_exact_size(vec2(MARK, MARK), Sense::hover());
                    icons::paint(ui.painter(), Icon::Logo, r.center(), MARK, c.accent);
                    ui.add_space(t.space.sp16);
                    let g =
                        look.layout(ui.ctx(), TITLE, Type::Title, c.text_strong, Fit::Wrap(col));
                    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
                    ui.painter().galley(r.min, g, c.text_strong);
                    resp.widget_info(|| WidgetInfo::labeled(Role::Heading, true, TITLE));
                    ui.add_space(t.space.sp8);
                    text(ui, &lead, Type::Body, c.text_muted, Fit::Wrap(col));
                    ui.add_space(t.space.sp24);
                    Card::new().show(ui, |ui| {
                        for (i, (icon, s)) in POINTS.iter().enumerate() {
                            if i > 0 {
                                Card::separator(ui);
                            }
                            point(ui, *icon, s);
                        }
                    });
                    ui.add_space(t.space.sp24);
                    if ui
                        .add(Button::new("Get started").primary().large())
                        .clicked()
                    {
                        send(out, A::Start);
                    }
                });
            });
        });
}

/// A row of the card: an icon in `text_muted` and a sentence.
fn point(ui: &mut Ui, icon: Icon, s: &str) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let icon_sz = t.size.fixed.icon;
    let text_x = t.space.sp12 + icon_sz + 10.0;
    let g = look.layout(
        ui.ctx(),
        s,
        Type::Ui,
        c.text,
        Fit::Wrap(w - text_x - t.space.sp12),
    );
    let h = (g.size().y + 2.0 * t.space.sp6).max(ROW_H);
    let (r, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let y = r.center().y;
    icons::paint(
        ui.painter(),
        icon,
        egui::pos2(r.left() + t.space.sp12 + icon_sz / 2.0, y),
        icon_sz,
        c.text_muted,
    );
    ui.painter().galley(
        egui::pos2(r.left() + text_x, y - g.size().y / 2.0),
        g,
        c.text,
    );
    let name = s.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &name));
}
