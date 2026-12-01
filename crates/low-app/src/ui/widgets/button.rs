//! Buttons (ui-spec.md 5.2).
//!
//! An optional icon 16, a label and an optional keycap, 6 apart and centred; radius `r.sm`.
//! Five variants (secondary by default, primary, ghost, danger, solid danger for dialogs)
//! and three sizes (small 24, medium `control`, large `control_lg`).

use super::chip::{KeycapOn, Keys, keycaps_width, paint_keycaps};
use super::{Preview, allocate, painter, sense, state, text_pos, tooltip};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Colors32, Fit, Look, Type, look};
use egui::accesskit::HasPopup;
use egui::{
    Color32, Response, Role, Sense, Stroke, StrokeKind, Ui, Widget, WidgetInfo, pos2, vec2,
};
use std::borrow::Cow;

/// The variants of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Variant {
    /// Soft: `control` filled, no outline (a `border_strong` one in the high-contrast
    /// profile).
    #[default]
    Secondary,
    /// `primary` (paper on ink in the dark theme, ink on paper in the light), at most one
    /// in a region.
    Primary,
    /// No fill and no outline.
    Ghost,
    /// A ghost in `error`.
    Danger,
    /// `error` filled: the main action of a dialog that destroys something.
    DangerSolid,
}

/// The sizes of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Size {
    /// 24 high, padding 8, `small` text.
    Small,
    /// `control` high, padding 12.
    #[default]
    Medium,
    /// `control_lg` high, padding 16 (dialogs, onboarding).
    Large,
}

/// The least width of a button in a dialog's action row (ui-spec.md 5.2).
const DIALOG_MIN_W: f32 = 72.0;
/// The height of a small button (fixed in both densities).
pub const SMALL_H: f32 = 24.0;
/// The chevron of a button with a menu.
const CHEVRON: f32 = 12.0;

/// A button.
pub struct Button<'a> {
    label: Cow<'a, str>,
    icon: Option<Icon>,
    keys: Option<Keys>,
    variant: Variant,
    size: Size,
    enabled: bool,
    reason: Option<Cow<'a, str>>,
    tooltip: Option<Cow<'a, str>>,
    loading: Option<bool>,
    menu: bool,
    dialog: bool,
    full_width: bool,
    /// The content starts at the left, the keycaps at the right edge.
    left: bool,
    focusable: bool,
    preview: Option<Preview>,
}

