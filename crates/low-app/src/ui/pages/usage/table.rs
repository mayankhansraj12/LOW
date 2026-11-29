//! The grouped table (ui-spec.md 6.13): the grouping control, then the table "Usage" with
//! a header that sorts and rows 32 high. Columns are tabular and right-aligned; the Cost
//! cell uses the words of 7.9; a row that holds approximate records has a quiet chip
//! "Approximate". Token counts are exact, with thousands marked; Cached is the share of
//! the row's input read from the cache, and the hover lists every figure of the row (cache
//! writes, reasoning, first token, speed). Narrow windows drop Time, then Requests, then
//! merge Input and Output into Tokens. A row click sets a filter, narrows the range or
//! opens a session.

use super::{GROUP_BY, GROUPS, TABLE, usage};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{self, Button, Segmented};
use egui::{Align2, CursorIcon, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::{Billing, UsageGroup, UsageRow};
use low_view::app::usage::{Column, UsageAction};
use low_view::app::{AppModel, UiAction};
use low_view::usage::{self as words};

/// A row's height, and the side padding of its cells.
pub(super) const ROW_H: f32 = 32.0;
const PAD: f32 = 12.0;
const NUM_W: f32 = 84.0;
const COST_W: f32 = 120.0;
/// The chip of a row with approximate records.
pub const APPROXIMATE: &str = "Approximate";

/// Which columns fit `width` (Name always does).
fn columns(width: f32, reprice: bool) -> Vec<Column> {
    let cost_w = if reprice { COST_W + 60.0 } else { COST_W };
    let full = 200.0 + 5.0 * NUM_W + cost_w + 2.0 * PAD;
    let mut cols = vec![
        Column::Name,
        Column::Requests,
        Column::Read,
        Column::Written,
        Column::Cached,
        Column::Time,
        Column::Cost,
    ];
    if width < full {
        cols.retain(|c| *c != Column::Time);
    }
    if width < full - NUM_W {
        cols.retain(|c| *c != Column::Requests);
    }
    cols
}

/// Read and Written are one "Tokens" column below this width.
fn merged(width: f32, reprice: bool) -> bool {
    let cost_w = if reprice { COST_W + 60.0 } else { COST_W };
    width < 200.0 + 3.0 * NUM_W + cost_w + 2.0 * PAD
}

fn col_w(c: Column, reprice: bool, merged: bool) -> f32 {
    match c {
        Column::Name => 0.0,
        Column::Cost if reprice => COST_W + 60.0,
        Column::Cost => COST_W,
        Column::Read if merged => NUM_W * 1.75,
        _ => NUM_W,
    }
}

pub(super) fn show(ui: &mut Ui, model: &AppModel, out: &mut Vec<UiAction>) {
    let u = &model.usage;
    let Some(s) = &u.summary else {
        return;
    };
    let current = GROUPS
        .iter()
        .position(|(g, _)| *g == u.query.group)
        .unwrap_or(GROUPS.len());
    let mut i = current;
    ui.add(Segmented::new(
        GROUP_BY,
        &mut i,
        GROUPS.iter().map(|(_, l)| *l),
    ));
    if i != current
        && let Some((g, _)) = GROUPS.get(i)
    {
        out.push(usage(UsageAction::Group(*g)));
    }
    let reprice = u.query.reprice;
    let w = ui.available_width();
    let cols = columns(w, reprice);
    let merged = merged(w, reprice);
    let rows = u.rows();
    widgets_table(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        header(ui, &cols, reprice, merged, u.sort, out);
        for r in &rows {
            row(ui, model, s.group, r, &cols, reprice, merged, out);
        }
    });
    if u.more() && ui.add(Button::new("Show more").small().ghost()).clicked() {
        out.push(usage(UsageAction::ShowMore));
    }
}

/// The table node "Usage", its rows inside it.
fn widgets_table(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    egui::Frame::new()
        .stroke(Stroke::new(t.stroke.hairline, c.border_subtle))
        .corner_radius(theme::corner(t.radius.md))
        .show(ui, |ui| {
            ui.scope_builder(
                UiBuilder::new()
                    .accessibility_role(Role::List)
                    .accessibility_label(TABLE),
                |ui| {
                    ui.set_width(ui.available_width());
                    add(ui)
                },
            );
        });
}

