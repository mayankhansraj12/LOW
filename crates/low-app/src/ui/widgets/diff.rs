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

use super::button::Button;
use super::{focus_ring, painter};
use crate::ui::a11y::names;
use crate::ui::theme::{self, Fit, Look, Type, layout_format, look};
use egui::{
    Align, AsIdSalt, EventFilter, Id, IdSalt, Key, Label, Layout, Margin, Modifiers, Painter, Rect,
    Response, Role, ScrollArea, Sense, Ui, UiBuilder, Vec2, Widget, WidgetInfo, pos2, vec2,
};
use low_view::format::{self, DiffKind, DiffLine};
use low_view::tokens::Tokens;
use std::borrow::Cow;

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
