//! Toggles, checkboxes, radios and radio cards (ui-spec.md 5.7). A label follows at 8 in
//! `ui`; clicking it changes the control. Space changes a toggle or checkbox; in a radio
//! group the arrow keys move and select, and the group is one Tab stop.

use super::{Preview, allocate, focus_ring, painter, sense, state};
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Colors32, Fit, Look, Type, look};
use egui::{
    Color32, EventFilter, Key, Modifiers, Painter, Rect, Response, Role, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Widget, WidgetInfo, pos2, vec2,
};
use low_view::motion::{Settle, Spring};
use std::borrow::Cow;

/// A toggle is 32 x 18 with a 12 knob 2 from its edge (ui-spec.md 5.7).
pub(crate) const TOGGLE: [f32; 2] = [32.0, 18.0];
const KNOB: f32 = 12.0;
/// Checkboxes and radios are 16; a radio's dot is 10.
pub(crate) const BOX: f32 = 16.0;
const DOT: f32 = 10.0;
/// Between the parts of a radio card (ui-spec.md 5.7 gives 10, off the spacing grid).
const CARD_GAP: f32 = 10.0;

/// The size of a control with its label: at least the smallest pointer target high.
fn row_size(look: &Look, ui: &Ui, control_w: f32, label: &str) -> (f32, f32) {
    let t = look.tokens();
    let label_w = if label.is_empty() {
        0.0
    } else {
        t.space.sp8 + look.text_width(ui.ctx(), label, Type::Ui)
    };
    (control_w + label_w, t.size.fixed.hit_min)
}

fn paint_label(ui: &Ui, p: &Painter, look: &Look, x: f32, y: f32, label: &str, enabled: bool) {
    if label.is_empty() {
        return;
    }
    let c = look.colors();
    let ink = if enabled { c.text } else { c.text_disabled };
    let g = look.layout(ui.ctx(), label, Type::Ui, ink, Fit::Extend);
    p.galley(super::text_pos(x, y, g.size().y), g, ink);
}

/// A toggle (a switch) over a bool.
pub struct Toggle<'a> {
    on: &'a mut bool,
    label: Cow<'a, str>,
    enabled: bool,
    preview: Option<Preview>,
}

impl<'a> Toggle<'a> {
    pub fn new(on: &'a mut bool, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            on,
            label: label.into(),
            enabled: true,
            preview: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

/// Where a toggle's knob is, 0 (off) to 1 (on), sliding on `snappy` (1.7 #3).
pub(crate) fn knob_at(ui: &Ui, id: egui::Id, on: bool) -> f32 {
    Motion::spring(
        ui.ctx(),
        id.with("low-knob"),
        f32::from(u8::from(on)),
        Spring::snappy(),
        Settle::UNIT,
    )
}

/// A toggle's track and knob in `rect` (32 x 18), the knob `at` of the way from off (0) to on (1); the track's
/// fill follows it.
pub(crate) fn paint_toggle_at(
    p: &Painter,
    look: &Look,
    rect: Rect,
    at: f32,
    enabled: bool,
    hovered: bool,
) {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(TOGGLE[1] / 2.0);
    let inset = t.space.sp2;
    let (fill, outline, knob) = if !enabled {
        (Color32::TRANSPARENT, c.border_subtle, c.text_disabled)
    } else {
        let lit = if hovered { c.accent_hover } else { c.accent };
        let rest = if hovered { c.text } else { c.text_muted };
        let k = at.clamp(0.0, 1.0);
        (
            motion::mix(Color32::TRANSPARENT, lit, k),
            motion::mix(c.border_strong, lit, k),
            motion::mix(rest, c.on_accent, k),
        )
    };
    p.rect(
        rect,
        r,
        fill,
        Stroke::new(t.stroke.hairline, outline),
        StrokeKind::Inside,
    );
    let (off_x, on_x) = (
        rect.left() + inset + KNOB / 2.0,
        rect.right() - inset - KNOB / 2.0,
    );
    let x = off_x + (on_x - off_x) * at;
    p.circle_filled(pos2(x, rect.center().y), KNOB / 2.0, knob);
}

impl Widget for Toggle<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let enabled = self.enabled && ui.is_enabled();
        let (w, h) = row_size(&look, ui, TOGGLE[0], &self.label);
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        if resp.clicked() && enabled {
            *self.on = !*self.on;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let track = Rect::from_min_size(
                pos2(rect.left(), rect.center().y - TOGGLE[1] / 2.0),
                vec2(TOGGLE[0], TOGGLE[1]),
            );
            let at = knob_at(ui, resp.id, *self.on);
            paint_toggle_at(&p, &look, track, at, enabled, st.hovered);
            paint_label(
                ui,
                &p,
                &look,
                track.right() + t.space.sp8,
                rect.center().y,
                &self.label,
                enabled,
            );
            motion::focus_ring(&p, resp.id, track, TOGGLE[1] / 2.0, &look, st.ring);
        }
        let (on, label) = (*self.on, self.label.to_string());
        resp.widget_info(|| WidgetInfo::selected(Role::Switch, enabled, on, &label));
        resp
    }
}

