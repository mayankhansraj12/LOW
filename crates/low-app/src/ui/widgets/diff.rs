//! The diff view (ui-spec.md 5.23): one component for the approval preview, edit tool cards
//! and the Changes tab, in `code_small` with old and new line numbers and `+` and `−`
//! markers. Built by the composer, status and approvals package (E4), which owns this file;
//! the inspector uses it read-only. Lines and their numbers come from
//! `low_view::format::diff_lines`.
//!
//! - Each line is 18 high. Two number columns, each 32 wide with its number right-aligned 6
//!   before the next column, in `text_disabled`; below 420 wide, one column of 36 with the
//!   new number, or the old one on removed lines. Then a marker column 16 wide and the code.
//! - Added and removed lines are filled across the whole width; a hunk header is 24 high on
//!   the `hover` layer, cut with an ellipsis. File headers are left out.
//! - Lines do not wrap: the code column scrolls sideways as one while numbers and markers
//!   stay. A selection copies the code only.
//! - More than 400 lines: the first 200 and "Show all n lines". A binary file and one larger
//!   than 1 MB say so instead.
//! - Keys with focus in the view: Up and Down scroll a line, Page Up and Page Down a page,
//!   Left and Right sideways, N and P jump to the next and previous hunk.
//!
//! In the Review tab a hunk's lines are a [`HunkLines`]: the same rows, each of which acts
//! (5.23 "In Review"). The row under the pointer lights up and offers the gutter's comment
//! button; a click selects a row, a drag or Shift and a click several; the code is coloured
//! by the language of the file's extension.

use super::button::Button;
use super::chip::Keys;
use super::{focus_ring, painter};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Icon};
use crate::ui::motion::Motion;
use crate::ui::session::code::{self, Class};
use crate::ui::theme::{self, Fit, Look, Type, layout_format, look};
use egui::text::LayoutJob;
use egui::{
    Align, AsIdSalt, EventFilter, Id, IdSalt, Key, Label, Layout, Margin, Modifiers, Painter, Rect,
    Response, Role, ScrollArea, Sense, Ui, UiBuilder, Vec2, Widget, WidgetInfo, pos2, vec2,
};
use low_view::format::{self, DiffKind, DiffLine};
use low_view::tokens::Tokens;
use std::borrow::Cow;
use std::ops::Range;

/// A hunk header is 24 high (ui-spec.md 5.23).
const HUNK_H: f32 = 24.0;
/// A number column of the two-column form; its number ends 6 before the next column.
const NUMBER_W: f32 = 32.0;
/// The one number column of a view narrower than 420.
const ONE_NUMBER_W: f32 = 36.0;
/// The `+` and `−` column.
const MARKER_W: f32 = 16.0;
/// The sideways step of Left and Right, in characters.
const SIDEWAYS_CHARS: f32 = 4.0;
/// Tabs are drawn as this many spaces.
const TAB: &str = "    ";
/// The height of the line that offers the rest of a long diff, and of the sentence shown
/// instead of lines (binary, too large).
const FOOT_H: f32 = 28.0;

/// The minus sign of removed lines.
pub const MINUS: &str = "\u{2212}";

/// What a view shows of a unified diff.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown<'a> {
    /// Its lines; `hidden` more of the `total` are offered by "Show all n lines".
    Lines {
        lines: Vec<DiffLine<'a>>,
        hidden: usize,
        total: usize,
    },
    /// "Binary file changed".
    Binary,
    /// "Too large to show (2.4 MB)", with its size in bytes.
    TooLarge(u64),
}

/// What a view of `unified` shows: of more than 400 lines the first 200, unless `all`.
pub fn shown(unified: &str, all: bool) -> Shown<'_> {
    let limits = &Tokens::get().limits;
    if unified.len() > limits.diff_max_bytes {
        return Shown::TooLarge(unified.len() as u64);
    }
    if format::diff_is_binary(unified) {
        return Shown::Binary;
    }
    let mut lines = format::diff_lines(unified);
    let total = lines.len();
    let hidden = if !all && total > limits.diff_lines {
        lines.truncate(limits.diff_head);
        total - limits.diff_head
    } else {
        0
    };
    Shown::Lines {
        lines,
        hidden,
        total,
    }
}

/// The numbers in a line's columns: old and new, or in the one-column form the new number,
/// or the old one on removed lines.
pub fn numbers(line: &DiffLine<'_>, one_column: bool) -> [Option<u32>; 2] {
    if one_column {
        [line.number(), None]
    } else {
        [line.old, line.new]
    }
}

/// The marker of a line: `+`, `−` or nothing.
pub fn marker(kind: DiffKind) -> Option<&'static str> {
    match kind {
        DiffKind::Added => Some("+"),
        DiffKind::Removed => Some(MINUS),
        _ => None,
    }
}

/// The view's accessible value: lines read as "added: …" and "removed: …".
pub fn spoken(lines: &[DiffLine<'_>]) -> String {
    let mut out = String::new();
    for l in lines {
        if !out.is_empty() {
            out.push('\n');
        }
        match l.kind {
            DiffKind::Added => out.push_str("added: "),
            DiffKind::Removed => out.push_str("removed: "),
            _ => {}
        }
        out.push_str(l.text);
    }
    out
}

/// What a diff view did this frame.
pub struct DiffOutput {
    pub response: Response,
    /// It drew one number column (it was narrower than 420).
    pub one_column: bool,
}

/// Kept between frames, per view.
#[derive(Clone, Copy, Debug, Default)]
struct DiffState {
    /// How far the code column is scrolled sideways.
    sideways: f32,
    /// The vertical scroll offset of the last frame.
    offset: f32,
    /// "Show all n lines" was chosen.
    all: bool,
}

/// A diff view of a unified diff.
pub struct DiffView<'a> {
    unified: &'a str,
    path: Cow<'a, str>,
    max_lines: Option<usize>,
    fill: bool,
    id_salt: Option<IdSalt>,
}

