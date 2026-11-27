//! The empty state (ui-spec.md 5.16): centred in its region, an optional icon 20 in
//! `text_muted`, a title in `subheading` `text_strong`, one or two lines in `ui`
//! `text_muted` at most 360 wide, and up to two buttons, at most one primary. 8 between icon
//! and title, 4 between title and text, 16 before the buttons. Section 6.12 has the words.

use super::button::Button;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Fit, Type, look};
use egui::{Align, Layout, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};
use std::borrow::Cow;

/// The widest the text of an empty state gets (ui-spec.md 5.16).
const TEXT_MAX_W: f32 = 360.0;

/// An empty state.
pub struct EmptyState<'a> {
    icon: Option<Icon>,
    title: Cow<'a, str>,
    text: Option<Cow<'a, str>>,
    primary: Option<(Cow<'a, str>, &'a mut bool)>,
    secondary: Option<(Cow<'a, str>, &'a mut bool)>,
}

impl<'a> EmptyState<'a> {
    pub fn new(title: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            text: None,
            primary: None,
            secondary: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn text(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The primary button; `clicked` is set by it.
    pub fn primary(mut self, label: impl Into<Cow<'a, str>>, clicked: &'a mut bool) -> Self {
        self.primary = Some((label.into(), clicked));
        self
    }

    /// A secondary button; `clicked` is set by it.
    pub fn secondary(mut self, label: impl Into<Cow<'a, str>>, clicked: &'a mut bool) -> Self {
        self.secondary = Some((label.into(), clicked));
        self
    }
}

impl Widget for EmptyState<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let text_w = w.min(TEXT_MAX_W);
        ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(i) = self.icon {
                let sz = t.size.fixed.icon_lg;
                let (r, _) = ui.allocate_exact_size(vec2(sz, sz), Sense::hover());
                icons::paint(ui.painter(), i, r.center(), sz, c.text_muted);
                ui.add_space(t.space.sp8);
            }
            let g = look.layout(
                ui.ctx(),
                self.title.as_ref(),
                Type::Subheading,
                c.text_strong,
                Fit::Wrap(text_w),
            );
            let (r, title) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(r.min, g, c.text_strong);
            let title_text = self.title.to_string();
            title.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title_text));
            if let Some(text) = &self.text {
                ui.add_space(t.space.sp4);
                let mut job = egui::text::LayoutJob::single_section(
                    text.to_string(),
                    look.format(Type::Ui, c.text_muted),
                );
                job.wrap.max_width = text_w;
                job.halign = Align::Center;
                let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
                let (r, resp) = ui.allocate_exact_size(vec2(text_w, g.size().y), Sense::hover());
                ui.painter()
                    .galley(pos2(r.center().x, r.top()), g, c.text_muted);
                let text = text.to_string();
                resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &text));
            }
            if self.primary.is_some() || self.secondary.is_some() {
                ui.add_space(t.space.sp16);
                let gap = t.space.sp8;
                let secondary = self.secondary.map(|(l, c)| (Button::new(l), c));
                let primary = self.primary.map(|(l, c)| (Button::new(l).primary(), c));
                let both: f32 = secondary
                    .iter()
                    .chain(primary.iter())
                    .map(|(b, _)| b.width(ui))
                    .sum::<f32>()
                    + if secondary.is_some() && primary.is_some() {
                        gap
                    } else {
                        0.0
                    };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    // Centred: the row starts half the room in.
                    ui.add_space(((ui.available_width() - both) / 2.0).max(0.0));
                    for (button, clicked) in secondary.into_iter().chain(primary) {
                        if ui.add(button).clicked() {
                            *clicked = true;
                        }
                    }
                });
            }
        })
        .response
    }
}
