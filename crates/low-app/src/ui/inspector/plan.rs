//! The Plan tab (ui-spec.md 6.1.5, 5.24; plan-frontier 5.2): the agent's plan, which the
//! user may change.
//!
//! ```text
//! | Step 4 of 5                                       3 done |
//! | ====================------                               |  done in ink, live in accent
//! | v  Reproduce the failure                     0:41 · 6  > |  a click opens what it did
//! | |    Explored 2 files, 1 search                          |  its rows go to the transcript
//! | @  Update the parser test's expectation      live · 0:18 |  the live step, its last 3 rows
//! | |    edit  tests/parser.rs                               |
//! | o  Run the whole suite                          ::  [...] |  pending: handle and menu
//! |    + Add a step…                                         |
//! | [Ask LOW to revise the plan…]                            |  pinned at the foot
//! ```
//!
//! Each row's time and action count come from `low_view::app::plan::rows`. An edit makes
//! the whole new list (`plan::apply`) and sends it as `Op::EditTodos`; the list shows it at
//! once, until the engine's own list comes back (during a turn, at its next step). Rows move
//! to their new places on the `smooth` spring. In plan mode the tab also offers the plan
//! card's two approve buttons.

use super::{InspectorAction, InspectorInput, empty, heading, text};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{
    Button, IconButton, Keys, Menu, MenuEntry, MenuItem, TextField, focus_ring, painter, scroll,
    tooltip,
};
use egui::{
    Align, Id, Key, Layout, Modifiers, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::{Decision, Op, Pending, PermissionMode, Todo, TodoStatus, ToolKind};
use low_view::AppState;
use low_view::app::plan::{self as model, PlanEdit, PlanRow};
use low_view::motion::{Settle, Spring};

/// The line under the list in plan mode.
pub const PLAN_MODE: &str = "Plan mode: nothing is changed until you approve a plan.";

/// What "Ask LOW to revise the plan…" puts in the composer.
pub const REVISE: &str = "Please revise the plan: ";

/// The words under the list while an edit waits for the turn's next step.
pub const EDIT_WAITS: &str = "Your change reaches LOW at its next step.";

/// "3 of 5 done".
pub fn summary(done: usize, total: usize) -> String {
    format!("{done} of {total} done")
}

/// The state of a to-do as assistive technology reads it (8.3).
pub fn spoken(status: TodoStatus) -> &'static str {
    match status {
        TodoStatus::Pending => "pending",
        TodoStatus::InProgress => "in progress",
        TodoStatus::Done => "done",
    }
}

/// What the Plan tab keeps between frames.
#[derive(Debug, Default)]
pub struct PlanUi {
    /// The row being edited: its place and the words so far.
    editing: Option<Field>,
    /// "+ Add a step…" is open, with the words so far.
    adding: Option<Field>,
    /// The list last sent, and the engine's list it was made from: shown until the engine's
    /// changes.
    sent: Option<(Vec<Todo>, Vec<Todo>)>,
    /// The rows, by the transcript's generation and the list shown.
    rows: Option<(u64, Vec<Todo>, Vec<PlanRow>)>,
    /// Done rows opened on what they did, by their key.
    open: std::collections::HashSet<String>,
    /// A pending row being dragged by its handle: its place, and its glyph's line.
    drag: Option<(usize, f32)>,
}

#[derive(Debug, Default)]
struct Field {
    at: usize,
    text: String,
    /// It opened this frame: it takes the focus.
    fresh: bool,
}

impl PlanUi {
    /// The list the tab shows: the one sent, while the engine has not answered it.
    fn list<'a>(&'a mut self, state: &'a AppState) -> &'a [Todo] {
        if self
            .sent
            .as_ref()
            .is_some_and(|(_, base)| *base != state.todos)
        {
            self.sent = None;
        }
        match &self.sent {
            Some((list, _)) => list,
            None => &state.todos,
        }
    }

    /// Make `edit` of the list shown and send it.
    fn send(&mut self, state: &AppState, edit: PlanEdit, out: &mut Vec<InspectorAction>) {
        let shown = self.list(state).to_vec();
        if let Some(todos) = model::apply(&shown, &edit) {
            out.push(InspectorAction::Op(Op::EditTodos {
                todos: todos.clone(),
            }));
            self.sent = Some((todos, state.todos.clone()));
        }
    }

