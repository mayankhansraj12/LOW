//! The session switcher (ui-spec.md 6.6): Ctrl+Tab held lists the nine most recently used
//! sessions (status glyph, title, project), 420 wide, centred like the palette. Each
//! further Tab moves down, Shift+Tab up; releasing Ctrl opens the current one; Esc closes
//! it. A quick Ctrl+Tab, released within 150 ms, goes straight to the previous session and
//! draws nothing.
//!
//! [`keys`] takes Ctrl+Tab and Ctrl+Shift+Tab (the chords of `session.switcher`) before any
//! widget would insert the Tab, and reports Ctrl's release; [`switcher`] draws the list
//! once it has been held long enough.

use super::UiCache;
use super::icons;
use super::palette::take_chords;
use super::theme::{self, Elevation, Fit, Type, look_of};
use super::widgets::SessionState;
use egui::{
    Align2, Area, Context, Id, Key, Margin, Modifiers, Order, Role, Sense, Ui, UiBuilder, Vec2,
    WidgetInfo, pos2, vec2,
};
use low_view::app::{AppModel, SWITCHER_REVEAL_SECS, SwitcherAction, UiAction};
use low_view::keymap::Action;
use std::time::Duration;

/// Ctrl+Tab and Ctrl+Shift+Tab, Ctrl's release and Esc while it is open. Call it with the
/// app's global keys, before any widget takes them.
pub fn keys(ctx: &Context, model: &AppModel, out: &mut Vec<UiAction>) {
    let mut open = model.switcher.is_open();
    for chord in take_chords(ctx, model, Action::Switcher) {
        out.push(UiAction::Switcher(SwitcherAction::Tab {
            back: chord.mods.shift,
        }));
        open = true;
    }
    if !open {
        return;
    }
    if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        out.push(UiAction::Switcher(SwitcherAction::Cancel));
        return;
    }
    // Released: none of the modifiers its chord holds is down any more.
    let held = model
        .keymap
        .chord(Action::Switcher)
        .map(|c| c.mods)
        .unwrap_or_default();
    let m = ctx.input(|i| i.modifiers);
    let down =
        (held.ctrl && m.ctrl) || (held.alt && m.alt) || (held.cmd && (m.mac_cmd || m.command));
    if !down {
        out.push(UiAction::Switcher(SwitcherAction::Release));
    }
}

/// Draw the switcher once Ctrl+Tab has been held long enough.
pub fn switcher(ui: &mut Ui, model: &AppModel, _cache: &mut UiCache, _out: &mut Vec<UiAction>) {
    let s = &model.switcher;
    if !s.is_open() {
        return;
    }
    let ctx = ui.ctx().clone();
    if !s.visible(model.now) {
        // Draw it when the time is up, if Ctrl is still held then.
        let wait = (SWITCHER_REVEAL_SECS - (model.now - s.since)).max(0.0);
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
        return;
    }
    let look = look_of(&ctx);
    let t = look.tokens();
    let c = look.colors();
    let width = t.layout.switcher_w;
    let pad = t.space.sp4;
    let inner_w = width - 2.0 * (t.stroke.hairline + pad);
    let frame = look.floating_frame(Elevation::Modal, t.radius.xl, Margin::same(pad as i8));
    Area::new(Id::unique("low-switcher"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_TOP, vec2(0.0, t.layout.palette_top))
        .interactable(false)
        .show(&ctx, |ui| {
            frame.show(ui, |ui| {
                ui.set_width(inner_w);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let list = UiBuilder::new().accessibility_role(Role::ListBox);
                ui.scope_builder(list, |ui| {
                    for (i, (project, id)) in s.rows.iter().enumerate() {
                        let on = i == s.current;
                        let h = look.size.palette_row;
                        let (rect, resp) = ui.allocate_exact_size(vec2(inner_w, h), Sense::hover());
                        let p = ui.painter();
                        let r = theme::corner(t.radius.sm);
                        if on {
                            p.rect_filled(rect, r, c.selected);
                        }
                        let y = rect.center().y;
                        let state = SessionState::from(model.status(id));
                        let icon = t.size.fixed.icon;
                        let mut x = rect.left() + t.space.sp8;
                        if let Some(g) = state.glyph() {
                            icons::paint(
                                p,
                                g,
                                pos2(x + icon / 2.0, y),
                                t.size.fixed.status_glyph,
                                state.color(&look),
                            );
                        }
                        x += icon + t.space.sp8;
                        let name = model.project(project).map_or("", |p| p.name.as_str());
                        let pg =
                            look.layout(ui.ctx(), name, Type::Small, c.text_muted, Fit::Extend);
                        let right = rect.right() - t.space.sp8;
                        let room = (right - pg.size().x - t.space.sp8 - x).max(0.0);
                        let title = model.title(id);
                        let tg = look.layout(
                            ui.ctx(),
                            title.as_str(),
                            Type::Ui,
                            c.text,
                            Fit::Truncate(room),
                        );
                        p.galley(pos2(x, y - tg.size().y / 2.0), tg, c.text);
                        p.galley(
                            pos2(right - pg.size().x, y - pg.size().y / 2.0),
                            pg,
                            c.text_muted,
                        );
                        let project = name.to_string();
                        resp.widget_info(|| WidgetInfo {
                            label: Some(title.clone()),
                            current_text_value: Some(format!("{}, {project}", state.word())),
                            ..WidgetInfo::new(Role::ListBoxOption)
                        });
                        ui.ctx()
                            .accesskit_node_builder(resp.id, |n| n.set_selected(on));
                    }
                });
            });
        });
}
