//! Toasts (ui-spec.md 5.15): something happened elsewhere and the user may want to act.
//! 360 wide, padding 10 10 10 12, radius `r.lg`, `overlay` with a `border` outline and the
//! overlay shadow: an icon 16, a title in `ui_strong` over at most three lines of `small`
//! `text_muted`, at most one small ghost button and a small `close` button. They stack at
//! the bottom right, 16 from the edges, 8 apart, newest lowest, and never take keyboard
//! focus. How long one stays is the model's business (`AppModel.toasts`).
//!
//! Motion (plan-frontier 1.7 #15): a new toast slides in `toast_slide` from the right and
//! fades in over `base_ms`; when the stack reflows (one above it went, or a new one pushed
//! it up) it moves to its new place on the `smooth` spring. Both stop once there.

use super::button::Button;
use super::icon_button::IconButton;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{Elevation, Fit, Type, look};
use egui::{
    Align, Align2, Area, Context, Id, Layout, Margin, Order, Response, Role, Sense, Ui, UiBuilder,
    Widget, WidgetInfo, emath::TSTransform, layers::ShapeIdx, pos2, vec2,
};
use low_view::motion::{Curve, Settle, Spring};
use std::borrow::Cow;
use std::hash::{Hash, Hasher};

/// What a toast tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToastKind {
    /// `info` in `text_muted`.
    #[default]
    Info,
    /// `check` in `success`.
    Success,
    /// `alert` in `warning`.
    Warning,
    /// `error` in `error`; it stays until closed.
    Error,
}

/// The padding of a toast (ui-spec.md 5.15 gives 10 10 10 12, off the spacing grid).
const PAD: f32 = 10.0;

/// One toast.
pub struct Toast<'a> {
    kind: ToastKind,
    title: Cow<'a, str>,
    text: Option<Cow<'a, str>>,
    action: Option<(Cow<'a, str>, &'a mut bool)>,
    close: Option<&'a mut bool>,
}

impl<'a> Toast<'a> {
    pub fn new(kind: ToastKind, title: impl Into<Cow<'a, str>>) -> Self {
        Self {
            kind,
            title: title.into(),
            text: None,
            action: None,
            close: None,
        }
    }

    /// At most three lines under the title.
    pub fn text(mut self, text: impl Into<Cow<'a, str>>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Its one action ("Undo", "Switch"); `clicked` is set by it.
    pub fn action(mut self, label: impl Into<Cow<'a, str>>, clicked: &'a mut bool) -> Self {
        self.action = Some((label.into(), clicked));
        self
    }

    /// The `close` button; `clicked` is set by it.
    pub fn close(mut self, clicked: &'a mut bool) -> Self {
        self.close = Some(clicked);
        self
    }

    /// The stack of toasts at the bottom right of the window: `add` draws them, oldest
    /// first, so the newest is lowest.
    pub fn stack(ctx: &Context, add: impl FnOnce(&mut Ui)) {
        let look = super::super::theme::look_of(ctx);
        let edge = look.tokens().space.sp16;
        Area::new(Id::unique("low-toasts"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-edge, -edge))
            .interactable(true)
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = look.tokens().space.sp8;
                add(ui);
            });
    }
}

