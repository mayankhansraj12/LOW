//! Onboarding's project step (ui-spec.md 6.3, mockup E): a drop area with "Choose a
//! folder…", the folders found from the terminal with a checkbox each, and how much LOW
//! asks before acting. A folder dropped on the page is the chosen one (7.4).

use super::{
    A, Item, cell, heading, left_centered, line_at, paint_card, radio_group, section, send,
};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{self, Button, Card, Chip, toggle};
use egui::{Pos2, Rect, Role, Sense, Shape, Stroke, Ui, WidgetInfo, pos2, vec2};
use low_types::PermissionMode;
use low_view::app::{AppModel, UiAction, last_used};

pub const TITLE: &str = "Open a project";
pub const LINE: &str = "LOW works inside one folder at a time.";
pub const CHOOSE: &str = "Choose a folder…";
pub const DROP: &str = "or drop a folder here";
pub const DROP_HINT: &str = "Drop to choose this folder";
pub const FOUND: &str = "Found from the terminal";
pub const FOUND_LINE: &str = "Folders where you have run low";
pub const ASK: &str = "How much should LOW ask before acting?";
/// The permission modes, as their cards say them (ui-spec.md 6.3, mockup E).
pub const MODES: [(PermissionMode, &str, &str); 3] = [
    (
        PermissionMode::Ask,
        "Ask first",
        "Edits and commands ask before they run.",
    ),
    (
        PermissionMode::AcceptEdits,
        "Accept edits",
        "File edits inside the project run without asking. Commands still ask.",
    ),
    (
        PermissionMode::Plan,
        "Plan only",
        "Read-only. LOW proposes and you decide.",
    ),
];

/// The drop area is 96 high (ui-spec.md 6.3); found rows are 40.
const DROP_H: f32 = 96.0;
const ROW_H: f32 = 40.0;
/// A found folder's name column (mockup E).
const NAME_W: f32 = 120.0;
const ROW_GAP: f32 = 10.0;

pub fn page(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let (dropped, hovering) = ui.ctx().input(|i| {
        (
            i.raw.dropped_files.first().map(|f| f.path().to_path_buf()),
            i.raw.hovered_files.iter().any(|f| f.path.is_some()),
        )
    });
    if let Some(path) = dropped {
        send(out, A::DropFolder(path));
    }
    heading(ui, TITLE, LINE);
    ui.add_space(t.space.sp8 + t.space.sp12);
    drop_area(ui, model, hovering, out);
    if !model.projects.is_empty() {
        ui.add_space(t.space.sp12 + t.space.sp8);
        section(ui, FOUND, Some(FOUND_LINE));
        ui.add_space(t.space.sp8);
        found(ui, model, out);
    }
    ui.add_space(t.space.sp12 + t.space.sp8);
    section(ui, ASK, None);
    ui.add_space(t.space.sp8);
    modes(ui, model.onboarding.project.mode, out);
}

/// A rounded rectangle's outline as points, for a dashed line around it.
fn round_rect_points(r: Rect, radius: f32) -> Vec<Pos2> {
    let steps = 6;
    let corners = [
        (pos2(r.right() - radius, r.top() + radius), -90.0f32),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
        (pos2(r.left() + radius, r.top() + radius), 180.0),
    ];
    let mut pts = vec![pos2(r.left() + radius, r.top())];
    for (c, start) in corners {
        for s in 0..=steps {
            let a = (start + 90.0 * s as f32 / steps as f32).to_radians();
            pts.push(c + vec2(a.cos(), a.sin()) * radius);
        }
    }
    pts.push(pos2(r.left() + radius, r.top()));
    pts
}

