//! The disclosure (ui-spec.md 5.14): a row that opens to show more below it, with a chevron
//! at 12 that turns 90° between `chevron_right` (closed) and `chevron_down` (open) over
//! `fast_ms`. The contents reveal by height and opacity over `base_ms` on `enter`, and
//! close in `fast_ms` on `exit` (1.7 #4); in the reduced tier both happen at once. Enter or
//! Space toggles; Right opens, Left closes.

use super::{Preview, allocate, focus_ring_inside, painter, sense, state, text_pos};
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use egui::{
    Color32, EventFilter, Key, Modifiers, Painter, Pos2, Rect, Response, Role, Sense, Stroke, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use low_view::motion::Curve;
use std::borrow::Cow;
use std::f32::consts::FRAC_PI_2;

/// The chevron of a disclosure row.
const CHEVRON: f32 = 12.0;

/// The chevron turned `turn` of the way from right (0) to down (1): `chevron_right`'s path
/// on the 16 grid, rotated about its centre. At rest it is the icon itself.
pub(crate) fn paint_chevron(p: &Painter, center: Pos2, size: f32, color: Color32, turn: f32) {
    if turn <= 0.0 {
        return icons::paint(p, Icon::ChevronRight, center, size, color);
    }
    if turn >= 1.0 {
        return icons::paint(p, Icon::ChevronDown, center, size, color);
    }
    let (sin, cos) = (turn * FRAC_PI_2).sin_cos();
    let k = size / 16.0;
    let pts = [(-2.0, -4.5), (2.5, 0.0), (-2.0, 4.5)].map(|(x, y): (f32, f32)| {
        pos2(
            center.x + (x * cos - y * sin) * k,
            center.y + (x * sin + y * cos) * k,
        )
    });
    p.line(pts.to_vec(), Stroke::new(1.5 * k, color));
}

/// A disclosure row over `open`, with its contents.
pub struct Disclosure<'a> {
    label: Cow<'a, str>,
    open: &'a mut bool,
    icon: Option<Icon>,
    detail: Option<Cow<'a, str>>,
    after: bool,
    tool_row: bool,
    preview: Option<Preview>,
}

impl<'a> Disclosure<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>, open: &'a mut bool) -> Self {
        Self {
            label: label.into(),
            open,
            icon: None,
            detail: None,
            after: false,
            tool_row: false,
            preview: None,
        }
    }

    /// An icon 16 before the label (the reasoning row's `thought`).
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Details after the label, in `small` `text_muted`.
    pub fn detail(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.detail = Some(text.into());
        self
    }

    /// The chevron after the label instead of before it (the reasoning row).
    pub fn chevron_after(mut self) -> Self {
        self.after = true;
        self
    }

    /// `tool_row` high instead of `row` (reasoning and tool rows).
    pub fn tool_row(mut self) -> Self {
        self.tool_row = true;
        self
    }

    #[doc(hidden)]
    pub fn preview(mut self, preview: Preview) -> Self {
        self.preview = Some(preview);
        self
    }

    /// The row, then `contents` below it while open.
    pub fn show<R>(
        self,
        ui: &mut Ui,
        contents: impl FnOnce(&mut Ui) -> R,
    ) -> (Response, Option<R>) {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = ui.is_enabled();
        let h = if self.tool_row {
            look.size.tool_row
        } else {
            look.size.row
        };
        let (rect, mut resp) = allocate(ui, vec2(ui.available_width(), h), sense(enabled), None);
        let mut toggle = resp.clicked();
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
            let (right, left) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowRight),
                    i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                )
            });
            toggle |= (right && !*self.open) || (left && *self.open);
        }
        if toggle {
            *self.open = !*self.open;
            resp.mark_changed();
        }
        let st = state(ui, &resp, enabled, self.preview);
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let r = theme::corner(t.radius.sm);
            if st.hovered {
                p.rect_filled(rect, r, c.hover);
            }
            if st.pressed {
                p.rect_filled(rect, r, c.pressed);
            }
            let y = rect.center().y;
            let pad = t.space.sp8;
            let mut x = rect.left() + pad;
            let turn = Motion::tween(
                ui.ctx(),
                resp.id.with("low-chevron"),
                f32::from(u8::from(*self.open)),
                t.motion.fast_ms,
                Curve::in_out(),
            );
            if !self.after {
                paint_chevron(&p, pos2(x + CHEVRON / 2.0, y), CHEVRON, c.text_muted, turn);
                x += CHEVRON + t.space.sp4;
            }
            if let Some(i) = self.icon {
                let sz = t.size.fixed.icon;
                icons::paint(&p, i, pos2(x + sz / 2.0, y), sz, c.text);
                x += sz + t.space.sp8;
            }
            let g = look.layout(
                ui.ctx(),
                self.label.as_ref(),
                Type::Ui,
                Color32::PLACEHOLDER,
                Fit::Truncate((rect.right() - pad - x).max(0.0)),
            );
            p.galley(text_pos(x, y, g.size().y), g.clone(), c.text);
            x += g.size().x;
            if let Some(d) = &self.detail {
                let g = look.layout(
                    ui.ctx(),
                    d.as_ref(),
                    Type::Small,
                    c.text_muted,
                    Fit::Truncate((rect.right() - pad - x).max(0.0)),
                );
                p.galley(
                    text_pos(x + t.space.sp8, y, g.size().y),
                    g.clone(),
                    c.text_muted,
                );
                x += t.space.sp8 + g.size().x;
            }
            if self.after {
                paint_chevron(
                    &p,
                    pos2(x + t.space.sp8 + CHEVRON / 2.0, y),
                    CHEVRON,
                    c.text_muted,
                    turn,
                );
            }
            if st.ring {
                focus_ring_inside(&p, rect, t.radius.sm, &look);
            }
        }
        let (label, open) = (self.label.to_string(), *self.open);
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &label));
        ui.ctx()
            .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
        let open = *self.open;
        let (ms, curve) = if open {
            (t.motion.base_ms, Curve::enter())
        } else {
            (t.motion.fast_ms, Curve::exit())
        };
        let shown = Motion::tween(
            ui.ctx(),
            resp.id.with("low-reveal"),
            f32::from(u8::from(open)),
            ms,
            curve,
        );
        let full_id = resp.id.with("low-reveal-h");
        if open && shown >= 1.0 {
            let r = ui.scope(contents);
            let h = r.response.rect.height();
            ui.ctx().data_mut(|d| d.insert_temp(full_id, h));
            return (resp, Some(r.inner));
        }
        if shown <= 0.0 {
            return (resp, None);
        }
        // Opening or closing: the contents drawn whole in a child, clipped to the part
        // shown, and only that part's height taken from the layout.
        let top = ui.cursor().min;
        let w = ui.available_width();
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(top, vec2(w, f32::INFINITY)))
                .layout(*ui.layout()),
        );
        let full: f32 = ui.ctx().data(|d| d.get_temp(full_id)).unwrap_or(0.0);
        let clip = Rect::from_min_size(top, vec2(w, full * shown)).intersect(ui.clip_rect());
        child.set_clip_rect(clip);
        child.multiply_opacity(shown);
        let inner = contents(&mut child);
        let h = child.min_rect().height();
        ui.ctx().data_mut(|d| d.insert_temp(full_id, h));
        ui.allocate_exact_size(vec2(w, h * shown), Sense::hover());
        (resp, open.then_some(inner))
    }
}
