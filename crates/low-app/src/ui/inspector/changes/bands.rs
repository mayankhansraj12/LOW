//! The Review tab's bands (plan-design-pass 1.3, 1.8, 1.13): the summary bar with its review
//! track and view menu, review mode's header band in its place, and the send bar.

use super::{
    ChangesUi, Ctx, HunkId, InspectorAction, ReviewAction, go_next, go_to_files, keep_all, totals,
};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Look, Type, look};
use crate::ui::widgets::{
    Button, IconButton, Keys, Menu, MenuEntry, MenuItem, Popover, Segmented, focus_ring, painter,
    tooltip,
};
use egui::{
    Align, Key, KeyboardShortcut, Layout, Modifiers, Rect, Response, Role, Sense, Stroke, Ui,
    UiBuilder, WidgetInfo, pos2, vec2,
};
use low_view::app::UiAction;
use low_view::app::review::{self, ReviewWidth, Split};

/// Review mode's header band (1.13).
const BAND_H: f32 = 44.0;

/// A segment of the review track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seg {
    Open,
    Kept,
    Cursor,
}

/// The track's segments, by file: kept or not, and the cursor's hunk.
fn segments(st: &ChangesUi, cx: &Ctx<'_>) -> Vec<Vec<Seg>> {
    cx.state
        .changes
        .iter()
        .map(|f| match st.diffs.get(&f.path) {
            Some(d) => d
                .hunks
                .iter()
                .map(|h| {
                    if st
                        .current
                        .as_ref()
                        .is_some_and(|c| c.0 == f.path && c.1 == h.key)
                    {
                        Seg::Cursor
                    } else if cx.kept(&f.path, &h.key) {
                        Seg::Kept
                    } else {
                        Seg::Open
                    }
                })
                .collect(),
            None => {
                let n = f.hunks.unwrap_or(0) as usize;
                let kept = super::kept_of(st, cx, f);
                (0..n)
                    .map(|i| if i < kept { Seg::Kept } else { Seg::Open })
                    .collect()
            }
        })
        .filter(|v: &Vec<Seg>| !v.is_empty())
        .collect()
}

/// The width the track takes for `segs` at most `max` wide.
fn track_width(segs: &[Vec<Seg>], max: f32) -> f32 {
    let n: usize = segs.iter().map(Vec::len).sum();
    if n == 0 {
        return 0.0;
    }
    if n > look_limits().review_track_segments {
        return max;
    }
    let gaps = gaps_of(segs);
    let w = ((max - gaps) / n as f32).clamp(4.0, 12.0);
    n as f32 * w + gaps
}

fn look_limits() -> &'static low_view::tokens::Limits {
    &low_view::tokens::Tokens::get().limits
}

/// 2 between the hunks of a file, 6 between files.
fn gaps_of(segs: &[Vec<Seg>]) -> f32 {
    let inner: usize = segs.iter().map(|f| f.len().saturating_sub(1)).sum();
    inner as f32 * 2.0 + segs.len().saturating_sub(1) as f32 * 6.0
}

/// Paint the review track at `left`, centred on `y`: one static block per hunk (6 high,
/// radius 2), or past `review_track_segments` one bar filled to the kept share.
fn paint_track(p: &egui::Painter, look: &Look, segs: &[Vec<Seg>], left: f32, y: f32, max: f32) {
    let c = look.colors();
    let n: usize = segs.iter().map(Vec::len).sum();
    if n == 0 {
        return;
    }
    let all_kept = segs.iter().flatten().all(|s| *s == Seg::Kept);
    let color = |s: Seg| match (all_kept, s) {
        (true, _) => c.success,
        (_, Seg::Cursor) => c.accent,
        (_, Seg::Kept) => c.text_muted,
        (_, Seg::Open) => c.border,
    };
    let radius = theme::corner(2.0);
    if n > look_limits().review_track_segments {
        let r = Rect::from_min_size(pos2(left, y - 3.0), vec2(max, 6.0));
        p.rect_filled(r, radius, c.border);
        let kept = segs.iter().flatten().filter(|s| **s == Seg::Kept).count();
        let share = kept as f32 / n as f32;
        if share > 0.0 {
            let k = Rect::from_min_size(r.min, vec2(max * share, 6.0));
            p.rect_filled(k, radius, if all_kept { c.success } else { c.text_muted });
        }
        return;
    }
    let w = ((max - gaps_of(segs)) / n as f32).clamp(4.0, 12.0);
    let mut x = left;
    for (i, file) in segs.iter().enumerate() {
        if i > 0 {
            x += 6.0 - 2.0;
        }
        for s in file {
            let r = Rect::from_min_size(pos2(x, y - 3.0), vec2(w, 6.0));
            p.rect_filled(r, radius, color(*s));
            x += w + 2.0;
        }
    }
}