/// The drop area: a dashed `border_strong` card 96 high with the `folder` icon, "Choose a
/// folder…" and "or drop a folder here" (the chosen folder, once there is one).
fn drop_area(ui: &mut Ui, model: &AppModel, hovering: bool, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, DROP_H), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, theme::corner(t.radius.md), c.surface);
    let inset = t.stroke.hairline / 2.0;
    p.extend(Shape::dashed_line(
        &round_rect_points(r.shrink(inset), t.radius.md),
        Stroke::new(t.stroke.hairline, c.border_strong),
        4.0,
        3.0,
    ));
    let icon = t.size.fixed.icon_lg;
    let choose = Button::new(CHOOSE).primary();
    let bw = choose.width(ui);
    let chosen = model
        .onboarding
        .project
        .path
        .as_ref()
        .map(|p| low_core::config::Paths::pretty(p));
    let (s, ty, ink) = match &chosen {
        Some(path) => (path.as_str(), Type::CodeSmall, c.text),
        None => (DROP, Type::Ui, c.text_muted),
    };
    let gap = t.space.sp12;
    let max_text = (w - 2.0 * t.space.sp16 - icon - bw - 2.0 * gap).max(0.0);
    let text_w = look.text_width(ui.ctx(), s, ty).min(max_text);
    let total = icon + gap + bw + gap + text_w;
    let mut x = r.center().x - total / 2.0;
    let y = r.center().y;
    icons::paint(
        ui.painter(),
        Icon::Folder,
        pos2(x + icon / 2.0, y),
        icon,
        c.text_muted,
    );
    x += icon + gap;
    let br = Rect::from_min_size(
        pos2(x, y - look.size.control / 2.0),
        vec2(bw, look.size.control),
    );
    if ui.put(br, choose).clicked() {
        send(out, A::PickFolder);
    }
    x += bw + gap;
    let shown = if chosen.is_some() {
        look.elide_path(ui.ctx(), s, ty, max_text)
    } else {
        s.to_string()
    };
    let tr = line_at(ui, &shown, ty, ink, x, y, max_text);
    let resp = ui.interact(tr, ui.scope_id().with("chosen-folder"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(Role::Label, true, s));
    if hovering {
        // Something that can be dropped is over the page: a dashed `accent` outline 4 inside
        // and a chip that says what happens (7.4).
        ui.painter().extend(Shape::dashed_line(
            &round_rect_points(r.shrink(t.space.sp4), t.radius.sm),
            Stroke::new(2.0, c.accent),
            6.0,
            4.0,
        ));
        let cw = 2.0 * t.space.sp6 + look.text_width(ui.ctx(), DROP_HINT, Type::Small);
        let cr = Rect::from_center_size(
            pos2(r.center().x, r.bottom() - t.space.sp16),
            vec2(cw, 20.0),
        );
        cell(ui, cr, left_centered(), |ui| ui.add(Chip::new(DROP_HINT)));
    }
}

/// The folders found from the terminal: a checkbox, the name, the path and when it was
/// last used.
fn found(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let pad = t.space.sp12;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let ticked = &model.onboarding.project.ticked;
    Card::new().show(ui, |ui| {
        let n = model.projects.len();
        for (i, p) in model.projects.iter().enumerate() {
            let w = ui.available_width();
            let (r, resp) = widgets::allocate(
                ui,
                vec2(w, ROW_H),
                widgets::sense(true),
                Some(ui.scope_id().with(("found", p.id.0.as_str()))),
            );
            let on = ticked.contains(&p.id);
            let st = widgets::state(ui, &resp, true, None);
            let painter = widgets::painter(ui);
            if st.hovered {
                painter.rect_filled(r, super::row_corners(i, n, t.radius.md), c.hover);
            }
            if i > 0 {
                painter.hline(
                    r.x_range(),
                    r.top() + 0.5,
                    Stroke::new(t.stroke.hairline, c.border_subtle),
                );
            }
            let y = r.center().y;
            let b = Rect::from_center_size(
                pos2(r.left() + pad + toggle::BOX / 2.0, y),
                vec2(toggle::BOX, toggle::BOX),
            );
            toggle::paint_box(&painter, &look, b, on, false, true, st.hovered);
            if st.ring {
                widgets::focus_ring_inside(&painter, r, 0.0, &look);
            }
            let x = b.right() + ROW_GAP;
            line_at(ui, &p.name, Type::UiMedium, c.text, x, y, NAME_W);
            let when = last_used(now, p.last_opened);
            let ww = look.text_width(ui.ctx(), &when, Type::Small);
            let wx = r.right() - pad - ww;
            line_at(ui, &when, Type::Small, c.text_muted, wx, y, ww);
            let px = x + NAME_W + ROW_GAP;
            let pw = (wx - ROW_GAP - px).max(0.0);
            let path = low_core::config::Paths::pretty(&p.path);
            let shown = look.elide_path(ui.ctx(), &path, Type::CodeSmall, pw);
            line_at(ui, &shown, Type::CodeSmall, c.text_muted, px, y, pw);
            let name = p.name.clone();
            resp.widget_info(|| {
                let mut info = WidgetInfo::labeled(Role::CheckBox, true, &name);
                info.selected = Some(on);
                info
            });
            let about = format!("{path}, {when}");
            ui.ctx()
                .accesskit_node_builder(resp.id, |n| n.set_description(about));
            let resp = if shown != path {
                resp.on_hover_text(path)
            } else {
                resp
            };
            if resp.clicked() {
                send(out, A::ChooseProject(p.id.clone()));
            }
        }
    });
}