    /// An edit was sent and the engine has not answered it yet.
    pub fn waiting(&self, state: &AppState) -> bool {
        self.sent
            .as_ref()
            .is_some_and(|(_, base)| *base == state.todos)
    }
}

/// The Plan tab: the head, the rows and "+ Add a step…" scroll; "Ask LOW to revise the
/// plan…" is pinned at the foot (plan-design-pass D2-16), with the plan card's buttons
/// above it in plan mode.
pub(super) fn show(
    ui: &mut Ui,
    input: &InspectorInput<'_>,
    st: &mut PlanUi,
    out: &mut Vec<InspectorAction>,
) {
    let state = input.state;
    let list = st.list(state).to_vec();
    if list.is_empty() {
        empty(
            ui,
            Icon::Plan,
            "No plan yet",
            "When LOW makes a to-do list for a task, it appears here.",
        );
        ui.vertical_centered(|ui| {
            ui.add_space(look(ui).tokens().space.sp12);
            add_step(ui, state, st, 0, out);
        });
        return;
    }
    // The rows, read again when the transcript or the list changes.
    if st
        .rows
        .as_ref()
        .is_none_or(|(g, l, _)| *g != state.generation || *l != list)
    {
        let rows = model::rows(&list, &state.cells);
        st.rows = Some((state.generation, list.clone(), rows));
    }
    let rows = st.rows.as_ref().map(|r| r.2.clone()).unwrap_or_default();
    let (done, total) = model::progress(&list);
    let plan_mode = state.mode == PermissionMode::Plan;
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    // The list's node comes before the foot's, so it is read first (7.2).
    let mut body = ui.new_child(
        UiBuilder::new()
            .id_salt("plan-body")
            .max_rect(ui.available_rect_before_wrap()),
    );
    egui::Panel::bottom("inspector-plan-foot")
        .frame(egui::Frame::NONE)
        .show_separator_line(false)
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.painter().hline(
                r.x_range(),
                r.top() + t.stroke.hairline / 2.0,
                egui::Stroke::new(t.stroke.hairline, c.border_subtle),
            );
            padded(ui, pad, |ui| {
                ui.spacing_mut().item_spacing.y = t.space.sp8;
                let w = ui.available_width();
                if plan_mode {
                    text(ui, PLAN_MODE, Type::Small, c.text_muted, Fit::Wrap(w));
                    approve(ui, state, out);
                }
                let revise = ui.add(
                    Button::new("Ask LOW to revise the plan\u{2026}")
                        .icon(Icon::Chat)
                        .full_width(),
                );
                ui.ctx()
                    .accesskit_node_builder(revise.id, |n| n.set_label(names::REVISE_PLAN));
                if revise.clicked() {
                    out.push(InspectorAction::Mention(REVISE.into()));
                }
            });
        });
    let rest = ui.available_rect_before_wrap();
    ui.allocate_rect(rest, Sense::hover());
    let mut area = body.new_child(UiBuilder::new().max_rect(rest));
    scroll::show(&mut area, scroll::vertical("inspector-plan"), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        padded(ui, pad, |ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp8;
            head(ui, &list, done, total);
        });
        ui.scope_builder(
            UiBuilder::new()
                .accessibility_role(Role::List)
                .accessibility_label(names::PLAN),
            |ui| list_rows(ui, state, st, &rows, out),
        );
        padded(ui, pad, |ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp8;
            let w = ui.available_width();
            add_step(ui, state, st, list.len(), out);
            if st.waiting(state) && state.busy {
                text(ui, EDIT_WAITS, Type::Small, c.text_muted, Fit::Wrap(w));
            }
        });
    });
}

