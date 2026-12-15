//! A file's section (plan-design-pass 1.5, 1.6, 1.9, 1.10): its sticky header, then its
//! hunks, each a quiet header with Keep and Revert always drawn and its lines; or the row a
//! binary, deleted, failed or loading file shows instead.

use super::notes::{self, Gap};
use super::{
    ChangesUi, Ctx, FileDiff, Filter, InspectorAction, QUEUED, REVERTING, ReviewAction,
    ReviewComment, SKELETON_AFTER_S, Selection, comment_on_selection, file_kind, hunks_of,
    keep_file, kept_of, open_editor, reference, revert, shown_lines, under,
};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::{self, Motion};
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::diff::{self, Grid, LineClasses, LineLayout, Pick, ReviewLines};
use crate::ui::widgets::{
    Button, IconButton, Keys, Menu, MenuEntry, MenuItem, Popover, focus_ring, painter, tooltip,
};
use egui::{
    Align, Layout, Rect, Response, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use low_types::FileChangeSummary;
use low_view::app::review::{self, FileKind, Hunk, ReviewWidth};
use low_view::format::{DiffKind, DiffLine};
use low_view::motion::Curve;
use std::ops::Range;

/// The room of a section whose diff is on its way.
const LOADING_H: f32 = 72.0;
/// A row that says something instead of lines (binary, deleted, failed, too large).
const ROW_H: f32 = 28.0;
/// "Changed since you opened it."
const CHANGED_H: f32 = 24.0;
/// The foot of a long hunk.
const FOOT_H: f32 = 28.0;
/// The cursor's rail.
const RAIL_W: f32 = 2.0;
/// Hunk headers start their label here (1.2: padding 0 6 0 24).
const HUNK_PAD_L: f32 = 24.0;
/// Keep and Revert are 24 x 24.
const ACTION: f32 = 24.0;

/// One file: its header, which sticks to the top while its hunks scroll, then its body.
/// Far from the view it is only room of its last height.
pub(super) fn section(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    view: Rect,
) {
    let look = look(ui);
    let header_h = look.size.review_file;
    let w = ui.available_width();
    let top = ui.cursor().top();
    let kind = file_kind(st, f);
    let last_h = st.heights.get(&f.path).copied().unwrap_or_else(|| {
        header_h
            + if st.diffs.contains_key(&f.path) || !st.is_open(f) {
                0.0
            } else {
                LOADING_H
            }
    });
    let margin = view.height();
    let near = top < view.bottom() + margin && top + last_h > view.top() - margin;
    let target = st.reveal.as_ref().is_some_and(|r| r.path == f.path);
    // Its diff, when it nears the view, or is wanted whole.
    if (near || target || st.keep_on_load.contains(&f.path)) && st.asked.is_none() && st.wants(f) {
        st.ask(cx.now, cx.state, f, cx.out);
    }
    if !near && !target {
        ui.allocate_space(vec2(w, last_h));
        return;
    }
    let hunks = hunks_of(st, f);
    let kept = kept_of(st, cx, f);
    let comments = cx.drafts_of(&f.path);
    let value = review::tagged_value(
        review::index_value(kind, f.added, f.removed, kept, hunks, comments),
        f,
    );
    let path = f.path.clone();
    let resp = ui.scope_builder(
        UiBuilder::new()
            .accessibility_role(Role::Group)
            .accessibility_label(path.clone()),
        |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let (_, slot) = ui.allocate_space(vec2(w, header_h));
            // Sticky: down to the view's top, but not past the section's end.
            let end = slot.top() + last_h;
            let y = view
                .top()
                .max(slot.top())
                .min(end - header_h)
                .max(slot.top());
            let at = Rect::from_min_size(pos2(slot.left(), y), slot.size());
            let stuck = y > slot.top() + 0.5;
            header(ui, st, cx, f, at, stuck, kind, hunks, kept);
            if st
                .reveal
                .as_ref()
                .is_some_and(|r| r.path == f.path && r.key.is_none())
            {
                ui.scroll_to_rect(slot, Some(Align::TOP));
                st.reveal = None;
            }
            // The body is clipped under the header that sticks above it.
            let mut clip = ui.clip_rect();
            clip.min.y = clip.min.y.max(at.bottom());
            ui.scope(|ui| {
                ui.set_clip_rect(clip);
                body(ui, st, cx, f, kind);
            });
        },
    );
    let h = resp.response.rect.height().max(header_h);
    if (h - last_h).abs() > 0.5 {
        st.heights.insert(f.path.clone(), h);
    }
    ui.ctx()
        .accesskit_node_builder(resp.response.id, |n| n.set_value(value));
}

/// What a file's menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileAct {
    Open,
    Copy,
    Mention,
    Keep,
    Filter(Filter),
    Fold,
    Revert,
}