/// How much LOW asks: three radio cards, stacked 8 apart, the radio first.
fn modes(ui: &mut Ui, mode: PermissionMode, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let pad = t.space.sp12;
    let gap = t.space.sp8;
    let title_h = look.line(Type::UiStrong);
    let text_x = pad + toggle::BOX + ROW_GAP;
    let text_w = (w - text_x - pad).max(0.0);
    let descs: Vec<_> = MODES
        .iter()
        .map(|(_, _, d)| look.layout(ui.ctx(), *d, Type::Small, c.text_muted, Fit::Wrap(text_w)))
        .collect();
    let heights: Vec<f32> = descs
        .iter()
        .map(|d| 2.0 * pad + title_h + t.space.sp2 + d.size().y.max(look.line(Type::Small)))
        .collect();
    let total = heights.iter().sum::<f32>() + gap * (MODES.len() - 1) as f32;
    let (rect, resp) = widgets::allocate(
        ui,
        vec2(w, total),
        widgets::sense(true),
        Some(ui.scope_id().with("modes")),
    );
    let mut y = rect.top();
    let items: Vec<Item> = MODES
        .iter()
        .zip(&heights)
        .map(|((_, title, desc), h)| {
            let r = Rect::from_min_size(pos2(rect.left(), y), vec2(w, *h));
            y += h + gap;
            Item {
                rect: r,
                enabled: true,
                name: title.to_string(),
                description: desc.to_string(),
            }
        })
        .collect();
    let value = MODES.iter().position(|(m, _, _)| *m == mode);
    let g = radio_group(ui, names::PERMISSION_MODE, rect, &resp, &items, value);
    for (i, ((_, title, _), desc)) in MODES.iter().zip(descs).enumerate() {
        let r = items[i].rect;
        let selected = value == Some(i);
        let hovered = g.items[i].hovered();
        paint_card(ui, r, selected, hovered, g.ring);
        let top = r.top() + pad;
        let p = widgets::painter(ui);
        toggle::paint_radio(
            &p,
            &c,
            pos2(r.left() + pad + toggle::BOX / 2.0, top + title_h / 2.0),
            selected,
            true,
            hovered,
        );
        let tx = r.left() + text_x;
        let tr = line_at(
            ui,
            title,
            Type::UiStrong,
            c.text_strong,
            tx,
            top + title_h / 2.0,
            text_w,
        );
        if i == 0 {
            let cw = 2.0 * t.space.sp6 + look.text_width(ui.ctx(), "Recommended", Type::Small);
            let cr = Rect::from_min_size(
                pos2(tr.right() + t.space.sp8, top + title_h / 2.0 - 10.0),
                vec2(cw, 20.0),
            );
            cell(ui, cr, left_centered(), |ui| {
                ui.add(Chip::new("Recommended").accent())
            });
        }
        widgets::painter(ui).galley(pos2(tx, top + title_h + t.space.sp2), desc, c.text_muted);
    }
    if let Some(i) = g.chosen {
        send(out, A::Mode(MODES[i].0));
    }
}