/// The right edges of the number columns, from the right of `r`.
fn layout(r: Rect, cols: &[Column], reprice: bool, merged: bool) -> Vec<(Column, Rect)> {
    let mut right = r.right() - PAD;
    let mut out = Vec::new();
    for c in cols.iter().rev() {
        if *c == Column::Name {
            continue;
        }
        if merged && *c == Column::Written {
            continue;
        }
        let w = col_w(*c, reprice, merged);
        out.push((
            *c,
            Rect::from_min_max(pos2(right - w, r.top()), pos2(right, r.bottom())),
        ));
        right -= w;
    }
    out.push((
        Column::Name,
        Rect::from_min_max(pos2(r.left() + PAD, r.top()), pos2(right - 8.0, r.bottom())),
    ));
    out.reverse();
    out
}

fn header(
    ui: &mut Ui,
    cols: &[Column],
    reprice: bool,
    merged: bool,
    sort: Option<low_view::app::usage::Sort>,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    for (col, cr) in layout(r, cols, reprice, merged) {
        let label = if merged && col == Column::Read {
            "Tokens"
        } else {
            col.label()
        };
        let resp = ui.interact(
            cr,
            ui.scope_id().with(("usage-head", label)),
            Sense::click(),
        );
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let name = label.to_string();
        resp.widget_info(|| WidgetInfo::labeled(Role::ColumnHeader, true, &name));
        // The order, as an arrow after the label of the column it is by.
        let arrow = match sort {
            Some(s) if s.column == col && s.descending => Some(Icon::ArrowDown),
            Some(s) if s.column == col => Some(Icon::ArrowUp),
            _ => None,
        };
        let ink = if resp.hovered() { c.text } else { c.text_muted };
        let g = look.layout(ui.ctx(), label, Type::SmallStrong, ink, Fit::Extend);
        let icon = look.tokens().size.fixed.icon_sm;
        let extra = if arrow.is_some() { icon + 2.0 } else { 0.0 };
        let y = cr.center().y;
        let at = if col == Column::Name {
            pos2(cr.left(), y - g.size().y / 2.0)
        } else {
            pos2(cr.right() - g.size().x - extra, y - g.size().y / 2.0)
        };
        let end = at.x + g.size().x;
        ui.painter().galley(at, g, ink);
        if let Some(a) = arrow {
            icons::paint(ui.painter(), a, pos2(end + 2.0 + icon / 2.0, y), icon, ink);
        }
        if widgets::state(ui, &resp, true, None).ring {
            widgets::focus_ring_inside(ui.painter(), cr, 0.0, &look);
        }
        if resp.clicked() {
            out.push(usage(UsageAction::Sort(col)));
        }
    }
    ui.painter().hline(
        r.x_range(),
        r.bottom() - 0.5,
        Stroke::new(look.tokens().stroke.hairline, c.border_subtle),
    );
}

/// A row's cells as words, in column order.
fn cells(r: &UsageRow, reprice: bool, merged: bool) -> Vec<(Column, String, Option<String>)> {
    let t = &r.totals;
    let partial = t.partial.unwrap_or(0) >= t.requests && t.requests > 0;
    let read = if partial {
        words::NOT_REPORTED.to_string()
    } else {
        low_view::format::count(t.usage.prompt_total())
    };
    let written = if partial {
        words::NOT_REPORTED.to_string()
    } else {
        low_view::format::count(t.usage.output)
    };
    let cost = if reprice {
        let now = words::cost_cell_now(r.billing, t).cell;
        let was = words::cost_cell(r.billing, t).cell;
        (now.clone(), (now != was).then_some(was))
    } else {
        (words::cost_cell(r.billing, t).cell, None)
    };
    let tokens = if merged {
        if partial {
            words::NOT_REPORTED.to_string()
        } else {
            format!("{} / {}", read, written)
        }
    } else {
        read
    };
    vec![
        (Column::Requests, low_view::format::count(t.requests), None),
        (Column::Read, tokens, None),
        (Column::Written, written, None),
        (Column::Cached, words::cached_share(t), None),
        (Column::Time, words::duration(t.wall_ms), None),
        (Column::Cost, cost.0, cost.1),
    ]
}

