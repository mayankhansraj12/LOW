//! The totals card (ui-spec.md 6.13): five cells (Cost, Tokens read, Tokens written,
//! Requests, Time), the value in `title` and its note in `small` `text_muted`; under the
//! Cost, what a ChatGPT plan would have cost at API prices; then one line per class that
//! has usage: Local, the plan (with "See your limits"), and the requests without a price
//! (with "Add a price…").
//!
//! It is the group "Totals"; each cell and line is one text node named by its label, its
//! value the rest ("Cost", "$2.45, estimate"). "See your limits" is read last.

use super::{named, usage};
use crate::ui::icons::{self, Icon};
use crate::ui::pages::models::text;
use crate::ui::theme::{Fit, Type, look};
use crate::ui::widgets::{self, Button, Popover};
use egui::{CursorIcon, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::UsageSummary;
use low_view::app::UiAction;
use low_view::app::usage::UsageAction;
use low_view::usage::{self as words, ClassKind};

/// The cell's parts: label 14, value 26, note 16, 2 between.
const CELL_H: f32 = 14.0 + 2.0 + 26.0 + 2.0 + 16.0;
/// A class line.
const LINE_H: f32 = 24.0;
/// "See your limits".
pub const SEE_LIMITS: &str = "See your limits";
pub const ADD_PRICE: &str = "Add a price\u{2026}";

pub(super) fn card_ui(ui: &mut Ui, s: &UsageSummary, reprice: bool, out: &mut Vec<UiAction>) {
    let look = look(ui);
    let c = look.colors();
    let t = look.tokens();
    let cells = words::total_cells(s, reprice);
    let gap = t.space.sp16;
    let w = ui.available_width();
    let cell_w = ((w - gap * 4.0) / 5.0).floor().max(0.0);
    let (row, _) = ui.allocate_exact_size(vec2(w, CELL_H), Sense::hover());
    for (i, cell) in cells.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(row.left() + i as f32 * (cell_w + gap), row.top()),
            vec2(cell_w, CELL_H),
        );
        let resp = ui.interact(r, ui.scope_id().with(("usage-total", i)), Sense::hover());
        let value = if cell.note.is_empty() {
            cell.value.clone()
        } else {
            format!("{}, {}", cell.value, cell.note)
        };
        named(ui, &resp, cell.label, &value);
        let p = ui.painter();
        let g = look.layout(
            ui.ctx(),
            cell.label,
            Type::SmallStrong,
            c.text_muted,
            Fit::Truncate(cell_w),
        );
        p.galley(r.min, g, c.text_muted);
        let g = look.layout_numbers(
            ui.ctx(),
            cell.value.as_str(),
            Type::Title,
            c.text_strong,
            Fit::Truncate(cell_w),
        );
        p.galley(pos2(r.left(), r.top() + 16.0), g, c.text_strong);
        if !cell.note.is_empty() {
            let g = look.layout(
                ui.ctx(),
                cell.note.as_str(),
                Type::Small,
                c.text_muted,
                Fit::Truncate(cell_w),
            );
            p.galley(pos2(r.left(), r.top() + 44.0), g, c.text_muted);
        }
    }
    if let Some(line) = words::plan_api_line(s, reprice) {
        text(ui, &line, Type::Small, c.text_muted);
    }
    // The class lines; "See your limits" is put where the plan's line leaves room for it,
    // after the rest, so it is read last.
    let mut limits: Option<Rect> = None;
    for line in words::class_lines(s) {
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
                limits = Some(Rect::from_min_size(
                    pos2(end + sep, r.top()),
                    vec2(lw, LINE_H),
                ));
                let g = look.layout(ui.ctx(), " · ", Type::Small, c.text_muted, Fit::Extend);
                ui.painter()
                    .galley(pos2(end, y - g.size().y / 2.0), g, c.text_muted);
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
    if let Some(r) = limits {
        link(ui, r, SEE_LIMITS, out);
    }
}

/// The card, as the group "Totals".
pub(super) fn card(ui: &mut Ui, s: &UsageSummary, reprice: bool, out: &mut Vec<UiAction>) {
    widgets::group(ui, super::TOTALS, |ui| {
        super::card(ui, 16.0, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            card_ui(ui, s, reprice, out);
        });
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
