//! Queued messages (ui-spec.md 5.17): a message sent during a turn waits in the engine, and
//! until the engine takes it, it is listed above the plan strip. Each is a row 28 high with
//! radius `r.md` and a 1 pt dashed `border` outline: the `clock` glyph in `text_muted`, the
//! message's first line, and "Queued" in `small` `text_muted` at the right. Three rows at
//! most, then "2 more queued". A row's small soft "Send now" steers the running turn with
//! the message (`Op::Steer { queued: Some(id) }`: the engine takes it out of the queue and
//! appends it after the current step's tool results), and its small `close` button takes
//! it back (`Op::Unqueue`, 11.4 D9). The row goes when the message appears in the
//! transcript.

use crate::OpSink;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::icon_button::SMALL;
use crate::ui::widgets::{Button, IconButton, painter};
use egui::{
    Painter, Pos2, Rect, Role, Sense, Shape, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{Op, QueuedMessage};

/// A queued row is 28 high (ui-spec.md 5.17; not a token).
pub const ROW_H: f32 = 28.0;
/// At most this many rows; the rest are counted.
pub const MAX_ROWS: usize = 3;
/// The name of a row's button that takes the message back. The specification gives the
/// button (11.4 D9) but not its name.
pub const TAKE_BACK: &str = crate::ui::a11y::names::TAKE_BACK;
/// A row's button that steers the running turn with it (`queued.send_now`).
pub const SEND_NOW: &str = low_view::format::SEND_NOW;

/// The operation "Send now" sends for a queued message: the engine takes it out of the
/// queue and steers with it in one step.
pub fn send_now(q: &QueuedMessage) -> Op {
    Op::Steer {
        text: q.text.clone(),
        queued: Some(q.id),
    }
}

/// The first line of a message, as its row shows it.
pub fn first_line(text: &str) -> &str {
    text.trim().lines().next().unwrap_or("").trim()
}

/// "2 more queued", for the messages beyond the rows shown.
pub fn more(queued: &[QueuedMessage]) -> Option<String> {
    let n = queued.len().saturating_sub(MAX_ROWS);
    (n > 0).then(|| format!("{n} more queued"))
}

/// Draw the queued messages, oldest first; a row's buttons send `Op::Steer` and
/// `Op::Unqueue`.
pub fn queued(ui: &mut Ui, queued: &[QueuedMessage], sink: &dyn OpSink) {
    if queued.is_empty() {
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let pad = t.space.sp8;
    for q in queued.iter().take(MAX_ROWS) {
        let (rect, resp) = ui.allocate_exact_size(vec2(w, ROW_H), Sense::hover());
        let p = painter(ui);
        dashed_rect(
            &p,
            rect.shrink(t.stroke.hairline / 2.0),
            t.radius.md,
            Stroke::new(t.stroke.hairline, c.border),
        );
        let y = rect.center().y;
        let glyph = t.size.fixed.status_glyph;
        let mut x = rect.left() + pad;
        icons::paint(
            &p,
            Glyph::Clock,
            pos2(x + glyph / 2.0, y),
            glyph,
            c.text_muted,
        );
        x += glyph + t.space.sp8;
        let button = SMALL;
        let close_x = rect.right() - t.space.sp2 - button;
        let now = Button::new(SEND_NOW).small();
        let now_w = now.width(ui);
        let now_x = close_x - t.space.sp4 - now_w;
        let tag = look.layout(ui.ctx(), "Queued", Type::Small, c.text_muted, Fit::Extend);
        let tag_x = now_x - t.space.sp8 - tag.size().x;
        p.galley(pos2(tag_x, y - tag.size().y / 2.0), tag, c.text_muted);
        let text = first_line(&q.text);
        let g = look.layout(
            ui.ctx(),
            text,
            Type::Small,
            c.text,
            Fit::Truncate((tag_x - t.space.sp8 - x).max(0.0)),
        );
        p.galley(pos2(x, y - g.size().y / 2.0), g, c.text);
        // "Send now" before "Take back", in reading order.
        let r = Rect::from_min_size(pos2(now_x, y - button / 2.0), vec2(now_w, button));
        let mut child = ui.new_child(UiBuilder::new().max_rect(r));
        let now = child.add(now);
        let first = text.to_string();
        ui.ctx()
            .accesskit_node_builder(now.id, |n| n.set_value(first));
        if now.clicked() {
            sink.send(send_now(q));
        }
        let r = Rect::from_min_size(pos2(close_x, y - button / 2.0), vec2(button, button));
        let mut child = ui.new_child(UiBuilder::new().max_rect(r));
        if child
            .add(IconButton::new(Icon::Close, TAKE_BACK).small())
            .clicked()
        {
            sink.send(Op::Unqueue { id: q.id });
        }
        let label = format!("Queued: {text}");
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &label));
        ui.add_space(t.space.sp4);
    }
    if let Some(more) = more(queued) {
        let line = look.line(Type::Small);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, line), Sense::hover());
        let g = look.layout(
            ui.ctx(),
            more.as_str(),
            Type::Small,
            c.text_muted,
            Fit::Extend,
        );
        ui.painter()
            .galley(pos2(rect.left() + pad, rect.top()), g, c.text_muted);
        resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, &more));
        ui.add_space(t.space.sp4);
    }
}

/// A dashed outline of a rounded rect (queued rows, the composer while files are dragged
/// over it).
pub fn dashed_rect(p: &Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let pts = rounded_outline(rect, radius);
    let dash = 4.0 * stroke.width;
    let gap = 3.0 * stroke.width;
    p.extend(Shape::dashed_line(&pts, stroke, dash, gap));
}

/// The points around a rounded rect, closed.
fn rounded_outline(rect: Rect, radius: f32) -> Vec<Pos2> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (pos2(rect.right() - r, rect.top() + r), -FRAC_PI_2),
        (pos2(rect.right() - r, rect.bottom() - r), 0.0),
        (pos2(rect.left() + r, rect.bottom() - r), FRAC_PI_2),
        (pos2(rect.left() + r, rect.top() + r), PI),
    ];
    const STEPS: usize = 6;
    let mut pts = vec![pos2(rect.left() + r, rect.top())];
    for (center, from) in corners {
        for i in 0..=STEPS {
            let a = from + FRAC_PI_2 * i as f32 / STEPS as f32;
            pts.push(center + vec2(a.cos(), a.sin()) * r);
        }
    }
    pts.push(pos2(rect.left() + r, rect.top()));
    pts
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::QueueId;

    #[test]
    fn rows_show_the_first_line_and_count_the_rest() {
        let q = |id, text: &str| QueuedMessage {
            id: QueueId(id),
            text: text.into(),
        };
        assert_eq!(
            first_line("  then run the tests\nand commit"),
            "then run the tests"
        );
        let three = [q(1, "a"), q(2, "b"), q(3, "c")];
        assert_eq!(more(&three), None);
        let five = [q(1, "a"), q(2, "b"), q(3, "c"), q(4, "d"), q(5, "e")];
        assert_eq!(more(&five).as_deref(), Some("2 more queued"));
        assert_eq!(
            send_now(&q(4, "also run clippy")),
            Op::Steer {
                text: "also run clippy".into(),
                queued: Some(QueueId(4)),
            }
        );
        let pts = rounded_outline(Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 28.0)), 8.0);
        assert_eq!(pts.first(), pts.last(), "closed");
    }
}