/// The file header (1.5): the chevron, the name (a button that opens the file at its first
/// change), the folder and the kind word, flexible space that folds the section, the
/// counts, the hunk fraction or a check, "Keep file" and "Revert…" from 480, and "File
/// actions"; on `surface`, sticky.
#[allow(clippy::too_many_arguments)]
fn header(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    rect: Rect,
    stuck: bool,
    kind: FileKind,
    hunks: Option<usize>,
    kept: usize,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let class = ReviewWidth::of(cx.width);
    let open = st.is_open(f);
    // The header's own surface: a click folds the section; its context menu is the file's.
    let back = ui.interact(rect, ui.scope_id().with("header"), Sense::CLICK);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 0.0, c.surface);
        p.hline(
            rect.x_range(),
            rect.bottom() - t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
        if stuck {
            let s = Rect::from_min_size(rect.left_bottom(), vec2(rect.width(), 3.0));
            p.rect_filled(s, 0.0, c.shadow.gamma_multiply(0.35));
        }
        // The chevron, in a 20 wide box at the left, turning as the section folds.
        let turn = Motion::tween(
            &ctx,
            ui.scope_id().with("chevron"),
            if open { 1.0 } else { 0.0 },
            t.motion.fast_ms,
            Curve::enter(),
        );
        let chevron = if turn > 0.5 {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        };
        let hot = back.hovered();
        icons::paint(
            p,
            chevron,
            pos2(rect.left() + 4.0 + 10.0, rect.center().y),
            12.0,
            if hot { c.text } else { c.text_muted },
        );
    }
    let all_kept = hunks.is_some_and(|n| n > 0 && kept >= n);
    let queued = st.is_reverting(&f.path);
    // The right side, measured first, drawn after the name in reading order.
    let hit = 24.0;
    let gap = t.space.sp4;
    let inline = review::file_actions_at(cx.width);
    let keep_b = Button::new(names::KEEP_FILE).small().ghost();
    let revert_word = match kind {
        FileKind::Created => "Delete\u{2026}",
        FileKind::Deleted => "Restore\u{2026}",
        _ => "Revert\u{2026}",
    };
    let revert_name = match kind {
        FileKind::Created => names::DELETE_FILE,
        FileKind::Deleted => names::RESTORE_FILE,
        _ => names::REVERT_FILE,
    };
    let revert_b = Button::new(revert_word).small().ghost();
    // A file too large to keep has no revert: the button says why (plan-windows-shell 2.4).
    let unkept = review::unkept_line(f.unkept);
    let revert_b = match (&unkept, queued) {
        (Some(why), _) => revert_b.disabled(why),
        (None, true) => revert_b.disabled(QUEUED),
        (None, false) => revert_b,
    };
    let inline_w = if inline {
        keep_b.width(ui) + revert_b.width(ui) + 2.0 * gap
    } else {
        0.0
    };
    let counts = counts_text(f);
    let counts_g = (!counts.is_empty()).then(|| {
        let mut job = egui::text::LayoutJob::default();
        if f.added > 0 {
            job.append(
                &format!("+{}", f.added),
                0.0,
                look.numbers_format(Type::Small, c.diff_add_quiet),
            );
        }
        if f.removed > 0 {
            job.append(
                &format!("\u{2212}{}", f.removed),
                if f.added > 0 { t.space.sp4 } else { 0.0 },
                look.numbers_format(Type::Small, c.diff_del_quiet),
            );
        }
        ctx.fonts_mut(|fo| fo.layout_job(job))
    });
    let fraction = match (queued, hunks) {
        (true, _) => Some(QUEUED.to_string()),
        (false, Some(n)) if n > 0 && !all_kept && class.folders() => {
            Some(review::fraction(kept, n))
        }
        _ => None,
    };
    let fraction_g = fraction
        .as_ref()
        .map(|s| look.layout_numbers(&ctx, s.clone(), Type::Micro, c.text_muted, Fit::Extend));
    let check_w = if all_kept && !queued { 12.0 + gap } else { 0.0 };
    let right_w = hit
        + inline_w
        + fraction_g
            .as_ref()
            .map_or(0.0, |g| g.size().x + t.space.sp8)
        + check_w
        + counts_g.as_ref().map_or(0.0, |g| g.size().x + t.space.sp8);
    let left = rect.left() + 4.0 + 20.0;
    let right = rect.right() - 6.0;
    let room = (right - right_w - left - t.space.sp8).max(24.0);
    // The name: opens the file at its first change, or at the line chosen.
    let line = file_line(st, f);
    let (name, folder) = review::index_row(&f.path);
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_max(
                pos2(left, rect.top()),
                pos2(left + room, rect.bottom()),
            ))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp6;
    let open_b = name_button(&mut row, name, &f.path, room, all_kept, line);
    st.remember(open_b.id);
    if open_b.clicked() {
        cx.act(ReviewAction::Open {
            session: cx.session.clone(),
            path: f.path.clone(),
            line,
        });
    }
    let after = row.cursor().left();
    let end = left + room;
    if class.folders() && ui.is_rect_visible(rect) {
        let p = ui.painter();
        let y = rect.center().y;
        let mut x = after;
        if !folder.is_empty() && end - x > 24.0 {
            let shown = super::index::elide_head(&look, &ctx, folder, Type::Small, end - x);
            let g = look.layout(&ctx, shown, Type::Small, c.text_muted, Fit::Extend);
            let gw = g.size().x;
            p.galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
            x += gw + t.space.sp6;
        }
        // The kind word and what commands did ("new · by a command").
        let word = review::kind_words(kind, f);
        if !word.is_empty() {
            let g = look.layout(
                &ctx,
                word,
                Type::Micro,
                c.text_muted,
                Fit::Truncate(end - x),
            );
            p.galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
        }
    }
    // The right side, from the right edge.
    let y = rect.center().y;
    let mut x = right;
    let more_rect = Rect::from_center_size(pos2(x - hit / 2.0, y), vec2(hit, hit));
    x -= hit;
    let mut inline_rects = None;
    if inline {
        let rw = revert_b.width(ui);
        let kw = keep_b.width(ui);
        let r_rect =
            Rect::from_min_max(pos2(x - gap - rw, rect.top()), pos2(x - gap, rect.bottom()));
        let k_rect = Rect::from_min_max(
            pos2(r_rect.left() - gap - kw, rect.top()),
            pos2(r_rect.left() - gap, rect.bottom()),
        );
        x = k_rect.left();
        inline_rects = Some((k_rect, r_rect));
    }
    if let Some(g) = &fraction_g {
        x -= t.space.sp8 + g.size().x;
        let at = Rect::from_min_size(pos2(x, y - g.size().y / 2.0), g.size());
        if ui.is_rect_visible(rect) {
            ui.painter().galley(at.min, g.clone(), c.text_muted);
        }
        if queued {
            // "revert queued" is read too.
            let r = ui.interact(at, ui.scope_id().with("queued"), Sense::hover());
            r.widget_info(|| WidgetInfo::labeled(Role::Label, true, QUEUED));
        }
    }
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if all_kept && !queued {
            x -= gap + 12.0;
            let pop = Motion::tween_from(
                &ctx,
                ui.scope_id().with("kept-pop"),
                Some(t.motion.pop_scale),
                1.0,
                t.motion.base_ms,
                Curve::enter(),
            );
            icons::paint(
                p,
                Glyph::Check,
                pos2(x + 6.0, y),
                12.0 * pop,
                c.success_quiet,
            );
        }
        if let Some(g) = &counts_g {
            x -= t.space.sp8 + g.size().x;
            p.galley(pos2(x, y - g.size().y / 2.0), g.clone(), c.text);
        }
    }
    // "Keep file" and "Revert…" from 480, then "File actions".
    let undo_id = ui.scope_id().with("revert-file");
    let mut anchor_rect = more_rect;
    if let Some((k_rect, r_rect)) = inline_rects {
        let mut slot = ui.new_child(
            UiBuilder::new()
                .id_salt("file-keep")
                .max_rect(k_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let k = slot.add(keep_b);
        st.remember(k.id);
        if k.clicked() {
            keep_file(st, cx, &f.path);
        }
        let mut slot = ui.new_child(
            UiBuilder::new()
                .id_salt("file-revert")
                .max_rect(r_rect)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let u = slot.add(revert_b);
        ctx.accesskit_node_builder(u.id, |n| n.set_label(revert_name));
        st.remember(u.id);
        anchor_rect = u.rect;
        if u.clicked() {
            st.prompt = Some(f.path.clone());
            Popover::open(&ctx, undo_id);
        }
    }
    let mut slot = ui.new_child(
        UiBuilder::new()
            .id_salt("file-more")
            .max_rect(more_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let more = slot.add(
        IconButton::new(Icon::More, names::FILE_ACTIONS)
            .small()
            .menu(),
    );
    st.remember(more.id);
    // The file's menu, from its button and as the header's context menu (7.5).
    let (entries, acts) = file_menu(st, f, kind, queued, hunks, open);
    let filter = st.filters.get(&f.path).copied().unwrap_or_default();
    let chosen = with_checks(Menu::new(&entries), &acts, filter)
        .show(&mut slot, &more)
        .or_else(|| with_checks(Menu::new(&entries), &acts, filter).context(ui, &back));
    if back.clicked() && !back.secondary_clicked() {
        st.set_open(f, !open);
    }
    let line_now = line;
    match chosen.and_then(|i| acts.get(i).copied().flatten()) {
        Some(FileAct::Open) => cx.act(ReviewAction::Open {
            session: cx.session.clone(),
            path: f.path.clone(),
            line: line_now,
        }),
        Some(FileAct::Copy) => cx.out.push(InspectorAction::Copy(f.path.clone())),
        Some(FileAct::Mention) => cx
            .out
            .push(InspectorAction::Mention(reference(&f.path, None))),
        Some(FileAct::Keep) => keep_file(st, cx, &f.path),
        Some(FileAct::Filter(x)) => {
            st.filters.insert(f.path.clone(), x);
        }
        Some(FileAct::Fold) => st.set_open(f, !open),
        Some(FileAct::Revert) => {
            st.prompt = Some(f.path.clone());
            Popover::open(&ctx, undo_id);
        }
        None => {}
    }
    // The revert popover asks first (6.9).
    if Popover::is_open(&ctx, undo_id) {
        let anchor = ui.interact(anchor_rect, undo_id, Sense::hover());
        let answer = Popover::new(&anchor, revert_name)
            .show(ui, |ui| revert::prompt(ui, f, cx.state.busy))
            .flatten();
        if let Some(yes) = answer {
            if yes {
                st.revert_as(cx.state, &f.path, false, cx.out);
            }
            st.prompt = None;
            Popover::close(&ctx, undo_id);
        }
    }
}

/// The file menu's entries and what each does.
fn file_menu(
    st: &ChangesUi,
    f: &FileChangeSummary,
    kind: FileKind,
    queued: bool,
    hunks: Option<usize>,
    open: bool,
) -> (Vec<MenuEntry<'static>>, Vec<Option<FileAct>>) {
    let mut e: Vec<MenuEntry<'static>> = Vec::new();
    let mut a: Vec<Option<FileAct>> = Vec::new();
    let mut push = |entry: MenuEntry<'static>, act: Option<FileAct>| {
        e.push(entry);
        a.push(act);
    };
    push(
        MenuItem::new("Open in the editor")
            .keys(Keys::words(&["O"]))
            .into(),
        Some(FileAct::Open),
    );
    push(MenuEntry::item("Copy path"), Some(FileAct::Copy));
    push(
        MenuEntry::item("Mention in the message"),
        Some(FileAct::Mention),
    );
    push(MenuEntry::Separator, None);
    let keep = MenuItem::new(names::KEEP_FILE).keys(Keys::of(egui::KeyboardShortcut::new(
        egui::Modifiers::SHIFT,
        egui::Key::A,
    )));
    let keep = if hunks == Some(0) {
        keep.disabled("No hunks")
    } else {
        keep
    };
    push(keep.into(), Some(FileAct::Keep));
    if st.diffs.get(&f.path).is_some_and(|d| !d.hunks.is_empty()) && kind != FileKind::Created {
        push(MenuEntry::Separator, None);
        push(
            MenuEntry::item(names::ALL_LINES),
            Some(FileAct::Filter(Filter::All)),
        );
        push(
            MenuEntry::item("Only added lines"),
            Some(FileAct::Filter(Filter::Added)),
        );
        push(
            MenuEntry::item("Only removed lines"),
            Some(FileAct::Filter(Filter::Removed)),
        );
    }
    if kind != FileKind::Binary {
        let word = match (kind, open) {
            (FileKind::Deleted, false) => "Show the lines",
            (_, false) => "Open the section",
            (_, true) => "Fold the section",
        };
        push(MenuEntry::item(word), Some(FileAct::Fold));
    }
    // A file too large to keep has no revert (plan-windows-shell 2.4).
    if !review::can_revert(f) {
        return (e, a);
    }
    push(MenuEntry::Separator, None);
    let revert = MenuItem::new(review::revert_label(f)).destructive();
    let revert = if queued {
        revert.disabled(QUEUED)
    } else {
        revert
    };
    push(revert.into(), Some(FileAct::Revert));
    (e, a)
}

/// The file menu's radios, checked by the file's filter.
fn with_checks<'a>(m: Menu<'a>, acts: &[Option<FileAct>], filter: Filter) -> Menu<'a> {
    let mut m = m;
    for (i, a) in acts.iter().enumerate() {
        if let Some(FileAct::Filter(x)) = a {
            m = m.checked(i, *x == filter);
        }
    }
    m
}

/// "+21 −6" as words.
fn counts_text(f: &FileChangeSummary) -> String {
    match (f.added, f.removed) {
        (0, 0) => String::new(),
        (a, 0) => format!("+{a}"),
        (0, r) => format!("\u{2212}{r}"),
        (a, r) => format!("+{a} \u{2212}{r}"),
    }
}

/// The line the name opens the file at: the line chosen, the cursor's hunk, else the first.
fn file_line(st: &ChangesUi, f: &FileChangeSummary) -> Option<u32> {
    st.selection
        .as_ref()
        .filter(|s| s.path == f.path)
        .and_then(|s| super::selection_line(st, s))
        .or_else(|| {
            st.current
                .as_ref()
                .filter(|c| c.0 == f.path)
                .and_then(|c| st.diffs.get(&f.path)?.hunk(&c.1).map(|h| h.line()))
        })
        .or_else(|| st.diffs.get(&f.path)?.hunks.first().map(|h| h.line()))
}

/// The name in `ui_medium` `text_strong`: a button, "Open {path}", underlined in `accent`
/// under the pointer.
fn name_button(
    ui: &mut Ui,
    name: &str,
    path: &str,
    room: f32,
    quiet: bool,
    line: Option<u32>,
) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let rest = if quiet { c.text_muted } else { c.text_strong };
    let g = look.layout(&ctx, name, Type::UiMedium, rest, Fit::Truncate(room));
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x, 24.0), Sense::click());
    let press = Motion::press(
        &ctx,
        resp.id,
        resp.hovered(),
        resp.is_pointer_button_down_on(),
    );
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let at = pos2(rect.left(), rect.center().y - g.size().y / 2.0);
        p.galley_with_override_text_color(at, g.clone(), rest);
        if press.hover > 0.0 {
            let y = at.y + g.size().y - 1.0;
            p.hline(
                at.x..=at.x + g.size().x,
                y,
                Stroke::new(t.stroke.hairline, c.accent.gamma_multiply(press.hover)),
            );
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, rect.expand(2.0), t.radius.sm, &look);
        }
    }
    let label = names::fill(names::OPEN_PATH, &[("path", path)]);
    let value = line.map(|l| format!("line {l}"));
    resp.widget_info(|| WidgetInfo {
        label: Some(label.clone()),
        current_text_value: value.clone(),
        ..WidgetInfo::new(Role::Button)
    });
    let tip = match line {
        Some(l) => format!("Open {path} at line {l}"),
        None => format!("Open {path}"),
    };
    tooltip::show(&resp, &tip, Some(&Keys::words(&["O"])));
    resp
}

