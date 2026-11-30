//! The stat tile (ui-spec.md 5.10): a figure with its label. `stat_tile` (72) high,
//! padding 12, fill `surface`, radius `r.md`, no outline (3.3 rule 7). The label in
//! `small` `text_muted`, the value in `metric`, the note in `small` `text_muted` on exactly
//! two lines, so tiles in a row line up. An unknown value is "—", never 0. As a selector
//! (the Usage page) the chosen tile has a 2 pt `accent` underline, not an outline.

use super::{Preview, allocate, focus_ring, painter, sense, state};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{Rect, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};
use low_view::format::UNKNOWN;
use std::borrow::Cow;

/// The chosen tile's underline.
pub const UNDERLINE: f32 = 2.0;

/// A stat tile.
pub struct StatTile<'a> {
    label: Cow<'a, str>,
    value: Option<Cow<'a, str>>,
    note: [Cow<'a, str>; 2],
    selector: bool,
    selected: bool,
    width: Option<f32>,
    preview: Option<Preview>,
}

impl<'a> StatTile<'a> {
    /// A tile named `label` showing `value`; `None` is not known ("—").
    pub fn new(label: impl Into<Cow<'a, str>>, value: Option<impl Into<Cow<'a, str>>>) -> Self {
        Self {
            label: label.into(),
            value: value.map(Into::into),
            note: [Cow::Borrowed(""), Cow::Borrowed("")],
            selector: false,
            selected: false,
            width: None,
            preview: None,
        }
    }

    /// The two lines under the value; an empty one keeps its height.
    pub fn note(mut self, first: impl Into<Cow<'a, str>>, second: impl Into<Cow<'a, str>>) -> Self {
        self.note = [first.into(), second.into()];
        self
    }

    /// A selector (the Usage page's tiles): a button, `selected` when chosen.
    pub fn selector(mut self, selected: bool) -> Self {
        self.selector = true;
        self.selected = selected;
        self
    }

    /// The tile's width; the space it is in by default.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The value as the tile shows it: "—" when unknown or empty.
    pub fn shown_value(value: Option<&str>) -> &str {
        value.filter(|v| !v.is_empty()).unwrap_or(UNKNOWN)
    }

    /// The accessible value: "{value}, {note}".
    pub fn spoken(&self) -> String {
        let mut parts = vec![Self::shown_value(self.value.as_deref()).to_owned()];
        parts.extend(
            self.note
                .iter()
                .filter(|l| !l.is_empty())
                .map(|l| l.to_string()),
        );
        parts.join(", ")
    }
}

impl Widget for StatTile<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let pad = t.space.sp12;
        let w = self.width.unwrap_or_else(|| ui.available_width());
        let lines = look.line(Type::Small) * 3.0 + look.line(Type::Metric);
        let h = (2.0 * pad + lines).max(t.size.fixed.stat_tile);
        let sense = if self.selector {
            sense(ui.is_enabled())
        } else {
            Sense::hover()
        };
        let (rect, resp) = allocate(ui, vec2(w, h), sense, None);
        let st = state(ui, &resp, self.selector && ui.is_enabled(), self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.md);
            p.rect_filled(rect, r, c.surface);
            if self.selector {
                let press = Motion::press(ui.ctx(), resp.id, st.hovered, st.pressed);
                p.rect_filled(rect, r, c.hover.gamma_multiply(press.hover));
                p.rect_filled(rect, r, c.pressed.gamma_multiply(press.press));
            }
            let room = (w - 2.0 * pad).max(0.0);
            let mut y = rect.top() + pad;
            let label = look.layout(
                ui.ctx(),
                self.label.as_ref(),
                Type::Small,
                c.text_muted,
                Fit::Truncate(room),
            );
            p.galley(pos2(rect.left() + pad, y), label, c.text_muted);
            y += look.line(Type::Small);
            let ink = if self.value.is_some() {
                c.text
            } else {
                c.text_muted
            };
            let value = look.layout(
                ui.ctx(),
                Self::shown_value(self.value.as_deref()),
                Type::Metric,
                ink,
                Fit::Truncate(room),
            );
            p.galley(pos2(rect.left() + pad, y), value, ink);
            y += look.line(Type::Metric);
            for line in &self.note {
                if !line.is_empty() {
                    let g = look.layout(
                        ui.ctx(),
                        line.as_ref(),
                        Type::Small,
                        c.text_muted,
                        Fit::Truncate(room),
                    );
                    p.galley(pos2(rect.left() + pad, y), g, c.text_muted);
                }
                y += look.line(Type::Small);
            }
            if self.selected {
                let inset = t.radius.md;
                p.rect_filled(
                    Rect::from_min_max(
                        pos2(rect.left() + inset, rect.bottom() - UNDERLINE),
                        pos2(rect.right() - inset, rect.bottom()),
                    ),
                    0.0,
                    c.accent,
                );
            }
            if st.ring {
                focus_ring(&p, rect, t.radius.md, &look);
            }
        }
        let (label, spoken, selector, selected) = (
            self.label.to_string(),
            self.spoken(),
            self.selector,
            self.selected,
        );
        let role = if selector { Role::Button } else { Role::Group };
        resp.widget_info(|| WidgetInfo {
            label: Some(label.clone()),
            current_text_value: Some(spoken.clone()),
            ..WidgetInfo::new(role)
        });
        if selector {
            ui.ctx()
                .accesskit_node_builder(resp.id, |n| n.set_selected(selected));
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_value_is_a_dash_and_the_note_is_spoken_after_it() {
        assert_eq!(StatTile::shown_value(None), "—");
        assert_eq!(StatTile::shown_value(Some("")), "—");
        assert_eq!(StatTile::shown_value(Some("$4.12")), "$4.12");
        let tile = StatTile::new("Cost", Some("$4.12")).note("12 sessions", "");
        assert_eq!(tile.spoken(), "$4.12, 12 sessions");
        assert_eq!(StatTile::new("Cache", None::<&str>).spoken(), "—");
    }
}