impl<'a> DiffView<'a> {
    /// A view of `unified`, the diff of `path` (its accessible name is "Diff of {path}").
    pub fn new(unified: &'a str, path: impl Into<Cow<'a, str>>) -> Self {
        Self {
            unified,
            path: path.into(),
            max_lines: None,
            fill: false,
            id_salt: None,
        }
    }

    /// At most `n` lines high, then it scrolls (the approval card shows 18).
    pub fn max_lines(mut self, n: usize) -> Self {
        self.max_lines = Some(n);
        self
    }

    /// As high as the space it is in (the Changes tab).
    pub fn fill(mut self) -> Self {
        self.fill = true;
        self
    }

    /// An id of its own, for a view whose place in the layout changes.
    pub fn id_salt(mut self, salt: impl AsIdSalt) -> Self {
        self.id_salt = Some(IdSalt::new(salt));
        self
    }

    /// Draw the view.
    pub fn show(self, ui: &mut Ui) -> DiffOutput {
        let look = look(ui);
        let one_column = format::diff_one_column(ui.available_width());
        let id = match self.id_salt {
            Some(s) => ui.scope_id().with_salt(s),
            None => ui.next_auto_id(),
        }
        .with("low-diff");
        let mut st: DiffState = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_default();
        let response = match shown(self.unified, st.all) {
            Shown::Binary => notice(ui, &look, "Binary file changed", &self.path),
            Shown::TooLarge(n) => {
                let text = format!("Too large to show ({})", format::bytes(n));
                notice(ui, &look, &text, &self.path)
            }
            Shown::Lines {
                lines,
                hidden,
                total,
            } => {
                let resp = self.lines(ui, &look, id, &lines, one_column, &mut st);
                if hidden > 0 {
                    let label = format!("Show all {} lines", format::count(total as u64));
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), FOOT_H), Sense::hover());
                    let pad = look.tokens().space.sp12;
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(pad, 0.0)))
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    if child.add(Button::new(label).ghost().small()).clicked() {
                        st.all = true;
                    }
                }
                resp
            }
        };
        ui.ctx().data_mut(|d| d.insert_temp(id, st));
        DiffOutput {
            response,
            one_column,
        }
    }

    fn lines(
        &self,
        ui: &mut Ui,
        look: &Look,
        id: Id,
        lines: &[DiffLine<'_>],
        one_column: bool,
        st: &mut DiffState,
    ) -> Response {
        let line_h = look.line(Type::CodeSmall);
        let w = ui.available_width();
        // Where each row starts, from the top of the content; the last is the end.
        let mut tops = Vec::with_capacity(lines.len() + 1);
        let mut y = 0.0;
        for l in lines {
            tops.push(y);
            y += if l.kind == DiffKind::Hunk {
                HUNK_H
            } else {
                line_h
            };
        }
        let content_h = y;
        tops.push(content_h);
        let view_h = if self.fill {
            ui.available_height().max(line_h)
        } else if let Some(n) = self.max_lines {
            content_h.min(n as f32 * line_h)
        } else {
            content_h
        };
        let gutter = if one_column {
            ONE_NUMBER_W
        } else {
            2.0 * NUMBER_W
        };
        let code_x = gutter + MARKER_W;
        let code_w = (w - code_x).max(0.0);
        // Code is monospace: the widest line is its characters times one advance.
        let char_w = look.text_width(ui.ctx(), "0", Type::CodeSmall);
        let widest = lines
            .iter()
            .filter(|l| is_code(l.kind))
            .map(|l| display(l.text).chars().count())
            .max()
            .unwrap_or(0) as f32
            * char_w;
        let max_sideways = (widest - code_w).max(0.0);

        let (view, resp) = ui.allocate_exact_size(vec2(w, view_h), Sense::click());
        if resp.clicked() {
            resp.request_focus();
        }
        let mut target = None;
        if resp.has_focus() {
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    EventFilter {
                        vertical_arrows: true,
                        horizontal_arrows: true,
                        tab: false,
                        escape: false,
                    },
                )
            });
            let keys = ui.input_mut(|i| {
                [
                    Key::ArrowUp,
                    Key::ArrowDown,
                    Key::PageUp,
                    Key::PageDown,
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::N,
                    Key::P,
                ]
                .map(|k| f32::from(u8::from(i.consume_key(Modifiers::NONE, k))))
            });
            let [up, down, page_up, page_down, left, right, next, prev] = keys;
            let page = (view_h - line_h).max(line_h);
            let mut v = st.offset + line_h * (down - up) + page * (page_down - page_up);
            let hunk_tops: Vec<f32> = lines
                .iter()
                .zip(&tops)
                .filter(|(l, _)| l.kind == DiffKind::Hunk)
                .map(|(_, y)| *y)
                .collect();
            if next > 0.0
                && let Some(y) = hunk_tops.iter().find(|y| **y > st.offset + 0.5)
            {
                v = *y;
            }
            if prev > 0.0
                && let Some(y) = hunk_tops.iter().rev().find(|y| **y < st.offset - 0.5)
            {
                v = *y;
            }
            let v = v.clamp(0.0, (content_h - view_h).max(0.0));
            if (v - st.offset).abs() > 0.01 {
                target = Some(v);
            }
            st.sideways += SIDEWAYS_CHARS * char_w * (right - left);
        }
        // Sideways: a sideways swipe, or Shift and the wheel, over the view.
        if ui.rect_contains_pointer(view) {
            let dx = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.x));
            st.sideways -= dx;
        }
        st.sideways = st.sideways.clamp(0.0, max_sideways);

        let mut area = ScrollArea::vertical()
            .id_salt(id.with("scroll"))
            .max_height(view_h)
            .auto_shrink([false, true])
            .content_margin(Margin::ZERO);
        if let Some(v) = target {
            area = area.vertical_scroll_offset(v);
        }
        let cols = Columns {
            code_x,
            sideways: st.sideways,
            one_column,
        };
        let mut child = ui.new_child(UiBuilder::new().max_rect(view));
        st.offset = scrolled(&mut child, look, area, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let (content, _) = ui.allocate_exact_size(vec2(w, content_h), Sense::hover());
            let clip = ui.clip_rect();
            let first = tops
                .partition_point(|&top| content.top() + top + HUNK_H < clip.top())
                .min(lines.len());
            let last = tops
                .partition_point(|&top| content.top() + top < clip.bottom())
                .min(lines.len());
            let p = painter(ui);
            let code_col = Rect::from_min_max(
                pos2(content.left() + code_x, clip.top()),
                pos2(content.right(), clip.bottom()),
            );
            let mut code_ui = ui.new_child(UiBuilder::new().max_rect(code_col));
            code_ui.set_clip_rect(code_col.intersect(clip));
            for k in first..last {
                let row = Rect::from_min_size(
                    pos2(content.left(), content.top() + tops[k]),
                    vec2(w, tops[k + 1] - tops[k]),
                );
                draw_line(&mut code_ui, &p, look, &lines[k], row, &cols);
            }
        });

        if ui.is_rect_visible(view) {
            let t = look.tokens();
            let p = painter(ui);
            // A sideways thumb while the pointer is over code wider than its column.
            if max_sideways > 0.0 && ui.rect_contains_pointer(view) {
                let bar = t.size.fixed.scrollbar;
                let thumb_w = (code_w * code_w / widest).max(2.0 * bar);
                let x = view.left() + code_x + (code_w - thumb_w) * (cols.sideways / max_sideways);
                let thumb = Rect::from_min_size(pos2(x, view.bottom() - bar), vec2(thumb_w, bar));
                p.rect_filled(thumb, theme::corner(bar / 2.0), look.colors().border_strong);
            }
            if resp.has_focus() && theme::focus_visible(ui.ctx()) {
                focus_ring(&p, view, 0.0, look);
            }
        }
        name_view(ui, &resp, &self.path, spoken(lines));
        resp
    }
}