/// A row that says something instead of lines: an optional glyph, the words, and ghost
/// buttons after them. Returns the buttons' responses.
fn say_row(
    ui: &mut Ui,
    st: &mut ChangesUi,
    words: &str,
    icon: Option<(Icon, egui::Color32)>,
    buttons: &[&str],
    h: f32,
) -> (Rect, Vec<Response>) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, h));
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp12, 0.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp6;
    if let Some((i, color)) = icon {
        let (r, _) = row.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icons::paint(row.painter(), i, r.center(), 14.0, color);
    }
    let b_w: f32 = buttons
        .iter()
        .map(|b| Button::new(*b).small().ghost().width(&row) + t.space.sp6)
        .sum();
    let room = (row.available_width() - b_w).max(0.0);
    if !words.is_empty() {
        super::super::text(
            &mut row,
            words,
            Type::Small,
            c.text_muted,
            Fit::Truncate(room),
        );
    }
    let resps = buttons
        .iter()
        .map(|b| {
            let r = row.add(Button::new(*b).small().ghost());
            st.remember(r.id);
            r
        })
        .collect();
    (rect, resps)
}

/// What is under the header: the hunks; a row for a binary file, a deleted one folded, a
/// file too large; placeholder lines while its diff is on its way; or "Could not load the
/// diff." with "Try again" and its details.
fn body(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, f: &FileChangeSummary, kind: FileKind) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let w = ui.available_width();
    if st.changed.contains_key(&f.path) {
        say_row(
            ui,
            st,
            "Changed since you opened it. Showing the new diff.",
            None,
            &[],
            CHANGED_H,
        );
    }
    // A command changed it while it was too large to keep: there are no lines to show,
    // and it cannot be reverted (plan-windows-shell 2.4).
    if let Some(line) = review::unkept_line(f.unkept).filter(|_| st.is_open(f)) {
        let pad = t.space.sp12;
        ui.add_space(t.space.sp6);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            super::super::text(
                ui,
                &line,
                Type::Small,
                c.text_muted,
                Fit::Wrap((w - 2.0 * pad).max(0.0)),
            );
        });
        ui.add_space(t.space.sp6);
        return;
    }
    if !st.is_open(f) {
        if kind == FileKind::Deleted {
            // Folded: one row, a click shows the lines.
            let words = format!(
                "{} lines deleted",
                low_view::format::count(f.removed as u64)
            );
            let (rect, _) = say_row(ui, st, &words, None, &[], ROW_H);
            let r = ui.interact(rect, ui.scope_id().with("deleted-row"), Sense::click());
            if r.hovered() && ui.is_rect_visible(rect) {
                ui.painter().rect_filled(rect, 0.0, c.hover);
            }
            if r.clicked() {
                st.set_open(f, true);
            }
        }
        return;
    }
    let Some(d) = st.diffs.get(&f.path) else {
        if kind == FileKind::Binary {
            say_row(ui, st, "Binary file changed", None, &[], ROW_H);
            return;
        }
        if let Some(failed) = st.failed.get(&f.path).cloned() {
            let open = st.details.contains(&f.path);
            let details = if open { "Hide details" } else { "Details" };
            let buttons: &[&str] = if failed.reason.is_some() {
                &["Try again", details]
            } else {
                &["Try again"]
            };
            let (_, b) = say_row(
                ui,
                st,
                "Could not load the diff.",
                Some((Icon::Alert, c.warning_quiet)),
                buttons,
                ROW_H,
            );
            if b.first().is_some_and(|r| r.clicked()) {
                st.ask(cx.now, cx.state, f, cx.out);
            }
            if b.get(1).is_some_and(|r| r.clicked()) {
                if open {
                    st.details.remove(&f.path);
                } else {
                    st.details.insert(f.path.clone());
                }
            }
            if let Some(reason) = failed.reason.filter(|_| open) {
                say_row(ui, st, &reason, None, &[], 24.0);
            }
            return;
        }
        // Quiet placeholder lines once it has taken 150 ms (5.16); still, so a diff that is
        // slow to come draws no frames meanwhile.
        let (_, rect) = ui.allocate_space(vec2(w, LOADING_H));
        let since = st
            .asked
            .as_ref()
            .filter(|a| a.path == f.path)
            .map_or(cx.now, |a| a.at);
        if cx.now - since < SKELETON_AFTER_S {
            ui.ctx()
                .request_repaint_after_secs((since + SKELETON_AFTER_S - cx.now).max(0.0) as f32);
        } else if ui.is_rect_visible(rect) {
            let code_x = review::number_col_w(3) + review::MARKER_W;
            let code_w = (w - code_x - review::CODE_PAD_RIGHT).max(0.0);
            let p = ui.painter();
            for (i, frac) in [0.62_f32, 0.8, 0.45].iter().enumerate() {
                let y = rect.top() + t.space.sp8 + i as f32 * 18.0;
                let bar = Rect::from_min_size(
                    pos2(rect.left() + code_x, y + 4.0),
                    vec2(code_w * frac, 10.0),
                );
                p.rect_filled(bar, theme::corner(t.radius.xs), c.hover);
            }
        }
        return;
    };
    match d.body {
        super::Body::Binary => {
            say_row(ui, st, "Binary file changed", None, &[], ROW_H);
            return;
        }
        super::Body::TooLarge(n) => {
            let words = format!("Too large to show ({})", low_view::format::bytes(n));
            let (_, b) = say_row(ui, st, &words, None, &["Open in the editor"], ROW_H);
            if b.first().is_some_and(|r| r.clicked()) {
                cx.act(ReviewAction::Open {
                    session: cx.session.clone(),
                    path: f.path.clone(),
                    line: None,
                });
            }
            return;
        }
        super::Body::Lines => {}
    }
    if d.hunks.is_empty() {
        let words = if kind == FileKind::Renamed {
            "Renamed. No lines changed."
        } else {
            "No lines changed"
        };
        say_row(ui, st, words, None, &[], ROW_H);
        return;
    }
    let n = d.hunks.len();
    for k in 0..n {
        let key = st.diffs[&f.path].hunks[k].key.clone();
        ui.push_id(("hunk", k, key.as_str()), |ui| hunk(ui, st, cx, f, k, kind));
    }
    // Comments whose lines are no longer in the diff: at the end of the file.
    let orphans: Vec<ReviewComment> = cx
        .review
        .map(|r| {
            r.drafts_of(&f.path)
                .filter(|c| st.diffs.get(&f.path).is_none_or(|d| under(d, c).is_none()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let code_left = review::number_col_w(3) + review::MARKER_W;
    for (i, comment) in orphans.iter().enumerate() {
        let h = notes::saved_height(ui, comment, w, code_left);
        let (_, rect) = ui.allocate_space(vec2(w, h));
        ui.push_id(("orphan", i), |ui| {
            notes::saved(ui, st, cx, comment, rect, code_left)
        });
    }
}

/// One hunk: its header, then its lines with the comments under them, then the foot of a
/// long one; folded to the header once kept. A new file has no header: its lines are plain.
fn hunk(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    k: usize,
    kind: FileKind,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let path = f.path.as_str();
    let d = &st.diffs[path];
    let h = d.hunks[k].clone();
    let label = d.labels.get(k).cloned().unwrap_or_default();
    let id = Ctx::hunk_id(path, &h.key);
    let kept = cx.kept(path, &h.key);
    let plain = kind == FileKind::Created;
    let muted = kind == FileKind::Deleted;
    let peeking = st.peek.contains(&id);
    let folded = kept && !st.unfold_kept && !peeking && !plain;
    let current = st.current.as_ref() == Some(&id);
    let reverting = st.is_reverting_hunk(path, &h.key);
    let filter = st.filters.get(path).copied().unwrap_or_default();
    let mut shown = shown_lines(d, &h, filter);
    // A new file past `review_new_file_lines`: the first half of that, then "Show all".
    let limit = t.limits.review_new_file_lines;
    let all_lines = shown.len();
    let cut_new = plain && !st.whole.contains(path) && all_lines > limit;
    if cut_new {
        shown.truncate(limit / 2);
    }
    // The lines, owned: the tab changes as they are drawn.
    let owned: Vec<super::Line> = shown.iter().map(|&i| d.lines[i].clone()).collect();
    let digits = d.digits.max(1);
    let rows: Vec<DiffLine<'_>> = owned.iter().map(|l| l.view()).collect();
    let trim = cx.prefs.trim_for(
        cx.width,
        rows.iter()
            .filter(|l| !matches!(l.kind, DiffKind::NoNewline | DiffKind::Hunk))
            .map(|l| l.text),
    );
    let class = ReviewWidth::of(cx.width);
    let layout = LineLayout {
        numbers: if class.two_numbers() { 2 } else { 1 },
        digits,
        wrap: cx.prefs.wrap,
        trim,
        split: cx.split,
        plain,
        muted,
    };
    let adv = diff::code_advance(&ctx, &look);
    let grid = Grid::new(&rows, w, layout, look.line(Type::CodeSmall), adv);
    let numbers = if grid.split { 1 } else { layout.numbers };
    let code_left = f32::from(numbers) * review::number_col_w(layout.digits) + review::MARKER_W;
    let note_w = if grid.split { (w / 2.0).floor() } else { w };
    // What goes under the lines: saved comments, and the field being written.
    let mut gaps: Vec<(usize, f32, bool, Gap)> = Vec::new();
    if let Some(r) = cx.review {
        for comment in r.drafts_of(path) {
            if st
                .editing
                .as_ref()
                .is_some_and(|e| e.path == path && notes::same_place(&e.comment, comment))
            {
                continue;
            }
            if let Some(u) = under(d, comment)
                && let Some(row) = shown.iter().position(|&i| i == u)
            {
                gaps.push((
                    row,
                    notes::saved_height(ui, comment, note_w, code_left),
                    comment.side == review::Side::Old,
                    Gap::Saved(comment.clone()),
                ));
            }
        }
    }
    if let Some(e) = &st.editing
        && e.path == path
        && let Some(row) = shown.iter().position(|&i| i == e.under)
    {
        gaps.push((
            row,
            notes::editor_height(ui, &e.comment.text, note_w, code_left, st.editor_h),
            e.comment.side == review::Side::Old,
            Gap::Editor,
        ));
    }
    gaps.sort_by_key(|g| g.0);
    let body_h = grid.height(gaps.iter().map(|g| g.1));
    let head_h = if plain { 0.0 } else { look.size.review_hunk };
    let foot = !plain && !reverting && rows.len() > t.limits.review_foot_rows;
    let tail_h = if foot { FOOT_H } else { 0.0 } + if cut_new { ROW_H } else { 0.0 };
    // The lines fold on `base_ms` when the hunk is kept or reverted, and open when shown.
    let open = Motion::tween(
        &ctx,
        ui.scope_id().with("open"),
        if folded || reverting { 0.0 } else { 1.0 },
        t.motion.base_ms,
        Curve::enter(),
    );
    let group_rect =
        Rect::from_min_size(ui.cursor().min, vec2(w, head_h + (body_h + tail_h) * open));
    let hot = current || ui.rect_contains_pointer(group_rect);
    st.stats
        .hunks
        .push((path.to_string(), h.key.clone(), grid.columns()));
    let draw = |ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if !plain {
            let first = k == 0 && !st.changed.contains_key(path);
            let head = hunk_header(
                ui,
                st,
                cx,
                f,
                &h,
                HeadLook {
                    label: &label,
                    trim,
                    kept,
                    folded,
                    hot,
                    reverting,
                    first,
                    wide: class.wide(),
                },
            );
            if st
                .reveal
                .as_ref()
                .is_some_and(|r| r.path == path && r.key.as_deref() == Some(h.key.as_str()))
            {
                // Below the sticky header.
                let target = head
                    .translate(vec2(0.0, -look.size.review_file))
                    .union(head);
                ui.scroll_to_rect(target, Some(Align::TOP));
                st.reveal = None;
            }
        } else if st
            .reveal
            .as_ref()
            .is_some_and(|r| r.path == path && r.key.as_deref() == Some(h.key.as_str()))
        {
            let at = Rect::from_min_size(ui.cursor().min, vec2(w, 18.0));
            ui.scroll_to_rect(
                at.translate(vec2(0.0, -look.size.review_file)),
                Some(Align::TOP),
            );
            st.reveal = None;
        }
        if open <= 0.0 {
            return;
        }
        let h_now = (body_h + tail_h) * open;
        let (_, slot) = ui.allocate_space(vec2(w, h_now));
        let mut lines_ui = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(slot.min, vec2(w, body_h + tail_h)))
                .layout(Layout::top_down(Align::Min)),
        );
        lines_ui.set_clip_rect(slot.intersect(ui.clip_rect()));
        if open < 1.0 {
            lines_ui.multiply_opacity(open);
        }
        lines(
            &mut lines_ui,
            st,
            cx,
            f,
            &h,
            &shown,
            &rows,
            &grid,
            &gaps,
            code_left,
        );
        if cut_new {
            let words = format!(
                "Show all {} lines",
                low_view::format::count(all_lines as u64)
            );
            let (_, b) = say_row(&mut lines_ui, st, "", None, &[words.as_str()], ROW_H);
            if b.first().is_some_and(|r| r.clicked()) {
                st.whole.insert(path.to_string());
            }
        }
        if foot {
            hunk_foot(&mut lines_ui, st, cx, path, &h, kept);
        }
    };
    let rect = if plain {
        let top = ui.cursor().top();
        draw(ui, st, cx);
        Rect::from_min_max(
            pos2(ui.min_rect().left(), top),
            pos2(ui.min_rect().right(), ui.cursor().top()),
        )
    } else {
        let name = names::fill(names::HUNK, &[("n", &h.line().to_string())]);
        let value = if reverting {
            if cx.state.busy { QUEUED } else { REVERTING }.to_string()
        } else if kept {
            "kept".to_string()
        } else {
            String::new()
        };
        let group = ui.scope_builder(
            UiBuilder::new()
                .accessibility_role(Role::Group)
                .accessibility_label(name),
            |ui| draw(ui, st, cx),
        );
        let n = st.diffs[path].hunks.len();
        let spoken = review::hunk_value(k + 1, n, &label, &h);
        ctx.accesskit_node_builder(group.response.id, |nb| {
            if value.is_empty() {
                nb.set_description(spoken);
            } else {
                nb.set_value(value);
                nb.set_description(spoken);
            }
        });
        group.response.rect
    };
    // The cursor's rail: 2 pt of `accent` at x = 0, from the header to the last row.
    let rail = Motion::fade(&ctx, ui.scope_id().with("rail"), current, t.motion.fast_ms);
    if rail > 0.0 && ui.is_rect_visible(rect) {
        let r = Rect::from_min_size(rect.min, vec2(RAIL_W, rect.height()));
        ui.painter()
            .rect_filled(r, 0.0, c.accent.gamma_multiply(rail));
    }
}