/// A checkbox over a bool; `mixed` shows the `dash` glyph.
pub struct Checkbox<'a> {
    on: &'a mut bool,
    label: Cow<'a, str>,
    mixed: bool,
    enabled: bool,
    preview: Option<Preview>,
}

impl<'a> Checkbox<'a> {
    pub fn new(on: &'a mut bool, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            on,
            label: label.into(),
            mixed: false,
            enabled: true,
            preview: None,
        }
    }

    /// Neither on nor off (some of a group): the `dash` glyph.
    pub fn mixed(mut self, mixed: bool) -> Self {
        self.mixed = mixed;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

pub(crate) fn paint_box(
    p: &Painter,
    look: &Look,
    rect: Rect,
    on: bool,
    mixed: bool,
    enabled: bool,
    hovered: bool,
) {
    let t = look.tokens();
    let c = look.colors();
    let r = theme::corner(t.radius.xs);
    let filled = (on || mixed) && enabled;
    let outline = if !enabled {
        c.border_subtle
    } else if filled {
        c.accent
    } else if hovered {
        c.text_muted
    } else {
        c.border_strong
    };
    let fill = if filled {
        c.accent
    } else {
        Color32::TRANSPARENT
    };
    p.rect(
        rect,
        r,
        fill,
        Stroke::new(t.stroke.hairline, outline),
        StrokeKind::Inside,
    );
    let mark = if enabled {
        c.on_accent
    } else {
        c.text_disabled
    };
    let g = t.size.fixed.status_glyph;
    if mixed {
        icons::paint(p, Glyph::Dash, rect.center(), g, mark);
    } else if on {
        icons::paint(p, Glyph::Check, rect.center(), g, mark);
    }
}

impl Widget for Checkbox<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let enabled = self.enabled && ui.is_enabled();
        let (w, h) = row_size(&look, ui, BOX, &self.label);
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        if resp.clicked() && enabled {
            *self.on = !*self.on;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let b = Rect::from_center_size(
                pos2(rect.left() + BOX / 2.0, rect.center().y),
                vec2(BOX, BOX),
            );
            paint_box(&p, &look, b, *self.on, self.mixed, enabled, st.hovered);
            paint_label(
                ui,
                &p,
                &look,
                b.right() + t.space.sp8,
                rect.center().y,
                &self.label,
                enabled,
            );
            if st.ring {
                focus_ring(&p, b, t.radius.xs, &look);
            }
        }
        let (on, mixed, label) = (*self.on, self.mixed, self.label.to_string());
        resp.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::CheckBox, enabled, &label);
            info.selected = (!mixed).then_some(on);
            info
        });
        resp
    }
}

pub(crate) fn paint_radio(
    p: &Painter,
    c: &Colors32,
    center: egui::Pos2,
    on: bool,
    enabled: bool,
    hovered: bool,
) {
    let outline = if !enabled {
        c.border_subtle
    } else if on {
        c.accent
    } else if hovered {
        c.text_muted
    } else {
        c.border_strong
    };
    p.circle_stroke(center, BOX / 2.0 - 0.5, Stroke::new(1.0, outline));
    if on {
        let dot = if enabled { c.accent } else { c.text_disabled };
        p.circle_filled(center, DOT / 2.0, dot);
    }
}

/// One radio button: clicked to choose it. Usually inside a [`RadioGroup`].
pub struct Radio<'a> {
    on: bool,
    label: Cow<'a, str>,
    enabled: bool,
    preview: Option<Preview>,
}

impl<'a> Radio<'a> {
    pub fn new(on: bool, label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            on,
            label: label.into(),
            enabled: true,
            preview: None,
        }
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for Radio<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let enabled = self.enabled && ui.is_enabled();
        let (w, h) = row_size(&look, ui, BOX, &self.label);
        let (rect, resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let center = pos2(rect.left() + BOX / 2.0, rect.center().y);
            paint_radio(&p, &look.colors(), center, self.on, enabled, st.hovered);
            paint_label(
                ui,
                &p,
                &look,
                rect.left() + BOX + t.space.sp8,
                rect.center().y,
                &self.label,
                enabled,
            );
            if st.ring {
                focus_ring(
                    &p,
                    Rect::from_center_size(center, vec2(BOX, BOX)),
                    BOX / 2.0,
                    &look,
                );
            }
        }
        let (on, label) = (self.on, self.label.to_string());
        resp.widget_info(|| WidgetInfo::selected(Role::RadioButton, enabled, on, &label));
        resp
    }
}