impl Widget for DiffView<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        self.show(ui).response
    }
}

/// Where the parts of a row go.
struct Columns {
    /// From the row's left edge to the code.
    code_x: f32,
    /// How far the code is scrolled sideways.
    sideways: f32,
    one_column: bool,
}

/// Lines with numbers and code (not a hunk header or a note).
fn is_code(kind: DiffKind) -> bool {
    matches!(
        kind,
        DiffKind::Context | DiffKind::Added | DiffKind::Removed
    )
}

/// A line's text as drawn: tabs as spaces.
fn display(text: &str) -> Cow<'_, str> {
    if text.contains('\t') {
        Cow::Owned(text.replace('\t', TAB))
    } else {
        Cow::Borrowed(text)
    }
}

/// Show a vertical scroll area with LOW's scroll thumb (ui-spec.md 4.4); returns its offset.
fn scrolled(ui: &mut Ui, look: &Look, area: ScrollArea, add: impl FnOnce(&mut Ui)) -> f32 {
    let c = look.colors();
    let radius = theme::corner(look.tokens().size.fixed.scrollbar / 2.0);
    ui.scope(|ui| {
        let inside = ui.style().clone();
        let wv = &mut ui.visuals_mut().widgets;
        for v in [&mut wv.inactive, &mut wv.hovered, &mut wv.active] {
            v.bg_fill = c.border_strong;
            v.corner_radius = radius;
        }
        area.show(ui, |ui| {
            ui.set_style(inside);
            add(ui)
        })
        .state
        .clamped_offset()
        .y
    })
    .inner
}

