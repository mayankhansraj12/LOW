//! The plan shelf (ui-spec.md 5.17; plan-design-pass 2.3): shown when the session has
//! to-dos, the composer's top shelf. It is as wide as the composer, under the composer's
//! top corners, 28 high, with a hairline under it; the composer draws the shared surface
//! and the line, and this draws what is on the shelf, side padding 10.
//!
//! Left: the glyph of the step in progress (else of the first pending step, else `check`),
//! then "Step 4 of 5 · Update the parser test's expectation" ("All 5 steps done" once
//! done). Right: five small progress segments, the steps done in `ink` and the live one in
//! `accent`, and `chevron_right`. The whole shelf is a button that opens the inspector on
//! Plan. A new step slides in from below over `base_ms`; the segments fill on `smooth`.

use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Look, Type, look};
use crate::ui::widgets::{focus_ring, painter, state};
use egui::text::{LayoutJob, TextWrapping};
use egui::{Color32, Rect, Response, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use low_types::{Todo, TodoStatus};
use low_view::motion::{Curve, Settle, Spring};
use std::borrow::Cow;
use std::hash::{Hash, Hasher};

/// The shelf is 28 high (ui-spec.md 5.17; not a token).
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
    /// The step's place in the plan, from 1; `None` once all are done.
    pub position: Option<usize>,
}

impl PlanSummary<'_> {
    /// "Plan · 3 of 5".
    pub fn count(&self) -> String {
        format!("Plan · {} of {}", self.done, self.total)
    }

    /// Where the plan is, as the shelf says it: "Step 4 of 5" (plan-design-pass 2.3, one
    /// counting convention: position as "Step 4 of 5", progress as "3 done").
    pub fn place(&self) -> Option<String> {
        self.position.map(|n| format!("Step {n} of {}", self.total))
    }

    /// The shelf's words: "Step 4 of 5 · Update the parser test's expectation", or "All 5
    /// steps done".
    pub fn line(&self) -> String {
        match self.place() {
            Some(place) => format!("{place} · {}", self.text),
            None => self.text.to_string(),
        }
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
        .position(|t| t.status == TodoStatus::InProgress)
        .or_else(|| todos.iter().position(|t| t.status == TodoStatus::Pending));
    Some(match now.map(|k| (k, &todos[k])) {
        Some((k, t)) => PlanSummary {
            position: Some(k + 1),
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
            position: None,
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

/// `ink` (plan-design-pass 2.2): `text` 45 % of the way to `background`, for marks that are
/// data and not live. Not a colour role yet.
fn ink(look: &Look) -> Color32 {
    let c = look.colors();
    motion::mix(c.text, c.background, 0.45)
}

/// Draw the shelf's contents in the space it is given (the composer's width, `HEIGHT`
/// high); `None` without to-dos. `radius` is the composer's: the hover layer takes its top
/// corners. A click on it should open the inspector on Plan.
pub fn plan_strip(ui: &mut Ui, todos: &[Todo], radius: f32) -> Option<Response> {
    let s = summary(todos)?;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEIGHT), Sense::click());
    let st = state(ui, &resp, true, None);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = radius.clamp(0.0, 255.0) as u8;
        let corners = egui::CornerRadius {
            nw: r,
            ne: r,
            sw: 0,
            se: 0,
        };
        if st.hovered {
            p.rect_filled(rect, corners, c.hover);
        }
        if st.pressed {
            p.rect_filled(rect, corners, c.pressed);
        }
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
        let right = rect.right() - PAD;
        let arrow = motion::mix(c.text_muted, c.text, if st.hovered { 1.0 } else { 0.0 });
        icons::paint(
            &p,
            Icon::ChevronRight,
            pos2(right - chevron / 2.0, y),
            chevron,
            arrow,
        );
        let edge = right - chevron - t.space.sp8;
        // The segments: the steps done in `ink`, the live one in `accent` (half full).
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
        let seg_x = edge - seg_w;
        let room_for_segments = seg_x - x > 80.0;
        if room_for_segments {
            let done_share = s.done as f32 / s.total.max(1) as f32 * SEGMENTS as f32;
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
                    // A segment past the share done holds the live step.
                    let live = s.status == TodoStatus::InProgress && i as f32 + 1.0 > done_share;
                    let tone = if live { c.accent } else { ink(&look) };
                    p.rect_filled(f, radius, tone);
                }
            }
        }
        let end = if room_for_segments { seg_x } else { edge };
        let room = (end - t.space.sp8 - x).max(0.0);
        let mut strong = look.format(Type::Small, c.text);
        if look.weights {
            strong.coords.clear();
            strong.coords.push(b"wght", 500.0);
        }
        let muted = look.format(Type::Small, c.text_muted);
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
        let mut job = LayoutJob::default();
        if let Some(place) = s.place() {
            job.append(&format!("{place} · "), 0.0, muted);
        }
        job.append(&s.text, 0.0, strong);
        job.wrap = TextWrapping {
            max_width: room,
            max_rows: 1,
            break_anywhere: true,
            ..Default::default()
        };
        let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
        let dy = (1.0 - arrive) * RISE;
        let clip = p.with_clip_rect(rect.intersect(p.clip_rect()));
        let mut faded = clip.clone();
        faded.set_opacity(clip.opacity() * arrive);
        faded.galley(pos2(x, y - g.size().y / 2.0 + dy), g, c.text);
        if st.ring {
            focus_ring(
                &p,
                rect.shrink(t.stroke.focus + t.stroke.focus_offset),
                radius,
                &look,
            );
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
        assert_eq!(
            s.line(),
            "Step 4 of 5 · Update the parser test's expectation"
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
        assert_eq!(s.line(), "All 2 steps done");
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
