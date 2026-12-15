//! The file index (plan-design-pass 1.4): one row a file, name first and folder second, its
//! state glyph, kind word, drafted comments and counts; the first block of the scroll in the
//! side panel, and review mode's file rail (1.13).

use super::{ChangesUi, Ctx, file_kind, hunks_of, kept_of};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{Button, focus_ring, painter, tooltip};
use egui::{Align, CursorIcon, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use low_types::FileChangeSummary;
use low_view::app::review::{self, ReviewWidth};
use low_view::tokens::Tokens;

/// The counts' column: wide enough that the counts line up.
const COUNTS_W: f32 = 64.0;
/// The weight bar, from `review_keep_all_from`.
const WEIGHT_W: f32 = 32.0;

/// Review mode's rail width: as dragged, within its limits.
pub(super) fn rail_width(st: &ChangesUi) -> f32 {
    let l = &Tokens::get().layout;
    st.rail_w
        .unwrap_or(l.review_rail)
        .clamp(l.review_rail_min, l.review_rail_max)
}

/// The index at the top of the scroll: a list named "Files"; past `review_index_files` the
/// first ten and "Show all n files".
pub(super) fn list(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>) {
    let look = look(ui);
    let t = look.tokens();
    let files = &cx.state.changes;
    let limit = t.limits.review_index_files;
    let shown = if st.all_files || files.len() <= limit + 1 {
        files.len()
    } else {
        limit
    };
    let resp = ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::List)
            .accessibility_label(names::FILES),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(t.space.sp4);
            let largest = largest(files);
            let w = ui.available_width();
            for f in files.iter().take(shown) {
                ui.push_id(("index", f.path.as_str()), |ui| {
                    row(ui, st, cx, f, w, largest, false)
                });
            }
            if shown < files.len() {
                let words = format!("Show all {} files", files.len());
                let (_, r) = ui.allocate_space(vec2(w, look.size.review_index_row));
                let mut slot = ui.new_child(
                    UiBuilder::new()
                        .max_rect(r.shrink2(vec2(t.space.sp8, 0.0)))
                        .layout(egui::Layout::left_to_right(Align::Center)),
                );
                let b = slot.add(Button::new(words).small().ghost());
                st.remember(b.id);
                if b.clicked() {
                    st.all_files = true;
                }
            }
            ui.add_space(t.space.sp4);
        },
    );
    let rect = resp.response.rect;
    if ui.is_rect_visible(rect) {
        ui.painter().hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, look.colors().border_subtle),
        );
    }
    if st.reveal_index {
        ui.scroll_to_rect(rect, Some(Align::TOP));
        st.reveal_index = false;
    }
}

/// Review mode's rail (1.13): the index rows in their own scroll, grouped by top-level
/// folder from `review_rail_group_from` files, resizable from its edge.
pub(super) fn rail(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, rect: Rect) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.background);
        ui.painter().vline(
            rect.right() - t.stroke.hairline / 2.0,
            rect.y_range(),
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt("review-rail")
            .max_rect(rect)
            .layout(egui::Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    crate::ui::widgets::scroll::show(
        &mut child,
        crate::ui::widgets::scroll::vertical("review-rail"),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.scope_builder(
                UiBuilder::new()
                    .accessibility_role(Role::List)
                    .accessibility_label(names::FILES),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(t.space.sp4);
                    let files = &cx.state.changes;
                    let largest = largest(files);
                    let group = files.len() >= t.limits.review_rail_group_from;
                    let w = ui.available_width();
                    let mut head: Option<&str> = None;
                    for f in files {
                        let top = f.path.split_once('/').map_or("", |(d, _)| d);
                        if group && head != Some(top) {
                            head = Some(top);
                            folder_head(ui, if top.is_empty() { "/" } else { top }, w);
                        }
                        ui.push_id(("rail", f.path.as_str()), |ui| {
                            row(ui, st, cx, f, w, largest, true)
                        });
                    }
                },
            );
        },
    );
    grip(ui, st, rect);
}

/// A 24 pt folder head of the rail, in `micro`.
fn folder_head(ui: &mut Ui, name: &str, w: f32) {
    let look = look(ui);
    let c = look.colors();
    let (_, r) = ui.allocate_space(vec2(w, 24.0));
    if ui.is_rect_visible(r) {
        let g = look.layout(
            ui.ctx(),
            name,
            Type::Micro,
            c.text_muted,
            Fit::Truncate(w - 24.0),
        );
        ui.painter().galley(
            pos2(r.left() + 12.0, r.bottom() - g.size().y - 4.0),
            g,
            c.text_muted,
        );
    }
}