/// Draw one row: its fill, numbers, marker and code; or a hunk header, or the note.
fn draw_line(
    code_ui: &mut Ui,
    p: &Painter,
    look: &Look,
    l: &DiffLine<'_>,
    row: Rect,
    cols: &Columns,
) {
    let t = look.tokens();
    let c = look.colors();
    let ctx = code_ui.ctx().clone();
    let y = row.center().y;
    match l.kind {
        DiffKind::Hunk => {
            p.rect_filled(row, 0.0, c.hover);
            let pad = t.space.sp12;
            let room = Fit::Truncate(row.width() - 2.0 * pad);
            let g = look.layout(&ctx, l.text, Type::CodeSmall, c.text_muted, room);
            p.galley(
                pos2(row.left() + pad, y - g.size().y / 2.0),
                g,
                c.text_muted,
            );
        }
        DiffKind::NoNewline => {
            let mut f = look.format(Type::CodeSmall, c.text_muted);
            f.italics = true;
            let room = Fit::Truncate((row.width() - cols.code_x).max(0.0));
            let g = layout_format(&ctx, l.text.to_string(), f, room);
            p.galley(
                pos2(row.left() + cols.code_x, y - g.size().y / 2.0),
                g,
                c.text_muted,
            );
        }
        DiffKind::Context | DiffKind::Added | DiffKind::Removed => {
            let fill = match l.kind {
                DiffKind::Added => Some(c.diff_add_bg),
                DiffKind::Removed => Some(c.diff_del_bg),
                _ => None,
            };
            if let Some(fill) = fill {
                p.rect_filled(row, 0.0, fill);
            }
            let col_w = if cols.one_column {
                ONE_NUMBER_W
            } else {
                NUMBER_W
            };
            for (i, n) in numbers(l, cols.one_column).iter().enumerate() {
                let Some(n) = n else { continue };
                let g = look.layout_numbers(
                    &ctx,
                    n.to_string(),
                    Type::CodeSmall,
                    c.text_disabled,
                    Fit::Extend,
                );
                let right = row.left() + col_w * (i as f32 + 1.0) - t.space.sp6;
                p.galley(
                    pos2(right - g.size().x, y - g.size().y / 2.0),
                    g,
                    c.text_disabled,
                );
            }
            if let Some(m) = marker(l.kind) {
                let color = if l.kind == DiffKind::Added {
                    c.diff_add
                } else {
                    c.diff_del
                };
                let g = look.layout(&ctx, m, Type::CodeSmall, color, Fit::Extend);
                let x = row.left() + cols.code_x - MARKER_W / 2.0;
                p.galley(pos2(x - g.size().x / 2.0, y - g.size().y / 2.0), g, color);
            }
            let text = display(l.text);
            if !text.is_empty() {
                let g = look.layout(
                    &ctx,
                    text.into_owned(),
                    Type::CodeSmall,
                    c.code,
                    Fit::Extend,
                );
                let at = Rect::from_min_size(
                    pos2(
                        row.left() + cols.code_x - cols.sideways,
                        y - g.size().y / 2.0,
                    ),
                    g.size(),
                );
                // A label, so a selection across lines copies the code alone.
                code_ui.put(at, Label::new(g).selectable(true));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// The Review tab's hunks

/// The syntax classes of one line: byte ranges of its text and their class.
pub type LineClasses = Vec<(Range<usize>, Class)>;

/// The syntax classes of a hunk's lines, by the language its path's extension names; `None`
/// for a language the highlighter does not know.
pub fn classes_of(path: &str, lines: &[DiffLine<'_>]) -> Option<Vec<LineClasses>> {
    let ext = std::path::Path::new(path).extension()?.to_str()?;
    let texts: Vec<&str> = lines
        .iter()
        .map(|l| if is_code(l.kind) { l.text } else { "" })
        .collect();
    code::classes(ext, &texts)
}

/// How a pointer chose rows of a [`HunkLines`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A click, or the start of a drag: this row alone.
    Start(usize),
    /// Shift and a click, or a drag over it: from the selection's first row to this one.
    Extend(usize),
}

/// What a [`HunkLines`] did this frame.
pub struct HunkOutput {
    /// The lines as one read-only text area, "Diff of {path}".
    pub response: Response,
    /// The row under the pointer.
    pub hovered: Option<usize>,
    pub pick: Option<Pick>,
    /// The gutter's comment button was used, on this row.
    pub comment: Option<usize>,
    /// Where the gaps opened, in the order given.
    pub gaps: Vec<Rect>,
    /// The rows, on screen (all of them, drawn or not).
    pub rows: Vec<Rect>,
}

/// The lines of one hunk, as the Review tab draws them: the rows of the diff view, the
/// pointer and the selection lighting them, and the gutter's comment button. `lines` are
/// the rows shown (a filter may leave some out), without the hunk header.
pub struct HunkLines<'a> {
    lines: &'a [DiffLine<'a>],
    path: &'a str,
    id: Id,
    gaps: &'a [(usize, f32)],
    selected: Option<(usize, usize)>,
    classes: Option<&'a [LineClasses]>,
    commentable: bool,
    numbers_from: f32,
    side_by_side: bool,
}

/// One row of a side-by-side hunk: the line on the old side and the line on the new side
/// (indices into the hunk's lines). A context line is on both; a run of removed lines pairs
/// with the added lines after it, row by row.
pub type SideRow = (Option<usize>, Option<usize>);

/// The rows of `lines` side by side ([`SideRow`]). The "no newline" note takes a row of its
/// own on the side of the line before it.
pub fn side_rows(lines: &[DiffLine<'_>]) -> Vec<SideRow> {
    let mut rows: Vec<SideRow> = Vec::with_capacity(lines.len());
    let mut k = 0;
    while k < lines.len() {
        match lines[k].kind {
            DiffKind::Removed | DiffKind::Added => {
                let start = k;
                while k < lines.len() && lines[k].kind == DiffKind::Removed {
                    k += 1;
                }
                let removed: Vec<usize> = (start..k).collect();
                let add_start = k;
                while k < lines.len() && lines[k].kind == DiffKind::Added {
                    k += 1;
                }
                let added: Vec<usize> = (add_start..k).collect();
                for i in 0..removed.len().max(added.len()) {
                    rows.push((removed.get(i).copied(), added.get(i).copied()));
                }
            }
            DiffKind::NoNewline => {
                let after_new = k > 0 && lines[k - 1].kind == DiffKind::Added;
                rows.push(if after_new {
                    (None, Some(k))
                } else {
                    (Some(k), None)
                });
                k += 1;
            }
            _ => {
                rows.push((Some(k), Some(k)));
                k += 1;
            }
        }
    }
    rows
}

impl<'a> HunkLines<'a> {
    pub fn new(lines: &'a [DiffLine<'a>], path: &'a str, id: Id) -> Self {
        Self {
            lines,
            path,
            id,
            gaps: &[],
            selected: None,
            classes: None,
            commentable: true,
            numbers_from: 0.0,
            side_by_side: false,
        }
    }

    /// Old and new side by side (review mode at 900 pt and wider, plan-frontier 5.2): each
    /// side has one number column, removed lines pair with the added lines after them.
    pub fn side_by_side(mut self, on: bool) -> Self {
        self.side_by_side = on;
        self
    }

    /// Room under rows for what the caller draws there: `(row, height)`, in row order.
    pub fn gaps(mut self, gaps: &'a [(usize, f32)]) -> Self {
        self.gaps = gaps;
        self
    }

    /// The rows selected, first and last (inclusive, either order).
    pub fn selected(mut self, selected: Option<(usize, usize)>) -> Self {
        self.selected = selected.map(|(a, b)| (a.min(b), a.max(b)));
        self
    }

    /// The rows' syntax classes ([`classes_of`]), one entry a row.
    pub fn classes(mut self, classes: Option<&'a [LineClasses]>) -> Self {
        self.classes = classes;
        self
    }

    /// Whether rows offer the comment button (not while the hunk is being reverted).
    pub fn commentable(mut self, on: bool) -> Self {
        self.commentable = on;
        self
    }

    /// Where the number columns start, from the left edge (room for a rail).
    pub fn inset(mut self, x: f32) -> Self {
        self.numbers_from = x;
        self
    }

    /// The height the lines take with their gaps.
    pub fn height(lines: usize, gaps: &[(usize, f32)], look: &Look) -> f32 {
        lines as f32 * look.line(Type::CodeSmall) + gaps.iter().map(|g| g.1).sum::<f32>()
    }

    /// The height of `lines` with their gaps, side by side when `side_by_side`.
    pub fn height_of(
        lines: &[DiffLine<'_>],
        gaps: &[(usize, f32)],
        side_by_side: bool,
        look: &Look,
    ) -> f32 {
        let rows = if side_by_side {
            side_rows(lines).len()
        } else {
            lines.len()
        };
        Self::height(rows, gaps, look)
    }

    pub fn show(self, ui: &mut Ui) -> HunkOutput {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let ctx = ui.ctx().clone();
        let line_h = look.line(Type::CodeSmall);
        let w = ui.available_width();
        let split = self.side_by_side;
        // The rows drawn: one a line, or side by side the pairs of `side_rows`.
        let shown: Vec<SideRow> = if split {
            side_rows(self.lines)
        } else {
            (0..self.lines.len()).map(|k| (Some(k), Some(k))).collect()
        };
        // Each line's row.
        let mut row_of = vec![0; self.lines.len()];
        for (r, (a, b)) in shown.iter().enumerate() {
            for k in [a, b].into_iter().flatten() {
                row_of[*k] = r;
            }
        }
        // Each row's top, and the gaps after rows (a gap after a line opens after its row).
        let mut tops = Vec::with_capacity(shown.len() + 1);
        let mut gap_tops = vec![(0.0, 0.0); self.gaps.len()];
        let mut y = 0.0;
        for r in 0..shown.len() {
            tops.push(y);
            y += line_h;
            for (i, (k, h)) in self.gaps.iter().enumerate() {
                if row_of.get(*k).copied().unwrap_or(*k) == r {
                    gap_tops[i] = (y, *h);
                    y += *h;
                }
            }
        }
        let total = y;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, total), Sense::click_and_drag());
        let half = (w / 2.0).floor();
        // A side's rect in row `r`: the whole width, or the old (left) or new (right) half.
        let cell = |r: usize, side: Option<bool>| {
            let top = rect.top() + tops[r];
            match side {
                None => Rect::from_min_size(pos2(rect.left(), top), vec2(w, line_h)),
                Some(false) => Rect::from_min_size(pos2(rect.left(), top), vec2(half, line_h)),
                Some(true) => {
                    Rect::from_min_size(pos2(rect.left() + half, top), vec2(w - half, line_h))
                }
            }
        };
        // Where line `k` is drawn: its side of its row, or the whole row.
        let side_of = |k: usize| -> Option<bool> {
            if !split {
                return None;
            }
            let (a, b) = shown[row_of[k]];
            match (a == Some(k), b == Some(k)) {
                (true, true) => None,
                (false, true) => Some(true),
                _ => Some(false),
            }
        };
        let row_rect = |k: usize| cell(row_of[k], side_of(k));
        let rows: Vec<Rect> = (0..self.lines.len()).map(row_rect).collect();
        let line_at = |p: egui::Pos2| -> Option<usize> {
            let rel = p.y - rect.top();
            let r = tops.partition_point(|&top| top <= rel).checked_sub(1)?;
            if rel >= tops[r] + line_h {
                return None;
            }
            let (a, b) = shown[r];
            if split && p.x >= rect.left() + half {
                b.or(a)
            } else {
                a.or(b)
            }
        };
        // Side by side each side has one number column.
        let one_column = split || format::diff_one_column(w);
        let gutter = self.numbers_from
            + if one_column {
                ONE_NUMBER_W
            } else {
                2.0 * NUMBER_W
            };
        let code_x = gutter + MARKER_W;
        let side_w = if split { w - half } else { w };
        let code_w = (side_w - code_x).max(0.0);
        // The pointer: the line under it, also while it is over the comment button.
        let pointer = ui
            .rect_contains_pointer(rect)
            .then(|| ctx.pointer_hover_pos())
            .flatten();
        let hovered = pointer.and_then(line_at);
        let interact = resp.interact_pointer_pos().and_then(line_at);
        let shift = ui.input(|i| i.modifiers.shift);
        let mut pick = None;
        if resp.drag_started() || resp.clicked() {
            if let Some(k) = interact {
                pick = Some(if shift {
                    Pick::Extend(k)
                } else {
                    Pick::Start(k)
                });
            }
            resp.request_focus();
        } else if resp.dragged()
            && let Some(k) = pointer.and_then(line_at)
        {
            pick = Some(Pick::Extend(k));
        }
        // Sideways: a sideways swipe, or Shift and the wheel, over the lines.
        let state_id = self.id.with("low-hunk-sideways");
        let mut sideways: f32 = ctx.data(|d| d.get_temp(state_id)).unwrap_or(0.0);
        let char_w = look.text_width(&ctx, "0", Type::CodeSmall);
        let widest = self
            .lines
            .iter()
            .filter(|l| is_code(l.kind))
            .map(|l| display(l.text).chars().count())
            .max()
            .unwrap_or(0) as f32
            * char_w;
        let max_sideways = (widest - code_w).max(0.0);
        if max_sideways > 0.0 && pointer.is_some() {
            let dx = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.x));
            sideways -= dx;
        }
        sideways = sideways.clamp(0.0, max_sideways);
        ctx.data_mut(|d| d.insert_temp(state_id, sideways));

        let clip = ui.clip_rect();
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let cols = Columns {
                code_x,
                sideways,
                one_column,
            };
            let first = tops
                .partition_point(|&top| rect.top() + top + line_h < clip.top())
                .min(shown.len());
            let last = tops
                .partition_point(|&top| rect.top() + top < clip.bottom())
                .min(shown.len());
            let paint = |k: usize, at: Rect, number: Option<u32>| {
                let l = &self.lines[k];
                let selected = self.selected.is_some_and(|(a, b)| (a..=b).contains(&k));
                let lit = Motion::fade(
                    &ctx,
                    self.id.with(("low-row-lit", k)),
                    hovered == Some(k),
                    t.motion.micro_ms,
                );
                let numbers = split.then_some([number, None]);
                paint_row(
                    &p,
                    &look,
                    l,
                    at,
                    &cols,
                    self.numbers_from,
                    lit,
                    selected,
                    numbers,
                );
                let code_clip = Rect::from_min_max(pos2(at.left() + code_x, clip.top()), clip.max)
                    .intersect(clip)
                    .intersect(Rect::from_x_y_ranges(at.x_range(), clip.y_range()));
                let classes = self.classes.and_then(|c| c.get(k));
                paint_code(&p.with_clip_rect(code_clip), &look, l, at, &cols, classes);
            };
            for (r, &(a, b)) in shown.iter().enumerate().take(last).skip(first) {
                if !split {
                    if let Some(k) = a {
                        paint(k, cell(r, None), None);
                    }
                    continue;
                }
                // The old side numbers by the old file, the new side by the new one.
                if let Some(k) = a {
                    paint(
                        k,
                        cell(r, Some(false)),
                        self.lines[k].old.or(self.lines[k].new),
                    );
                }
                if let Some(k) = b {
                    paint(
                        k,
                        cell(r, Some(true)),
                        self.lines[k].new.or(self.lines[k].old),
                    );
                }
            }
            if split {
                // The line between the sides.
                let x = rect.left() + half - 0.5;
                p.vline(
                    x,
                    rect.y_range(),
                    egui::Stroke::new(t.stroke.hairline, c.border_subtle),
                );
            }
            if resp.has_focus() && theme::focus_visible(&ctx) {
                focus_ring(&p, rect, 0.0, &look);
            }
            // A sideways thumb while the pointer is over code wider than its column.
            if max_sideways > 0.0 && pointer.is_some() {
                let bar = t.size.fixed.scrollbar;
                let thumb_w = (code_w * code_w / widest).max(2.0 * bar);
                let left = if split {
                    rect.left() + half
                } else {
                    rect.left()
                };
                let x = left + code_x + (code_w - thumb_w) * (sideways / max_sideways);
                let thumb = Rect::from_min_size(pos2(x, rect.bottom() - bar), vec2(thumb_w, bar));
                p.rect_filled(thumb, theme::corner(bar / 2.0), c.border_strong);
            }
        }
        name_view(ui, &resp, self.path, spoken(self.lines));
        // The gutter's comment button: on the row under the pointer, or, with the focus in
        // the lines, on the last row selected.
        let mut comment = None;
        let at = hovered.or_else(|| {
            resp.has_focus()
                .then(|| self.selected.map(|(_, b)| b))
                .flatten()
        });
        if self.commentable
            && let Some(k) = at.filter(|k| is_code(self.lines[*k].kind))
            && let Some(n) = self.lines[k].number()
        {
            let row = row_rect(k);
            let size = MARKER_W;
            let b = Rect::from_center_size(
                pos2(row.left() + code_x - MARKER_W / 2.0, row.center().y),
                vec2(size, size),
            );
            let bid = self.id.with(("low-comment-on", k));
            let br = ui.interact(b, bid, Sense::click());
            let press = Motion::press(&ctx, bid, br.hovered(), br.is_pointer_button_down_on());
            if ui.is_rect_visible(b) {
                let p = painter(ui);
                let r = press.rect(b);
                let fill = crate::ui::motion::mix(c.accent, c.accent_hover, press.hover);
                p.circle_filled(r.center(), r.width() / 2.0, fill);
                icons::paint(&p, Icon::Plus, r.center(), 12.0 * press.scale, c.on_accent);
                if br.has_focus() && theme::focus_visible(&ctx) {
                    focus_ring(&p, r, size / 2.0, &look);
                }
            }
            let name = crate::ui::a11y::names::fill(
                crate::ui::a11y::names::COMMENT_ON_LINE,
                &[("n", &n.to_string())],
            );
            br.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
            if br.hovered() {
                crate::ui::widgets::tooltip::show(&br, &name, Some(&Keys::words(&["C"])));
            }
            if br.clicked() {
                comment = Some(k);
            }
        }
        HunkOutput {
            gaps: gap_tops
                .iter()
                .map(|(top, h)| {
                    Rect::from_min_size(pos2(rect.left(), rect.top() + top), vec2(w, *h))
                })
                .collect(),
            response: resp,
            hovered,
            pick,
            comment,
            rows,
        }
    }
}

