//! Tabs (ui-spec.md 5.12): a bar `tab_bar` high (the inspector's top band is `header` high
//! in the egui app), 12 at the sides and 16 between tabs, a `border_subtle` line at the
//! bottom. The selected tab's label is `text_strong` over a 2 pt `accent` line. The bar is
//! one Tab stop; Left and Right select the neighbouring tab at once, Home and End jump.

use super::chip::Badge;
use super::{Preview, allocate, focus_ring, painter, sense, state, tooltip};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{Fit, Type, look};
use egui::{
    Color32, EventFilter, Key, Modifiers, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder,
    Widget, WidgetInfo, pos2, vec2,
};
use std::borrow::Cow;

/// One tab.
pub struct Tab<'a> {
    pub label: Cow<'a, str>,
    pub icon: Option<Icon>,
    pub badge: Option<Badge>,
    /// The badge as a screen reader says it: "2 files", "3 of 5" (ui-spec.md 8.3).
    pub spoken: Option<Cow<'a, str>>,
    pub enabled: bool,
    /// A 6 pt `accent` dot 6 after the label (or the badge): something in the tab is live
    /// (the Agents tab, plan-parallel-agents 4.3).
    pub dot: bool,
}

impl<'a> Tab<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            badge: None,
            spoken: None,
            enabled: true,
            dot: false,
        }
    }

    /// The icon shown in place of the label in a narrow bar.
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// A badge 6 after the label ("2 files", "3 of 5").
    pub fn badge(mut self, badge: Badge) -> Self {
        self.badge = Some(badge);
        self
    }

    /// A badge and how it is said: "2 files" for `2`, "3 of 5" for `3/5`.
    pub fn badge_said(mut self, badge: Badge, spoken: impl Into<Cow<'a, str>>) -> Self {
        self.badge = Some(badge);
        self.spoken = Some(spoken.into());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The live dot, said as "live" when the tab has no badge of its own.
    pub fn dot(mut self, on: bool) -> Self {
        self.dot = on;
        if on && self.spoken.is_none() {
            self.spoken = Some(Cow::Borrowed(LIVE));
        }
        self
    }
}

/// The value of a tab with the live dot.
pub const LIVE: &str = "live";

impl<'a> From<&'a str> for Tab<'a> {
    fn from(s: &'a str) -> Self {
        Tab::new(s)
    }
}

impl<'a> From<&&'a str> for Tab<'a> {
    fn from(s: &&'a str) -> Self {
        Tab::new(*s)
    }
}

/// A tab bar over `value`, the index of the selected tab. It fills the width it is given.
pub struct Tabs<'a> {
    name: Cow<'a, str>,
    value: &'a mut usize,
    tabs: Vec<Tab<'a>>,
    band: bool,
    icons_only: bool,
    /// Icons only as well when the labels with their badges do not fit the width.
    fit: bool,
    preview: Option<Preview>,
    /// The tab bar's own id, for focusing it from outside (F6).
    id: Option<egui::Id>,
}

impl<'a> Tabs<'a> {
    pub fn new<T: Into<Tab<'a>>>(
        name: impl Into<Cow<'a, str>>,
        value: &'a mut usize,
        tabs: impl IntoIterator<Item = T>,
    ) -> Self {
        Self {
            name: name.into(),
            value,
            tabs: tabs.into_iter().map(Into::into).collect(),
            band: false,
            icons_only: false,
            fit: false,
            preview: None,
            id: None,
        }
    }

    /// Give the tab bar an id of its own, which F6 can move the focus to.
    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

    /// The top band of the inspector: `header` high, beside the header.
    pub fn header_band(mut self) -> Self {
        self.band = true;
        self
    }

    /// Icons only, each with its label as tooltip and name (an inspector narrower than 340).
    pub fn icons_only(mut self, on: bool) -> Self {
        self.icons_only = on;
        self
    }

    /// Show icons only, too, when the labels with their badges and dots do not fit the
    /// bar (the inspector's five tabs at a larger text size, plan-parallel-agents 4.3).
    pub fn icons_when_cramped(mut self) -> Self {
        self.fit = true;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The panel of the selected tab: a tab panel for assistive technology, named by it.
    pub fn panel<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
        ui.scope_builder(
            UiBuilder::new()
                .accessibility_role(Role::TabPanel)
                .accessibility_label(label),
            add,
        )
        .inner
    }
}