/// How a hunk header is drawn.
struct HeadLook<'a> {
    label: &'a str,
    trim: u16,
    kept: bool,
    folded: bool,
    /// The pointer is on the hunk, or the cursor.
    hot: bool,
    reverting: bool,
    /// Right under the file header: no hairline above.
    first: bool,
    /// From 420: hover and the cursor show "Keep" and "Revert" in place of the counts.
    wide: bool,
}

/// The hunk header (1.6): the label, the range, the trim chip, the counts, and Keep and
/// Revert, always drawn: quiet at rest, `text` on the hunk; kept, Keep is `success` on
/// `success_soft`. A click on it opens a kept hunk or folds it again.
fn hunk_header(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    h: &Hunk,
    hl: HeadLook<'_>,
) -> Rect {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let w = ui.available_width();
    let path = f.path.as_str();
    let id = Ctx::hunk_id(path, &h.key);
    let (_, rect) = ui.allocate_space(vec2(w, look.size.review_hunk));
    let back = ui.interact(rect, ui.scope_id().with("head"), Sense::CLICK);
    if ui.is_rect_visible(rect) && !hl.first {
        ui.painter().hline(
            rect.x_range(),
            rect.top() + t.stroke.hairline / 2.0,
            Stroke::new(t.stroke.hairline, c.border_subtle),
        );
    }
    if back.clicked() {
        if hl.kept {
            if st.peek.contains(&id) || st.unfold_kept {
                st.peek.remove(&id);
            } else {
                st.peek.insert(id.clone());
            }
        }
        st.current = Some(id.clone());
        st.selection = None;
    }
    let y = rect.center().y;
    let right = rect.right() - 6.0;
    // The actions' room, from the right: Revert and Keep, then the counts or the labels.
    let keep_r = Rect::from_center_size(
        pos2(right - ACTION - 2.0 - ACTION / 2.0, y),
        vec2(ACTION, ACTION),
    );
    let revert_r = Rect::from_center_size(pos2(right - ACTION / 2.0, y), vec2(ACTION, ACTION));
    let show_revert = !hl.folded && !hl.reverting;
    let show_keep = !hl.reverting;
    let labelled = hl.wide && hl.hot && !hl.folded && !hl.reverting;
    let label_fade = Motion::fade(
        &ctx,
        ui.scope_id().with("labels"),
        labelled,
        t.motion.micro_ms,
    );
    let counts = format!("+{} \u{2212}{}", h.added, h.removed);
    let counts_g = look.layout_numbers(&ctx, counts, Type::Small, c.quiet, Fit::Extend);
    let mut f_lab = super::super::weighted(Type::Small, 500, c.text, ui);
    f_lab.color = c.text;
    let keep_lab = theme::layout_format(&ctx, "Keep".into(), f_lab.clone(), Fit::Extend);
    let revert_lab = theme::layout_format(&ctx, "Revert".into(), f_lab, Fit::Extend);
    let labels_w = if hl.wide {
        keep_lab.size().x + revert_lab.size().x + 2.0 * t.space.sp4
    } else {
        0.0
    };
    let reserved = counts_g.size().x.max(labels_w);
    let actions_left = keep_r.left() - t.space.sp8;
    let mut x = rect.left() + HUNK_PAD_L;
    let room_end = actions_left - reserved - t.space.sp8;
    let hot = Motion::fade(&ctx, ui.scope_id().with("hot"), hl.hot, t.motion.micro_ms);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        // The label, mono at weight 500.
        let ink = if hl.folded || hl.reverting {
            c.text_disabled
        } else {
            motion::mix(c.text_muted, c.text, hot)
        };
        let range = h
            .span()
            .trim_start_matches("lines ")
            .trim_start_matches("line ")
            .to_string();
        let range_g = look.layout_numbers(&ctx, range, Type::Small, c.quiet, Fit::Extend);
        let chip = (hl.trim > 0).then(|| {
            look.layout(
                &ctx,
                hl.trim.to_string(),
                Type::Micro,
                c.text_disabled,
                Fit::Extend,
            )
        });
        let tail_w = range_g.size().x
            + t.space.sp8
            + chip
                .as_ref()
                .map_or(0.0, |g| g.size().x + 10.0 + t.space.sp6);
        let label_room = (room_end - x - tail_w).max(24.0);
        let lg = look.layout(
            &ctx,
            hl.label,
            Type::CodeSmall,
            ink,
            Fit::Truncate(label_room),
        );
        p.galley(pos2(x, y - lg.size().y / 2.0), lg.clone(), ink);
        x += lg.size().x + t.space.sp8;
        p.galley(
            pos2(x, y - range_g.size().y / 2.0),
            range_g.clone(),
            c.quiet,
        );
        x += range_g.size().x + t.space.sp6;
        if let Some(g) = chip {
            // "⇥4": a tab mark drawn, then the columns.
            let mark = 10.0;
            let chip_rect = Rect::from_min_size(
                pos2(x, y - g.size().y / 2.0),
                vec2(mark + g.size().x, g.size().y),
            );
            let s = Stroke::new(1.0, c.text_disabled);
            p.hline(x..=x + 6.0, y, s);
            p.line_segment([pos2(x + 4.0, y - 2.5), pos2(x + 6.5, y)], s);
            p.line_segment([pos2(x + 4.0, y + 2.5), pos2(x + 6.5, y)], s);
            p.vline(x + 8.0, (y - 3.5)..=(y + 3.5), s);
            p.galley(pos2(x + mark, chip_rect.top()), g, c.text_disabled);
            let r = ui.interact(chip_rect, ui.scope_id().with("trim"), Sense::hover());
            tooltip::show(
                &r,
                &format!(
                    "{} columns of shared indentation are hidden at this width",
                    hl.trim
                ),
                None,
            );
            x = chip_rect.right() + t.space.sp6;
        }
        if hl.folded {
            let g = look.layout(&ctx, "kept", Type::Small, c.text_muted, Fit::Extend);
            p.galley(pos2(x, y - g.size().y / 2.0), g, c.text_muted);
        }
        if hl.reverting {
            let words = if cx.state.busy { QUEUED } else { REVERTING };
            let g = look.layout(&ctx, words, Type::Small, c.text_muted, Fit::Extend);
            icons::paint(
                p,
                Glyph::Clock,
                pos2(right - g.size().x - 10.0, y),
                12.0,
                c.text_muted,
            );
            p.galley(
                pos2(right - g.size().x, y - g.size().y / 2.0),
                g,
                c.text_muted,
            );
        }
        // The counts, cross-fading with the labels.
        if !hl.folded && !hl.reverting && label_fade < 1.0 {
            let at = pos2(
                actions_left - counts_g.size().x,
                y - counts_g.size().y / 2.0,
            );
            p.galley(
                at,
                counts_g.clone(),
                c.quiet.gamma_multiply(1.0 - label_fade),
            );
        }
    }
    // Keep and Revert.
    let mut keep_rect = keep_r;
    let mut revert_rect = revert_r;
    if labelled {
        revert_rect.min.x -= revert_lab.size().x + t.space.sp4;
        keep_rect = keep_rect.translate(vec2(-(revert_lab.size().x + t.space.sp4), 0.0));
        keep_rect.min.x -= keep_lab.size().x + t.space.sp4;
    }
    if show_keep {
        let k = action(
            ui,
            st,
            keep_rect,
            Act {
                icon: Icon::Check,
                size: 12.0,
                name: names::KEEP_HUNK,
                tip: "Keep hunk",
                key: "A",
                label: labelled.then_some(&keep_lab),
                hot,
                kept: hl.kept,
                danger: false,
            },
        );
        let chosen = st
            .reveal
            .as_ref()
            .is_some_and(|r| r.path == path && r.key.as_deref() == Some(h.key.as_str()));
        // The focus follows the hunk chosen, so the keys go on acting on it.
        if back.clicked() || chosen {
            k.request_focus();
        }
        if k.clicked() {
            st.current = Some(id.clone());
            if hl.kept {
                st.peek.remove(&id);
                cx.act(ReviewAction::Unkeep {
                    session: cx.session.clone(),
                    hunk: id.clone(),
                });
            } else {
                cx.act(ReviewAction::Keep {
                    session: cx.session.clone(),
                    hunks: vec![id.clone()],
                });
            }
        }
    }
    if show_revert {
        let r = action(
            ui,
            st,
            revert_rect,
            Act {
                icon: Icon::Undo,
                size: 14.0,
                name: names::REVERT_HUNK,
                tip: "Revert hunk",
                key: "X",
                label: labelled.then_some(&revert_lab),
                hot,
                kept: false,
                danger: true,
            },
        );
        if r.clicked() {
            st.current = Some(id.clone());
            super::revert_and_go(st, cx, path, &h.key);
        }
    }
    // The hunk's context menu (7.5): Copy · Comment on this hunk · Mention in the message.
    let entries = [
        MenuEntry::item("Copy"),
        MenuEntry::item("Comment on this hunk"),
        MenuEntry::item("Mention in the message"),
    ];
    match Menu::new(&entries).context(ui, &back) {
        Some(0) => {
            let d = &st.diffs[path];
            cx.out
                .push(InspectorAction::Copy(code_of(d, h.lines.clone())));
        }
        Some(1) => {
            st.current = Some(id.clone());
            st.selection = None;
            comment_on_selection(st, cx.review);
        }
        Some(2) => {
            let header = format!(
                "@@ -{},{} +{},{} @@",
                h.old_start, h.old_lines, h.new_start, h.new_lines
            );
            cx.out
                .push(InspectorAction::Mention(reference(path, Some(&header))));
        }
        _ => {}
    }
    rect
}