/// A row's fill, the pointer's light, the selection and its rail, the numbers and the
/// marker; the code is [`paint_code`]'s.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    p: &Painter,
    look: &Look,
    l: &DiffLine<'_>,
    row: Rect,
    cols: &Columns,
    numbers_from: f32,
    lit: f32,
    selected: bool,
    shown_numbers: Option<[Option<u32>; 2]>,
) {
    let t = look.tokens();
    let c = look.colors();
    let ctx = p.ctx();
    let y = row.center().y;
    match l.kind {
        DiffKind::Added => {
            p.rect_filled(row, 0.0, c.diff_add_bg);
        }
        DiffKind::Removed => {
            p.rect_filled(row, 0.0, c.diff_del_bg);
        }
        _ => {}
    }
    if selected {
        p.rect_filled(row, 0.0, c.selection);
        let rail = Rect::from_min_size(row.min, vec2(t.stroke.focus, row.height()));
        p.rect_filled(rail, 0.0, c.accent);
    } else if lit > 0.0 {
        p.rect_filled(row, 0.0, c.hover.gamma_multiply(lit));
    }
    if l.kind == DiffKind::NoNewline {
        let mut f = look.format(Type::CodeSmall, c.text_muted);
        f.italics = true;
        let room = Fit::Truncate((row.width() - cols.code_x).max(0.0));
        let g = layout_format(ctx, l.text.to_string(), f, room);
        p.galley(
            pos2(row.left() + cols.code_x, y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
        return;
    }
    let col_w = if cols.one_column {
        ONE_NUMBER_W
    } else {
        NUMBER_W
    };
    let ink = if selected || lit > 0.5 {
        c.text_muted
    } else {
        c.text_disabled
    };
    let nums = shown_numbers.unwrap_or_else(|| numbers(l, cols.one_column));
    for (i, n) in nums.iter().enumerate() {
        let Some(n) = n else { continue };
        let g = look.layout_numbers(ctx, n.to_string(), Type::CodeSmall, ink, Fit::Extend);
        let right = row.left() + numbers_from + col_w * (i as f32 + 1.0) - t.space.sp6;
        p.galley(pos2(right - g.size().x, y - g.size().y / 2.0), g, ink);
    }
    if let Some(m) = marker(l.kind) {
        let color = if l.kind == DiffKind::Added {
            c.diff_add
        } else {
            c.diff_del
        };
        let g = look.layout(ctx, m, Type::CodeSmall, color, Fit::Extend);
        let x = row.left() + cols.code_x - MARKER_W / 2.0;
        p.galley(pos2(x - g.size().x / 2.0, y - g.size().y / 2.0), g, color);
    }
}

/// A row's code, coloured by its syntax classes when it has them.
fn paint_code(
    p: &Painter,
    look: &Look,
    l: &DiffLine<'_>,
    row: Rect,
    cols: &Columns,
    classes: Option<&LineClasses>,
) {
    if !is_code(l.kind) || l.text.is_empty() {
        return;
    }
    let c = look.colors();
    let base = look.format(Type::CodeSmall, c.code);
    let mut job = LayoutJob::default();
    let mut at = 0;
    let push = |job: &mut LayoutJob, s: &str, color| {
        if s.is_empty() {
            return;
        }
        let mut f = base.clone();
        f.color = color;
        job.append(&display(s), 0.0, f);
    };
    for (r, class) in classes.into_iter().flatten() {
        let (start, end) = (r.start.min(l.text.len()), r.end.min(l.text.len()));
        if start < at || !l.text.is_char_boundary(start) || !l.text.is_char_boundary(end) {
            continue;
        }
        push(&mut job, &l.text[at..start], c.code);
        push(&mut job, &l.text[start..end], code::color(*class, look));
        at = end;
    }
    push(&mut job, &l.text[at..], c.code);
    let g = p.ctx().fonts_mut(|f| f.layout_job(job));
    let y = row.center().y - g.size().y / 2.0;
    p.galley(pos2(row.left() + cols.code_x - cols.sideways, y), g, c.code);
}

/// A view that shows a sentence instead of lines.
fn notice(ui: &mut Ui, look: &Look, text: &str, path: &str) -> Response {
    let pad = look.tokens().space.sp12;
    let c = look.colors();
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, FOOT_H), Sense::hover());
    if ui.is_rect_visible(rect) {
        let g = look.layout(
            ui.ctx(),
            text,
            Type::Small,
            c.text_muted,
            Fit::Truncate(w - 2.0 * pad),
        );
        ui.painter().galley(
            pos2(rect.left() + pad, rect.center().y - g.size().y / 2.0),
            g,
            c.text_muted,
        );
    }
    name_view(ui, &resp, path, text.to_string());
    resp
}