/// "Step 4 of 5" and "3 done", then a 4 pt bar: done in `ink`, the live step in `accent`
/// (ui-spec.md 6.1.5, one counting convention).
fn head(ui: &mut Ui, list: &[Todo], done: usize, total: usize) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let place = crate::ui::session::plan_strip::summary(list)
        .and_then(|s| s.place())
        .unwrap_or_else(|| format!("All {total} steps done"));
    ui.horizontal(|ui| {
        let h = heading(ui, &place, Type::UiStrong, c.text_strong);
        // The heading is the tab's: "Plan", with where it is as its value.
        let value = format!("{place}, {}", done_words(done));
        ui.ctx().accesskit_node_builder(h.id, |n| {
            n.set_label(names::PLAN);
            n.set_value(value);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let f = look.numbers_format(Type::Small, c.text_muted);
            super::text_in(ui, &done_words(done), f, Fit::Extend);
        });
    });
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, BAR_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = theme::corner(BAR_H / 2.0);
        p.rect_filled(rect, r, c.border);
        let n = total.max(1) as f32;
        let done_w = rect.width() * done as f32 / n;
        if done_w > 0.0 {
            p.rect_filled(Rect::from_min_size(rect.min, vec2(done_w, BAR_H)), r, c.ink);
        }
        if list.iter().any(|t| t.status == TodoStatus::InProgress) {
            let live = Rect::from_min_size(
                pos2(rect.left() + done_w + 1.0, rect.top()),
                vec2((rect.width() / n - 1.0).max(2.0), BAR_H),
            );
            p.rect_filled(live, r, c.accent);
        }
    }
    let pct = 100.0 * done as f64 / total.max(1) as f64;
    resp.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, names::PLAN));
    ui.ctx().accesskit_node_builder(resp.id, |n| {
        n.set_numeric_value(pct);
        n.set_min_numeric_value(0.0);
        n.set_max_numeric_value(100.0);
    });
    let _ = t;
}

/// "3 done".
pub fn done_words(done: usize) -> String {
    format!("{done} done")
}

/// The plan's bar is 4 high.
const BAR_H: f32 = 4.0;
/// A line of a step's activity.
const ACT_H: f32 = 20.0;

/// `add` inset by `pad` on every side.
fn padded(ui: &mut Ui, pad: f32, add: impl FnOnce(&mut Ui)) {
    ui.add_space(pad);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - pad).max(0.0));
            add(ui);
        });
    });
    ui.add_space(pad);
}

/// The plan card's two approve buttons, while a plan waits (plan mode).
fn approve(ui: &mut Ui, state: &AppState, out: &mut Vec<InspectorAction>) {
    let Some(Pending::Approval(r)) = state.pending.front() else {
        return;
    };
    if r.kind != ToolKind::Meta {
        return;
    }
    let t = look(ui).tokens();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(t.space.sp8, t.space.sp8);
        let decide = |d| {
            InspectorAction::Op(Op::Approval {
                request: r.id,
                decision: d,
            })
        };
        if ui
            .add(Button::new("Approve and allow edits").small().primary())
            .clicked()
        {
            out.push(decide(Decision::AllowSession));
        }
        if ui
            .add(Button::new("Approve, ask before each edit").small())
            .clicked()
        {
            out.push(decide(Decision::AllowOnce));
        }
    });
}

/// "+ Add a step…", or the field it opens: Enter adds the step and leaves the field open
/// for the next; Esc, or leaving it empty, closes it.
fn add_step(
    ui: &mut Ui,
    state: &AppState,
    st: &mut PlanUi,
    at: usize,
    out: &mut Vec<InspectorAction>,
) {
    let t = look(ui).tokens();
    let Some(mut f) = st.adding.take() else {
        let b = ui.add(
            Button::new("Add a step\u{2026}")
                .small()
                .ghost()
                .icon(Icon::Plus),
        );
        ui.ctx()
            .accesskit_node_builder(b.id, |n| n.set_label(names::ADD_STEP));
        if b.clicked() {
            st.adding = Some(Field {
                at,
                text: String::new(),
                fresh: true,
            });
        }
        return;
    };
    let id = Id::unique("low-plan-add");
    let (enter, esc) = keys_of(ui, id);
    let resp = ui.add(
        TextField::new(&mut f.text, names::STEP)
            .placeholder("Add a step\u{2026}")
            .small()
            .id(id),
    );
    if f.fresh {
        resp.request_focus();
        f.fresh = false;
    }
    ui.add_space(t.space.sp2);
    if enter && !f.text.trim().is_empty() {
        st.send(
            state,
            PlanEdit::Add {
                text: f.text.clone(),
            },
            out,
        );
        f.text.clear();
        resp.request_focus();
    }
    let gone = esc || (resp.lost_focus() && f.text.trim().is_empty() && !enter);
    if !gone {
        st.adding = Some(f);
    }
}