/// The rail's grip: 6 wide on its edge, the resize cursor and an `accent` line after the
/// dwell; a drag resizes within the limits, a double click restores 240.
fn grip(ui: &mut Ui, st: &mut ChangesUi, rect: Rect) {
    let look = look(ui);
    let t = look.tokens();
    let half = t.size.fixed.resize_grip / 2.0;
    let line = rect.right() - 0.5;
    let area = Rect::from_x_y_ranges(line - half..=line + half, rect.y_range());
    let id = ui.scope_id().with("review-rail-grip");
    let resp = ui.interact(area, id, Sense::click_and_drag() - Sense::FOCUSABLE);
    let lit = crate::ui::panes::dwell(ui.ctx(), id, resp.hovered()) || resp.dragged();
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
        st.rail_w = None;
    } else if resp.dragged()
        && let Some(p) = resp.interact_pointer_pos()
    {
        st.rail_w = Some((p.x - rect.left()).round());
    }
}

/// The largest file's changed lines, for the weight bars.
fn largest(files: &[FileChangeSummary]) -> u32 {
    files.iter().map(|f| f.added + f.removed).max().unwrap_or(0)
}

/// One index row (28, `r.sm` hover and selected layers inset 4): the state glyph, the name,
/// the folder (cut at its head), the kind word, the drafted comments, the weight bar from
/// 420, and the counts in their column. A button named by the path.
fn row(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    w: f32,
    largest: u32,
    rail: bool,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let class = if rail {
        ReviewWidth::S
    } else {
        ReviewWidth::of(w)
    };
    let h = look.size.review_index_row;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let kind = file_kind(st, f);
    let hunks = hunks_of(st, f);
    let kept = kept_of(st, cx, f);
    let comments = cx.drafts_of(&f.path);
    let current = st.current.as_ref().is_some_and(|cur| cur.0 == f.path);
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let layer = rect.shrink2(vec2(4.0, 1.0));
        let radius = theme::corner(t.radius.sm);
        if current && rail {
            p.rect_filled(layer, radius, c.selected);
        }
        if press.hover > 0.0 {
            p.rect_filled(layer, radius, c.hover.gamma_multiply(press.hover));
        }
        let y = rect.center().y;
        let mut x = rect.left() + t.space.sp12;
        // The state glyph: a ring, a half ring, or a check.
        let s = 12.0;
        let all = hunks.is_some_and(|n| n > 0 && kept >= n);
        let glyph_at = pos2(x + s / 2.0, y);
        if all {
            icons::paint(&p, Glyph::Check, glyph_at, s, c.success_quiet);
        } else if kept > 0 {
            icons::paint(&p, Glyph::HalfRing, glyph_at, s, c.text_muted);
        } else {
            p.circle_stroke(glyph_at, s / 2.0 - 1.5, Stroke::new(1.25, c.text_muted));
        }
        x += s + t.space.sp8;
        let right = rect.right() - t.space.sp8;
        let counts = counts_galleys(&look, &ctx, f);
        let counts_left = right - COUNTS_W;
        let weight = class.wide() && !rail && largest > 0;
        let mut end = counts_left - t.space.sp8;
        if weight {
            let bar = Rect::from_min_size(pos2(end - WEIGHT_W, y - 2.0), vec2(WEIGHT_W, 4.0));
            paint_weight(&p, &look, bar, f, largest);
            end = bar.left() - t.space.sp8;
        }
        // The comment mark.
        if comments > 0 {
            let g = look.layout(
                &ctx,
                comments.to_string(),
                Type::Micro,
                c.accent,
                Fit::Extend,
            );
            let mw = 12.0 + 2.0 + g.size().x;
            let mx = end - mw;
            icons::paint(&p, Icon::Chat, pos2(mx + 6.0, y), 12.0, c.accent);
            p.galley(pos2(mx + 14.0, y - g.size().y / 2.0), g, c.accent);
            end = mx - t.space.sp8;
        }
        // The kind word and what commands did ("new · by a command").
        let word = review::kind_words(kind, f);
        let word_g = (class.folders() && !word.is_empty())
            .then(|| look.layout(&ctx, word, Type::Micro, c.text_muted, Fit::Extend));
        let word_w = word_g.as_ref().map_or(0.0, |g| g.size().x + t.space.sp8);
        // Name first, then the folder (which gives way first), then the kind word.
        let (name, folder) = review::index_row(&f.path);
        let name_ty = if current { Type::UiMedium } else { Type::Ui };
        let room = (end - x - word_w).max(0.0);
        let name_g = look.layout(&ctx, name, name_ty, c.text, Fit::Truncate(room));
        p.galley(pos2(x, y - name_g.size().y / 2.0), name_g.clone(), c.text);
        let mut after = x + name_g.size().x + t.space.sp8;
        if class.folders() && !folder.is_empty() && end - word_w - after > 24.0 {
            let shown = elide_head(&look, &ctx, folder, Type::Small, end - word_w - after);
            let g = look.layout(&ctx, shown, Type::Small, c.text_muted, Fit::Extend);
            let gw = g.size().x;
            p.galley(pos2(after, y - g.size().y / 2.0), g, c.text_muted);
            after += gw + t.space.sp8;
        }
        if let Some(g) = word_g {
            p.galley(pos2(after, y - g.size().y / 2.0), g, c.text_muted);
        }
        // The counts, right-aligned in their column.
        let mut cx_right = right;
        for (g, color) in counts.into_iter().rev() {
            cx_right -= g.size().x;
            p.galley(pos2(cx_right, y - g.size().y / 2.0), g, color);
            cx_right -= t.space.sp6;
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, layer, t.radius.sm, &look);
        }
    }
    let value = review::tagged_value(
        review::index_value(kind, f.added, f.removed, kept, hunks, comments),
        f,
    );
    let path = f.path.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(path.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Row)
    });
    tooltip::show(&resp, &f.path, None);
    st.remember(resp.id);
    if resp.clicked() {
        st.go_file(cx, &f.path);
    }
}

