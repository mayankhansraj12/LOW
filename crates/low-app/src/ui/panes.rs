//! The side panes (ui-spec.md 4.4, 4.5): docked beside the chat area, with a grip on the
//! line between them, or, in a narrow window, a drawer over the chat area above `scrim`.
//! Which panes show at a width is the model's rule ([`low_view::app::Layout::panes`]); this
//! file only draws them.
//!
//! The grip is 6 wide, centred on the line. Over it the pointer becomes the resize arrow
//! and the line is drawn 2 pt in `accent`; dragging resizes within the pane's limits and a
//! double click restores its default width.

use crate::ui::theme::{self, look};
use egui::{
    Context, CursorIcon, Frame, Id, Order, Rangef, Rect, Sense, Stroke, Ui, UiBuilder, pos2,
};
use low_view::app::UiAction;
use low_view::group::Pane;
use low_view::tokens::Tokens;

/// The id of a pane's region, for tests and for parenting its contents.
pub fn region_id(pane: Pane) -> Id {
    match pane {
        Pane::Sidebar => Id::unique("low-pane-sidebar"),
        Pane::Inspector => Id::unique("low-pane-inspector"),
    }
}

fn fill(pane: Pane, c: &theme::Colors32) -> egui::Color32 {
    match pane {
        Pane::Sidebar => c.sidebar,
        Pane::Inspector => c.background,
    }
}

/// The 1 pt `border_subtle` line on a pane's inner edge.
fn edge(ui: &Ui, x: f32, y: Rangef) {
    let look = look(ui);
    let t = look.tokens();
    ui.painter().vline(
        x,
        y,
        Stroke::new(t.stroke.hairline, look.colors().border_subtle),
    );
}

/// A pane docked at the side of `ui`, `width` wide, drawn by `add`; its grip reports drags
/// as width changes. Returns the pane's rect.
pub fn docked(
    ui: &mut Ui,
    pane: Pane,
    width: f32,
    out: &mut Vec<UiAction>,
    add: impl FnOnce(&mut Ui),
) -> Rect {
    let look = look(ui);
    let c = look.colors();
    let panel = match pane {
        Pane::Sidebar => egui::Panel::left("low-sidebar"),
        Pane::Inspector => egui::Panel::right("low-inspector"),
    };
    let shown = panel
        .resizable(false)
        .show_separator_line(false)
        .exact_size(width)
        .frame(Frame::new().fill(fill(pane, &c)))
        .show(ui, |ui| {
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(region_id(pane))
                    .max_rect(ui.max_rect()),
                add,
            );
        });
    let rect = shown.response.rect;
    let line = match pane {
        Pane::Sidebar => rect.right() - 0.5,
        Pane::Inspector => rect.left() + 0.5,
    };
    edge(ui, line, rect.y_range());
    grip(ui, pane, rect, line, width, out);
    rect
}

/// The grip on a docked pane's line.
fn grip(ui: &mut Ui, pane: Pane, rect: Rect, line: f32, width: f32, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let half = t.size.fixed.resize_grip / 2.0;
    let area = Rect::from_x_y_ranges(line - half..=line + half, rect.y_range());
    let id = region_id(pane).with("grip");
    let resp = ui.interact(area, id, Sense::click_and_drag() - Sense::FOCUSABLE);
    let l = &Tokens::get().layout;
    let (default, report): (f32, fn(f32) -> UiAction) = match pane {
        Pane::Sidebar => (l.sidebar_default, UiAction::SidebarWidth),
        Pane::Inspector => (l.inspector_default, UiAction::InspectorWidth),
    };
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        ui.painter().vline(
            line,
            rect.y_range(),
            Stroke::new(2.0 * t.stroke.hairline, look.colors().accent),
        );
    }
    if resp.double_clicked() {
        out.push(report(default));
    } else if resp.dragged()
        && let Some(p) = resp.interact_pointer_pos()
    {
        let w = match pane {
            Pane::Sidebar => p.x - rect.left(),
            Pane::Inspector => rect.right() - p.x,
        };
        if (w - width).abs() >= 0.5 {
            out.push(report(w.round()));
        }
    }
}

/// A pane as a drawer over `area` (the window's content below the app banner), `width`
/// wide, from the left (the sidebar) or the right (the inspector). The rest of the area is
/// under `scrim`, and a click there closes the drawer.
pub fn drawer(
    ctx: &Context,
    pane: Pane,
    area: Rect,
    width: f32,
    out: &mut Vec<UiAction>,
    add: impl FnOnce(&mut Ui),
) {
    let look = theme::look_of(ctx);
    let c = look.colors();
    let id = region_id(pane).with("drawer");
    egui::Area::new(id)
        .order(Order::Middle)
        .fixed_pos(area.min)
        .constrain(false)
        .show(ctx, |ui| {
            let (panel, scrim) = match pane {
                Pane::Sidebar => {
                    let split = area.left() + width;
                    (
                        Rect::from_min_max(area.min, pos2(split, area.bottom())),
                        Rect::from_min_max(pos2(split, area.top()), area.max),
                    )
                }
                Pane::Inspector => {
                    let split = area.right() - width;
                    (
                        Rect::from_min_max(pos2(split, area.top()), area.max),
                        Rect::from_min_max(area.min, pos2(split, area.bottom())),
                    )
                }
            };
            ui.allocate_rect(area, Sense::hover());
            ui.painter().rect_filled(scrim, 0.0, c.scrim);
            let behind = ui.interact(scrim, id.with("scrim"), Sense::click() - Sense::FOCUSABLE);
            if behind.clicked() {
                out.push(UiAction::CloseDrawer);
            }
            ui.painter().rect_filled(panel, 0.0, fill(pane, &c));
            let line = match pane {
                Pane::Sidebar => panel.right() - 0.5,
                Pane::Inspector => panel.left() + 0.5,
            };
            edge(ui, line, panel.y_range());
            ui.scope_builder(
                UiBuilder::new().id_salt(region_id(pane)).max_rect(panel),
                |ui| {
                    ui.set_clip_rect(panel);
                    add(ui)
                },
            );
        });
}

/// The room a drawer leaves of `area`: its width at this window width (4.5).
pub fn drawer_width(pane: Pane, window: f32) -> f32 {
    low_view::group::drawer_width(pane, window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawers_leave_room_for_the_scrim() {
        assert_eq!(drawer_width(Pane::Sidebar, 700.0), 264.0);
        assert_eq!(drawer_width(Pane::Inspector, 600.0), 360.0);
        assert_eq!(drawer_width(Pane::Inspector, 400.0), 344.0);
    }
}