impl<'a> Button<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            keys: None,
            variant: Variant::Secondary,
            size: Size::Medium,
            enabled: true,
            reason: None,
            tooltip: None,
            loading: None,
            menu: false,
            dialog: false,
            full_width: false,
            left: false,
            focusable: true,
            preview: None,
        }
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn primary(self) -> Self {
        self.variant(Variant::Primary)
    }

    pub fn ghost(self) -> Self {
        self.variant(Variant::Ghost)
    }

    pub fn danger(self) -> Self {
        self.variant(Variant::Danger)
    }

    /// The solid danger button: only as the main action of a dialog.
    pub fn danger_solid(self) -> Self {
        self.variant(Variant::DangerSolid)
    }

    pub fn small(mut self) -> Self {
        self.size = Size::Small;
        self
    }

    pub fn large(mut self) -> Self {
        self.size = Size::Large;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The shortcut in keycaps after the label; also the element's keyboard shortcut for
    /// assistive technology (keycaps are not part of the name).
    pub fn keycap(mut self, keys: impl Into<Keys>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    /// Ends in `chevron_down`: the button opens a menu (see [`super::Menu`]).
    pub fn menu(mut self) -> Self {
        self.menu = true;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Disabled, with the reason in its tooltip ("Stop the turn first").
    pub fn disabled(mut self, reason: impl Into<Cow<'a, str>>) -> Self {
        self.enabled = false;
        self.reason = Some(reason.into());
        self
    }

    pub fn tooltip(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    /// A button that starts something: while `loading` its leading icon is the still
    /// spinner, its text muted, and it cannot be clicked. Its width is the same either way.
    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = Some(loading);
        self
    }

    /// In a dialog's action row: at least 72 wide.
    pub fn in_dialog(mut self) -> Self {
        self.dialog = true;
        self
    }

    /// As wide as the space it is in.
    /// Content at the left and keycaps at the right ("New session" in the sidebar,
    /// ui-spec.md 6.1.1), for a button wider than its content.
    pub fn left_aligned(mut self) -> Self {
        self.left = true;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Not a Tab stop of its own, as in toasts, which never take focus (ui-spec.md 5.15).
    pub fn unfocusable(mut self) -> Self {
        self.focusable = false;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

/// Fill, outline and text of a variant in a state (ui-spec.md 5.2).
struct Paint {
    fill: Color32,
    layers: [Color32; 2],
    outline: Option<Color32>,
    text: Color32,
}

/// The soft secondary has no outline of its own (ui-spec.md 3.3 rule 7); the high-contrast
/// profile (`hc`) keeps a `border_strong` one.
fn paint_of(
    v: Variant,
    c: &Colors32,
    hc: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
) -> Paint {
    let none = Color32::TRANSPARENT;
    if !enabled {
        return match v {
            Variant::Secondary => Paint {
                fill: c.control.gamma_multiply(0.5),
                layers: [none; 2],
                outline: hc.then_some(c.border_subtle),
                text: c.text_disabled,
            },
            Variant::Primary | Variant::DangerSolid => Paint {
                fill: c.surface,
                layers: [none; 2],
                outline: Some(c.border_subtle),
                text: c.text_disabled,
            },
            Variant::Ghost | Variant::Danger => Paint {
                fill: none,
                layers: [none; 2],
                outline: None,
                text: c.text_disabled,
            },
        };
    }
    let layer = |on: bool, color: Color32| if on { color } else { none };
    match v {
        Variant::Secondary => Paint {
            fill: c.control,
            layers: [
                layer(hovered && !pressed, c.hover),
                layer(pressed, c.pressed),
            ],
            outline: hc.then_some(c.border_strong),
            text: c.text,
        },
        Variant::Primary => Paint {
            fill: if pressed {
                motion::mix(c.primary, c.on_primary, 0.16)
            } else if hovered {
                motion::mix(c.primary, c.on_primary, 0.08)
            } else {
                c.primary
            },
            layers: [none; 2],
            outline: None,
            text: c.on_primary,
        },
        Variant::Ghost => Paint {
            fill: none,
            layers: [
                layer(hovered && !pressed, c.hover),
                layer(pressed, c.pressed),
            ],
            outline: None,
            text: c.text,
        },
        Variant::Danger => Paint {
            fill: none,
            layers: [
                layer(hovered || pressed, c.error_soft),
                layer(pressed, c.pressed),
            ],
            outline: None,
            text: c.error,
        },
        Variant::DangerSolid => Paint {
            fill: c.error,
            layers: [
                layer(hovered && !pressed, c.hover),
                layer(pressed, c.pressed),
            ],
            outline: None,
            text: c.on_error,
        },
    }
}

/// The paint of a variant part way between its states: `press.hover` of the way from rest
/// to hovered, and `press.press` of the way to pressed.
fn paint_between(v: Variant, c: &Colors32, hc: bool, enabled: bool, press: motion::Press) -> Paint {
    let at = |h, p| paint_of(v, c, hc, enabled, h, p);
    let (h, p) = (press.hover, press.press);
    let lerp = |a: Paint, b: Paint, t: f32| Paint {
        fill: motion::mix(a.fill, b.fill, t),
        layers: [
            motion::mix(a.layers[0], b.layers[0], t),
            motion::mix(a.layers[1], b.layers[1], t),
        ],
        outline: match (a.outline, b.outline) {
            (Some(x), Some(y)) => Some(motion::mix(x, y, t)),
            (x, y) => {
                if t < 0.5 {
                    x
                } else {
                    y
                }
            }
        },
        text: motion::mix(a.text, b.text, t),
    };
    let rest = lerp(at(false, false), at(true, false), h);
    let down = lerp(at(false, true), at(true, true), h);
    lerp(rest, down, p)
}

impl Button<'_> {
    fn metrics(&self, look: &Look) -> (f32, f32, Type) {
        let t = look.tokens();
        match self.size {
            Size::Small => (SMALL_H, t.space.sp8, Type::Small),
            Size::Medium => (look.size.control, t.space.sp12, Type::UiMedium),
            Size::Large => (look.size.control_lg, t.space.sp16, Type::UiMedium),
        }
    }

    /// The width the button takes: its contents and padding (at least 72 in a dialog),
    /// before `full_width` widens it.
    pub fn width(&self, ui: &Ui) -> f32 {
        let look = look(ui);
        let t = look.tokens();
        let (_, pad, ty) = self.metrics(&look);
        let gap = t.space.sp6;
        let lead = if self.icon.is_some() || self.loading.is_some() {
            t.size.fixed.icon + gap
        } else {
            0.0
        };
        let keys_w = self
            .keys
            .as_ref()
            .map_or(0.0, |k| gap + keycaps_width(&look, ui, k));
        let chevron_w = if self.menu { gap + CHEVRON } else { 0.0 };
        let label_w = look.text_width(ui.ctx(), &self.label, ty);
        let natural = pad + lead + label_w + keys_w + chevron_w + pad;
        if self.dialog {
            natural.max(DIALOG_MIN_W)
        } else {
            natural
        }
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let (h, pad, ty) = self.metrics(&look);
        let gap = t.space.sp6;
        let icon = t.size.fixed.icon;
        let loading = self.loading == Some(true);
        let enabled = self.enabled && ui.is_enabled() && !loading;
        // The leading slot: the icon, or room for the spinner of a button that can load.
        let lead = if self.icon.is_some() || self.loading.is_some() {
            icon + gap
        } else {
            0.0
        };
        let keys_w = self
            .keys
            .as_ref()
            .map_or(0.0, |k| gap + keycaps_width(&look, ui, k));
        let chevron_w = if self.menu { gap + CHEVRON } else { 0.0 };
        let label_w = look.text_width(ui.ctx(), &self.label, ty);
        let mut w = self.width(ui);
        if self.full_width {
            w = w.max(ui.available_width());
        }
        let mut sense = sense(enabled);
        if !self.focusable {
            sense -= Sense::FOCUSABLE;
        }
        let (rect, resp) = allocate(ui, vec2(w, h), sense, None);
        let st = state(ui, &resp, enabled, self.preview);
        // The hover layer fades in `micro_ms`; a press scales the surface to 0.97 (1.7 #1).
        let press = Motion::press(ui.ctx(), resp.id, st.hovered, st.pressed);
        let mut cut = false;
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.sm);
            let hc = look.palette.high_contrast;
            let mut paint = paint_between(self.variant, &c, hc, enabled, press);
            if loading {
                // Loading keeps the variant's fill; only the text gives way.
                paint = paint_of(self.variant, &c, hc, true, false, false);
                paint.text = c.text_muted;
            }
            let surface = press.rect(rect);
            p.rect_filled(surface, r, paint.fill);
            for l in paint.layers {
                p.rect_filled(surface, r, l);
            }
            if let Some(o) = paint.outline {
                p.rect_stroke(
                    surface,
                    r,
                    Stroke::new(t.stroke.hairline, o),
                    StrokeKind::Inside,
                );
            }
            // The content, centred in the button.
            let inner = w - 2.0 * pad;
            let content = (lead + label_w + keys_w + chevron_w).min(inner);
            let mut x = if self.left {
                rect.left() + pad
            } else {
                rect.left() + pad + (inner - content).max(0.0) / 2.0
            };
            let y = rect.center().y;
            if loading {
                icons::paint(
                    &p,
                    Glyph::Spinner,
                    pos2(x + icon / 2.0, y),
                    icon,
                    paint.text,
                );
                x += lead;
            } else if let Some(i) = self.icon {
                icons::paint(&p, i, pos2(x + icon / 2.0, y), icon, paint.text);
                x += lead;
            } else if self.loading.is_some() {
                // No icon: the spinner's slot is left as padding around the label.
                x += lead / 2.0;
            }
            let room = (rect.right() - pad - keys_w - chevron_w - x).max(0.0);
            let label = look.layout(
                ui.ctx(),
                self.label.as_ref(),
                ty,
                Color32::PLACEHOLDER,
                Fit::Truncate(room),
            );
            p.galley(text_pos(x, y, label.size().y), label.clone(), paint.text);
            cut = label.elided;
            x += label.size().x;
            if self.left {
                // The keycaps (and the chevron) sit at the right edge.
                x = x.max(rect.right() - pad - keys_w - chevron_w);
            }
            if let Some(keys) = &self.keys {
                let filled = self.enabled && ui.is_enabled();
                let on = match self.variant {
                    Variant::Primary | Variant::DangerSolid if filled => KeycapOn::Fill(paint.text),
                    _ => KeycapOn::Surface,
                };
                x += gap + paint_keycaps(ui, &p, &look, keys, x + gap, y, on);
            }
            if self.menu {
                let at = pos2(x + gap + CHEVRON / 2.0, y);
                icons::paint(&p, Icon::ChevronDown, at, CHEVRON, paint.text);
            }
            motion::focus_ring(&p, resp.id, rect, t.radius.sm, &look, st.ring);
        }
        let label = self.label.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
        ui.ctx().accesskit_node_builder(resp.id, |n| {
            if let Some(keys) = &self.keys {
                n.set_keyboard_shortcut(keys.text());
            }
            if self.menu {
                n.set_has_popup(HasPopup::Menu);
            }
            if loading {
                n.set_busy();
            }
        });
        if let Some(reason) = self.reason.as_deref().filter(|_| !enabled) {
            tooltip::show(&resp, reason, None);
        } else if let Some(tip) = &self.tooltip {
            tooltip::show(&resp, tip, self.keys.as_ref());
        } else if cut {
            // A cut label has a tooltip with the full text (ui-spec.md 5.1).
            tooltip::show(&resp, &self.label, self.keys.as_ref());
        }
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::Look;
    use low_view::theme;

    #[test]
    fn variants_follow_the_table_of_5_2() {
        let c = Look::new(&theme::low_dark()).colors();
        let p = paint_of(Variant::Secondary, &c, false, true, true, false);
        assert_eq!((p.fill, p.outline, p.layers[0]), (c.control, None, c.hover));
        let p = paint_of(Variant::Secondary, &c, false, true, false, false);
        assert_eq!((p.fill, p.outline, p.text), (c.control, None, c.text));
        let p = paint_of(Variant::Secondary, &c, true, true, false, false);
        assert_eq!(p.outline, Some(c.border_strong));
        let p = paint_of(Variant::Secondary, &c, false, false, false, false);
        assert_eq!(
            (p.fill, p.outline, p.text),
            (c.control.gamma_multiply(0.5), None, c.text_disabled)
        );
        let p = paint_of(Variant::Primary, &c, false, true, false, false);
        assert_eq!((p.fill, p.text), (c.primary, c.on_primary));
        let p = paint_of(Variant::Primary, &c, false, true, false, true);
        assert_ne!(p.fill, c.primary);
        let p = paint_of(Variant::Primary, &c, false, false, false, false);
        assert_eq!(
            (p.fill, p.outline, p.text),
            (c.surface, Some(c.border_subtle), c.text_disabled)
        );
        let p = paint_of(Variant::Danger, &c, false, true, true, false);
        assert_eq!((p.layers[0], p.text), (c.error_soft, c.error));
        let p = paint_of(Variant::DangerSolid, &c, false, true, false, false);
        assert_eq!((p.fill, p.text), (c.error, c.on_error));
        let p = paint_of(Variant::Ghost, &c, false, false, true, true);
        assert_eq!(
            (p.fill, p.outline, p.text),
            (Color32::TRANSPARENT, None, c.text_disabled)
        );
    }

    #[test]
    fn a_button_that_loads_keeps_its_width() {
        let look = Look::new(&theme::low_dark());
        let mut widths = Vec::new();
        let ctx = egui::Context::default();
        for loading in [false, true] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let r = ui.add(Button::new("Test").loading(loading));
                widths.push(r.rect.width());
            });
            out.textures_delta.clear();
        }
        assert_eq!(widths[0], widths[1]);
        assert_eq!(look.size.control, 28.0);
    }
}
