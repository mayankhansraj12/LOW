//! The tiles (ui-spec.md 6.13, plan-frontier 5.3, D2-06): Spend, Tokens, Cache, Speed and
//! Work, each a value in `metric`, a note in `small` `text_muted` on exactly two lines and a
//! sparkline of the range's series when it has three distinct values; the tiles are the one
//! metric selector: a click sets the chart's metric and the chosen tile has a 2 pt `accent`
//! underline (no outlines, 3.3 rule 7). Speed's lists the speeds by who pays; the hover
//! lists the exact figures. Under them, one strip titled "Not in the total" with a line per
//! class that has usage: Local, the plan (with "See your limits"), and the requests without
//! a price (with "Add a price…").
//!
//! Each tile is a button named by its label, its value the rest ("Spend", "$2.45, ChatGPT
//! plan: about $0.548 at API prices"); each class line a text node named by its name.
//! "See your limits" is read after the plan's line.

use super::{named, numbers, usage};
use crate::ui::icons::{self, Icon};
use crate::ui::pages::models::text;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{self, Button, Popover};
use egui::{CursorIcon, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::UsageSummary;
use low_view::app::UiAction;
use low_view::app::usage::{UsageAction, UsageModel};
use low_view::usage::{self as words, ClassKind};
use std::sync::Arc;

/// A tile: padding 12, label 16, value 28, two note lines of 16, then the sparkline 20.
const TILE_PAD: f32 = 12.0;
const SPARK_H: f32 = 20.0;
const TILE_H: f32 = TILE_PAD * 2.0 + 16.0 + 28.0 + 2.0 * 16.0 + 6.0 + SPARK_H;
/// The strip's title.
pub const NOT_IN_TOTAL: &str = "Not in the total";
/// A class line.
const LINE_H: f32 = 24.0;
/// "See your limits".
pub const SEE_LIMITS: &str = "See your limits";
pub const ADD_PRICE: &str = "Add a price\u{2026}";

type Sparks = Arc<Vec<Vec<Vec<(f32, f32)>>>>;

/// The sparklines of the tiles, worked out once for the data and the width.
fn sparks(ui: &Ui, u: &UsageModel, tiles: &[words::Tile], w: f32) -> Sparks {
    let id = ui.scope_id().with("usage-sparks");
    let key = (u.version, u.query.reprice, w.to_bits());
    if let Some((k, v)) = ui
        .ctx()
        .data(|d| d.get_temp::<((u64, bool, u32), Sparks)>(id))
        && k == key
    {
        return v;
    }
    let v: Sparks = Arc::new(
        tiles
            .iter()
            .map(|t| words::spark(&t.spark, w, SPARK_H))
            .collect(),
    );
    ui.ctx().data_mut(|d| d.insert_temp(id, (key, v.clone())));
    v
}

/// The five tiles in a row.
fn tiles(ui: &mut Ui, u: &UsageModel, s: &UsageSummary, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let tiles = words::tiles(s, u.query.reprice);
    let gap = t.space.sp12;
    let w = ui.available_width();
    let tile_w = ((w - gap * 4.0) / 5.0).floor().max(0.0);
    let inner_w = (tile_w - 2.0 * TILE_PAD).max(0.0);
    let lines = sparks(ui, u, &tiles, inner_w);
    let (row, _) = ui.allocate_exact_size(vec2(w, TILE_H), Sense::hover());
    // The tile that drives the chart, pressed: the first of its metric.
    let lit = tiles.iter().position(|x| x.metric == Some(u.metric));
    for (i, tile) in tiles.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(row.left() + i as f32 * (tile_w + gap), row.top()),
            vec2(tile_w, TILE_H),
        );
        let resp = ui.interact(r, ui.scope_id().with(("usage-tile", i)), Sense::click());
        let name = tile.label.to_string();
        let value = tile.spoken();
        resp.widget_info(|| {
            let mut info = WidgetInfo::labeled(Role::Button, true, &name);
            info.current_text_value = Some(value.clone());
            info
        });
        let on = lit == Some(i);
        let p = ui.painter();
        p.rect_filled(r, theme::corner(t.radius.md), c.surface);
        if resp.hovered() {
            p.rect_filled(r, theme::corner(t.radius.md), c.hover);
        }
        // The chosen tile: a 2 pt `accent` underline, not an outline.
        if on {
            let line = Rect::from_min_max(
                pos2(
                    r.left() + t.radius.md,
                    r.bottom() - widgets::stat_tile::UNDERLINE,
                ),
                pos2(r.right() - t.radius.md, r.bottom()),
            );
            p.rect_filled(line, theme::corner(1.0), c.accent);
        }
        let x = r.left() + TILE_PAD;
        let mut y = r.top() + TILE_PAD;
        let label_ink = if on { c.text } else { c.text_muted };
        let g = look.layout(
            ui.ctx(),
            tile.label,
            Type::SmallStrong,
            label_ink,
            Fit::Truncate(inner_w),
        );
        p.galley(pos2(x, y), g, label_ink);
        y += 16.0;
        // `metric` when it fits the tile, else a step down, so a value is not cut.
        let ty = [Type::Metric, Type::Title, Type::Subheading]
            .into_iter()
            .find(|ty| look.numbers_width(ui.ctx(), &tile.value, *ty) <= inner_w)
            .unwrap_or(Type::Subheading);
        let g = look.layout_numbers(
            ui.ctx(),
            tile.value.as_str(),
            ty,
            c.text_strong,
            Fit::Truncate(inner_w),
        );
        p.galley(pos2(x, y), g, c.text_strong);
        y += 28.0;
        // The note, on exactly two lines (the model gives both), so tiles line up. A note
        // alone may take both lines ("ChatGPT plan: about $0.548 at API prices").
        if tile.note2.is_empty() {
            if !tile.note.is_empty() {
                let g = look.layout(
                    ui.ctx(),
                    tile.note.as_str(),
                    Type::Small,
                    c.text_muted,
                    Fit::Lines(inner_w, 2),
                );
                p.galley(pos2(x, y), g, c.text_muted);
            }
            y += 32.0;
        } else {
            for note in [&tile.note, &tile.note2] {
                if !note.is_empty() {
                    let g = look.layout(
                        ui.ctx(),
                        note.as_str(),
                        Type::Small,
                        c.text_muted,
                        Fit::Truncate(inner_w),
                    );
                    p.galley(pos2(x, y), g, c.text_muted);
                }
                y += 16.0;
            }
        }
        y += 6.0;
        // No sparkline for a series of fewer than three distinct values (a flat line).
        if words::spark_shown(&tile.spark) {
            let ink = if on { c.accent } else { c.text_muted };
            for run in lines.get(i).into_iter().flatten() {
                let pts: Vec<egui::Pos2> =
                    run.iter().map(|(px, py)| pos2(x + px, y + py)).collect();
                p.add(egui::Shape::line(pts, Stroke::new(1.5, ink)));
            }
        }
        if widgets::state(ui, &resp, true, None).ring {
            widgets::focus_ring(ui.painter(), r, t.radius.md, &look);
        }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let speeds_open = Popover::is_open(ui.ctx(), resp.id);
        if resp.hovered() && !speeds_open {
            let details = words::total_details(&s.total, None, u.query.reprice);
            resp.clone().on_hover_ui(|ui| details_tip(ui, &details));
        }
        match tile.metric {
            Some(m) => {
                if resp.clicked() && u.metric != m {
                    out.push(usage(UsageAction::Metric(m)));
                }
            }
            // Speed has no metric: its click lists the speeds by who pays.
            None => speeds(ui, &resp, s),
        }
    }
}

