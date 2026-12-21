//! The side panes (ui-spec.md 4.4, 4.5): docked beside the chat area, with a grip on the
//! line between them, or, in a narrow window, a drawer over the chat area above `scrim`.
//! Which panes show at a width is the model's rule ([`low_view::app::Layout::panes`]); this
//! file only draws them.
//!
//! The grip is 6 wide, centred on the line. Over it the pointer becomes the resize arrow,
//! and after `grip_dwell_ms` the line is drawn 2 pt in `accent` (at once while dragging or
//! focused); dragging resizes within the pane's limits, a release within `grip_snap` of the
//! default width glides to it, and a double click restores it (ui-spec.md 4.4).

use crate::ui::motion::Motion;
use crate::ui::theme::{self, look};
use egui::{
    Context, CursorIcon, Frame, Id, Order, Rangef, Rect, Sense, Stroke, Ui, UiBuilder, pos2,
};
use low_view::app::UiAction;
use low_view::group::Pane;
use low_view::motion::{Settle, Spring};
use low_view::tokens::Tokens;

/// The id of a pane's region, for tests and for parenting its contents.
pub fn region_id(pane: Pane) -> Id {
    match pane {
        Pane::Sidebar => Id::unique("low-pane-sidebar"),
        Pane::Inspector => Id::unique("low-pane-inspector"),
    }
}

pub fn fill(pane: Pane, c: &theme::Colors32) -> egui::Color32 {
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

/// How far a docked pane is open, from 0 to 1, and the width it opens to. Its width
/// opens and closes on the `smooth` spring (plan-frontier 1.7 #13), registered with the
/// frame scheduler so frames stop once it arrives; with reduced motion or in low-memory
/// mode it is at once. `width` is the docked width while it is docked (0 otherwise): the
/// pane closes from the width it had.
pub fn slide(ctx: &Context, pane: Pane, docked: bool, width: f32) -> (f32, f32) {
    let id = region_id(pane).with("slide");
    if docked && width > 0.0 {
        ctx.data_mut(|d| d.insert_temp(id.with("width"), width));
    }
    let full = ctx
        .data(|d| d.get_temp::<f32>(id.with("width")))
        .unwrap_or(width);
    // The launch assembles in the middle of the chat area these widths leave.
    crate::ui::intro::note_pane(ctx, pane, if docked { full } else { 0.0 });
    let target = if docked { 1.0 } else { 0.0 };
    // It stops within half a point of its place, as positions do: the last third of a
    // point is not worth the frames past the settle time.
    let w = full.max(1.0);
    let settle = Settle {
        distance: Settle::POINTS.distance / w,
        speed: Settle::POINTS.speed / w,
    };
    let t = Motion::spring(ctx, id, target, Spring::smooth(), settle);
    (t.clamp(0.0, 1.0), full)
}

/// The rects of a docked pane: what shows of it, and where its contents are laid out (its
/// full width, sliding in from its side while it opens).
#[derive(Clone, Copy, Debug)]
pub struct Docked {
    pub shown: Rect,
    pub content: Rect,
}

/// A pane docked at the side of `ui`, `width` wide and `open` of it showing ([`slide`]),
/// drawn by `add`; its grip reports drags as width changes once it is open.
pub fn docked(
    ui: &mut Ui,
    pane: Pane,
    width: f32,
    open: f32,
    out: &mut Vec<UiAction>,
    add: impl FnOnce(&mut Ui),
) -> Docked {
    let look = look(ui);
    let c = look.colors();
    let panel = match pane {
        Pane::Sidebar => egui::Panel::left("low-sidebar"),
        Pane::Inspector => egui::Panel::right("low-inspector"),
    };
    let open = open.clamp(0.0, 1.0);
    let content_of = |r: Rect| match pane {
        Pane::Sidebar => Rect::from_min_max(pos2(r.right() - width, r.top()), r.max),
        Pane::Inspector => Rect::from_min_max(r.min, pos2(r.left() + width, r.bottom())),
    };
    let shown = panel
        .resizable(false)
        .show_separator_line(false)
        .exact_size((width * open).round())
        .frame(Frame::new().fill(fill(pane, &c)))
        .show(ui, |ui| {
            let r = ui.max_rect();
            ui.scope_builder(
                UiBuilder::new()
                    .id_salt(region_id(pane))
                    .max_rect(content_of(r)),
                |ui| {
                    ui.set_clip_rect(r.intersect(ui.clip_rect()));
                    add(ui)
                },
            );
        });
    let rect = shown.response.rect;
    let line = match pane {
        Pane::Sidebar => rect.right() - 0.5,
        Pane::Inspector => rect.left() + 0.5,
    };
    edge(ui, line, rect.y_range());
    if open >= 1.0 {
        grip(ui, pane, rect, line, width, out);
    }
    Docked {
        shown: rect,
        content: content_of(rect),
    }
}

/// A focused grip moves its line by this much per arrow key.
pub const KEY_STEP: f32 = 16.0;

/// The id of a docked pane's grip.
pub fn grip_id(pane: Pane) -> Id {
    region_id(pane).with("grip")
}

/// Give a docked pane's grip the keyboard focus (F6): it takes Left and Right until the
/// focus moves on.
pub fn focus_grip(ctx: &Context, pane: Pane) {
    let id = grip_id(pane);
    ctx.data_mut(|d| d.insert_temp(id.with("armed"), true));
    ctx.memory_mut(|m| m.request_focus(id));
}

/// Whether a grip under the pointer has waited `grip_dwell_ms` (ui-spec.md 4.4): the line
/// lights only then, so passing over it does not flash. One wake is asked for when the
/// pointer arrives; nothing else repaints.
pub fn dwell(ctx: &Context, id: Id, hovered: bool) -> bool {
    let key = id.with("dwell-since");
    if !hovered {
        ctx.data_mut(|d| d.remove::<f64>(key));
        return false;
    }
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(key, || now));
    let wait = f64::from(Tokens::get().motion.grip_dwell_ms) / 1000.0;
    if now - since >= wait {
        true
    } else {
        ctx.request_repaint_after_secs((since + wait - now) as f32);
        false
    }
}

