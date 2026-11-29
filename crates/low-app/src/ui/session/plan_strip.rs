//! The plan strip (ui-spec.md 5.17): shown when the session has to-dos, 28 high, 12 in
//! from the composer's sides and attached to its top: a 1 pt `border_subtle` line on the
//! top and sides, radius `r.md` on the top corners, `background`, side padding 10.
//!
//! Left: the glyph and text of the step in progress, else of the first pending step, else
//! `check` and "All 5 steps done". Right: five small progress segments, "Plan · 3 of 5" and
//! `chevron_right` (plan-frontier 5.2). The whole strip is a button that opens the inspector
//! on Plan. A new step slides in from below over `base_ms`; the segments fill on `smooth`.

use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{focus_ring, painter, state};
use egui::epaint::{PathShape, PathStroke};
use egui::{Color32, Pos2, Rect, Response, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2};
use low_types::{Todo, TodoStatus};
use low_view::motion::{Curve, Settle, Spring};
use std::borrow::Cow;
use std::hash::{Hash, Hasher};

/// The strip is 28 high (ui-spec.md 5.17; not a token).
pub const HEIGHT: f32 = 28.0;
/// Its side padding (5.17 gives 10, off the spacing grid).
const PAD: f32 = 10.0;
/// The progress segments: five, each 10 x 3, 2 apart.
pub const SEGMENTS: usize = 5;
const SEGMENT_W: f32 = 10.0;
const SEGMENT_H: f32 = 3.0;
const SEGMENT_GAP: f32 = 2.0;
/// How far a new step rises as it comes in.
const RISE: f32 = 8.0;

/// How full each of the five segments is for `done` of `total` (0 to 1 each): the share
/// done spread over five.
pub fn segments(done: f32, total: usize) -> [f32; SEGMENTS] {
    let share = if total == 0 {
        0.0
    } else {
        (done / total as f32).clamp(0.0, 1.0)
    };
    std::array::from_fn(|i| (share * SEGMENTS as f32 - i as f32).clamp(0.0, 1.0))
}

/// What the strip says about a list of to-dos.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanSummary<'a> {
    /// The glyph before the text: in progress, pending, or `check` when all are done.
    pub glyph: Glyph,
    pub status: TodoStatus,
    /// The step in progress, else the first pending one, else "All 5 steps done".
    pub text: Cow<'a, str>,
    pub done: usize,
    pub total: usize,
}

impl PlanSummary<'_> {
    /// "Plan · 3 of 5".
    pub fn count(&self) -> String {
        format!("Plan · {} of {}", self.done, self.total)
    }

    /// The strip's accessible value: "3 of 5 done. Now: {step}".
    pub fn spoken(&self) -> String {
        if self.status == TodoStatus::Done {
            format!("{} of {} done.", self.done, self.total)
        } else {
            format!("{} of {} done. Now: {}", self.done, self.total, self.text)
        }
    }
}

/// The summary of a non-empty list of to-dos.
pub fn summary(todos: &[Todo]) -> Option<PlanSummary<'_>> {
    if todos.is_empty() {
        return None;
    }
    let done = todos
        .iter()
        .filter(|t| t.status == TodoStatus::Done)
        .count();
    let total = todos.len();
    let now = todos
        .iter()
        .find(|t| t.status == TodoStatus::InProgress)
        .or_else(|| todos.iter().find(|t| t.status == TodoStatus::Pending));
    Some(match now {
        Some(t) => PlanSummary {
            glyph: if t.status == TodoStatus::InProgress {
                Glyph::TodoProgress
            } else {
                Glyph::TodoPending
            },
            status: t.status,
            text: Cow::Borrowed(t.text.as_str()),
            done,
            total,
        },
        None => PlanSummary {
            glyph: Glyph::Check,
            status: TodoStatus::Done,
            text: Cow::Owned(format!("All {total} steps done")),
            done,
            total,
        },
    })
}

