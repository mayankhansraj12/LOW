//! The Plan tab (ui-spec.md 6.1.5, 5.24; plan-frontier 5.2): the agent's plan, which the
//! user may change.
//!
//! ```text
//! | Plan                                        3 of 5 done |
//! | [##############################..................]      |  the progress bar
//! |  (check) Read the lexer and the failing test  0:41 · 6 > |  a click: the transcript there
//! |  (half)  Fix the token order in src/lexer.rs   live · 2 > |
//! |  (ring)  Run the parser tests                     [...] |  Edit, Skip, Move up, Move down, Remove
//! |  + Add a step…                                           |
//! | [Ask LOW to revise the plan…]                            |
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
    Button, IconButton, Keys, Menu, MenuEntry, MenuItem, ProgressBar, TextField, focus_ring,
    painter, scroll, tooltip,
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

/// The Plan tab.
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
    scroll::show(ui, scroll::vertical("inspector-plan"), |ui| {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        ui.spacing_mut().item_spacing.y = 0.0;
        let pad = t.space.sp12;
        padded(ui, pad, |ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp8;
            ui.horizontal(|ui| {
                heading(ui, names::PLAN, Type::UiStrong, c.text_strong);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let f = look.numbers_format(Type::Small, c.text_muted);
                    super::text_in(ui, &summary(done, total), f, Fit::Extend);
                });
            });
            ui.add(ProgressBar::new(names::PLAN, done as f32 / total as f32));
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
            if plan_mode {
                text(ui, PLAN_MODE, Type::Small, c.text_muted, Fit::Wrap(w));
                approve(ui, state, out);
            }
            ui.add_space(t.space.sp4);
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
}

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
/// the `smooth` spring.
fn list_rows(
    ui: &mut Ui,
    state: &AppState,
    st: &mut PlanUi,
    rows: &[PlanRow],
    out: &mut Vec<InspectorAction>,
) {
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let heights: Vec<f32> = rows
        .iter()
        .enumerate()
        .map(|(k, r)| row_height(ui, r, w, st.editing.as_ref().is_some_and(|e| e.at == k)))
        .collect();
    let total: f32 = heights.iter().sum();
    let (area, _) = ui.allocate_exact_size(vec2(w, total), Sense::hover());
    let mut y = 0.0;
    let n = rows.len();
    let base = ui.scope_id();
    for (k, r) in rows.iter().enumerate() {
        let key = if r.id != 0 {
            base.with(("row", r.id))
        } else {
            base.with(("row-text", r.text.as_str()))
        };
        let at = Motion::spring(&ctx, key.with("y"), y, Spring::smooth(), Settle::POINTS);
        let rect = Rect::from_min_size(pos2(area.left(), area.top() + at), vec2(w, heights[k]));
        y += heights[k];
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(rect)
                .id_salt(key)
                .layout(Layout::top_down(Align::Min)),
        );
        row(&mut child, state, st, r, k, n, rect, out);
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

/// The glyph's size, where the text starts, and the room at the right (meta, chevron and
/// the actions button).
fn row_metrics(ui: &Ui, r: &PlanRow) -> (f32, f32, f32) {
    let look = look(ui);
    let t = look.tokens();
    let size = t.size.fixed.status_glyph;
    let text_x = t.space.sp12 + size + t.space.sp8;
    let meta_w = model::meta(r).map_or(0.0, |m| {
        look.numbers_width(ui.ctx(), &m, Type::Small) + t.space.sp8
    });
    let right = meta_w + t.size.fixed.icon_sm + t.space.sp4 + 24.0 + t.space.sp8;
    (size, text_x, right)
}

/// One to-do (5.24): a button that scrolls the transcript to where its steps ran, with its
/// glyph, its words and, at the right, its time and actions and the "Step actions" menu.
/// Double-click or F2 edits it; Alt+Up and Alt+Down move it.
#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    state: &AppState,
    st: &mut PlanUi,
    r: &PlanRow,
    k: usize,
    n: usize,
    rect: Rect,
    out: &mut Vec<InspectorAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let (size, text_x, right_w) = row_metrics(ui, r);
    let (px, py) = (t.space.sp12, 5.0);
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
    let resp = ui.interact(rect, ui.scope_id().with("row"), Sense::click());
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
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        if r.status == TodoStatus::InProgress {
            p.rect_filled(rect, 0.0, c.accent_soft);
            let rail = Rect::from_min_size(rect.min, vec2(t.stroke.focus, rect.height()));
            p.rect_filled(rail, 0.0, c.accent);
        }
        if press.hover > 0.0 {
            p.rect_filled(rect, 0.0, c.hover.gamma_multiply(press.hover));
        }
        if press.press > 0.0 {
            p.rect_filled(rect, 0.0, c.pressed.gamma_multiply(press.press));
        }
        let line = look.line(Type::Ui);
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
        // At the right: the time and actions, then the chevron that says where a click goes.
        let mut x = rect.right() - t.space.sp8 - 24.0 - t.space.sp4;
        let y = rect.top() + py + line / 2.0;
        if r.cell.is_some() {
            let s = t.size.fixed.icon_sm;
            let chevron = motion::mix(c.text_disabled, c.text_muted, lit);
            icons::paint(&p, Icon::ChevronRight, pos2(x - s / 2.0, y), s, chevron);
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
            focus_ring(&p, rect.shrink(2.0), t.radius.sm, &look);
        }
    }
    let (label, value) = (r.text.clone(), model::spoken(r));
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    if resp.hovered() {
        let tip = if r.cell.is_some() {
            "Show where this step ran"
        } else {
            "Double-click to edit"
        };
        tooltip::show(&resp, tip, None);
    }
    if resp.double_clicked() {
        edit(st, k, r);
    } else if resp.clicked()
        && let Some(cell) = r.cell
    {
        out.push(InspectorAction::Reveal(cell));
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
    // "Step actions": quiet until the row is under the pointer or focused.
    let b = Rect::from_min_size(
        pos2(
            rect.right() - t.space.sp8 - 24.0,
            rect.top() + py + look.line(Type::Ui) / 2.0 - 12.0,
        ),
        vec2(24.0, 24.0),
    );
    let mut slot = ui.new_child(UiBuilder::new().max_rect(b));
    slot.multiply_opacity(0.4 + 0.6 * lit);
    let more = slot.add(
        IconButton::new(Icon::More, names::STEP_ACTIONS)
            .small()
            .menu(),
    );
    let skip = if r.status == TodoStatus::Done {
        MenuItem::new("Skip").disabled("Done already")
    } else {
        MenuItem::new("Skip").description("Mark it done without doing it")
    };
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