/// The default width a release within `grip_snap` of it glides to.
pub fn snapped(width: f32, default: f32) -> f32 {
    if (width - default).abs() <= Tokens::get().layout.grip_snap {
        default
    } else {
        width
    }
}

/// The grip on a docked pane's line.
fn grip(ui: &mut Ui, pane: Pane, rect: Rect, line: f32, width: f32, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let half = t.size.fixed.resize_grip / 2.0;
    let area = Rect::from_x_y_ranges(line - half..=line + half, rect.y_range());
    let id = grip_id(pane);
    // Tab passes the grip by; F6 focuses it (`focus_grip`), and it keeps the focus until it
    // moves on.
    let armed_id = id.with("armed");
    let armed = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(armed_id))
        .unwrap_or(false);
    let sense = if armed {
        Sense::click_and_drag()
    } else {
        Sense::click_and_drag() - Sense::FOCUSABLE
    };
    let resp = ui.interact(area, id, sense);
    let name = match pane {
        Pane::Sidebar => crate::ui::a11y::names::RESIZE_SIDEBAR,
        Pane::Inspector => crate::ui::a11y::names::RESIZE_INSPECTOR,
    };
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::Splitter, true, name);
        info.current_text_value = Some(format!("{} points", width.round()));
        info
    });
    let l = &Tokens::get().layout;
    let (default, report): (f32, fn(f32) -> UiAction) = match pane {
        Pane::Sidebar => (l.sidebar_default, UiAction::SidebarWidth),
        Pane::Inspector => (l.inspector_default, UiAction::InspectorWidth),
    };
    if armed && !resp.has_focus() {
        ui.ctx().data_mut(|d| d.remove::<bool>(armed_id));
    }
    let focused = armed && resp.has_focus();
    if focused {
        // Left and Right move the line by 16 (ui-spec.md 4.4).
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    ..Default::default()
                },
            )
        });
        let (left, right) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        let step = KEY_STEP * (f32::from(u8::from(right)) - f32::from(u8::from(left)));
        // The sidebar grows to the right, the inspector to the left.
        let by = match pane {
            Pane::Sidebar => step,
            Pane::Inspector => -step,
        };
        if by != 0.0 {
            out.push(report((width + by).round()));
        }
    }
    let lit = dwell(ui.ctx(), id, resp.hovered()) || resp.dragged() || focused;
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if lit {
        ui.painter().vline(
            line,
            rect.y_range(),
            Stroke::new(2.0 * t.stroke.hairline, look.colors().accent),
        );
    }
    if resp.double_clicked() {
        out.push(report(default));
    } else if resp.drag_stopped() && snapped(width, default) != width {
        // Released near the default: there it goes.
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

    #[test]
    fn a_release_near_the_default_snaps_to_it() {
        let snap = Tokens::get().layout.grip_snap;
        assert_eq!(snapped(360.0 + snap, 360.0), 360.0);
        assert_eq!(snapped(360.0 - snap, 360.0), 360.0);
        assert_eq!(snapped(360.0 + snap + 1.0, 360.0), 361.0 + snap);
    }
}