/// Enter and Esc, taken before the field with `id` sees them, while it has the focus.
fn keys_of(ui: &mut Ui, id: Id) -> (bool, bool) {
    if !ui.memory(|m| m.has_focus(id)) {
        return (false, false);
    }
    ui.input_mut(|i| {
        (
            i.consume_key(Modifiers::NONE, Key::Enter),
            i.consume_key(Modifiers::NONE, Key::Escape),
        )
    })
}

/// The rows, each where its place in the list puts it; a row that moves glides there on
/// the `smooth` spring. A 1 pt rail in `border_subtle` joins the glyphs' centres.
fn list_rows(
    ui: &mut Ui,
    state: &AppState,
    st: &mut PlanUi,
    rows: &[PlanRow],
    out: &mut Vec<InspectorAction>,
) {
    let ctx = ui.ctx().clone();
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let heights: Vec<(f32, f32)> = rows
        .iter()
        .enumerate()
        .map(|(k, r)| {
            let editing = st.editing.as_ref().is_some_and(|e| e.at == k);
            let title = row_height(ui, r, w, editing);
            let acts = if editing {
                0.0
            } else {
                activity_lines(st, r, &state.cells).len() as f32 * ACT_H
            };
            (title, acts)
        })
        .collect();
    let total: f32 = heights.iter().map(|(a, b)| a + b).sum();
    let (area, _) = ui.allocate_exact_size(vec2(w, total), Sense::hover());
    let mut y = 0.0;
    let n = rows.len();
    let base = ui.scope_id();
    let mut glyphs = Vec::with_capacity(n);
    let mut rects = Vec::with_capacity(n);
    for (k, r) in rows.iter().enumerate() {
        let key = if r.id != 0 {
            base.with(("row", r.id))
        } else {
            base.with(("row-text", r.text.as_str()))
        };
        let at = Motion::spring(&ctx, key.with("y"), y, Spring::smooth(), Settle::POINTS);
        let (th, ah) = heights[k];
        let rect = Rect::from_min_size(pos2(area.left(), area.top() + at), vec2(w, th + ah));
        y += th + ah;
        let line = look.line(Type::Ui);
        glyphs.push(pos2(
            rect.left() + t.space.sp12 + t.size.fixed.status_glyph / 2.0,
            rect.top() + 5.0 + line / 2.0,
        ));
        rects.push(rect);
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt(key)
                .layout(Layout::top_down(Align::Min)),
        );
        row(&mut child, state, st, r, k, n, rect, th, out);
    }
    // The rail, under the glyphs' gaps.
    let half = t.size.fixed.status_glyph / 2.0 + 2.0;
    let rail = egui::Stroke::new(t.stroke.hairline, c.border_subtle);
    for pair in glyphs.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b.y - a.y > 2.0 * half {
            ui.painter().vline(a.x, (a.y + half)..=(b.y - half), rail);
        }
    }
    // A pending row dragged by its handle: a line where it would go; on release, it moves
    // there (`PlanEdit::Move`).
    if let Some((from, _)) = st.drag {
        let to = ctx
            .pointer_interact_pos()
            .map(|p| drop_place(&rects, p.y))
            .unwrap_or(from);
        let y = if to > from {
            rects[to].bottom()
        } else {
            rects[to].top()
        };
        ui.painter()
            .hline(area.x_range(), y, egui::Stroke::new(2.0, c.accent));
        if !ctx.input(|i| i.pointer.any_down()) {
            st.drag = None;
            if to != from {
                st.send(state, PlanEdit::Move { from, to }, out);
            }
        }
    }
}

/// The place a row dropped at `y` takes: the row whose rect holds it, the last below them.
fn drop_place(rects: &[Rect], y: f32) -> usize {
    rects
        .iter()
        .position(|r| y < r.bottom())
        .unwrap_or(rects.len().saturating_sub(1))
}

/// The lines under a row: a done step's activity when opened, else its one-line summary;
/// the live step's last three trace rows; none for a pending one.
fn activity_lines(st: &PlanUi, r: &PlanRow, cells: &[low_view::Cell]) -> Vec<Activity> {
    match r.status {
        TodoStatus::Pending => Vec::new(),
        TodoStatus::InProgress => model::live_rows(r, cells)
            .into_iter()
            .map(Activity::Call)
            .collect(),
        TodoStatus::Done if st.open.contains(&row_key(r)) => model::activity(r, cells)
            .into_iter()
            .map(Activity::Call)
            .collect(),
        TodoStatus::Done => model::activity_summary(r, cells)
            .map(Activity::Summary)
            .into_iter()
            .collect(),
    }
}