/// The Speed tile's popover: "Speed by who pays", a line each, "Metered · 38.8 tok/s · 1.4
/// s to first token". Drawn only while open, on input.
fn speeds(ui: &Ui, resp: &egui::Response, s: &UsageSummary) {
    let look = look(ui);
    let c = look.colors();
    Popover::new(resp, words::SPEED_TITLE).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        text(ui, words::SPEED_TITLE, Type::SmallStrong, c.text);
        let lines = words::speed_lines(s);
        if lines.is_empty() {
            text(ui, words::NO_SPEEDS, Type::Small, c.text_muted);
        }
        for l in &lines {
            text(ui, l, Type::Small, c.text_muted);
        }
    });
}

/// Exact figures, a label and a value a line.
pub(super) fn details_tip(ui: &mut Ui, details: &[(String, String)]) {
    let look = look(ui);
    let c = look.colors();
    ui.spacing_mut().item_spacing.y = 2.0;
    egui::Grid::new("usage-details")
        .num_columns(2)
        .spacing(vec2(12.0, 2.0))
        .show(ui, |ui| {
            for (l, v) in details {
                text(ui, l, Type::Small, c.text_muted);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    numbers(ui, v, Type::SmallStrong, c.text_strong);
                });
                ui.end_row();
            }
        });
}

pub(super) fn card_ui(ui: &mut Ui, u: &UsageModel, s: &UsageSummary, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    tiles(ui, u, s, out);
    let lines = words::class_lines(s);
    if lines.is_empty() {
        return;
    }
    // One strip, "Not in the total", with the class lines; "See your limits" goes where the
    // plan's line leaves room for it, after the rest, so it is read last.
    ui.add_space(t.space.sp8);
    ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::Group)
            .accessibility_label(NOT_IN_TOTAL),
        |ui| {
            super::card(ui, t.space.sp12, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let g = look.layout(
                    ui.ctx(),
                    NOT_IN_TOTAL,
                    Type::SmallStrong,
                    c.text,
                    Fit::Extend,
                );
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
                ui.painter().galley(pos2(r.left(), r.top()), g, c.text);
                class_lines(ui, s, lines, out);
            });
        },
    );
}

