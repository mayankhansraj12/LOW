//! Settings › Appearance (ui-spec.md 6.4): the theme cards, following the system's light or
//! dark setting, density, text size and the transcript's options. Choosing a theme applies
//! it at once (the page's look follows the settings).

use super::{Page, gap, lit, rows_of, small, table_card};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Banner, BannerKind, Button, Card};
use egui::{Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use low_view::Theme;
use low_view::app::settings::{Section, SettingsAction};
use std::path::PathBuf;

/// A theme card's preview (6.4).
const CARD_W: f32 = 148.0;
const CARD_H: f32 = 92.0;

pub fn show(ui: &mut Ui, p: &mut Page) {
    let t = look(ui).tokens();
    lit(ui, p.lit("theme"), |ui| {
        Card::new().padded().show(ui, |ui| {
            super::text(
                ui,
                "Theme",
                Type::UiMedium,
                look(ui).colors().text,
                ui.available_width(),
            );
            ui.add_space(t.space.sp8);
            if p.s.facts.no_color {
                ui.add(Banner::new(
                    BannerKind::Neutral,
                    "NO_COLOR is set: the mono theme is used.",
                ));
                ui.add_space(t.space.sp8);
            }
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(t.space.sp12, t.space.sp12);
                for theme in &p.s.themes {
                    if theme_card(ui, theme, theme.name == p.s.theme).clicked() {
                        p.send(SettingsAction::Theme(theme.name.clone()));
                    }
                }
            });
            ui.add_space(t.space.sp8);
            if ui
                .add(Button::new("Open the themes folder").ghost().small())
                .clicked()
            {
                p.send(SettingsAction::Reveal(PathBuf::from(&p.s.facts.themes_dir)));
            }
        });
    });
    gap(ui);
    let mut ids = vec!["ui.follow_system"];
    if p.s.bool("ui.follow_system") {
        ids.extend(["ui.theme_light", "ui.theme_dark"]);
    }
    table_card(ui, p, rows_of(Section::Appearance, &ids));
    gap(ui);
    table_card(
        ui,
        p,
        rows_of(
            Section::Appearance,
            &[
                "app.density",
                "app.text_scale",
                "app.wide_transcript",
                "show_thinking",
                "ui.reasoning",
                "app.tool_steps",
                "app.wrap_code",
                "app.reduce_motion",
                "app.motion",
                "app.intro",
                "app.low_memory",
            ],
        ),
    );
    ui.add_space(t.space.sp6);
    small(ui, &low_memory_state(p));
}

/// The state line of "Low-memory mode": "On: this computer has 8 GB of memory."
pub fn low_memory_state(p: &Page) -> String {
    let setting = p.s.str("app.low_memory").unwrap_or("auto");
    let ram = p.s.facts.total_ram_mib.filter(|m| *m > 0);
    let on = match setting {
        "on" => true,
        "off" => false,
        _ => ram.is_some_and(|m| m <= 8 * 1024),
    };
    let state = if on { "On" } else { "Off" };
    match ram {
        Some(mib) if setting == "auto" => {
            let gb = (mib as f64 / 1024.0).round() as u64;
            format!(
                "Low-memory mode is {}: this computer has {gb} GB of memory.",
                state.to_lowercase()
            )
        }
        _ => format!("Low-memory mode is {}.", state.to_lowercase()),
    }
}

/// A theme card: a still preview in the theme's own colours (a `background` field, a
/// `surface` bar, two lines of `text`, an `accent` dot) and its name below. The chosen one
/// has a 2 pt `accent` outline.
fn theme_card(ui: &mut Ui, t: &Theme, selected: bool) -> egui::Response {
    let look = look(ui);
    let tk = look.tokens();
    let c = look.colors();
    let name_h = look.line(Type::Small);
    let (rect, resp) =
        ui.allocate_exact_size(vec2(CARD_W, CARD_H + tk.space.sp6 + name_h), Sense::click());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let k = |rgb| theme::color(rgb);
        let field = Rect::from_min_size(rect.min, vec2(CARD_W, CARD_H));
        let r = theme::corner(tk.radius.md);
        p.rect_filled(field, r, k(t.colors.background));
        let bar = Rect::from_min_size(field.min + vec2(10.0, 10.0), vec2(CARD_W - 20.0, 18.0));
        p.rect_filled(bar, theme::corner(tk.radius.sm), k(t.colors.surface));
        for (i, w) in [96.0, 64.0].into_iter().enumerate() {
            let line = Rect::from_min_size(
                pos2(field.left() + 12.0, bar.bottom() + 14.0 + i as f32 * 14.0),
                vec2(w, 6.0),
            );
            p.rect_filled(line, theme::corner(3.0), k(t.colors.text));
        }
        p.circle_filled(
            pos2(field.right() - 18.0, field.bottom() - 18.0),
            6.0,
            k(t.colors.accent),
        );
        let (width, outline) = if selected {
            (2.0, c.accent)
        } else if resp.hovered() {
            (tk.stroke.hairline, c.border_strong)
        } else {
            (tk.stroke.hairline, c.border_subtle)
        };
        p.rect_stroke(field, r, Stroke::new(width, outline), StrokeKind::Outside);
        if resp.has_focus() && theme::focus_visible(ui.ctx()) {
            p.rect_stroke(
                field.expand(3.0),
                theme::corner(tk.radius.md + 3.0),
                Stroke::new(tk.stroke.focus, c.accent),
                StrokeKind::Middle,
            );
        }
        let ink = if selected { c.text_strong } else { c.text };
        let g = look.layout(ui.ctx(), &t.name, Type::Small, ink, Fit::Truncate(CARD_W));
        p.galley(pos2(field.left(), field.bottom() + tk.space.sp6), g, ink);
    }
    let name = t.name.clone();
    resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, &name));
    resp
}