/// The colour of a to-do glyph (ui-spec.md 5.24).
fn glyph_color(look: &Look, status: TodoStatus) -> Color32 {
    let c = look.colors();
    match status {
        TodoStatus::Pending => c.text_muted,
        TodoStatus::InProgress => c.accent,
        TodoStatus::Done => c.success,
    }
}

/// Draw the strip as wide as the space it is given (the composer's, less 12 on each side);
/// `None` without to-dos. A click on it should open the inspector on Plan.
pub fn plan_strip(ui: &mut Ui, todos: &[Todo]) -> Option<Response> {
    let s = summary(todos)?;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEIGHT), Sense::click());
    let st = state(ui, &resp, true, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = t.radius.md;
        let corners = egui::CornerRadius {
            nw: r as u8,
            ne: r as u8,
            sw: 0,
            se: 0,
        };
        p.rect_filled(rect, corners, c.background);
        if st.hovered {
            p.rect_filled(rect, corners, c.hover);
        }
        if st.pressed {
            p.rect_filled(rect, corners, c.pressed);
        }
        // The line on the top and sides; the composer's own outline is its bottom.
        p.add(PathShape::line(
            top_and_sides(rect.shrink(t.stroke.hairline / 2.0), r),
            PathStroke::from(Stroke::new(t.stroke.hairline, c.border_subtle)),
        ));
        let y = rect.center().y;
        let glyph = t.size.fixed.status_glyph;
        let mut x = rect.left() + PAD;
        icons::paint(
            &p,
            s.glyph,
            pos2(x + glyph / 2.0, y),
            glyph,
            glyph_color(&look, s.status),
        );
        x += glyph + t.space.sp8;
        let chevron = t.size.fixed.icon_sm;
        let count =
            look.layout_numbers(ui.ctx(), s.count(), Type::Small, c.text_muted, Fit::Extend);
        let right = rect.right() - PAD;
        let ink = motion::mix(c.text_muted, c.text, if st.hovered { 1.0 } else { 0.0 });
        icons::paint(
            &p,
            Icon::ChevronRight,
            pos2(right - chevron / 2.0, y),
            chevron,
            ink,
        );
        let count_x = right - chevron - t.space.sp6 - count.size().x;
        p.galley(pos2(count_x, y - count.size().y / 2.0), count, c.text_muted);
        // The segments: the share done, with the step in progress as half a step.
        let half = if s.status == TodoStatus::InProgress {
            0.5
        } else {
            0.0
        };
        let shown = Motion::spring(
            ui.ctx(),
            resp.id.with("low-plan-share"),
            s.done as f32 + half,
            Spring::smooth(),
            Settle::UNIT,
        );
        let seg_w = SEGMENTS as f32 * SEGMENT_W + (SEGMENTS - 1) as f32 * SEGMENT_GAP;
        let seg_x = count_x - t.space.sp8 - seg_w;
        let room_for_segments = seg_x - x > 80.0;
        if room_for_segments {
            for (i, fill) in segments(shown, s.total).iter().enumerate() {
                let r = Rect::from_min_size(
                    pos2(
                        seg_x + i as f32 * (SEGMENT_W + SEGMENT_GAP),
                        y - SEGMENT_H / 2.0,
                    ),
                    vec2(SEGMENT_W, SEGMENT_H),
                );
                let radius = theme::corner(SEGMENT_H / 2.0);
                p.rect_filled(r, radius, c.border);
                if *fill > 0.0 {
                    let f = Rect::from_min_size(r.min, vec2(SEGMENT_W * fill, SEGMENT_H));
                    let tone = if s.status == TodoStatus::Done {
                        c.success
                    } else {
                        c.accent
                    };
                    p.rect_filled(f, radius, tone);
                }
            }
        }
        let end = if room_for_segments { seg_x } else { count_x };
        let room = (end - t.space.sp8 - x).max(0.0);
        let mut f = look.format(Type::Small, c.text);
        if look.weights {
            f.coords.clear();
            f.coords.push(b"wght", 500.0);
        }
        // A new step rises in from below as it fades in (base_ms, enter).
        let mut h = std::collections::hash_map::DefaultHasher::new();
        s.text.hash(&mut h);
        let arrive = Motion::tween_from(
            ui.ctx(),
            resp.id.with(("low-plan-step", h.finish())),
            Some(0.0),
            1.0,
            t.motion.base_ms,
            Curve::enter(),
        );
        let g = theme::layout_format(ui.ctx(), s.text.to_string(), f, Fit::Truncate(room));
        let dy = (1.0 - arrive) * RISE;
        let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
        clip.galley(
            pos2(x, y - g.size().y / 2.0 + dy),
            g,
            c.text.gamma_multiply(arrive),
        );
        if st.ring {
            focus_ring(&p, rect, r, &look);
        }
    }
    let value = s.spoken();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::PLAN.to_string()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    Some(resp)
}

