//! Icon buttons (ui-spec.md 5.3): a square of `control` (small: 24), radius `r.sm`, an
//! icon 16 (small: 14) in `text_muted`. Always a tooltip with its name and shortcut.

use super::chip::Keys;
use super::{Preview, allocate, focus_ring, painter, sense, state, tooltip};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, look};
use egui::accesskit::HasPopup;
use egui::{Color32, Response, Role, Ui, Widget, WidgetInfo, vec2};
use std::borrow::Cow;

/// The side of a small icon button, in both densities.
pub(crate) const SMALL: f32 = 24.0;

/// An icon button. It has no label, so its name is required.
pub struct IconButton<'a> {
    icon: Icon,
    name: Cow<'a, str>,
    small: bool,
    toggled: Option<bool>,
    keys: Option<Keys>,
    enabled: bool,
    reason: Option<Cow<'a, str>>,
    menu: bool,
    focusable: bool,
    id: Option<egui::Id>,
    tip: Option<Cow<'a, str>>,
    preview: Option<Preview>,
}

impl<'a> IconButton<'a> {
    pub fn new(icon: Icon, name: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon,
            name: name.into(),
            small: false,
            toggled: None,
            keys: None,
            enabled: true,
            reason: None,
            menu: false,
            focusable: true,
            id: None,
            tip: None,
            preview: None,
        }
    }

    /// A tooltip other than its name ("Add files, mentions and commands").
    pub fn tooltip(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.tip = Some(text.into());
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    /// A toggle (the sidebar and inspector buttons): the `selected` layer while on, and the
    /// pressed state reported to assistive technology.
    pub fn toggled(mut self, on: bool) -> Self {
        self.toggled = Some(on);
        self
    }

    /// The shortcut shown in its tooltip.
    pub fn shortcut(mut self, keys: impl Into<Keys>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Disabled, with the reason in its tooltip.
    pub fn disabled(mut self, reason: impl Into<Cow<'a, str>>) -> Self {
        self.enabled = false;
        self.reason = Some(reason.into());
        self
    }

    /// It opens a menu (see [`super::Menu`]): a button with a menu for assistive technology.
    pub fn menu(mut self) -> Self {
        self.menu = true;
        self
    }

    /// An id of its own, e.g. to find whether its menu is open.
    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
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

impl Widget for IconButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = self.enabled && ui.is_enabled();
        let side = if self.small { SMALL } else { look.size.control };
        let icon = if self.small {
            t.size.fixed.icon_sm
        } else {
            t.size.fixed.icon
        };
        let mut sense = sense(enabled);
        if !self.focusable {
            sense -= egui::Sense::FOCUSABLE;
        }
        let (rect, resp) = allocate(ui, vec2(side, side), sense, self.id);
        let st = state(ui, &resp, enabled, self.preview);
        let on = self.toggled == Some(true);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.sm);
            let fill = if !enabled {
                Color32::TRANSPARENT
            } else if st.pressed || on {
                c.selected
            } else if st.hovered {
                c.hover
            } else {
                Color32::TRANSPARENT
            };
            p.rect_filled(rect, r, fill);
            let ink = if !enabled {
                c.text_disabled
            } else if st.hovered || st.pressed || on {
                c.text
            } else {
                c.text_muted
            };
            icons::paint(&p, self.icon, rect.center(), icon, ink);
            if st.ring {
                focus_ring(&p, rect, t.radius.sm, &look);
            }
        }
        let name = self.name.to_string();
        let toggled = self.toggled;
        resp.widget_info(|| match toggled {
            Some(on) => WidgetInfo::selected(Role::Button, enabled, on, &name),
            None => WidgetInfo::labeled(Role::Button, enabled, &name),
        });
        if self.keys.is_some() || self.menu {
            ui.ctx().accesskit_node_builder(resp.id, |n| {
                if let Some(keys) = &self.keys {
                    n.set_keyboard_shortcut(keys.text());
                }
                if self.menu {
                    n.set_has_popup(HasPopup::Menu);
                }
            });
        }
        match self.reason.as_deref().filter(|_| !enabled) {
            Some(reason) => tooltip::show(&resp, reason, None),
            None => tooltip::show(
                &resp,
                self.tip.as_deref().unwrap_or(&self.name),
                self.keys.as_ref(),
            ),
        }
        resp
    }
}