/// The lines of the "Not in the total" strip.
fn class_lines(
    ui: &mut Ui,
    s: &UsageSummary,
    lines: Vec<words::ClassLine>,
    out: &mut Vec<UiAction>,
) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    for line in lines {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), LINE_H), Sense::hover());
        let resp = ui.interact(
            r,
            ui.scope_id().with(("usage-class", line.name.as_str())),
            Sense::hover(),
        );
        named(ui, &resp, &line.name, &line.detail);
        let icon = match line.kind {
            ClassKind::Local => Icon::Chip,
            ClassKind::Plan => Icon::Cloud,
            ClassKind::NoPrice => Icon::Info,
        };
        let size = t.size.fixed.icon_sm;
        let y = r.center().y;
        icons::paint(
            ui.painter(),
            icon,
            pos2(r.left() + size / 2.0, y),
            size,
            c.text_muted,
        );
        let words_text = if line.detail.is_empty() {
            line.name.clone()
        } else {
            format!("{} · {}", line.name, line.detail)
        };
        let x = r.left() + size + t.space.sp6;
        let g = look.layout_numbers(
            ui.ctx(),
            words_text,
            Type::Small,
            c.text_muted,
            Fit::Truncate(r.right() - x),
        );
        let end = x + g.size().x;
        ui.painter()
            .galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
        match line.kind {
            ClassKind::Plan => {
                let sep = look.text_width(ui.ctx(), " · ", Type::Small);
                let lw = look.text_width(ui.ctx(), SEE_LIMITS, Type::Small);
                let limits = Rect::from_min_size(pos2(end + sep, r.top()), vec2(lw, LINE_H));
                let g = look.layout(ui.ctx(), " · ", Type::Small, c.text_muted, Fit::Extend);
                ui.painter()
                    .galley(pos2(end, y - g.size().y / 2.0), g, c.text_muted);
                link(ui, limits, SEE_LIMITS, out);
            }
            ClassKind::NoPrice => {
                let b = Button::new(ADD_PRICE).small();
                let bw = b.width(ui);
                let br = Rect::from_min_size(pos2(r.right() - bw, y - 12.0), vec2(bw, 24.0));
                let resp = ui.put(br, b);
                add_price(ui, &resp, words::first_unpriced_model(s), out);
            }
            ClassKind::Local => {}
        }
    }
}

/// The tiles and the class lines.
pub(super) fn card(ui: &mut Ui, u: &UsageModel, s: &UsageSummary, out: &mut Vec<UiAction>) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        card_ui(ui, u, s, out);
    });
}

/// "Add a price…": the `[[prices]]` row for the first model without one, with "Copy" and
/// "Open config.toml".
fn add_price(ui: &mut Ui, resp: &egui::Response, key: Option<&str>, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    Popover::new(resp, "Add a price").show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        let snippet = words::price_snippet(key);
        crate::ui::pages::models::wrapped(
            ui,
            "Add this to config.toml with the provider's prices, in USD per million tokens:",
            Type::Small,
            c.text_muted,
        );
        for l in snippet.lines() {
            text(ui, l, Type::CodeSmall, c.text);
        }
        ui.horizontal(|ui| {
            if ui
                .add(Button::new("Copy").small().icon(Icon::Copy))
                .clicked()
            {
                out.push(UiAction::Copy {
                    text: snippet.clone(),
                    said: "Copied the price row".into(),
                });
                Popover::close(ui.ctx(), resp.id);
            }
            if ui
                .add(
                    Button::new("Open config.toml")
                        .small()
                        .ghost()
                        .icon(Icon::External),
                )
                .clicked()
            {
                out.push(usage(UsageAction::OpenConfig));
                Popover::close(ui.ctx(), resp.id);
            }
        });
    });
}

/// A link in `accent`, underlined on hover: opens the ChatGPT plan's usage page.
fn link(ui: &mut Ui, r: Rect, s: &str, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let child = ui.new_child(UiBuilder::new().max_rect(r));
    let resp = child.interact(r, child.scope_id().with("usage-limits"), Sense::click());
    let g = look.layout(ui.ctx(), s, Type::Small, c.accent, Fit::Extend);
    let y = r.center().y;
    let tr = Rect::from_min_size(widgets::text_pos(r.left(), y, g.size().y), g.size());
    ui.painter().galley(tr.min, g, c.accent);
    if resp.hovered() {
        ui.painter().hline(
            tr.x_range(),
            tr.bottom() - 1.0,
            Stroke::new(t.stroke.hairline, c.accent),
        );
    }
    if widgets::state(ui, &resp, true, None).ring {
        widgets::focus_ring(ui.painter(), r, t.radius.xs, &look);
    }
    let name = s.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Link, true, &name));
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() {
        out.push(UiAction::OpenUrl(low_types::CHATGPT_USAGE_URL.into()));
    }
}