/// How a hunk action is drawn.
struct Act<'a> {
    icon: Icon,
    size: f32,
    name: &'a str,
    tip: &'a str,
    key: &'a str,
    label: Option<&'a std::sync::Arc<egui::Galley>>,
    /// How much the hunk is under the pointer or the cursor.
    hot: f32,
    /// Keep of a kept hunk: pressed, `success` on `success_soft`.
    kept: bool,
    /// Revert: `error` on `error_soft` under the pointer.
    danger: bool,
}

/// Keep or Revert: an icon in a 24 x 24 box, with its label from 420 on the hunk.
fn action(ui: &mut Ui, st: &mut ChangesUi, rect: Rect, a: Act<'_>) -> Response {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let id = ui.scope_id().with(a.name);
    let resp = ui.interact(rect, id, Sense::click());
    let press = Motion::press(&ctx, id, resp.hovered(), resp.is_pointer_button_down_on());
    if ui.is_rect_visible(rect) {
        let p = painter(ui);
        let r = press.rect(rect);
        let radius = theme::corner(t.radius.sm);
        let rest = motion::mix(c.quiet, c.text, a.hot);
        let ink = if a.kept {
            p.rect_filled(r, radius, c.success_soft);
            c.success
        } else if a.danger && press.hover > 0.0 {
            p.rect_filled(r, radius, c.error_soft.gamma_multiply(press.hover));
            motion::mix(rest, c.error, press.hover)
        } else {
            if press.hover > 0.0 {
                p.rect_filled(r, radius, c.hover.gamma_multiply(press.hover));
            }
            rest
        };
        if press.press > 0.0 {
            p.rect_filled(r, radius, c.pressed.gamma_multiply(press.press));
        }
        let icon_x = r.left() + ACTION / 2.0;
        icons::paint(
            &p,
            a.icon,
            pos2(icon_x, r.center().y),
            a.size * press.scale,
            ink,
        );
        if let Some(g) = a.label {
            p.galley(
                pos2(r.left() + ACTION - 2.0, r.center().y - g.size().y / 2.0),
                g.clone(),
                ink,
            );
        }
        if resp.has_focus() && theme::focus_visible(&ctx) {
            focus_ring(&p, rect, t.radius.sm, &look);
        }
    }
    let name = a.name.to_string();
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
    tooltip::show(&resp, a.tip, Some(&Keys::words(&[a.key])));
    st.remember(resp.id);
    resp
}