/// A line under a row.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Activity {
    /// "Explored 2 files, 1 search".
    Summary(String),
    /// "edit  tests/parser.rs": a click scrolls the transcript there.
    Call(model::ActivityRow),
}

/// What keeps a row's open state across edits of the list.
fn row_key(r: &PlanRow) -> String {
    if r.id != 0 {
        r.id.to_string()
    } else {
        r.text.clone()
    }
}

/// A row's height: its text wrapped, at least `row`, padding 5 above and below; a row being
/// edited is a field's height.
fn row_height(ui: &Ui, r: &PlanRow, w: f32, editing: bool) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    if editing {
        return look.size.control + 2.0 * 5.0;
    }
    let (_, text_x, right_w) = row_metrics(ui, r);
    let g = look.layout(
        ui.ctx(),
        r.text.as_str(),
        Type::Ui,
        look.colors().text,
        Fit::Wrap((w - text_x - right_w - t.space.sp12).max(40.0)),
    );
    (g.size().y + 2.0 * 5.0).max(look.size.row)
}

/// The glyph's size, where the text starts, and the room at the right (meta, chevron and,
/// on a pending row, the handle and the actions button).
fn row_metrics(ui: &Ui, r: &PlanRow) -> (f32, f32, f32) {
    let look = look(ui);
    let t = look.tokens();
    let size = t.size.fixed.status_glyph;
    let text_x = t.space.sp12 + size + t.space.sp8;
    let meta_w = model::meta(r).map_or(0.0, |m| {
        look.numbers_width(ui.ctx(), &m, Type::Small) + t.space.sp8
    });
    let tools = if r.status == TodoStatus::Pending {
        2.0 * 24.0 + t.space.sp4
    } else {
        0.0
    };
    let right = meta_w + t.size.fixed.icon_sm + t.space.sp4 + tools + t.space.sp8;
    (size, text_x, right)
}

