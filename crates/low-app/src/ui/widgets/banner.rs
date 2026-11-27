//! Banners (ui-spec.md 5.15): a condition that lasts and affects what the user can do. A
//! strip at least 36 high across its region, padding 6 x 12, text in `ui`: an icon 16, one
//! or two lines, up to two small buttons at the right and a small `close` button when it
//! can be dismissed; a `border_subtle` line below.

use super::button::Button;
use super::icon_button::IconButton;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Type, look};
use egui::{
    Align, Layout, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder, Widget, WidgetInfo, pos2,
    vec2,
};
use std::borrow::Cow;

/// The kinds of banner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BannerKind {
    /// `surface`, `info` in `text_muted`.
    #[default]
    Neutral,
    /// `warning_soft` over `background`, `alert` in `warning`.
    Warning,
    /// `error_soft` over `background`, `error` in `error`.
    Error,
}

/// The least height of a banner (ui-spec.md 5.15).
const MIN_H: f32 = 36.0;

/// A banner.
pub struct Banner<'a> {
    kind: BannerKind,
    text: Cow<'a, str>,
    buttons: Vec<(Cow<'a, str>, &'a mut bool)>,
    dismiss: Option<&'a mut bool>,
}

impl<'a> Banner<'a> {
    pub fn new(kind: BannerKind, text: impl Into<Cow<'a, str>>) -> Self {
        Self {
            kind,
            text: text.into(),
            buttons: Vec::new(),
            dismiss: None,
        }
    }

    /// A small button at the right (two at most); `clicked` is set by it.
    pub fn button(mut self, label: impl Into<Cow<'a, str>>, clicked: &'a mut bool) -> Self {
        if self.buttons.len() < 2 {
            self.buttons.push((label.into(), clicked));
        }
        self
    }

    /// It can be dismissed: a small `close` button; `clicked` is set by it.
    pub fn dismiss(mut self, clicked: &'a mut bool) -> Self {
        self.dismiss = Some(clicked);
        self
    }
}

impl Widget for Banner<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let (px, py) = (t.space.sp12, t.space.sp6);
        let icon = t.size.fixed.icon;
        let gap = t.space.sp8;
        let (glyph, tint, fill, layer) = match self.kind {
            BannerKind::Neutral => (Icon::Info, c.text_muted, c.surface, None),
            BannerKind::Warning => (Icon::Alert, c.warning, c.background, Some(c.warning_soft)),
            BannerKind::Error => (Icon::Error, c.error, c.background, Some(c.error_soft)),
        };
        let buttons_w: f32 = self
            .buttons
            .iter()
            .map(|(l, _)| {
                look.text_width(ui.ctx(), l, Type::Small) + 2.0 * t.space.sp8 + t.space.sp6
            })
            .sum::<f32>()
            + if self.dismiss.is_some() {
                super::icon_button::SMALL + t.space.sp6
            } else {
                0.0
            };
        let text_w = (w - 2.0 * px - icon - gap - buttons_w - gap).max(0.0);
        let mut job = egui::text::LayoutJob::single_section(
            self.text.to_string(),
            look.format(Type::Ui, c.text),
        );
        job.wrap = egui::text::TextWrapping {
            max_width: text_w,
            max_rows: 2,
            ..Default::default()
        };
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let h = (g.size().y + 2.0 * py).max(MIN_H);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            p.rect_filled(rect, 0.0, fill);
            if let Some(l) = layer {
                p.rect_filled(rect, 0.0, l);
            }
            p.hline(
                rect.x_range(),
                rect.bottom() - 0.5,
                Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            let y = rect.center().y;
            icons::paint(p, glyph, pos2(rect.left() + px + icon / 2.0, y), icon, tint);
            p.galley(
                pos2(rect.left() + px + icon + gap, y - g.size().y / 2.0),
                g,
                c.text,
            );
        }
        let right = Rect::from_min_max(
            pos2(rect.right() - px - buttons_w, rect.top()),
            pos2(rect.right() - px, rect.bottom()),
        );
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(right)
                .layout(Layout::right_to_left(Align::Center)),
        );
        child.spacing_mut().item_spacing.x = t.space.sp6;
        if let Some(d) = self.dismiss
            && child
                .add(IconButton::new(Icon::Close, "Dismiss").small())
                .clicked()
        {
            *d = true;
        }
        for (label, clicked) in self.buttons.into_iter().rev() {
            if child.add(Button::new(label).small()).clicked() {
                *clicked = true;
            }
        }
        let text = self.text.to_string();
        let role = match self.kind {
            BannerKind::Neutral => Role::Status,
            _ => Role::Alert,
        };
        resp.widget_info(|| WidgetInfo::labeled(role, true, &text));
        resp
    }
}