impl Widget for Toast<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let width = t.layout.toast_w;
        let frame = look.floating_frame(
            Elevation::Overlay,
            t.radius.lg,
            Margin {
                left: t.space.sp12 as i8,
                right: PAD as i8,
                top: PAD as i8,
                bottom: PAD as i8,
            },
        );
        let inner_w = width - t.space.sp12 - PAD - 2.0 * t.stroke.hairline;
        let icon = t.size.fixed.icon;
        let close_w = super::icon_button::SMALL;
        let (glyph, tint) = match self.kind {
            ToastKind::Info => (Icon::Info, c.text_muted),
            ToastKind::Success => (Icon::Check, c.success),
            ToastKind::Warning => (Icon::Alert, c.warning),
            ToastKind::Error => (Icon::Error, c.error),
        };
        let gap = t.space.sp8;
        let action_w = self.action.as_ref().map_or(0.0, |(l, _)| {
            look.text_width(ui.ctx(), l, Type::Small) + 2.0 * t.space.sp8 + gap
        });
        let text_w = (inner_w - icon - gap - action_w - close_w - gap).max(0.0);
        let mut close_clicked = false;
        let mut action_clicked = false;
        // The toast's motion is kept by what it says: the stack has no ids of its own.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.kind as u8, self.title.as_ref(), self.text.as_deref()).hash(&mut h);
        let id = Id::unique(("low-toast", h.finish()));
        let ctx = ui.ctx().clone();
        let slide = t.motion.toast_slide;
        let dx = Motion::tween_from(
            &ctx,
            id.with("in"),
            Some(slide),
            0.0,
            t.motion.base_ms,
            Curve::enter(),
        );
        let opacity = if slide > 0.0 { 1.0 - dx / slide } else { 1.0 };
        let layer = ui.layer_id();
        let next =
            |ctx: &Context| ctx.graphics(|g| g.get(layer).map_or(ShapeIdx(0), |l| l.next_idx()));
        let start = next(&ctx);
        let resp = ui
            .scope(|ui| {
                ui.multiply_opacity(opacity);
                frame
                    .show(ui, |ui| {
                        ui.set_width(inner_w);
                        let title = look.layout(
                            ui.ctx(),
                            self.title.as_ref(),
                            Type::UiStrong,
                            c.text_strong,
                            Fit::Truncate(text_w),
                        );
                        let body = self.text.as_deref().map(|s| {
                            let mut job = egui::text::LayoutJob::single_section(
                                s.to_string(),
                                look.format(Type::Small, c.text_muted),
                            );
                            job.wrap = egui::text::TextWrapping {
                                max_width: text_w,
                                max_rows: t.limits.toast_lines,
                                ..Default::default()
                            };
                            ui.ctx().fonts_mut(|f| f.layout_job(job))
                        });
                        let h = title.size().y
                            + body.as_ref().map_or(0.0, |b| t.space.sp2 + b.size().y);
                        let h = h.max(close_w);
                        let (rect, _) = ui.allocate_exact_size(vec2(inner_w, h), Sense::hover());
                        let p = ui.painter();
                        let line = look.line(Type::UiStrong);
                        icons::paint(
                            p,
                            glyph,
                            pos2(rect.left() + icon / 2.0, rect.top() + line / 2.0),
                            icon,
                            tint,
                        );
                        let tx = rect.left() + icon + gap;
                        p.galley(pos2(tx, rect.top()), title.clone(), c.text_strong);
                        if let Some(b) = body {
                            p.galley(
                                pos2(tx, rect.top() + title.size().y + t.space.sp2),
                                b,
                                c.text_muted,
                            );
                        }
                        let close_r = egui::Rect::from_min_size(
                            pos2(rect.right() - close_w, rect.top()),
                            vec2(close_w, close_w),
                        );
                        let mut child = ui.new_child(UiBuilder::new().max_rect(close_r));
                        close_clicked = child
                            .add(IconButton::new(Icon::Close, "Close").small().unfocusable())
                            .clicked();
                        if let Some((label, _)) = &self.action {
                            let ar = egui::Rect::from_min_max(
                                pos2(close_r.left() - action_w, rect.top()),
                                pos2(close_r.left() - gap, rect.top() + close_w),
                            );
                            let mut child = ui.new_child(
                                UiBuilder::new()
                                    .max_rect(ar)
                                    .layout(Layout::right_to_left(Align::Min)),
                            );
                            action_clicked = child
                                .add(Button::new(label.clone()).small().ghost().unfocusable())
                                .clicked();
                        }
                    })
                    .response
            })
            .inner;
        let end = next(&ctx);
        let top = resp.rect.top();
        let shown = Motion::spring(&ctx, id.with("y"), top, Spring::smooth(), Settle::POINTS);
        let shift = vec2(dx, shown - top);
        if shift != egui::Vec2::ZERO {
            ctx.graphics_mut(|g| {
                g.entry(layer)
                    .transform_range(start, end, TSTransform::from_translation(shift))
            });
        }
        if close_clicked && let Some(c) = self.close {
            *c = true;
        }
        if action_clicked && let Some((_, a)) = self.action {
            *a = true;
        }
        let spoken = match &self.text {
            Some(text) => format!("{} {}", self.title, text),
            None => self.title.to_string(),
        };
        let role = match self.kind {
            ToastKind::Warning | ToastKind::Error => Role::Alert,
            _ => Role::Status,
        };
        resp.widget_info(|| WidgetInfo::labeled(role, true, &spoken));
        resp
    }
}