/// One to-do (5.24): its glyph, its words and, at the right, its time and actions. A done
/// step opens what it did (its activity rows, each a way to its place in the transcript);
/// the live one goes to its step and shows its last three rows. A pending one carries a
/// drag handle and the "Step actions" menu, quiet at rest; double-click or F2 edits it, and
/// Alt+Up and Alt+Down move it.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    state: &AppState,
    st: &mut PlanUi,
    r: &PlanRow,
    k: usize,
    n: usize,
    rect: Rect,
    title_h: f32,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let (size, text_x, right_w) = row_metrics(ui, r);
    let (px, py) = (t.space.sp12, 5.0);
    let pending = r.status == TodoStatus::Pending;
    // Being edited: a field in place of the words.
    if st.editing.as_ref().is_some_and(|e| e.at == k)
        && let Some(mut f) = st.editing.take()
    {
        let id = ui.scope_id().with("edit");
        let (enter, esc) = keys_of(ui, id);
        let inner = Rect::from_min_max(
            pos2(rect.left() + text_x - t.space.sp6, rect.top() + py),
            pos2(rect.right() - px, rect.bottom() - py),
        );
        let mut slot = ui.new_child(UiBuilder::new().max_rect(inner));
        let resp = slot.add(TextField::new(&mut f.text, names::STEP).small().id(id));
        if f.fresh {
            resp.request_focus();
            f.fresh = false;
        }
        if enter || (resp.lost_focus() && !esc) {
            st.send(
                state,
                PlanEdit::Edit {
                    at: k,
                    text: f.text.clone(),
                },
                out,
            );
        } else if !esc {
            st.editing = Some(f);
        }
        return;
    }
    let title = Rect::from_min_size(rect.min, vec2(rect.width(), title_h));
    let resp = ui.interact(title, ui.scope_id().with("row"), Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    let hot = ui.rect_contains_pointer(rect) || resp.has_focus();
    let lit = Motion::fade(&ctx, resp.id.with("lit"), hot, t.motion.micro_ms);
    let (glyph, ink, ty, color) = match r.status {
        TodoStatus::Pending => (Glyph::TodoPending, c.text_muted, Type::Ui, c.text),
        TodoStatus::InProgress => (Glyph::TodoProgress, c.accent, Type::UiMedium, c.text_strong),
        TodoStatus::Done => (Glyph::Check, c.success, Type::Ui, c.text_muted),
    };
    let open = st.open.contains(&row_key(r));
    let line = look.line(Type::Ui);
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        if press.hover > 0.0 {
            p.rect_filled(title, 0.0, c.hover.gamma_multiply(press.hover));
        }
        if press.press > 0.0 {
            p.rect_filled(title, 0.0, c.pressed.gamma_multiply(press.press));
        }
        icons::paint(
            &p,
            glyph,
            pos2(rect.left() + px + size / 2.0, rect.top() + py + line / 2.0),
            size,
            ink,
        );
        let room = (rect.width() - text_x - right_w - px).max(40.0);
        let g = look.layout(ui.ctx(), r.text.as_str(), ty, color, Fit::Wrap(room));
        p.galley(pos2(rect.left() + text_x, rect.top() + py), g, color);
        // At the right: the time and actions, then the chevron that says what a click does.
        let mut x = rect.right() - t.space.sp8;
        if pending {
            x -= 2.0 * 24.0 + t.space.sp4;
        }
        let y = rect.top() + py + line / 2.0;
        if r.cell.is_some() {
            let s = t.size.fixed.icon_sm;
            let chevron = motion::mix(c.text_disabled, c.text_muted, lit);
            let icon = match (r.status, open) {
                (TodoStatus::Done, true) => Icon::ChevronDown,
                _ => Icon::ChevronRight,
            };
            icons::paint(&p, icon, pos2(x - s / 2.0, y), s, chevron);
            x -= s + t.space.sp4;
        }
        if let Some(m) = model::meta(r) {
            let tone = if r.status == TodoStatus::InProgress {
                c.accent
            } else {
                c.text_muted
            };
            let g = look.layout_numbers(ui.ctx(), m, Type::Small, tone, Fit::Extend);
            p.galley(pos2(x - g.size().x, y - g.size().y / 2.0), g, tone);
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, title.shrink(2.0), t.radius.sm, &look);
        }
    }
    let (label, value) = (r.text.clone(), model::spoken(r));
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    if resp.hovered() {
        let tip = match r.status {
            TodoStatus::Done if r.cell.is_some() => "Show what this step did",
            _ if r.cell.is_some() => "Show where this step ran",
            _ => "Double-click to edit",
        };
        tooltip::show(&resp, tip, None);
    }
    if resp.double_clicked() && pending {
        edit(st, k, r);
    } else if resp.clicked() {
        match r.status {
            TodoStatus::Done if r.cell.is_some() => {
                if !st.open.remove(&row_key(r)) {
                    st.open.insert(row_key(r));
                }
            }
            _ => {
                if let Some(cell) = r.cell {
                    out.push(InspectorAction::Reveal(cell));
                }
            }
        }
    }
    // What the step did, indented under its title.
    let mut y = rect.top() + title_h;
    for (j, a) in activity_lines(st, r, &state.cells).into_iter().enumerate() {
        let line_r = Rect::from_min_size(
            pos2(rect.left() + text_x, y),
            vec2(rect.width() - text_x - px, ACT_H),
        );
        y += ACT_H;
        match a {
            Activity::Summary(s) => {
                let g = look.layout(
                    ui.ctx(),
                    &s,
                    Type::Small,
                    c.text_muted,
                    Fit::Truncate(line_r.width()),
                );
                ui.painter().galley(
                    pos2(line_r.left(), line_r.center().y - g.size().y / 2.0),
                    g,
                    c.text_muted,
                );
            }
            Activity::Call(call) => {
                let hit = ui.interact(line_r, ui.scope_id().with(("act", j)), Sense::click());
                if hit.hovered() {
                    ui.painter()
                        .rect_filled(line_r, theme::corner(t.radius.xs), c.hover);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                let mut job = egui::text::LayoutJob::default();
                job.append(&call.verb, 0.0, look.format(Type::CodeSmall, c.text_muted));
                job.append("  ", 0.0, look.format(Type::Small, c.text_muted));
                job.append(&call.argument, 0.0, look.format(Type::Small, c.text_muted));
                job.wrap = egui::text::TextWrapping::truncate_at_width(line_r.width());
                let g = ui.ctx().fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(
                    pos2(
                        line_r.left() + t.space.sp4,
                        line_r.center().y - g.size().y / 2.0,
                    ),
                    g,
                    c.text_muted,
                );
                let name = names::fill(
                    names::TOOL,
                    &[("verb", &call.verb), ("argument", &call.argument)],
                );
                hit.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
                if hit.clicked() {
                    out.push(InspectorAction::Reveal(call.cell));
                }
            }
        }
    }
    if !pending {
        return;
    }
    // Keys on the focused row: F2 edits, Alt+Up and Alt+Down move it.
    if resp.has_focus() {
        let (f2, up, down) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::F2),
                i.consume_key(Modifiers::ALT, Key::ArrowUp),
                i.consume_key(Modifiers::ALT, Key::ArrowDown),
            )
        });
        if f2 {
            edit(st, k, r);
        }
        if up {
            st.send(state, PlanEdit::MoveUp { at: k }, out);
        }
        if down {
            st.send(state, PlanEdit::MoveDown { at: k }, out);
        }
    }
    // The drag handle, then "Step actions": quiet at rest (`text_disabled`), `text` under
    // the pointer; nothing is hover-only.
    let cy = rect.top() + py + line / 2.0;
    let grip = Rect::from_min_size(
        pos2(
            rect.right() - t.space.sp8 - 2.0 * 24.0 - t.space.sp4,
            cy - 12.0,
        ),
        vec2(24.0, 24.0),
    );
    let handle = ui.interact(grip, ui.scope_id().with("grip"), Sense::drag());
    if handle.hovered() || handle.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if handle.drag_started() {
        st.drag = Some((k, cy));
    }
    let grip_ink = if handle.hovered() || st.drag.is_some_and(|(f, _)| f == k) {
        c.text
    } else {
        motion::mix(c.text_disabled, c.text_muted, lit)
    };
    // Two columns of three dots.
    for col in [-2.5f32, 2.5] {
        for row_y in [-4.0f32, 0.0, 4.0] {
            ui.painter().circle_filled(
                pos2(grip.center().x + col, grip.center().y + row_y),
                1.2,
                grip_ink,
            );
        }
    }
    let b = Rect::from_min_size(
        pos2(rect.right() - t.space.sp8 - 24.0, cy - 12.0),
        vec2(24.0, 24.0),
    );
    let mut slot = ui.new_child(UiBuilder::new().max_rect(b));
    slot.multiply_opacity(0.4 + 0.6 * lit);
    let more = slot.add(
        IconButton::new(Icon::More, names::STEP_ACTIONS)
            .small()
            .menu(),
    );
    let skip = MenuItem::new("Skip").description("Mark it done without doing it");
    let up = MenuItem::new("Move up").keys(Keys::words(&["Alt", "Up"]));
    let down = MenuItem::new("Move down").keys(Keys::words(&["Alt", "Down"]));
    let entries = [
        MenuEntry::from(
            MenuItem::new("Edit")
                .icon(Icon::Edit)
                .keys(Keys::words(&["F2"])),
        ),
        skip.into(),
        if k == 0 {
            up.disabled("First already")
        } else {
            up
        }
        .into(),
        if k + 1 == n {
            down.disabled("Last already")
        } else {
            down
        }
        .into(),
        MenuEntry::Separator,
        MenuItem::new("Remove").icon(Icon::Trash).into(),
    ];
    let chosen = Menu::new(&entries).show(&mut slot, &more);
    match chosen {
        Some(0) => edit(st, k, r),
        Some(1) => st.send(state, PlanEdit::Skip { at: k }, out),
        Some(2) => st.send(state, PlanEdit::MoveUp { at: k }, out),
        Some(3) => st.send(state, PlanEdit::MoveDown { at: k }, out),
        Some(5) => st.send(state, PlanEdit::Remove { at: k }, out),
        _ => {}
    }
}

fn edit(st: &mut PlanUi, k: usize, r: &PlanRow) {
    st.editing = Some(Field {
        at: k,
        text: r.text.clone(),
        fresh: true,
    });
}
