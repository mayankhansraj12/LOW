//! Reasoning rows (ui-spec.md 5.19, level 4 of 5.20): a disclosure row `tool_row` high,
//! the `thought` icon and a label in `small`, both in `quiet`, then a chevron that turns as
//! the disclosure's does. The label reads "Thinking · 96 words" while it streams (the count
//! changes at most 4 times a second), then one line, "Thought 14 s" when the duration is
//! known, else "Thought · 96 words". Open, the text is below in `small` 12 / 16, upright,
//! `quiet`, behind a 2 pt `border_subtle` line, 14 from it; while it streams, only its last
//! 8 lines. The reasoning recedes by size and tone, never by a blur. "Show reasoning"
//! (Ctrl+T) decides whether rows start open.

use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::disclosure::paint_chevron;
use crate::ui::widgets::{focus_ring_inside, state};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Context, Galley, Id, Key, Label, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use std::sync::Arc;

/// The icon and the chevron are 12 (the mockup's size; 5.14 gives the chevron's).
const MARK: f32 = 12.0;
/// The body's line: 2 pt at 5 from the left, the text 14 after it; it starts 4 into the row.
const LINE_X: f32 = 5.0;
const LINE_W: f32 = 2.0;
const TEXT_GAP: f32 = 14.0;
const BODY_PULL: f32 = 4.0;

/// The word count of a streaming row changes at most this often (ui-spec.md 5.19).
pub const WORDS_EVERY_S: f64 = 0.25;

/// A reasoning row laid out.
pub struct ReasoningLayout {
    pub open: bool,
    /// The text, and how much of its top is scrolled away (only the last 8 lines of a
    /// streaming row show).
    pub body: Option<(Arc<Galley>, f32)>,
    pub height: f32,
}

fn text_x() -> f32 {
    LINE_X + LINE_W + TEXT_GAP
}

/// Lay out a reasoning row for a column `width` wide.
pub fn layout(
    ctx: &Context,
    look: &Look,
    text: &str,
    streaming: bool,
    open: bool,
    width: f32,
) -> ReasoningLayout {
    let row = look.size.tool_row;
    if !open {
        return ReasoningLayout {
            open,
            body: None,
            height: row,
        };
    }
    let c = look.colors();
    let f = look.format(Type::Small, c.quiet);
    let line = look.line(Type::Small);
    let mut job = LayoutJob::single_section(text.trim().to_string(), f);
    job.wrap = TextWrapping::wrap_at_width((width - text_x()).max(1.0));
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    let live = look.tokens().limits.reasoning_live_lines;
    let full = galley.size().y;
    let shown = if streaming {
        full.min(live as f32 * line)
    } else {
        full
    };
    ReasoningLayout {
        open,
        body: Some((galley, full - shown)),
        height: row - BODY_PULL + shown,
    }
}

/// The row's label: "Thinking · 96 words" while streaming, then "Thought 14 s" when
/// `secs` is known, else "Thought · 96 words".
pub fn label(streaming: bool, words: usize, secs: Option<f64>) -> String {
    let words = low_view::format::count(words as u64);
    let unit = if words == "1" { "word" } else { "words" };
    match (streaming, secs) {
        (true, _) => format!("Thinking · {words} {unit}"),
        (false, Some(s)) => format!("Thought {}", low_view::format::estimate(s)),
        (false, None) => format!("Thought · {words} {unit}"),
    }
}

/// Draw a reasoning row in `rect`. `words` is the count its value states. Returns whether
/// it was opened or closed.
pub fn paint(
    ui: &mut Ui,
    rect: Rect,
    l: &ReasoningLayout,
    text: &str,
    words: usize,
    id: Id,
) -> bool {
    let look = theme::look(ui);
    let t = look.tokens();
    let c = look.colors();
    let row = Rect::from_min_size(rect.min, vec2(rect.width(), look.size.tool_row));
    // The hover layer reaches 6 beyond the column, as on tool rows.
    let hit = row.expand2(vec2(t.space.sp6, 0.0));
    let resp = ui.interact(hit, id.with("row"), Sense::click());
    let st = state(ui, &resp, true, None);
    let p = ui.painter().clone();
    let r = theme::corner(t.radius.sm);
    if st.hovered {
        p.rect_filled(hit, r, c.hover);
    }
    if st.pressed {
        p.rect_filled(hit, r, c.pressed);
    }
    let y = row.center().y;
    let mut x = row.left();
    // Quiet until looked at: hover lifts the row to `text_muted`.
    let ink = if st.hovered || st.focused {
        c.text_muted
    } else {
        c.quiet
    };
    icons::paint(&p, Icon::Thought, pos2(x + MARK / 2.0, y), MARK, ink);
    x += MARK + t.space.sp8;
    let g = look.layout(
        ui.ctx(),
        text,
        Type::Small,
        ink,
        Fit::Truncate(row.right() - x - MARK - t.space.sp8),
    );
    p.galley(pos2(x, y - g.size().y / 2.0), g.clone(), ink);
    x += g.size().x + t.space.sp8;
    let turn = Motion::tween(
        ui.ctx(),
        id.with("low-chevron"),
        f32::from(u8::from(l.open)),
        t.motion.fast_ms,
        low_view::motion::Curve::in_out(),
    );
    paint_chevron(&p, pos2(x + MARK / 2.0, y), MARK, ink, turn);
    if st.ring {
        focus_ring_inside(&p, hit, t.radius.sm, &look);
    }
    let open = l.open;
    let value = format!(
        "{} {}",
        low_view::format::count(words as u64),
        if words == 1 { "word" } else { "words" }
    );
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Button, true, names::REASONING);
        info.current_text_value = Some(value.clone());
        info
    });
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_expanded(open));
    if let Some((galley, hidden)) = &l.body {
        let top = row.bottom() - BODY_PULL;
        let body = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), rect.bottom()));
        p.rect_filled(
            Rect::from_min_size(pos2(body.left() + LINE_X, top), vec2(LINE_W, body.height())),
            0.0,
            c.border_subtle,
        );
        let at = pos2(body.left() + text_x(), top - hidden);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(at, galley.size()))
                .id_salt(id.with("text")),
        );
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        child.add(Label::new(galley.clone()).selectable(true));
    }
    let keys =
        resp.has_focus() && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
    resp.clicked() || keys
}

#[cfg(test)]
mod tests {
    use super::label;

    #[test]
    fn the_label_follows_the_row_through_its_life() {
        assert_eq!(label(true, 96, None), "Thinking · 96 words");
        assert_eq!(label(true, 1, None), "Thinking · 1 word");
        assert_eq!(label(false, 96, Some(14.2)), "Thought 14 s");
        assert_eq!(label(false, 96, None), "Thought · 96 words");
        assert_eq!(label(false, 1240, None), "Thought · 1,240 words");
    }
}