/// The view for assistive technology: a read-only text area, "Diff of {path}".
fn name_view(ui: &Ui, resp: &Response, path: &str, value: String) {
    let name = names::fill(names::DIFF, &[("path", path)]);
    resp.widget_info(|| WidgetInfo {
        label: Some(name.clone()),
        current_text_value: Some(value.clone()),
        ..WidgetInfo::new(Role::MultilineTextInput)
    });
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_read_only());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Side by side, a removed run pairs with the added run after it row by row; context
    /// is on both sides; a lone added or removed line has its own row.
    #[test]
    fn side_rows_pair_removed_with_added_lines() {
        let unified = "@@ -1,5 +1,6 @@\n a\n-b\n-c\n+B\n d\n+e\n-f\n+F\n+G\n";
        let lines: Vec<_> = format::diff_lines(unified)
            .into_iter()
            .filter(|l| l.kind != DiffKind::Hunk)
            .collect();
        let rows = side_rows(&lines);
        assert_eq!(
            rows,
            [
                (Some(0), Some(0)),
                (Some(1), Some(3)),
                (Some(2), None),
                (Some(4), Some(4)),
                (None, Some(5)),
                (Some(6), Some(7)),
                (None, Some(8)),
            ]
        );
    }

    /// A diff as the edit tool writes it: two hunks, a removed line that looks like a header,
    /// a missing newline at the end, and a new file after it.
    const FIXTURE: &str = "diff --git a/tests/parser.rs b/tests/parser.rs