/// The track and its words: one button, "Next hunk to review" (N), its value the full
/// summary. Under the pointer it gets the `hover` layer and an arrow after the words.
fn track_button(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &Ctx<'_>,
    class: ReviewWidth,
    max_w: f32,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let segs = segments(st, cx);
    let (kept, all) = totals(st, cx);
    let files = cx.state.changes.len();
    let words = match all {
        Some(n) if n > 0 && !class.words() => review::fraction(kept, n),
        _ => review::summary_short(kept, all, files),
    };
    let value = match all {
        Some(n) if n > 0 => review::summary(kept, n, cx.drafts()),
        _ => review::summary_short(kept, all, files),
    };
    let track_max = class.track_max();
    let tw = track_width(&segs, track_max);
    let pad = t.space.sp6;
    let arrow = t.size.fixed.icon_sm;
    let gap = if tw > 0.0 { t.space.sp8 } else { 0.0 };
    let room = (max_w - 2.0 * pad - tw - gap - arrow - t.space.sp4).max(24.0);
    let f = super::super::weighted(Type::Small, 500, c.text, ui);
    let g = theme::layout_format(&ctx, words.clone(), f, Fit::Truncate(room));
    let size = vec2(
        2.0 * pad + tw + gap + g.size().x + t.space.sp4 + arrow,
        t.size.fixed.hit_min,
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = press.rect(rect);
        if press.hover > 0.0 {
            p.rect_filled(
                r,
                theme::corner(t.radius.sm),
                c.hover.gamma_multiply(press.hover),
            );
        }
        if press.press > 0.0 {
            p.rect_filled(
                r,
                theme::corner(t.radius.sm),
                c.pressed.gamma_multiply(press.press),
            );
        }
        let y = r.center().y;
        paint_track(
            &p,
            &look,
            &segs,
            r.left() + pad,
            y,
            track_max.min(tw.max(1.0)),
        );
        let ink = motion::mix(c.text, c.text_strong, press.hover);
        let x = r.left() + pad + tw + gap;
        p.galley(pos2(x, y - g.size().y / 2.0), g.clone(), ink);
        if press.hover > 0.0 {
            icons::paint(
                &p,
                Icon::ArrowDown,
                pos2(x + g.size().x + t.space.sp4 + arrow / 2.0, y),
                arrow,
                c.text_muted.gamma_multiply(press.hover),
            );
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, rect, t.radius.sm, &look);
        }
    }
    resp.widget_info(|| WidgetInfo {
        label: Some(names::NEXT_HUNK.to_string()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    tooltip::show(&resp, "Next hunk to review", Some(&Keys::words(&["N"])));
    st.remember(resp.id);
    resp
}

/// The summary bar (1.3), or in review mode its header band (1.13).
pub(super) fn summary(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    order: &[HunkId],
    pane_w: f32,
) {
    if cx.mode {
        band(ui, st, cx, order, pane_w);
        return;
    }
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let class = ReviewWidth::of(w);
    let (_, rect) = ui.allocate_space(vec2(w, look.size.review_summary));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.background);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    let inner = Rect::from_min_max(
        pos2(rect.left() + t.space.sp12 - t.space.sp6, rect.top()),
        pos2(rect.right() - t.space.sp8, rect.bottom()),
    );
    let keep = Button::new(names::KEEP_ALL).small().ghost();
    let menu_w = t.size.fixed.hit_min;
    let right_w = menu_w
        + if class.wide() {
            keep.width(ui) + t.space.sp4
        } else {
            0.0
        };
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    let next = track_button(
        &mut row,
        st,
        cx,
        class,
        inner.width() - right_w - t.space.sp8,
    );
    if next.clicked() {
        go_next(st, cx, order);
    }
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt("review-summary-right")
            .max_rect(Rect::from_min_max(
                pos2(inner.right() - right_w, inner.top()),
                inner.max,
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = t.space.sp4;
    if class.wide() {
        let k = right.add(keep);
        st.remember(k.id);
        if k.clicked() {
            keep_all(st, cx, order);
        }
    }
    view_menu(&mut right, st, cx, order);
}

/// Review mode's header band (1.13): "‹ Chat", "Review", the track and its words, then
/// "Unified | Split", "Keep all", the view menu and the toggle that leaves.
fn band(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId], pane_w: f32) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = band_rect(ui, w);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp8;
    back(&mut row, st, cx.out);
    super::super::text(
        &mut row,
        "Review",
        Type::UiStrong,
        c.text_strong,
        Fit::Extend,
    );
    // The right side's width first.
    let keep = Button::new(names::KEEP_ALL).small().ghost();
    let hit = t.size.fixed.hit_min;
    let seg_w = 150.0;
    let right_w = seg_w + keep.width(ui) + 2.0 * hit + 3.0 * t.space.sp8;
    let room = (rect.right() - t.space.sp8 - right_w - row.cursor().left() - t.space.sp8).max(0.0);
    let next = track_button(&mut row, st, cx, ReviewWidth::of(pane_w.max(560.0)), room);
    if next.clicked() {
        go_next(st, cx, order);
    }
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt("review-band-right")
            .max_rect(Rect::from_min_max(
                pos2(rect.right() - t.space.sp8 - right_w, rect.top()),
                pos2(rect.right() - t.space.sp8, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    right.spacing_mut().item_spacing.x = t.space.sp8;
    // "Unified | Split": the layout in force; a choice is remembered.
    let mut layout = usize::from(cx.split);
    let before = layout;
    right.scope(|ui| {
        ui.set_max_width(seg_w);
        let r = ui.add(Segmented::new(
            names::DIFF_LAYOUT,
            &mut layout,
            [names::UNIFIED, names::SPLIT],
        ));
        st.remember(r.id);
    });
    if layout != before {
        let mut p = cx.prefs;
        p.split = if layout == 1 {
            Split::Split
        } else {
            Split::Unified
        };
        st.set_prefs(cx, p);
    }
    let k = right.add(keep);
    st.remember(k.id);
    if k.clicked() {
        keep_all(st, cx, order);
    }
    view_menu(&mut right, st, cx, order);
    mode_toggle(&mut right, st, cx.out, true);
}

/// The band's rect, on `background` with its bottom hairline.
fn band_rect(ui: &mut Ui, w: f32) -> (Response, Rect) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, BAND_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.background);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    (resp, rect)
}

/// Review mode's band with no changes: the way back and the toggle.
pub(super) fn empty_band(ui: &mut Ui, out: &mut Vec<InspectorAction>) {
    let look = look(ui);
    let t = look.tokens();
    let w = ui.available_width();
    let (_, rect) = band_rect(ui, w);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    let mut st = ChangesUi::default();
    back(&mut row, &mut st, out);
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt("review-band-right")
            .max_rect(Rect::from_min_max(
                pos2(
                    rect.right() - t.space.sp8 - t.size.fixed.hit_min,
                    rect.top(),
                ),
                pos2(rect.right() - t.space.sp8, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    mode_toggle(&mut right, &mut st, out, true);
}

/// "‹ Chat": leaves review mode.
fn back(ui: &mut Ui, st: &mut ChangesUi, out: &mut Vec<InspectorAction>) {
    let b = ui.add(Button::new("Chat").small().ghost().icon(Icon::ChevronLeft));
    ui.ctx()
        .accesskit_node_builder(b.id, |n| n.set_label(names::BACK_TO_CHAT));
    tooltip::show(&b, names::BACK_TO_CHAT, Some(&Keys::words(&["Esc"])));
    st.remember(b.id);
    if b.clicked() {
        out.push(InspectorAction::Ui(UiAction::Review(ReviewAction::Mode(
            false,
        ))));
    }
}

/// The review mode toggle, pressed while it is on (E).
pub(in crate::ui::inspector) fn mode_toggle(
    ui: &mut Ui,
    st: &mut ChangesUi,
    out: &mut Vec<InspectorAction>,
    on: bool,
) {
    let icon = if on { Icon::Collapse } else { Icon::Expand };
    let resp = ui.add(
        IconButton::new(icon, names::REVIEW_MODE)
            .toggled(on)
            .shortcut(Keys::words(&["E"])),
    );
    st.remember(resp.id);
    if resp.clicked() {
        out.push(InspectorAction::Ui(UiAction::Review(ReviewAction::Mode(
            !on,
        ))));
    }
}

/// The view menu, "Review options" (1.3), and the keys' popover it opens.
fn view_menu(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, order: &[HunkId]) {
    let ctx = ui.ctx().clone();
    let resp = ui.add(IconButton::new(Icon::More, names::REVIEW_OPTIONS).menu());
    st.remember(resp.id);
    let p = cx.prefs;
    let entries = [
        MenuEntry::item(names::KEEP_ALL),
        MenuItem::new("Revert all\u{2026}").destructive().into(),
        MenuEntry::Separator,
        MenuItem::new(names::WRAP_LONG_LINES)
            .keys(Keys::words(&["W"]))
            .into(),
        MenuEntry::item(names::TRIM_INDENT),
        MenuEntry::Separator,
        MenuEntry::item(names::FOLD_KEPT),
        MenuEntry::item(names::EXPAND_ALL),
        MenuEntry::Separator,
        MenuItem::new(names::GO_TO_FILES)
            .keys(Keys::words(&["F"]))
            .into(),
        MenuItem::new(names::REVIEW_MODE)
            .keys(Keys::words(&["E"]))
            .into(),
        MenuItem::new(names::KEYBOARD_SHORTCUTS)
            .keys(Keys::words(&["?"]))
            .into(),
    ];
    let chosen = Menu::new(&entries)
        .checked(3, p.wrap)
        .checked(4, p.trim)
        .checked(6, !st.unfold_kept)
        .checked(10, cx.mode)
        .show(ui, &resp);
    match chosen {
        Some(0) => keep_all(st, cx, order),
        Some(1) => st.all_open = true,
        Some(3) => {
            let mut n = p;
            n.wrap = !n.wrap;
            st.set_prefs(cx, n);
        }
        Some(4) => {
            let mut n = p;
            n.trim = !n.trim;
            st.set_prefs(cx, n);
        }
        Some(6) => st.unfold_kept = !st.unfold_kept,
        Some(7) => {
            st.unfold_kept = true;
            st.closed.clear();
            for f in &cx.state.changes {
                st.opened.insert(f.path.clone());
            }
        }
        Some(9) => go_to_files(st, cx),
        Some(10) => cx.act(ReviewAction::Mode(!cx.mode)),
        Some(11) => st.keys_open = true,
        _ => {}
    }
    // The keys (?): a popover under the menu's button.
    let keys_id = resp.id.with("keys");
    if st.keys_open && !Popover::is_open(&ctx, keys_id) {
        Popover::open(&ctx, keys_id);
    }
    if Popover::is_open(&ctx, keys_id) {
        let anchor = ui.interact(resp.rect, keys_id, Sense::hover());
        Popover::new(&anchor, names::KEYBOARD_SHORTCUTS).show(ui, keys_table);
        if !Popover::is_open(&ctx, keys_id) {
            st.keys_open = false;
        }
    } else {
        st.keys_open = false;
    }
}

/// The table of ui-spec.md 7.1 for the Review tab.
fn keys_table(ui: &mut Ui) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let send = Keys::of(KeyboardShortcut::new(Modifiers::COMMAND, Key::Enter)).text();
    let shift = |k: Key| Keys::of(KeyboardShortcut::new(Modifiers::SHIFT, k)).text();
    let files = format!("{}  {}", shift(Key::N), shift(Key::P));
    let more = format!("{}  {}", shift(Key::ArrowDown), shift(Key::ArrowUp));
    let keep = format!("A  {}", shift(Key::A));
    let rows: [(&str, &str); 13] = [
        ("N  P", "Next and previous hunk"),
        (&files, "Next and previous file"),
        ("Down  Up", "Move the line cursor"),
        (&more, "Choose more lines"),
        (&keep, "Keep the hunk, keep the file"),
        ("X", "Revert the hunk"),
        ("C", "Comment on the lines"),
        ("O", "Open the file at the line"),
        ("W", "Wrap long lines"),
        ("F", "Go to the file list"),
        ("E", "Review mode"),
        (&send, "Send the comments"),
        ("Esc", "Close, clear the lines, leave"),
    ];
    ui.spacing_mut().item_spacing.y = t.space.sp4;
    for (k, what) in rows {
        ui.horizontal(|ui| {
            let g = look.layout(ui.ctx(), k, Type::CodeSmall, c.text_muted, Fit::Extend);
            let (r, _) = ui.allocate_exact_size(vec2(88.0, g.size().y), Sense::hover());
            ui.painter().galley(r.min, g, c.text_muted);
            super::super::text(ui, what, Type::Small, c.text, Fit::Extend);
        });
    }
}

/// Whether the send bar shows: while there is a draft or an open comment field.
pub(super) fn send_shown(st: &ChangesUi, cx: &Ctx<'_>) -> bool {
    cx.drafts() > 0 || st.editing.is_some()
}

/// The send bar (1.8): "Send n comments to LOW" (Mod+Enter), the panel's one primary
/// button, and "n drafts ▾" with the drafts' popover.
pub(super) fn send_bar(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, look.size.review_send));
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.surface);
        ui.painter().hline(
            rect.x_range(),
            rect.top() + t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    let inner = rect.shrink2(vec2(t.space.sp12, 0.0));
    let drafts = cx.drafts();
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let label = if drafts > 0 {
        review::send_label(drafts)
    } else {
        "Send comments to LOW".to_string()
    };
    let send = Button::new(label)
        .small()
        .primary()
        .keycap(Keys::of(KeyboardShortcut::new(
            Modifiers::COMMAND,
            Key::Enter,
        )));
    let send = if drafts > 0 {
        send
    } else {
        send.disabled("Add a comment first")
    };
    let b = row.add(send);
    let said = review::summary(0, 0, drafts);
    ctx.accesskit_node_builder(b.id, |n| {
        n.set_label(names::SEND_COMMENTS);
        n.set_value(said);
    });
    st.remember(b.id);
    if b.clicked() && drafts > 0 {
        cx.act(ReviewAction::Send {
            session: cx.session.clone(),
        });
    }
    let mut right = ui.new_child(
        UiBuilder::new()
            .id_salt("review-send-right")
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center)),
    );
    if cx.state.busy && cx.width < t.layout.review_keep_all_from {
        super::super::text(
            &mut right,
            "sent when the turn ends",
            Type::Small,
            c.text_muted,
            Fit::Extend,
        );
        return;
    }
    if drafts == 0 {
        return;
    }
    let words = if drafts == 1 {
        "1 draft".to_string()
    } else {
        format!("{drafts} drafts")
    };
    let d = right.add(Button::new(words).small().ghost().menu());
    ctx.accesskit_node_builder(d.id, |n| n.set_label(names::DRAFTS));
    st.remember(d.id);
    if let Some(Some(act)) =
        Popover::new(&d, names::DRAFTS).show(&right, |ui| drafts_list(ui, st, cx))
    {
        match act {
            DraftAct::Go(path, line) => {
                let key = st.diffs.get(&path).and_then(|df| {
                    df.hunks
                        .iter()
                        .find(|h| {
                            let a = h.new_start.min(h.old_start.max(1));
                            let z = (h.new_start + h.new_lines).max(h.old_start + h.old_lines);
                            (a..=z).contains(&line)
                        })
                        .map(|h| h.key.clone())
                });
                match key {
                    Some(k) => st.go((path, k)),
                    None => st.go_file(cx, &path),
                }
                Popover::close(&ctx, d.id);
            }
            DraftAct::Drop(i) => {
                if let Some(c) = cx.review.and_then(|r| r.drafts.get(i)).cloned() {
                    cx.act(ReviewAction::DropComment {
                        session: cx.session.clone(),
                        path: c.path,
                        line: c.line,
                        side: c.side,
                    });
                }
            }
            DraftAct::DropAll => {
                let all: Vec<_> = cx.review.map(|r| r.drafts.clone()).unwrap_or_default();
                for c in all {
                    cx.act(ReviewAction::DropComment {
                        session: cx.session.clone(),
                        path: c.path,
                        line: c.line,
                        side: c.side,
                    });
                }
                st.discard_asked = false;
                Popover::close(&ctx, d.id);
            }
        }
    }
}

