//! The Plan tab and the to-do list (ui-spec.md 6.1.5, 5.24): "3 of 5 done" and a progress
//! bar, then the agent's plan, read-only; in plan mode a neutral line under it.

use super::{InspectorInput, empty, plan_counts, text};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{ProgressBar, scroll};
use egui::{Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::{PermissionMode, Todo, TodoStatus};

/// The line under the list in plan mode.
pub const PLAN_MODE: &str = "Plan mode: nothing is changed until you approve a plan.";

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

/// The Plan tab.
pub(super) fn show(ui: &mut Ui, input: &InspectorInput<'_>) {
    let state = input.state;
    if state.todos.is_empty() {
        empty(
            ui,
            Icon::Plan,
            "No plan yet",
            "When LOW makes a to-do list for a task, it appears here.",
        );
        return;
    }
    let (done, total) = plan_counts(state);
    let plan_mode = state.mode == PermissionMode::Plan;
    scroll::show(ui, scroll::vertical("inspector-plan"), |ui| {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        ui.spacing_mut().item_spacing.y = 0.0;
        let pad = t.space.sp12;
        padded(ui, pad, |ui| {
            ui.spacing_mut().item_spacing.y = t.space.sp8;
            let w = ui.available_width();
            let f = look.numbers_format(Type::Small, c.text_muted);
            super::text_in(ui, &summary(done, total), f, Fit::Truncate(w));
            ui.add(ProgressBar::new(names::PLAN, done as f32 / total as f32));
        });
        ui.scope_builder(UiBuilder::new().accessibility_role(Role::List), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for todo in &state.todos {
                item(ui, todo);
            }
        });
        if plan_mode {
            padded(ui, pad, |ui| {
                let w = ui.available_width();
                text(ui, PLAN_MODE, Type::Small, c.text_muted, Fit::Wrap(w));
            });
        }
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

/// One to-do (5.24): at least `row` high, padding 5 x 12; a glyph 12 level with the first
/// line, 8, the text in `ui`. Pending: `todo_pending` in `text_muted`; in progress:
/// `todo_progress` in `accent`, the text at weight 500; done: `check` in `success`, the
/// text in `text_muted`, not struck through.
fn item(ui: &mut Ui, todo: &Todo) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (glyph, ink, ty, color) = match todo.status {
        TodoStatus::Pending => (Glyph::TodoPending, c.text_muted, Type::Ui, c.text),
        TodoStatus::InProgress => (Glyph::TodoProgress, c.accent, Type::UiMedium, c.text),
        TodoStatus::Done => (Glyph::Check, c.success, Type::Ui, c.text_muted),
    };
    let (px, py) = (t.space.sp12, 5.0);
    let size = t.size.fixed.status_glyph;
    let w = ui.available_width();
    let text_x = px + size + t.space.sp8;
    let g = look.layout(
        ui.ctx(),
        todo.text.as_str(),
        ty,
        color,
        Fit::Wrap((w - text_x - px).max(0.0)),
    );
    let h = (g.size().y + 2.0 * py).max(look.size.row);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        let line = look.line(Type::Ui);
        let p = ui.painter();
        icons::paint(
            p,
            glyph,
            pos2(rect.left() + px + size / 2.0, rect.top() + py + line / 2.0),
            size,
            ink,
        );
        p.galley(pos2(rect.left() + text_x, rect.top() + py), g, color);
    }
    let (label, value) = (todo.text.clone(), spoken(todo.status));
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: Some(value.to_string()),
        ..WidgetInfo::new(Role::ListItem)
    });
}