/// The arrow keys of a radio group with focus: the option they move to, if any.
fn arrow_choice(ui: &Ui, resp: &Response, value: usize, enabled: &[bool]) -> Option<usize> {
    if !resp.has_focus() {
        return None;
    }
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            resp.id,
            EventFilter {
                horizontal_arrows: true,
                vertical_arrows: true,
                ..Default::default()
            },
        )
    });
    let (back, fwd) = ui.input_mut(|i| {
        let back = i.consume_key(Modifiers::NONE, Key::ArrowUp)
            | i.consume_key(Modifiers::NONE, Key::ArrowLeft);
        let fwd = i.consume_key(Modifiers::NONE, Key::ArrowDown)
            | i.consume_key(Modifiers::NONE, Key::ArrowRight);
        (back, fwd)
    });
    if !(back || fwd) {
        return None;
    }
    ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    let n = enabled.len();
    let mut i = value.min(n.saturating_sub(1));
    for _ in 0..n {
        i = if fwd { (i + 1) % n } else { (i + n - 1) % n };
        if enabled[i] {
            return Some(i);
        }
    }
    None
}

/// A group of radios over `value`: one Tab stop, arrows move and select.
pub struct RadioGroup<'a> {
    name: Cow<'a, str>,
    value: &'a mut usize,
    options: Vec<(Cow<'a, str>, bool)>,
    preview: Option<Preview>,
}

impl<'a> RadioGroup<'a> {
    pub fn new<S: Into<Cow<'a, str>>>(
        name: impl Into<Cow<'a, str>>,
        value: &'a mut usize,
        options: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            name: name.into(),
            value,
            options: options.into_iter().map(|o| (o.into(), true)).collect(),
            preview: None,
        }
    }

    /// An option that cannot be chosen now.
    pub fn disable(mut self, index: usize) -> Self {
        if let Some(o) = self.options.get_mut(index) {
            o.1 = false;
        }
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for RadioGroup<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = ui.is_enabled() && self.options.iter().any(|o| o.1);
        let rows: Vec<(f32, f32)> = self
            .options
            .iter()
            .map(|(label, _)| row_size(&look, ui, BOX, label))
            .collect();
        let w = rows.iter().map(|r| r.0).fold(0.0, f32::max);
        let gap = t.space.sp4;
        let h = rows.iter().map(|r| r.1).sum::<f32>() + gap * (rows.len() as f32 - 1.0).max(0.0);
        let (rect, mut resp) = allocate(ui, vec2(w, h), sense(enabled), None);
        let flags: Vec<bool> = self.options.iter().map(|o| o.1 && enabled).collect();
        if let Some(i) = arrow_choice(ui, &resp, *self.value, &flags) {
            *self.value = i;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, self.preview);
        let child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .accessibility_parent(resp.id),
        );
        let mut y = rect.top();
        for (i, ((label, on), (rw, rh))) in self.options.iter().zip(&rows).enumerate() {
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(*rw, *rh));
            let live = *on && enabled;
            let rr = child.interact(
                r,
                resp.id.with(i),
                if live { Sense::CLICK } else { Sense::hover() },
            );
            if rr.clicked() && live && *self.value != i {
                *self.value = i;
                resp.mark_changed();
            }
            let selected = *self.value == i;
            if ui.is_rect_visible(r) {
                let p = painter(ui);
                let center = pos2(r.left() + BOX / 2.0, r.center().y);
                paint_radio(&p, &c, center, selected, live, rr.hovered() && live);
                paint_label(
                    ui,
                    &p,
                    &look,
                    r.left() + BOX + t.space.sp8,
                    r.center().y,
                    label,
                    live,
                );
                if selected && st.ring {
                    focus_ring(
                        &p,
                        Rect::from_center_size(center, vec2(BOX, BOX)),
                        BOX / 2.0,
                        &look,
                    );
                }
            }
            let label = label.to_string();
            rr.widget_info(|| WidgetInfo::selected(Role::RadioButton, live, selected, &label));
            y += rh + gap;
        }
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, &name));
        resp
    }
}

/// A radio card: a choice with an explanation (ui-spec.md 5.7). Cards in a group behave as a
/// radio group: one Tab stop, arrows move and select.
pub struct RadioCard<'a> {
    pub icon: Option<Icon>,
    pub title: Cow<'a, str>,
    pub description: Cow<'a, str>,
    pub enabled: bool,
}

