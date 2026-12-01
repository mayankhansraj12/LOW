//! The segmented control (ui-spec.md 5.4): two to four choices of which one is on, e.g. the
//! Rich | Terminal switch. One Tab stop; Left and Right move the selection and apply it at
//! once, Home and End go to the ends. Assistive technology sees a radio group.

use super::{Preview, allocate, painter, sense, state};
use crate::ui::icons::{self, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Type, look};
use egui::{
    Color32, EventFilter, Key, Modifiers, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Widget, WidgetInfo, pos2, vec2,
};
use low_view::motion::{Settle, Spring};
use std::borrow::Cow;

/// One choice of a segmented control.
#[derive(Clone, Debug, PartialEq)]
pub struct Segment<'a> {
    pub label: Cow<'a, str>,
    pub icon: Option<Icon>,
    /// A count after the label, in `micro` (the model manager's views).
    pub count: Option<usize>,
    pub enabled: bool,
}

impl<'a> Segment<'a> {
    pub fn new(label: impl Into<Cow<'a, str>>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            count: None,
            enabled: true,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn count(mut self, n: usize) -> Self {
        self.count = Some(n);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

impl<'a> From<&(&'a str, Icon)> for Segment<'a> {
    fn from(s: &(&'a str, Icon)) -> Self {
        Segment::new(s.0).icon(s.1)
    }
}

impl<'a> From<(&'a str, Icon)> for Segment<'a> {
    fn from(s: (&'a str, Icon)) -> Self {
        Segment::new(s.0).icon(s.1)
    }
}

impl<'a> From<&'a str> for Segment<'a> {
    fn from(s: &'a str) -> Self {
        Segment::new(s)
    }
}

impl<'a> From<&&'a str> for Segment<'a> {
    fn from(s: &&'a str) -> Self {
        Segment::new(*s)
    }
}

/// A segmented control over `value`, the index of the selected segment.
pub struct Segmented<'a> {
    name: Cow<'a, str>,
    value: &'a mut usize,
    segments: Vec<Segment<'a>>,
    enabled: bool,
    preview: Option<Preview>,
    /// Segments with an icon show it alone, their label in a tooltip and to assistive
    /// technology (a compact header, ui-spec.md 4.5).
    icons_only: bool,
}

