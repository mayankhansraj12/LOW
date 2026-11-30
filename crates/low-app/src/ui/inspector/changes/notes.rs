//! Comments (plan-design-pass 1.8): a saved comment is a tinted note under its line, not a
//! card; the field that writes one opens there too. Esc keeps the text as a draft; only
//! "Cancel" discards it.

use super::{ChangesUi, Ctx, Editing, ReviewAction, ReviewComment, under};
use crate::ui::a11y::names;
use crate::ui::icons::Icon;
use crate::ui::motion::Motion;
use crate::ui::theme::{self, Fit, Type, look};
use crate::ui::widgets::{Button, IconButton, Keys, TextField, painter, tooltip};
use egui::{
    Align, Key, KeyboardShortcut, Layout, Modifiers, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo,
    pos2, vec2,
};

/// What a gap under a line holds.
pub(super) enum Gap {
    Saved(ReviewComment),
    Editor,
}

/// The note's padding, and the room of its two icon buttons at the top right.
const PAD_X: f32 = 8.0;
const PAD_Y: f32 = 6.0;
const ICONS_W: f32 = 2.0 * 20.0 + 4.0;
/// The field's rows: one to eight, as its text needs.
const FIELD_MAX_ROWS: usize = 8;
/// The row under the field: its place, "Cancel" and "Add comment".
const EDITOR_ROW_H: f32 = 28.0;

pub(super) fn same_place(a: &ReviewComment, b: &ReviewComment) -> bool {
    a.path == b.path && a.line == b.line && a.side == b.side
}

/// The note's rect in a gap: from the code column's left edge to 8 from the right, 4 above
/// and below.
fn note_rect(gap: Rect, code_left: f32) -> Rect {
    let left = (gap.left() + code_left).min(gap.right() - 120.0);
    Rect::from_min_max(
        pos2(left, gap.top() + 4.0),
        pos2(gap.right() - 8.0, gap.bottom() - 4.0),
    )
}

/// "lines 58–61" above a comment on several lines; none on one, which its line says.
fn range_words(c: &ReviewComment) -> Option<String> {
    c.end.map(|e| format!("lines {}\u{2013}{e}", c.line))
}

/// A saved comment's height in a gap `w` wide.
pub(super) fn saved_height(ui: &Ui, comment: &ReviewComment, w: f32, code_left: f32) -> f32 {
    let look = look(ui);
    let note = note_rect(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 100.0)),
        code_left,
    );
    let text_w = (note.width() - 2.0 * PAD_X - 2.0 - ICONS_W).max(40.0);
    let g = look.layout(
        ui.ctx(),
        comment.text.trim(),
        Type::Ui,
        look.colors().text,
        Fit::Wrap(text_w),
    );
    let range = if range_words(comment).is_some() {
        look.line(Type::Micro)
    } else {
        0.0
    };
    8.0 + 2.0 * PAD_Y + range + g.size().y.max(look.line(Type::Ui))
}

/// A saved comment under its line: `note_bg`, a 2 pt `accent` rail at its leading edge, its
/// words in `ui`; a click (or Enter) edits it; "Edit comment" and "Delete comment" at its
/// top right, quiet until the pointer or the focus is on it.
pub(super) fn saved(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    comment: &ReviewComment,
    rect: Rect,
    code_left: f32,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let note = note_rect(rect, code_left);
    let resp = ui.interact(note, ui.scope_id().with("note"), Sense::click());
    let hot = Motion::fade(
        &ctx,
        resp.id.with("hot"),
        resp.hovered() || resp.has_focus(),
        t.motion.micro_ms,
    );
    if ui.is_rect_visible(note) {
        let p = painter(ui);
        let radius = theme::corner(t.radius.sm);
        p.rect_filled(note, radius, theme::layer(look.palette.note_bg));
        let rail = Rect::from_min_size(note.min, vec2(2.0, note.height()));
        p.rect_filled(rail, theme::corner(1.0), c.accent);
        let x = note.left() + 2.0 + PAD_X;
        let mut y = note.top() + PAD_Y;
        if let Some(words) = range_words(comment) {
            let g = look.layout(&ctx, words, Type::Micro, c.text_muted, Fit::Extend);
            let gh = g.size().y;
            p.galley(pos2(x, y), g, c.text_muted);
            y += gh.max(look.line(Type::Micro));
        }
        let text_w = (note.width() - 2.0 * PAD_X - 2.0 - ICONS_W).max(40.0);
        let g = look.layout(
            &ctx,
            comment.text.trim(),
            Type::Ui,
            c.text,
            Fit::Wrap(text_w),
        );
        p.galley(pos2(x, y), g, c.text);
        if resp.has_focus() && theme::focus_visible(&ctx) {
            crate::ui::widgets::focus_ring(&p, note, t.radius.sm, &look);
        }
    }
    let words = comment.text.clone();
    resp.widget_info(|| WidgetInfo {
        label: Some(names::COMMENT.to_string()),
        current_text_value: Some(words.clone()),
        ..WidgetInfo::new(Role::Button)
    });
    tooltip::show(&resp, "Edit the comment", None);
    st.remember(resp.id);
    // Edit and delete, at the top right.
    let icons = Rect::from_min_size(
        pos2(note.right() - ICONS_W - 2.0, note.top() + 2.0),
        vec2(ICONS_W, 20.0),
    );
    let mut slot = ui.new_child(
        UiBuilder::new()
            .max_rect(icons)
            .layout(Layout::left_to_right(Align::Center)),
    );
    slot.spacing_mut().item_spacing.x = 4.0;
    slot.multiply_opacity(0.55 + 0.45 * hot);
    let edit = slot.add(IconButton::new(Icon::Edit, names::EDIT_COMMENT).small());
    let drop = slot.add(IconButton::new(Icon::Trash, names::DELETE_COMMENT).small());
    st.this_frame.extend([edit.id, drop.id]);
    if drop.clicked() {
        cx.act(ReviewAction::DropComment {
            session: cx.session.clone(),
            path: comment.path.clone(),
            line: comment.line,
            side: comment.side,
        });
        cx.out
            .push(super::InspectorAction::Toast("Comment deleted".into()));
    } else if (resp.clicked() || edit.clicked())
        && let Some(d) = st.diffs.get(&comment.path)
    {
        let u = under(d, comment).unwrap_or(0);
        st.editing = Some(Editing {
            path: comment.path.clone(),
            under: u,
            comment: comment.clone(),
            fresh: true,
        });
    }
}