/// The top and side edges of a rect with rounded top corners, as one open line.
fn top_and_sides(rect: Rect, radius: f32) -> Vec<Pos2> {
    let r = radius.min(rect.width() / 2.0).min(rect.height());
    let mut pts = vec![rect.left_bottom()];
    let arc = |center: Pos2, from: f32, to: f32, pts: &mut Vec<Pos2>| {
        const STEPS: usize = 6;
        for i in 0..=STEPS {
            let a = from + (to - from) * i as f32 / STEPS as f32;
            pts.push(center + vec2(a.cos(), a.sin()) * r);
        }
    };
    use std::f32::consts::{FRAC_PI_2, PI};
    arc(
        pos2(rect.left() + r, rect.top() + r),
        PI,
        PI + FRAC_PI_2,
        &mut pts,
    );
    arc(
        pos2(rect.right() - r, rect.top() + r),
        PI + FRAC_PI_2,
        2.0 * PI,
        &mut pts,
    );
    pts.push(rect.right_bottom());
    pts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(text: &str, status: TodoStatus) -> Todo {
        Todo::new(text, status)
    }

    #[test]
    fn the_strip_names_the_step_in_progress_else_the_next_else_all_done() {
        use TodoStatus::*;
        let list = [
            todo("Read the lexer", Done),
            todo("Fix peek", Done),
            todo("Run the tests", Done),
            todo("Update the parser test's expectation", InProgress),
            todo("Run them again", Pending),
        ];
        let s = summary(&list).unwrap();
        assert_eq!(
            (s.glyph, s.text.as_ref(), s.count()),
            (
                Glyph::TodoProgress,
                "Update the parser test's expectation",
                "Plan · 3 of 5".to_string()
            )
        );
        assert_eq!(
            s.spoken(),
            "3 of 5 done. Now: Update the parser test's expectation"
        );
        let pending = [todo("A", Done), todo("B", Pending), todo("C", Pending)];
        let s = summary(&pending).unwrap();
        assert_eq!((s.glyph, s.text.as_ref()), (Glyph::TodoPending, "B"));
        let done = [todo("A", Done), todo("B", Done)];
        let s = summary(&done).unwrap();
        assert_eq!(
            (s.glyph, s.text.as_ref(), s.spoken()),
            (Glyph::Check, "All 2 steps done", "2 of 2 done.".to_string())
        );
        assert!(summary(&[]).is_none());
    }

    #[test]
    fn the_segments_fill_with_the_share_done() {
        assert_eq!(segments(0.0, 5), [0.0; 5]);
        assert_eq!(segments(3.0, 5), [1.0, 1.0, 1.0, 0.0, 0.0]);
        assert_eq!(segments(3.5, 5), [1.0, 1.0, 1.0, 0.5, 0.0]);
        assert_eq!(segments(1.0, 2), [1.0, 1.0, 0.5, 0.0, 0.0]);
        assert_eq!(segments(10.0, 10), [1.0; 5]);
        assert_eq!(segments(1.0, 0), [0.0; 5]);
    }
}
