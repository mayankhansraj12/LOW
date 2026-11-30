//! Cache health (ui-spec.md 6.13, plan-frontier 3.4.5): the share of input cached, the
//! avoidable misses and what they re-read, then a bar of the range's input (cached,
//! uncached, cache writes) with its exact figures, how much of what was expected from the
//! cache was cached, what the cache saved, and the misses by reason. An unknown cause, the
//! alarm, is marked with the warning glyph. "What is this?" says what docs/caching.md
//! says, in short. Every word is `low_view::usage::cache_health`'s.
//!
//! The group "Cache health", its value the first line.

use super::card;
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::pages::models::{text, wrapped};
use crate::ui::theme::{Type, look};
use crate::ui::widgets::{Button, Popover, bars};
use egui::{Rect, Sense, Ui, pos2, vec2};
use low_types::UsageSummary;
use low_view::format;
use low_view::usage::{self as words, BarPart};

pub const WHAT_IS_THIS: &str = "What is this?";

pub(super) fn show(ui: &mut Ui, s: &UsageSummary) {
    let Some(h) = words::cache_health(s) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let spoken = h.spoken();
    let group = ui.scope_builder(
        egui::UiBuilder::new()
            .accessibility_role(egui::accesskit::Role::Group)
            .accessibility_label(names::CACHE_HEALTH),
        |ui| {
            card(ui, 16.0, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                text(ui, names::CACHE_HEALTH, Type::SmallStrong, c.text_muted);
                text(ui, &h.line, Type::Ui, c.text);
                // The input of the range, split: cached, uncached, cache writes.
                let parts = words::input_parts(&s.total);
                let total: u64 = parts.iter().map(|(_, v)| v).sum();
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
                if total > 0 {
                    let mut x = r.left();
                    let shown: Vec<(BarPart, u64)> =
                        parts.iter().copied().filter(|(_, v)| *v > 0).collect();
                    let gaps = 2.0 * shown.len().saturating_sub(1) as f32;
                    let room = (r.width() - gaps).max(0.0);
                    for (i, (p, v)) in shown.iter().enumerate() {
                        let w = if i + 1 == shown.len() {
                            (r.right() - x).max(1.0)
                        } else {
                            (room * *v as f32 / total as f32).round().max(1.0)
                        };
                        let seg = Rect::from_min_size(pos2(x, r.top()), vec2(w, 8.0));
                        ui.painter().rect_filled(seg, 4.0, health_ink(&look, *p));
                        x += w + 2.0;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (p, v) in parts {
                        let (sr, _) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::hover());
                        bars::swatch(ui, sr.center(), health_ink(&look, p));
                        text(ui, p.label(), Type::Small, c.text_muted);
                        text(ui, &format::count(v), Type::Small, c.text);
                        ui.add_space(8.0);
                    }
                });
                for line in [&h.expected, &h.saved].into_iter().flatten() {
                    text(ui, line, Type::Small, c.text_muted);
                }
                // The misses by reason; an unknown cause, the alarm, in the warning glyph.
                for m in &h.miss_rows {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let unknown = m.reason == low_types::CacheMiss::Unknown;
                        let size = look.tokens().size.fixed.icon_sm;
                        let (ir, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
                        let (icon, tint) = if unknown {
                            (Icon::Alert, c.warning)
                        } else {
                            (Icon::Info, c.text_muted)
                        };
                        icons::paint(ui.painter(), icon, ir.center(), size, tint);
                        text(ui, &m.name, Type::Small, c.text);
                        text(ui, &m.detail, Type::Small, c.text_muted);
                        if unknown {
                            text(ui, words::UNKNOWN_MISS, Type::Small, c.warning);
                        }
                    });
                }
                ui.horizontal(|ui| {
                    crate::ui::widgets::trailing(ui, "usage-cache-help", |ui| {
                        let resp = ui.add(Button::new(WHAT_IS_THIS).small().ghost());
                        help(ui, &resp);
                    });
                });
            });
        },
    );
    let id = group.response.id;
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_value(spoken.clone()));
}

/// Cache health's colours (D2-06): cached in `accent`, uncached input in `ink`, cache
/// writes a step down the ink ramp, avoidable misses in `warning`; never the saturated
/// series slot that made uncached the loudest thing on the page.
fn health_ink(look: &crate::ui::theme::Look, p: BarPart) -> egui::Color32 {
    let c = look.colors();
    match p {
        BarPart::Cached => c.accent,
        BarPart::Missed => c.warning,
        BarPart::CacheWrite => look.ink_ramp(2),
        _ => c.ink,
    }
}

/// "What is this?": docs/caching.md, in three paragraphs.
fn help(ui: &Ui, resp: &egui::Response) {
    let look = look(ui);
    let c = look.colors();
    Popover::new(resp, "Prompt caching").wide().show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        for p in words::CACHE_HELP {
            wrapped(ui, p, Type::Small, c.text);
        }
    });
}