/// The field's rows for its text at a width.
fn field_rows(ui: &Ui, text: &str, w: f32) -> usize {
    let look = look(ui);
    let g = look.layout(
        ui.ctx(),
        if text.is_empty() { " " } else { text },
        Type::Ui,
        look.colors().text,
        Fit::Wrap((w - 24.0).max(40.0)),
    );
    (g.rows.len().max(1) + usize::from(text.ends_with('\n'))).clamp(1, FIELD_MAX_ROWS)
}

/// The editor's height in a gap `w` wide: as measured when last drawn, at least.
pub(super) fn editor_height(ui: &Ui, text: &str, w: f32, code_left: f32, last: Option<f32>) -> f32 {
    let look = look(ui);
    let t = look.tokens();
    let note = note_rect(
        Rect::from_min_size(pos2(0.0, 0.0), vec2(w, 100.0)),
        code_left,
    );
    let rows = field_rows(ui, text, note.width());
    let guess = 8.0 + rows as f32 * look.line(Type::Ui) + 2.0 * t.space.sp8 + EDITOR_ROW_H;
    last.map_or(guess, |h| h.max(guess))
}

/// The comment field under its lines (1.8): "Say what to change…", then its place, "Cancel"
/// and "Add comment" (the composer's send key). Esc saves what it holds as a draft and
/// closes, or closes an empty one; only Cancel discards.
pub(super) fn editor(
    ui: &mut Ui,
    st: &mut ChangesUi,
    cx: &mut Ctx<'_>,
    rect: Rect,
    code_left: f32,
) {
    let look = look(ui);
    let t = look.tokens();
    let c = look.colors();
    let ctx = ui.ctx().clone();
    let Some(mut e) = st.editing.take() else {
        return;
    };
    let note = note_rect(rect, code_left);
    let edit_id = ui
        .scope_id()
        .with(("comment-field", &e.path, e.comment.line));
    let focused = ctx.memory(|m| m.has_focus(edit_id));
    let (save_key, esc) = if focused {
        ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        })
    } else {
        (false, false)
    };
    let mut inner = ui.new_child(
        UiBuilder::new()
            .max_rect(note)
            .layout(Layout::top_down(Align::Min)),
    );
    inner.spacing_mut().item_spacing.y = 0.0;
    let rows = field_rows(&inner, &e.comment.text, note.width());
    let field = inner.add(
        TextField::new(&mut e.comment.text, names::COMMENT)
            .multiline(rows)
            .placeholder("Say what to change\u{2026}")
            .id(edit_id),
    );
    if e.fresh {
        field.request_focus();
        e.fresh = false;
    }
    if field.has_focus() {
        // Esc is the tab's (it keeps the text), not a way out of the field.
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                edit_id,
                egui::EventFilter {
                    escape: true,
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            )
        });
    }
    let mut save = save_key;
    let mut cancel = false;
    let place = match (e.comment.end, e.comment.side) {
        (Some(end), _) => format!("Lines {}\u{2013}{end}", e.comment.line),
        (None, low_view::app::review::Side::Old) => format!("Line {}, removed", e.comment.line),
        (None, _) => format!("Line {}", e.comment.line),
    };
    inner.allocate_ui_with_layout(
        vec2(inner.available_width(), EDITOR_ROW_H),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = t.space.sp8;
            let s = ui.add(
                Button::new("Add comment")
                    .small()
                    .keycap(Keys::of(KeyboardShortcut::new(
                        Modifiers::COMMAND,
                        Key::Enter,
                    )))
                    .enabled(!e.comment.text.trim().is_empty()),
            );
            ctx.accesskit_node_builder(s.id, |n| n.set_label(names::SAVE_COMMENT));
            save |= s.clicked();
            let d = ui.add(Button::new("Cancel").small().ghost());
            ctx.accesskit_node_builder(d.id, |n| n.set_label(names::DISCARD_COMMENT));
            cancel |= d.clicked();
            st.this_frame.extend([s.id, d.id]);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                super::super::text(
                    ui,
                    &place,
                    Type::Micro,
                    c.text_muted,
                    Fit::Truncate(ui.available_width()),
                );
            });
        },
    );
    st.remember(field.id);
    // What it took, for the room the next frame leaves it.
    st.editor_h = Some(inner.min_rect().height() + 8.0);
    let has_text = !e.comment.text.trim().is_empty();
    if (save || esc) && has_text {
        // Esc keeps the text: the comment is saved as a draft (ui-spec.md 7.1).
        cx.act(ReviewAction::Comment {
            session: cx.session.clone(),
            comment: e.comment.clone(),
        });
        st.selection = None;
        return;
    }
    if cancel || esc {
        // A saved comment opened for editing goes back as it was; a new one goes.
        return;
    }
    st.editing = Some(e);
}
