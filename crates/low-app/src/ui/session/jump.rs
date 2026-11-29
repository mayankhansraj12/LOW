//! The "Jump to latest" pill (ui-spec.md 5.25): it appears when the transcript is not at
//! its end (7.6). 28 high, padding 0 12 0 8, radius `r.pill`, `overlay` with a 1 pt
//! `border` and the `overlay` shadow; the `arrow_down` icon at 14, the situation's glyph,
//! and a label in `small` at weight 500. It is centred in the chat area, 12 above the dock.
//! A click, or Enter on it, scrolls to the end and follows again; so does the "Jump to
//! latest" key (End), which the transcript handles.
//!
//! It arrives rising 8 pt, fading in and scaling from 0.96 on `snappy`, and leaves by
//! fading out in `fast_ms` (1.7 #9); a pill on its way out is only a picture, which
//! nothing can click or read.

use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Colors32, Elevation, Fit, Type, look};
use crate::ui::widgets::{focus_ring, state};
use egui::{Color32, Id, Key, Pos2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use low_view::motion::{Curve, Settle, Spring};

/// What the pill says (ui-spec.md 5.25).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill {
    /// The user scrolled up.
    Latest,
    /// New content arrived since: a `dot` in `accent` before the label.
    NewContent,
    /// An approval waits below: `diamond_filled` in `warning`.
    Approval,
    /// A question waits below: `diamond_dot` in `warning`.
    Question,
}

impl Pill {
    /// The label, which is also its accessible name.
    pub fn label(self) -> &'static str {
        match self {
            Pill::Latest | Pill::NewContent => names::JUMP_TO_LATEST,
            Pill::Approval => names::APPROVAL_NEEDED,
            Pill::Question => names::QUESTION_WAITING,
        }
    }

    fn glyph(self, c: &Colors32) -> Option<(Glyph, Color32)> {
        match self {
            Pill::Latest => None,
            Pill::NewContent => Some((Glyph::Dot, c.accent)),
            Pill::Approval => Some((Glyph::DiamondFilled, c.warning)),
            Pill::Question => Some((Glyph::DiamondDot, c.warning)),
        }
    }
}

const HEIGHT: f32 = 28.0;
const PAD_LEFT: f32 = 8.0;
const PAD_RIGHT: f32 = 12.0;
const GAP: f32 = 6.0;
/// How far above the dock the pill floats.
pub const ABOVE_DOCK: f32 = 12.0;

/// Draw the pill centred on `area`'s width, 12 above its bottom, while `pill` is `Some`,
/// and the last one on its way out after. Returns whether it was used (clicked, or Enter
/// while it had focus).
pub fn show(ui: &mut Ui, area: Rect, pill: Option<Pill>, id: Id) -> bool {
    let ctx = ui.ctx().clone();
    let m = &low_view::Tokens::get().motion;
    let last_id = id.with("low-last");
    let shown = pill.is_some();
    let Some(kind) = pill.or_else(|| ctx.data(|d| d.get_temp::<Pill>(last_id))) else {
        return false;
    };
    let rise = Motion::spring_from(
        &ctx,
        id.with("low-rise"),
        Some(0.0),
        f32::from(u8::from(shown)),
        Spring::snappy(),
        Settle::UNIT,
    );
    let out = Motion::tween_from(
        &ctx,
        id.with("low-out"),
        Some(0.0),
        f32::from(u8::from(shown)),
        if shown { 0 } else { m.fast_ms },
        Curve::exit(),
    );
    if shown {
        ctx.data_mut(|d| d.insert_temp(last_id, kind));
    } else if out <= 0.0 {
        ctx.data_mut(|d| d.remove::<Pill>(last_id));
        return false;
    }
    let (alpha, lift, scale) = if shown {
        let k = rise.clamp(0.0, 1.0);
        (
            k,
            (1.0 - rise) * m.pill_rise,
            m.pill_scale + (1.0 - m.pill_scale) * rise,
        )
    } else {
        (out, 0.0, 1.0)
    };
    paint(ui, area, kind, id, shown, alpha, lift, scale)
}

#[expect(clippy::too_many_arguments)]
fn paint(
    ui: &mut Ui,
    area: Rect,
    pill: Pill,
    id: Id,
    live: bool,
    alpha: f32,
    lift: f32,
    scale: f32,
) -> bool {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let label = look.layout(ui.ctx(), pill.label(), Type::Small, c.text, Fit::Extend);
    let icon = t.size.fixed.icon_sm;
    let glyph = pill.glyph(&c);
    let glyph_w = if glyph.is_some() {
        t.size.fixed.status_glyph + GAP
    } else {
        0.0
    };
    let w = PAD_LEFT + icon + GAP + glyph_w + label.size().x + PAD_RIGHT;
    let rest = Rect::from_min_size(
        pos2(
            (area.center().x - w / 2.0).round(),
            area.bottom() - ABOVE_DOCK - HEIGHT,
        ),
        vec2(w, HEIGHT),
    );
    let rect = Rect::from_center_size(rest.center() + vec2(0.0, lift), rest.size() * scale);
    let sense = if live { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rest, id, sense);
    let st = state(ui, &resp, live, None);
    let mut p = ui.painter().clone();
    p.set_opacity(p.opacity() * alpha);
    let p = &p;
    let radius = theme::corner(t.radius.pill);
    p.add(look.shadow(Elevation::Overlay).as_shape(rect, radius));
    p.rect(
        rect,
        radius,
        c.overlay,
        look.floating_stroke(),
        StrokeKind::Inside,
    );
    if st.hovered {
        p.rect_filled(rect, radius, c.hover);
    }
    if st.pressed {
        p.rect_filled(rect, radius, c.pressed);
    }
    let y = rect.center().y;
    let mut x = rect.left() + PAD_LEFT;
    icons::paint(p, Icon::ArrowDown, pos2(x + icon / 2.0, y), icon, c.text);
    x += icon + GAP;
    if let Some((g, color)) = glyph {
        let s = t.size.fixed.status_glyph;
        icons::paint(p, g, pos2(x + s / 2.0, y), s, color);
        x += s + GAP;
    }
    p.galley(Pos2::new(x, y - label.size().y / 2.0), label, c.text);
    if st.ring {
        focus_ring(p, rect, HEIGHT / 2.0, &look);
    }
    if !live {
        return false;
    }
    let name = pill.label();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let enter = resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    resp.clicked() || enter
}