--- a/tests/parser.rs
+++ b/tests/parser.rs
@@ -118,4 +118,4 @@ fn tokens_after_comment() {
     let toks = lex(\"a // note\\nb\");
     assert_eq!(
-        kinds(&toks), vec![Ident, Comment, Ident, Newline]
+        kinds(&toks), vec![Ident, Comment, Newline, Ident]
     );
@@ -71,4 +71,5 @@ impl Lexer {
     }

+    /// Read one token.
+    fn scan(&mut self) -> Option<Token> {
     pub fn next(&mut self) -> Option<Token> {
---- a comment line
\\ No newline at end of file
";

    #[test]
    fn numbers_follow_the_hunk_headers_in_both_forms() {
        let Shown::Lines { lines, hidden, .. } = shown(FIXTURE, false) else {
            panic!("lines");
        };
        assert_eq!(hidden, 0);
        let two: Vec<[Option<u32>; 2]> = lines.iter().map(|l| numbers(l, false)).collect();
        let one: Vec<Option<u32>> = lines.iter().map(|l| numbers(l, true)[0]).collect();
        assert_eq!(
            two,
            [
                [None, None],
                [Some(118), Some(118)],
                [Some(119), Some(119)],
                [Some(120), None],
                [None, Some(120)],
                [Some(121), Some(121)],
                [None, None],
                [Some(71), Some(71)],
                [Some(72), Some(72)],
                [None, Some(73)],
                [None, Some(74)],
                [Some(73), Some(75)],
                [Some(74), None],
                [None, None],
            ]
        );
        assert_eq!(
            one,
            [
                None,
                Some(118),
                Some(119),
                Some(120),
                Some(120),
                Some(121),
                None,
                Some(71),
                Some(72),
                Some(73),
                Some(74),
                Some(75),
                Some(74),
                None,
            ]
        );
        assert!(lines.iter().all(|l| numbers(l, true)[1].is_none()));
        let kinds: Vec<Option<&str>> = lines.iter().map(|l| marker(l.kind)).collect();
        assert_eq!(kinds[3], Some(MINUS));
        assert_eq!(kinds[4], Some("+"));
        assert_eq!(kinds[1], None);
        assert_eq!(lines[12].text, "--- a comment line");
        assert_eq!(lines[13].kind, DiffKind::NoNewline);
    }

    #[test]
    fn long_large_and_binary_diffs_are_cut_or_named() {
        let mut long = String::from("@@ -1,500 +1,500 @@\n");
        for i in 0..500 {
            long.push_str(&format!(" line {i}\n"));
        }
        match shown(&long, false) {
            Shown::Lines {
                lines,
                hidden,
                total,
            } => assert_eq!((lines.len(), hidden, total), (200, 301, 501)),
            other => panic!("{other:?}"),
        }
        assert!(matches!(shown(&long, true), Shown::Lines { hidden: 0, .. }));
        let big = format!("@@ -1 +1 @@\n+{}\n", "x".repeat(1_100_000));
        assert_eq!(shown(&big, false), Shown::TooLarge(big.len() as u64));
        let binary = "diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n";
        assert_eq!(shown(binary, false), Shown::Binary);
    }

    #[test]
    fn lines_are_read_as_added_and_removed() {
        let Shown::Lines { lines, .. } = shown(FIXTURE, false) else {
            panic!("lines");
        };
        let text = spoken(&lines[3..5]);
        assert_eq!(
            text,
            "removed:         kinds(&toks), vec![Ident, Comment, Ident, Newline]\n\
             added:         kinds(&toks), vec![Ident, Comment, Newline, Ident]"
        );
        assert_eq!(display("\tx"), "    x");
    }
}