fn neighbour(tabs: &[Tab<'_>], from: usize, forward: bool) -> usize {
    let mut i = from;
    loop {
        i = match (forward, i) {
            (true, i) if i + 1 < tabs.len() => i + 1,
            (false, i) if i > 0 => i - 1,
            _ => return from,
        };
        if tabs[i].enabled {
            return i;
        }
    }
}

impl Widget for Tabs<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let h = if self.band {
            look.size.header
        } else {
            look.size.tab_bar
        };
        let side = t.space.sp12;
        let between = t.space.sp16;
        let badge_gap = t.space.sp6;
        let icon = t.size.fixed.icon;
        let dot = t.space.sp6;
        let labelled: Vec<f32> = self
            .tabs
            .iter()
            .map(|tab| {
                let mut w = look.text_width(ui.ctx(), &tab.label, Type::UiMedium);
                if let Some(b) = &tab.badge {
                    w += badge_gap + b.size(&look, ui).x;
                }
                if tab.dot {
                    w += badge_gap + dot;
                }
                w
            })
            .collect();
        let span = |widths: &[f32]| {
            2.0 * side + widths.iter().sum::<f32>() + between * (widths.len() as f32 - 1.0).max(0.0)
        };
        let icons_only = self.icons_only || (self.fit && span(&labelled) > ui.available_width());
        let widths: Vec<f32> = if icons_only {
            vec![t.size.fixed.hit_min.max(icon); self.tabs.len()]
        } else {
            labelled
        };
        let natural = span(&widths);
        let w = natural.max(ui.available_width());
        let any_enabled = ui.is_enabled() && self.tabs.iter().any(|t| t.enabled);
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(any_enabled), self.id);
        let st = state(ui, &resp, any_enabled, self.preview);
        let before = *self.value;
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    },
                )
            });
            let (left, right, home, end) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                    i.consume_key(Modifiers::NONE, Key::Home),
                    i.consume_key(Modifiers::NONE, Key::End),
                )
            });
            if left || right {
                ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
            }
            let cur = (*self.value).min(self.tabs.len().saturating_sub(1));
            if left {
                *self.value = neighbour(&self.tabs, cur, false);
            }
            if right {
                *self.value = neighbour(&self.tabs, cur, true);
            }
            if home && let Some(i) = self.tabs.iter().position(|t| t.enabled) {
                *self.value = i;
            }
            if end && let Some(i) = self.tabs.iter().rposition(|t| t.enabled) {
                *self.value = i;
            }
        }
        let child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .accessibility_parent(resp.id),
        );
        let mut x = rect.left() + side;
        let mut placed = Vec::with_capacity(self.tabs.len());
        for (i, (tab, tw)) in self.tabs.iter().zip(&widths).enumerate() {
            let r = Rect::from_min_size(pos2(x, rect.top()), vec2(*tw, h));
            let on = tab.enabled && ui.is_enabled();
            let tr = child.interact(
                r,
                resp.id.with(i),
                if on { Sense::CLICK } else { Sense::hover() },
            );
            if tr.clicked() && on {
                *self.value = i;
            }
            let label = tab.label.to_string();
            let selected = i == *self.value;
            let spoken = tab.spoken.as_ref().map(|s| s.to_string());
            tr.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::Tab, on, &label);
                info.current_text_value = spoken.clone();
                info
            });
            ui.ctx()
                .accesskit_node_builder(tr.id, |n| n.set_selected(selected));
            if icons_only {
                tooltip::show(&tr, &tab.label, None);
            }
            placed.push((r, tr.hovered() && on));
            x += tw + between;
        }
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let line_y = rect.bottom() - t.stroke.hairline / 2.0;
            p.hline(
                rect.x_range(),
                line_y,
                Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            for (i, ((r, hovered), tab)) in placed.iter().zip(&self.tabs).enumerate() {
                let selected = i == *self.value;
                let ink = if !(tab.enabled && ui.is_enabled()) {
                    c.text_disabled
                } else if selected {
                    c.text_strong
                } else if *hovered {
                    c.text
                } else {
                    c.text_muted
                };
                let cy = r.center().y;
                let mut content =
                    Rect::from_center_size(r.center(), vec2(r.width(), look.line(Type::UiMedium)));
                if icons_only {
                    if let Some(ic) = tab.icon {
                        icons::paint(&p, ic, r.center(), icon, ink);
                    }
                    content = Rect::from_center_size(r.center(), vec2(icon, icon));
                    if tab.dot {
                        let at = r.center() + vec2(icon / 2.0, -icon / 2.0);
                        p.circle_filled(at, dot / 2.0, c.accent);
                    }
                } else {
                    let g = look.layout(
                        ui.ctx(),
                        tab.label.as_ref(),
                        Type::UiMedium,
                        Color32::PLACEHOLDER,
                        Fit::Extend,
                    );
                    let gx = r.left();
                    p.galley(super::text_pos(gx, cy, g.size().y), g.clone(), ink);
                    if let Some(b) = &tab.badge {
                        let bs = b.size(&look, ui);
                        let br = Rect::from_min_size(
                            pos2(gx + g.size().x + badge_gap, cy - bs.y / 2.0),
                            bs,
                        );
                        b.paint(&look, ui, &p, br);
                    }
                    if tab.dot {
                        let mut x = gx + g.size().x + badge_gap;
                        if let Some(b) = &tab.badge {
                            x += b.size(&look, ui).x + badge_gap;
                        }
                        p.circle_filled(pos2(x + dot / 2.0, cy), dot / 2.0, c.accent);
                    }
                }
                if selected {
                    let underline = Rect::from_min_max(
                        pos2(r.left(), rect.bottom() - t.stroke.focus),
                        pos2(r.right(), rect.bottom()),
                    );
                    p.rect_filled(underline, 0.0, c.accent);
                }
                if selected && st.ring {
                    focus_ring(&p, content, t.radius.xs, &look);
                }
            }
        }
        if *self.value != before {
            resp.mark_changed();
        }
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::TabList, any_enabled, &name));
        resp
    }
}