impl<'a> RadioCard<'a> {
    pub fn new(title: impl Into<Cow<'a, str>>, description: impl Into<Cow<'a, str>>) -> Self {
        Self {
            icon: None,
            title: title.into(),
            description: description.into(),
            enabled: true,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// A group of cards over `value`, stacked, each as wide as the group.
    pub fn group(
        name: impl Into<Cow<'a, str>>,
        value: &'a mut usize,
        cards: Vec<RadioCard<'a>>,
    ) -> RadioCards<'a> {
        RadioCards {
            name: name.into(),
            value,
            cards,
            preview: None,
        }
    }
}

/// A group of radio cards.
pub struct RadioCards<'a> {
    name: Cow<'a, str>,
    value: &'a mut usize,
    cards: Vec<RadioCard<'a>>,
    preview: Option<Preview>,
}

impl RadioCards<'_> {
    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }
}

impl Widget for RadioCards<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let w = ui.available_width();
        let pad = t.space.sp12;
        let gap = CARD_GAP;
        let icon = t.size.fixed.icon;
        let title_line = look.line(Type::UiStrong);
        let small_line = look.line(Type::Small);
        let text_x = pad + icon + gap;
        let text_w = (w - text_x - gap - BOX - pad).max(0.0);
        let layouts: Vec<_> = self
            .cards
            .iter()
            .map(|card| {
                let d = look.layout(
                    ui.ctx(),
                    card.description.as_ref(),
                    Type::Small,
                    c.text_muted,
                    Fit::Wrap(text_w),
                );
                let h = 2.0 * pad + title_line + t.space.sp2 + d.size().y.max(small_line);
                (d, h)
            })
            .collect();
        let between = t.space.sp8;
        let total = layouts.iter().map(|l| l.1).sum::<f32>()
            + between * (layouts.len() as f32 - 1.0).max(0.0);
        let enabled = ui.is_enabled() && self.cards.iter().any(|c| c.enabled);
        let (rect, mut resp) = allocate(ui, vec2(w, total), sense(enabled), None);
        let flags: Vec<bool> = self.cards.iter().map(|c| c.enabled && enabled).collect();
        if let Some(i) = arrow_choice(ui, &resp, *self.value, &flags) {
            *self.value = i;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, self.preview);
        let child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .accessibility_parent(resp.id),
        );
        let mut y = rect.top();
        for (i, (card, (desc, h))) in self.cards.iter().zip(layouts).enumerate() {
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(w, h));
            let live = card.enabled && enabled;
            let cr = child.interact(
                r,
                resp.id.with(i),
                if live { Sense::CLICK } else { Sense::hover() },
            );
            if cr.clicked() && live && *self.value != i {
                *self.value = i;
                resp.mark_changed();
            }
            let selected = *self.value == i;
            if ui.is_rect_visible(r) {
                let p = painter(ui);
                let radius = theme::corner(t.radius.md);
                p.rect_filled(r, radius, c.surface);
                let outline = if selected {
                    p.rect_filled(r, radius, c.accent_soft);
                    c.accent
                } else if cr.hovered() && live {
                    c.border_strong
                } else {
                    c.border
                };
                p.rect_stroke(
                    r,
                    radius,
                    Stroke::new(t.stroke.hairline, outline),
                    StrokeKind::Inside,
                );
                let top = r.top() + pad;
                let ink = if live { c.text_strong } else { c.text_disabled };
                if let Some(ic) = card.icon {
                    let at = pos2(r.left() + pad + icon / 2.0, top + title_line / 2.0);
                    icons::paint(
                        &p,
                        ic,
                        at,
                        icon,
                        if live { c.text } else { c.text_disabled },
                    );
                }
                let g = look.layout(
                    ui.ctx(),
                    card.title.as_ref(),
                    Type::UiStrong,
                    ink,
                    Fit::Truncate(text_w),
                );
                p.galley(pos2(r.left() + text_x, top), g, ink);
                p.galley(
                    pos2(r.left() + text_x, top + title_line + t.space.sp2),
                    desc,
                    c.text_muted,
                );
                let rc = pos2(r.right() - pad - BOX / 2.0, top + title_line / 2.0);
                paint_radio(&p, &c, rc, selected, live, cr.hovered() && live);
                if selected && st.ring {
                    focus_ring(&p, r, t.radius.md, &look);
                }
            }
            let (title, desc_text) = (card.title.to_string(), card.description.to_string());
            cr.widget_info(|| WidgetInfo::selected(Role::RadioButton, live, selected, &title));
            ui.ctx()
                .accesskit_node_builder(cr.id, |n| n.set_description(desc_text));
            y += h + between;
        }
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, &name));
        resp
    }
}