impl<'a> Segmented<'a> {
    /// `Segmented::new(names::VIEW, &mut view, &[("Rich", Icon::Chat), ("Terminal",
    /// Icon::Terminal)])`.
    pub fn new<S: Into<Segment<'a>>>(
        name: impl Into<Cow<'a, str>>,
        value: &'a mut usize,
        segments: impl IntoIterator<Item = S>,
    ) -> Self {
        Self {
            name: name.into(),
            value,
            segments: segments.into_iter().map(Into::into).collect(),
            enabled: true,
            preview: None,
            icons_only: false,
        }
    }

    /// Show the icons of segments that have one, without their labels.
    pub fn icons_only(mut self, on: bool) -> Self {
        self.icons_only = on;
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

/// The next enabled segment from `from` in a direction, or `from` when there is none.
fn step(segments: &[Segment<'_>], from: usize, forward: bool) -> usize {
    let n = segments.len();
    let mut i = from;
    for _ in 0..n {
        i = if forward {
            if i + 1 >= n {
                return from;
            }
            i + 1
        } else {
            if i == 0 {
                return from;
            }
            i - 1
        };
        if segments[i].enabled {
            return i;
        }
    }
    from
}

impl Widget for Segmented<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let enabled = self.enabled && ui.is_enabled();
        let border = t.stroke.hairline;
        let pad = t.space.sp2;
        let gap = t.space.sp2;
        let h = look.size.control;
        let seg_h = h - 2.0 * (border + pad);
        let icon = t.size.fixed.icon_sm;
        let inner_gap = t.space.sp6;
        // Measure.
        let widths: Vec<f32> = self
            .segments
            .iter()
            .map(|s| {
                if self.icons_only && s.icon.is_some() {
                    return 2.0 * t.space.sp6 + icon;
                }
                let mut w = 2.0 * t.space.sp8 + look.text_width(ui.ctx(), &s.label, Type::Small);
                if s.icon.is_some() {
                    w += icon + inner_gap;
                }
                if let Some(n) = s.count {
                    w += inner_gap + look.numbers_width(ui.ctx(), &n.to_string(), Type::Micro);
                }
                w
            })
            .collect();
        let n = widths.len() as f32;
        let total = 2.0 * (border + pad) + widths.iter().sum::<f32>() + gap * (n - 1.0).max(0.0);
        let (rect, mut resp) = allocate(ui, vec2(total, h), sense(enabled), None);
        let st = state(ui, &resp, enabled, self.preview);
        let before = *self.value;

        // Keys: one Tab stop, arrows inside.
        if resp.has_focus() && enabled {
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
            let cur = (*self.value).min(self.segments.len().saturating_sub(1));
            if left {
                *self.value = step(&self.segments, cur, false);
            }
            if right {
                *self.value = step(&self.segments, cur, true);
            }
            if home && let Some(i) = self.segments.iter().position(|s| s.enabled) {
                *self.value = i;
            }
            if end && let Some(i) = self.segments.iter().rposition(|s| s.enabled) {
                *self.value = i;
            }
        }

        // Segments, nested under the group in the accessibility tree. The group's node is
        // made first, so they nest under it also in a disabled `Ui`.
        let name = self.name.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, &name));
        let child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .accessibility_parent(resp.id),
        );
        let mut x = rect.left() + border + pad;
        let y = rect.top() + border + pad;
        let mut seg_rects = Vec::with_capacity(widths.len());
        for (i, (seg, w)) in self.segments.iter().zip(&widths).enumerate() {
            let r = Rect::from_min_size(pos2(x, y), vec2(*w, seg_h));
            let seg_on = seg.enabled && enabled;
            let sense = if seg_on { Sense::CLICK } else { Sense::hover() };
            let sr = child.interact(r, resp.id.with(i), sense);
            if sr.clicked() && seg_on {
                *self.value = i;
            }
            let label = seg.label.to_string();
            let selected = i == *self.value;
            sr.widget_info(|| WidgetInfo::selected(Role::RadioButton, seg_on, selected, &label));
            if self.icons_only && seg.icon.is_some() {
                super::tooltip::show(&sr, &seg.label, None);
            }
            seg_rects.push((r, sr.hovered() && seg_on));
            x += w + gap;
        }

        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            p.rect(
                rect,
                theme::corner(t.radius.sm),
                c.surface,
                Stroke::new(border, c.border_subtle),
                StrokeKind::Inside,
            );
            // The thumb slides to the selected segment on `snappy` (1.7 #3).
            if let Some((r, _)) = seg_rects.get(*self.value) {
                let ctx = ui.ctx();
                let (left, width) = (r.left() - rect.left(), r.width());
                let snappy = Spring::snappy();
                let x = Motion::spring(
                    ctx,
                    resp.id.with("low-thumb-x"),
                    left,
                    snappy,
                    Settle::POINTS,
                );
                let w = Motion::spring(
                    ctx,
                    resp.id.with("low-thumb-w"),
                    width,
                    snappy,
                    Settle::POINTS,
                );
                let thumb =
                    Rect::from_min_size(pos2(rect.left() + x, r.top()), vec2(w, r.height()));
                p.rect(
                    thumb,
                    theme::corner(t.radius.xs),
                    c.overlay,
                    Stroke::new(border, c.border),
                    StrokeKind::Inside,
                );
            }
            for (i, ((r, hovered), seg)) in seg_rects.iter().zip(&self.segments).enumerate() {
                let selected = i == *self.value;
                let ink = if !(seg.enabled && enabled) {
                    c.text_disabled
                } else if selected {
                    c.text_strong
                } else if *hovered {
                    c.text
                } else {
                    c.text_muted
                };
                let cy = r.center().y;
                if self.icons_only
                    && let Some(ic) = seg.icon
                {
                    icons::paint(&p, ic, pos2(r.center().x, cy), icon, ink);
                    continue;
                }
                let mut sx = r.left() + t.space.sp8;
                if let Some(ic) = seg.icon {
                    icons::paint(&p, ic, pos2(sx + icon / 2.0, cy), icon, ink);
                    sx += icon + inner_gap;
                }
                let g = look.layout(
                    ui.ctx(),
                    seg.label.as_ref(),
                    Type::Small,
                    Color32::PLACEHOLDER,
                    Fit::Extend,
                );
                p.galley(super::text_pos(sx, cy, g.size().y), g.clone(), ink);
                sx += g.size().x;
                if let Some(n) = seg.count {
                    let g = look.layout_numbers(
                        ui.ctx(),
                        n.to_string(),
                        Type::Micro,
                        c.text_muted,
                        Fit::Extend,
                    );
                    p.galley(
                        super::text_pos(sx + inner_gap, cy, g.size().y),
                        g,
                        c.text_muted,
                    );
                }
            }
            motion::focus_ring(&p, resp.id, rect, t.radius.sm, &look, st.ring);
        }
        if *self.value != before {
            resp.mark_changed();
        }
        resp.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, enabled, &name));
        resp
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_skip_disabled_segments_and_stop_at_the_ends() {
        let segs = vec![
            Segment::new("a"),
            Segment::new("b").enabled(false),
            Segment::new("c"),
        ];
        assert_eq!(step(&segs, 0, true), 2);
        assert_eq!(step(&segs, 2, true), 2);
        assert_eq!(step(&segs, 2, false), 0);
        assert_eq!(step(&segs, 0, false), 0);
    }
}