/// What the drafts' popover asked for.
enum DraftAct {
    Go(String, u32),
    Drop(usize),
    DropAll,
}

/// The drafts, each as `path:line` and its first line, with its trash button; "Discard
/// all…" at the foot, which asks once more.
fn drafts_list(ui: &mut Ui, st: &mut ChangesUi, cx: &Ctx<'_>) -> Option<DraftAct> {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let mut act = None;
    let drafts = cx.review.map(|r| r.drafts.clone()).unwrap_or_default();
    ui.spacing_mut().item_spacing.y = t.space.sp4;
    for (i, d) in drafts.iter().enumerate() {
        ui.push_id(("draft", i), |ui| {
            let w = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(w, 40.0), Sense::click());
            let press = Motion::press(ui.ctx(), resp.id, resp.hovered(), false);
            let text_w = w - 28.0 - t.space.sp8;
            if ui.is_rect_visible(rect) {
                let p = ui.painter();
                if press.hover > 0.0 {
                    p.rect_filled(
                        rect,
                        theme::corner(t.radius.sm),
                        c.hover.gamma_multiply(press.hover),
                    );
                }
                let place = format!("{}:{}", d.path, d.line);
                let g = look.layout(
                    ui.ctx(),
                    place,
                    Type::CodeSmall,
                    c.text_muted,
                    Fit::Truncate(text_w),
                );
                p.galley(pos2(rect.left() + 4.0, rect.top() + 2.0), g, c.text_muted);
                let first = d.text.lines().next().unwrap_or_default().to_string();
                let g = look.layout(ui.ctx(), first, Type::Ui, c.text, Fit::Truncate(text_w));
                p.galley(pos2(rect.left() + 4.0, rect.top() + 20.0), g, c.text);
            }
            let label = format!("{}:{}", d.path, d.line);
            let text = d.text.clone();
            resp.widget_info(|| WidgetInfo {
                label: Some(label.clone()),
                current_text_value: Some(text.clone()),
                ..WidgetInfo::new(Role::Button)
            });
            if resp.clicked() {
                act = Some(DraftAct::Go(d.path.clone(), d.line));
            }
            let x = Rect::from_center_size(
                pos2(rect.right() - 14.0, rect.center().y),
                vec2(24.0, 24.0),
            );
            let mut slot = ui.new_child(UiBuilder::new().max_rect(x));
            if slot
                .add(IconButton::new(Icon::Trash, names::DELETE_COMMENT).small())
                .clicked()
            {
                act = Some(DraftAct::Drop(i));
            }
        });
    }
    ui.add_space(t.space.sp4);
    let all = if st.discard_asked {
        ui.add(
            Button::new(format!("Discard {}", drafts.len()))
                .small()
                .danger_solid(),
        )
    } else {
        ui.add(Button::new("Discard all\u{2026}").small().danger())
    };
    if all.clicked() {
        if st.discard_asked {
            act = Some(DraftAct::DropAll);
        } else {
            st.discard_asked = true;
        }
    }
    act
}