/// The foot of a long hunk (1.6): "Comment", "Revert" and "Keep" where the reading ends.
fn hunk_foot(ui: &mut Ui, st: &mut ChangesUi, cx: &mut Ctx<'_>, path: &str, h: &Hunk, kept: bool) {
    let look = look(ui);
    let t = look.tokens();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, FOOT_H));
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(rect.shrink2(vec2(t.space.sp8, 0.0)))
            .layout(Layout::right_to_left(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = t.space.sp4;
    let id = Ctx::hunk_id(path, &h.key);
    let k = row.add(
        Button::new(if kept { "Kept" } else { "Keep" })
            .small()
            .ghost(),
    );
    let r = row.add(Button::new("Revert").small().ghost());
    let c = row.add(Button::new("Comment").small().ghost());
    st.this_frame.extend([k.id, r.id, c.id]);
    if k.clicked() {
        st.current = Some(id.clone());
        if kept {
            cx.act(ReviewAction::Unkeep {
                session: cx.session.clone(),
                hunk: id.clone(),
            });
        } else {
            cx.act(ReviewAction::Keep {
                session: cx.session.clone(),
                hunks: vec![id.clone()],
            });
        }
    }
    if r.clicked() {
        st.current = Some(id.clone());
        super::revert_and_go(st, cx, path, &h.key);
    }
    if c.clicked() {
        st.current = Some(id);
        st.selection = None;
        comment_on_selection(st, cx.review);
    }
}

/// The code of diff lines, without numbers or markers (what Copy copies).
fn code_of(d: &FileDiff, range: Range<usize>) -> String {
    range
        .filter_map(|i| d.lines.get(i))
        .filter(|l| l.is_code())
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// A hunk's lines, the comments under them, and what the pointer does to them.
#[allow(clippy::too_many_arguments)]
fn lines(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    f: &FileChangeSummary,
    h: &Hunk,
    shown: &[usize],
    rows: &[DiffLine<'_>],
    grid: &Grid,
    gaps: &[(usize, f32, bool, Gap)],
    code_left: f32,
) {
    let path = f.path.as_str();
    let look = look(ui);
    let may_color = !(look.low_memory && !look.tokens().low_memory.highlight);
    let gap_sizes: Vec<(usize, f32, bool)> = gaps.iter().map(|g| (g.0, g.1, g.2)).collect();
    let id = ui.scope_id().with("lines");
    let d = &st.diffs[path];
    let k = d.position(&h.key).unwrap_or(h.index as usize);
    let pick_of = |v: &Vec<Vec<Range<usize>>>| -> Vec<Vec<Range<usize>>> {
        shown
            .iter()
            .map(|&i| v.get(i - h.lines.start).cloned().unwrap_or_default())
            .collect()
    };
    let classes: Option<Vec<LineClasses>> = d
        .classes
        .get(k)
        .and_then(|c| c.as_ref())
        .filter(|_| may_color)
        .map(|all| {
            shown
                .iter()
                .map(|&i| all.get(i - h.lines.start).cloned().unwrap_or_default())
                .collect()
        });
    let marks: Option<Vec<Vec<Range<usize>>>> = d.marks.get(k).map(pick_of);
    let selected = st
        .selection
        .as_ref()
        .filter(|s| s.path == path && s.key == h.key)
        .map(|s| {
            let (a, b) = s.range();
            let first = shown.iter().position(|&i| i >= a).unwrap_or(0);
            let last = shown.iter().rposition(|&i| i <= b).unwrap_or(first);
            (first, last)
        });
    let commentable = !st.is_reverting_hunk(path, &h.key);
    let out = ReviewLines::new(rows, grid, path, id)
        .gaps(&gap_sizes)
        .selected(selected)
        .classes(classes.as_deref())
        .marks(
            marks
                .as_deref()
                .filter(|_| !grid.layout.plain && !grid.layout.muted),
        )
        .commentable(commentable)
        .show(ui);
    st.remember(out.response.id);
    st.stats.rows += out.drawn.rows;
    st.stats.continued += out.drawn.continued;
    st.stats.overflow = st.stats.overflow.max(out.drawn.overflow);
    let hid = Ctx::hunk_id(path, &h.key);
    if let Some(pick) = out.pick {
        st.current = Some(hid.clone());
        match pick {
            Pick::Start(k) => {
                st.selection = Some(Selection {
                    path: path.to_string(),
                    key: h.key.clone(),
                    anchor: shown[k],
                    end: shown[k],
                });
            }
            Pick::Extend(k) => {
                let anchor = st
                    .selection
                    .as_ref()
                    .filter(|s| s.path == path && s.key == h.key)
                    .map_or(shown[k], |s| s.anchor);
                st.selection = Some(Selection {
                    path: path.to_string(),
                    key: h.key.clone(),
                    anchor,
                    end: shown[k],
                });
            }
        }
    }
    if let Some(k) = out.comment {
        st.current = Some(hid.clone());
        let (a, b) = match &st.selection {
            Some(s)
                if s.path == path && s.key == h.key && {
                    let (a, b) = s.range();
                    (a..=b).contains(&shown[k])
                } =>
            {
                s.range()
            }
            _ => (shown[k], shown[k]),
        };
        open_editor(st, cx.review, path, a, b);
    }
    // Copy: the lines selected, with the focus in them.
    if out.response.has_focus() {
        let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
        if copy && let Some(s) = st.selection.as_ref().filter(|s| s.path == path) {
            let (a, b) = s.range();
            let d = &st.diffs[path];
            ui.ctx().copy_text(code_of(d, a..b + 1));
        }
    }
    // The comments under the lines.
    for ((_, _, _, gap), rect) in gaps.iter().zip(out.gaps) {
        match gap {
            Gap::Saved(comment) => {
                ui.push_id(("saved", comment.line, comment.side), |ui| {
                    notes::saved(ui, st, cx, comment, rect, code_left)
                });
            }
            Gap::Editor => notes::editor(ui, st, cx, rect, code_left),
        }
    }
}

/// The end of the scroll once every hunk is kept: a check and "All 6 hunks kept.".
pub(super) fn all_kept(ui: &mut Ui, st: &ChangesUi, cx: &Ctx<'_>) {
    let (kept, all) = super::totals(st, cx);
    let Some(n) = all.filter(|n| *n > 0 && kept >= *n) else {
        return;
    };
    let look = look(ui);
    let c = look.colors();
    let w = ui.available_width();
    let (_, rect) = ui.allocate_space(vec2(w, 40.0));
    if ui.is_rect_visible(rect) {
        let words = if n == 1 {
            "The hunk is kept.".to_string()
        } else {
            format!("All {n} hunks kept.")
        };
        let g = look.layout(ui.ctx(), words, Type::Small, c.text_muted, Fit::Extend);
        let total = 12.0 + 6.0 + g.size().x;
        let x = rect.center().x - total / 2.0;
        let y = rect.center().y;
        icons::paint(
            ui.painter(),
            Glyph::Check,
            pos2(x + 6.0, y),
            12.0,
            c.success_quiet,
        );
        ui.painter()
            .galley(pos2(x + 18.0, y - g.size().y / 2.0), g, c.text_muted);
    }
}