/// `+21` and `−6`, quiet, in tabular figures; a count of 0 is left out.
fn counts_galleys(
    look: &Look,
    ctx: &egui::Context,
    f: &FileChangeSummary,
) -> Vec<(std::sync::Arc<egui::Galley>, egui::Color32)> {
    let c = look.colors();
    let mut out = Vec::new();
    if f.added > 0 {
        out.push((
            look.layout_numbers(
                ctx,
                format!("+{}", f.added),
                Type::Small,
                c.diff_add_quiet,
                Fit::Extend,
            ),
            c.diff_add_quiet,
        ));
    }
    if f.removed > 0 {
        out.push((
            look.layout_numbers(
                ctx,
                format!("\u{2212}{}", f.removed),
                Type::Small,
                c.diff_del_quiet,
                Fit::Extend,
            ),
            c.diff_del_quiet,
        ));
    }
    out
}

/// The 32 x 4 weight bar: added and removed, scaled by square root to the largest file.
fn paint_weight(p: &egui::Painter, look: &Look, bar: Rect, f: &FileChangeSummary, largest: u32) {
    let c = look.colors();
    let total = (f.added + f.removed) as f32;
    let scale = (total / largest as f32).sqrt();
    let w = bar.width() * scale;
    if total <= 0.0 || w <= 0.0 {
        return;
    }
    let add_w = w * f.added as f32 / total;
    let radius = theme::corner(1.0);
    let x = bar.right() - w;
    p.rect_filled(
        Rect::from_min_size(pos2(x, bar.top()), vec2(add_w, bar.height())),
        radius,
        c.diff_add_quiet,
    );
    p.rect_filled(
        Rect::from_min_size(pos2(x + add_w, bar.top()), vec2(w - add_w, bar.height())),
        radius,
        c.diff_del_quiet,
    );
}

/// A folder cut at its head, so its last parts stay: "…/lexer/".
pub(super) fn elide_head(
    look: &Look,
    ctx: &egui::Context,
    text: &str,
    ty: Type,
    max: f32,
) -> String {
    if look.text_width(ctx, text, ty) <= max {
        return text.to_string();
    }
    for (i, _) in text.char_indices().skip(1) {
        let s = format!("\u{2026}{}", &text[i..]);
        if look.text_width(ctx, &s, ty) <= max {
            return s;
        }
    }
    "\u{2026}".to_string()
}