#[allow(clippy::too_many_arguments)]
fn row(
    ui: &mut Ui,
    model: &AppModel,
    group: UsageGroup,
    r: &UsageRow,
    cols: &[Column],
    reprice: bool,
    merged: bool,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let cells = cells(r, reprice, merged);
    let spoken: Vec<String> = cells
        .iter()
        .filter(|(col, ..)| cols.contains(col) && !(merged && *col == Column::Written))
        .map(|(col, v, _)| format!("{} {v}", col.label()))
        .collect();
    let name = r.label.clone();
    let value = spoken.join(", ");
    resp.widget_info(|| {
        let mut info = WidgetInfo::labeled(Role::Row, true, &name);
        info.current_text_value = Some(value.clone());
        info
    });
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let resp = if resp.hovered() {
        let details = words::total_details(&r.totals, r.billing, reprice);
        resp.on_hover_ui(|ui| super::totals::details_tip(ui, &details))
    } else {
        resp
    };
    if !ui.is_rect_visible(rect) {
        if resp.clicked() {
            out.push(usage(UsageAction::Row(r.key.clone())));
        }
        return;
    }
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, c.hover);
    }
    for (col, cr) in layout(rect, cols, reprice, merged) {
        let y = cr.center().y;
        if col == Column::Name {
            name_cell(ui, model, group, r, cr);
            continue;
        }
        let Some((_, v, was)) = cells.iter().find(|(k, ..)| *k == col) else {
            continue;
        };
        let ink = if col == Column::Cost {
            c.text_muted
        } else {
            c.text
        };
        let g = look.layout_numbers(
            ui.ctx(),
            v.as_str(),
            Type::Ui,
            ink,
            Fit::Truncate(cr.width()),
        );
        let mut right = cr.right();
        if let Some(was) = was {
            let gw = look.layout_numbers(
                ui.ctx(),
                was.as_str(),
                Type::Small,
                c.text_disabled,
                Fit::Extend,
            );
            ui.painter().galley(
                pos2(right - gw.size().x, y - gw.size().y / 2.0),
                gw.clone(),
                c.text_disabled,
            );
            right -= gw.size().x + 6.0;
        }
        ui.painter()
            .galley(pos2(right - g.size().x, y - g.size().y / 2.0), g, ink);
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(t.stroke.hairline, c.border_subtle),
    );
    if widgets::state(ui, &resp, true, None).ring {
        widgets::focus_ring_inside(ui.painter(), rect, 0.0, &look);
    }
    if resp.clicked() {
        out.push(usage(UsageAction::Row(r.key.clone())));
    }
}

/// The Name cell: the class's icon, the name (a model's in `mono`), and the chip of a row
/// with approximate records, whose tooltip says what that means.
fn name_cell(ui: &mut Ui, model: &AppModel, group: UsageGroup, r: &UsageRow, cr: Rect) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let y = cr.center().y;
    let mut x = cr.left();
    let icon = match (group, r.billing) {
        (_, Some(Billing::Local)) => Some(Icon::Chip),
        (_, Some(_)) => Some(Icon::Cloud),
        (UsageGroup::Project, _) => Some(Icon::Folder),
        (UsageGroup::Session, _) => Some(Icon::Chat),
        _ => None,
    };
    if let Some(i) = icon {
        let size = t.size.fixed.icon;
        icons::paint(ui.painter(), i, pos2(x + size / 2.0, y), size, c.text_muted);
        x += size + t.space.sp8;
    }
    let ty = match group {
        UsageGroup::Model => Type::CodeSmall,
        _ => Type::Ui,
    };
    let label = match group {
        // A project row named by the sidebar's name for it, when it has one.
        UsageGroup::Project => r
            .project
            .as_deref()
            .and_then(|p| {
                model
                    .projects
                    .iter()
                    .find(|x| x.path.to_string_lossy() == p)
            })
            .map(|p| p.name.clone())
            .unwrap_or_else(|| r.label.clone()),
        _ => r.label.clone(),
    };
    let approx = r.totals.approx.unwrap_or(0) > 0;
    let chip_w = if approx {
        look.text_width(ui.ctx(), APPROXIMATE, Type::Micro) + 2.0 * t.space.sp6
    } else {
        0.0
    };
    let room = (cr.right() - x - chip_w - t.space.sp8).max(0.0);
    let g = look.layout(ui.ctx(), label, ty, c.text, Fit::Truncate(room));
    let end = x + g.size().x;
    ui.painter()
        .galley(pos2(x, y - g.size().y / 2.0), g, c.text);
    if approx {
        let chip = Rect::from_min_size(pos2(end + t.space.sp8, y - 9.0), vec2(chip_w, 18.0));
        ui.painter()
            .rect_filled(chip, theme::corner(t.radius.xs), c.hover);
        ui.painter().text(
            chip.center(),
            Align2::CENTER_CENTER,
            APPROXIMATE,
            look.font(Type::Micro),
            c.text_muted,
        );
        let tip = ui.interact(
            chip,
            ui.scope_id().with(("usage-approx", r.key.as_str())),
            Sense::hover(),
        );
        tip.on_hover_text(words::APPROX_TIP);
    }
}
