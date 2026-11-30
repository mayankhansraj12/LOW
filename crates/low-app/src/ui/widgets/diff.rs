//! The diff view (ui-spec.md 5.23): one component for the approval preview, edit tool cards
//! and the Review tab, in `code_small` with old and new line numbers and `+` and `−`
//! markers. Lines and their numbers come from `low_view::format::diff_lines`.
//!
//! - Each line is 18 high. Two number columns, each 32 wide with its number right-aligned 6
//!   before the next column, in `text_disabled`; below 560 wide, one column of 36 with the
//!   new number, or the old one on removed lines. Then a marker column 16 wide and the code.
//! - Added and removed lines are filled across the whole width; a hunk header is 24 high on
//!   the `hover` layer, cut with an ellipsis. File headers are left out.
//! - [`DiffView`] lines do not wrap: the code column scrolls sideways as one while numbers
//!   and markers stay, and a veil to the row's fill shows where a line goes on. A selection
//!   copies the code only. Inside a card (the approval preview, an edit's tool card;
//!   plan-design-pass D2-20) [`DiffView::wrap`] wraps each line at the code column with the
//!   shared rule (`low_view::format::wrap_code`) and a hanging indent instead.
//! - More than 400 lines: the first 200 and "Show all n lines". A binary file and one larger
//!   than 1 MB say so instead.
//! - Keys with focus in the view: Up and Down scroll a line, Page Up and Page Down a page,
//!   Left and Right sideways, N and P jump to the next and previous hunk.
//!
//! In the Review tab a hunk's lines are a [`ReviewLines`] over a [`Grid`] (plan-design-pass
//! 1.7): each line wraps at the shared column (`low_view::format::wrap_code`) with a hanging
//! indent and the wrap mark in the number column, after the hunk's shared indentation is
//! trimmed; or, with wrapping off, scrolls sideways under a veil. Paired removed and added
//! lines get word marks, code its syntax colour. The line under the pointer offers the
//! gutter's comment button; a click selects a line, a drag or Shift and a click several.

use super::button::Button;
use super::chip::Keys;
use super::{focus_ring, painter};
use crate::ui::a11y::names;
use crate::ui::icons::{self, Glyph, Icon};
use crate::ui::motion::Motion;
use crate::ui::session::code::{self, Class};
use crate::ui::theme::{self, Fit, Look, Type, layout_format, look};
use egui::text::LayoutJob;
use egui::{
    Align, AsIdSalt, EventFilter, Id, IdSalt, Key, Label, Layout, Margin, Modifiers, Painter, Rect,
    Response, Role, ScrollArea, Sense, Ui, UiBuilder, Vec2, Widget, WidgetInfo, pos2, vec2,
};
use low_view::app::review;
use low_view::format::{self, DiffKind, DiffLine, WrapRow};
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
    wrap: bool,
}

/// The visual rows of each line of a view `width` wide that wraps: code lines at the code
/// column with the shared rule, the others one row.
pub fn wrap_rows(
    ctx: &egui::Context,
    look: &Look,
    lines: &[DiffLine<'_>],
    width: f32,
) -> Vec<Vec<WrapRow>> {
    let one_column = format::diff_one_column(width);
    let gutter = if one_column {
        ONE_NUMBER_W
    } else {
        2.0 * NUMBER_W
    };
    let char_w = code_advance(ctx, look);
    let code_w = (width - gutter - MARKER_W - review::CODE_PAD_RIGHT).max(char_w);
    let cols = ((code_w / char_w).floor() as u16).max(1);
    let max_rows = Tokens::get().limits.wrap_max_rows.clamp(1, 255) as u8;
    lines
        .iter()
        .map(|l| {
            if is_code(l.kind) {
                let mut r = format::wrap_code(&display(l.text), cols, 0, max_rows);
                if r.is_empty() {
                    r.push(WrapRow::default());
                }
                r
            } else {
                vec![WrapRow::default()]
            }
        })
        .collect()
}

/// How high a view that wraps draws `unified` in `width`, at most `max_lines` lines high,
/// with its foot when cut; `None` for a binary or too large diff.
pub fn wrapped_height(
    ctx: &egui::Context,
    look: &Look,
    unified: &str,
    width: f32,
    max_lines: usize,
) -> Option<f32> {
    match shown(unified, false) {
        Shown::Lines { lines, hidden, .. } => {
            let line_h = look.line(Type::CodeSmall);
            let rows = wrap_rows(ctx, look, &lines, width);
            let content: f32 = lines
                .iter()
                .zip(&rows)
                .map(|(l, r)| {
                    if l.kind == DiffKind::Hunk {
                        HUNK_H
                    } else {
                        r.len() as f32 * line_h
                    }
                })
                .sum();
            let view = content.min(max_lines as f32 * line_h);
            Some(view + if hidden > 0 { FOOT_H } else { 0.0 })
        }
        _ => None,
    }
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
            wrap: false,
        }
    }

    /// Long lines wrap at the code column with a hanging indent, instead of scrolling
    /// sideways (inside cards).
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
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
        let wraps = self.wrap.then(|| wrap_rows(ui.ctx(), look, lines, w));
        // Where each row starts, from the top of the content; the last is the end.
        let mut tops = Vec::with_capacity(lines.len() + 1);
        let mut y = 0.0;
        for (k, l) in lines.iter().enumerate() {
            tops.push(y);
            y += if l.kind == DiffKind::Hunk {
                HUNK_H
            } else {
                line_h * wraps.as_ref().map_or(1, |w| w[k].len()) as f32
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
        let max_sideways = if self.wrap {
            0.0
        } else {
            (widest - code_w).max(0.0)
        };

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
            char_w,
            line_h,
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
                let wrap = wraps.as_ref().map(|w| w[k].as_slice());
                draw_line(&mut code_ui, &p, look, &lines[k], row, &cols, wrap);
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
    /// The code font's advance, and a line's height.
    char_w: f32,
    line_h: f32,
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

/// Draw one row: its fill, numbers, marker and code; or a hunk header, or the note. `wrap`:
/// the line's visual rows, when the view wraps.
fn draw_line(
    code_ui: &mut Ui,
    p: &Painter,
    look: &Look,
    l: &DiffLine<'_>,
    row: Rect,
    cols: &Columns,
    wrap: Option<&[WrapRow]>,
) {
    let t = look.tokens();
    let c = look.colors();
    let ctx = code_ui.ctx().clone();
    // Numbers and the marker sit level with the first visual row.
    let y = match wrap {
        Some(_) => row.top() + cols.line_h / 2.0,
        None => row.center().y,
    };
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
            if let Some(rows) = wrap.filter(|_| !text.is_empty()) {
                for (r, w) in rows.iter().enumerate() {
                    let end = w.end.min(text.len());
                    let start = w.start.min(end);
                    let mut piece = text[start..end].to_string();
                    if w.cut {
                        piece.push('…');
                    }
                    let g = look.layout(&ctx, piece, Type::CodeSmall, c.code, Fit::Extend);
                    let top = row.top() + r as f32 * cols.line_h;
                    let at = Rect::from_min_size(
                        pos2(
                            row.left() + cols.code_x + f32::from(w.indent) * cols.char_w,
                            top + (cols.line_h - g.size().y) / 2.0,
                        ),
                        g.size(),
                    );
                    code_ui.put(at, Label::new(g).selectable(true));
                }
            } else if !text.is_empty() {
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
                let goes_on = at.right() > row.right() + 0.5;
                // A label, so a selection across lines copies the code alone.
                code_ui.put(at, Label::new(g).selectable(true));
                if goes_on {
                    let base = opaque_fill(look, l.kind, false);
                    veil(
                        p,
                        row.right() - review::CODE_PAD_RIGHT,
                        row.top(),
                        row.height(),
                        base,
                        p.clip_rect(),
                    );
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// The Review tab's hunks (plan-design-pass 1.7, 1.13)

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

/// How a pointer chose rows of a hunk's lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// A click, or the start of a drag: this row alone.
    Start(usize),
    /// Shift and a click, or a drag over it: from the selection's first row to this one.
    Extend(usize),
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

/// A hunk shows one kind of change only (a new file, only additions, only removals): side by
/// side it is drawn as one full-width column (plan-design-pass 1.13).
pub fn one_sided(lines: &[DiffLine<'_>]) -> bool {
    let added = lines.iter().any(|l| l.kind == DiffKind::Added);
    let removed = lines.iter().any(|l| l.kind == DiffKind::Removed);
    !(added && removed)
}

/// The word marks of a hunk's lines (plan-design-pass 1.7): in a run where removed and
/// added lines pair one to one, at most `word_marks_max_lines` long, the changed words of
/// each pair, as byte ranges of each line's text. Empty for the other lines.
pub fn word_marks_of(lines: &[DiffLine<'_>]) -> Vec<Vec<Range<usize>>> {
    let max = Tokens::get().limits.word_marks_max_lines;
    let mut out = vec![Vec::new(); lines.len()];
    let mut k = 0;
    while k < lines.len() {
        if lines[k].kind != DiffKind::Removed {
            k += 1;
            continue;
        }
        let start = k;
        while k < lines.len() && lines[k].kind == DiffKind::Removed {
            k += 1;
        }
        let mid = k;
        while k < lines.len() && lines[k].kind == DiffKind::Added {
            k += 1;
        }
        let (removed, added) = (mid - start, k - mid);
        if removed == added && removed <= max {
            for i in 0..removed {
                let (old, new) = format::word_marks(lines[start + i].text, lines[mid + i].text);
                out[start + i] = old;
                out[mid + i] = new;
            }
        }
    }
    out
}

/// How a hunk's lines are laid out (plan-design-pass 1.7).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineLayout {
    /// Line-number columns: 1, or old and new from `diff_one_number_below`.
    pub numbers: u8,
    /// The digits of the largest line number the file's diff shows.
    pub digits: u32,
    /// Long lines wrap with a hanging indent; off, each line is one row and the code column
    /// scrolls sideways under a veil.
    pub wrap: bool,
    /// Columns of shared indentation left out of every line.
    pub trim: u16,
    /// Old and new side by side (review mode); a one-sided hunk stays one column.
    pub split: bool,
    /// A new file's lines: no tints and no markers.
    pub plain: bool,
    /// A deleted file's lines: plain, in `text_muted`.
    pub muted: bool,
}

impl Default for LineLayout {
    fn default() -> Self {
        Self {
            numbers: 1,
            digits: 3,
            wrap: true,
            trim: 0,
            split: false,
            plain: false,
            muted: false,
        }
    }
}

/// A band of a hunk's grid: one line across the width, or side by side an old and a new
/// line (either may be missing). As tall as its taller side's visual rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub rows: usize,
}

/// Which part of a band a line is drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Full,
    Old,
    New,
}

/// A hunk's lines as visual rows at a width: the shared wrap of `low_view::format`, so both
/// apps break each line at the same column.
#[derive(Clone, Debug)]
pub struct Grid {
    pub layout: LineLayout,
    /// Side by side, after the one-sided rule.
    pub split: bool,
    pub width: f32,
    pub bands: Vec<Band>,
    /// Each line's visual rows.
    pub wraps: Vec<Vec<WrapRow>>,
    /// Each line's band.
    pub band_of: Vec<usize>,
    /// The code columns of the full width, or of the old and the new side.
    pub cols: [u16; 2],
    line_h: f32,
    advance: f32,
}

/// The code font's advance, measured.
pub fn code_advance(ctx: &egui::Context, look: &Look) -> f32 {
    look.text_width(ctx, "0", Type::CodeSmall).max(1.0)
}

impl Grid {
    /// The grid of `lines` (a hunk's, without its header) `width` wide.
    pub fn new(
        lines: &[DiffLine<'_>],
        width: f32,
        layout: LineLayout,
        line_h: f32,
        advance: f32,
    ) -> Grid {
        let split = layout.split && !one_sided(lines);
        let mut g = Grid {
            layout,
            split,
            width,
            bands: Vec::new(),
            wraps: vec![Vec::new(); lines.len()],
            band_of: vec![0; lines.len()],
            cols: [1, 1],
            line_h,
            advance,
        };
        let half = g.half();
        g.cols = if split {
            [g.code_of(half, 1).1, g.code_of(width - half, 1).1]
        } else {
            let c = g.code_of(width, layout.numbers).1;
            [c, c]
        };
        let max_rows = Tokens::get().limits.wrap_max_rows.clamp(1, 255) as u8;
        for (k, l) in lines.iter().enumerate() {
            let cols = match (split, l.kind) {
                (false, _) => g.cols[0],
                (true, DiffKind::Removed) => g.cols[0],
                (true, DiffKind::Added) => g.cols[1],
                (true, _) => g.cols[0].min(g.cols[1]),
            };
            g.wraps[k] = if !is_code(l.kind) {
                vec![WrapRow {
                    start: 0,
                    end: l.text.len(),
                    indent: 0,
                    cut: false,
                }]
            } else if layout.wrap {
                format::wrap_code(l.text, cols, layout.trim, max_rows)
            } else {
                // One row, after the trim.
                let mut r = format::wrap_code(l.text, u16::MAX, layout.trim, 1);
                r.truncate(1);
                r
            };
            if g.wraps[k].is_empty() {
                g.wraps[k].push(WrapRow::default());
            }
        }
        let pairs: Vec<SideRow> = if split {
            side_rows(lines)
        } else {
            (0..lines.len()).map(|k| (Some(k), Some(k))).collect()
        };
        for (b, (old, new)) in pairs.into_iter().enumerate() {
            let rows = [old, new]
                .into_iter()
                .flatten()
                .map(|k| g.wraps[k].len())
                .max()
                .unwrap_or(1);
            for k in [old, new].into_iter().flatten() {
                g.band_of[k] = b;
            }
            g.bands.push(Band { old, new, rows });
        }
        g
    }

    fn half(&self) -> f32 {
        (self.width / 2.0).floor()
    }

    /// The code column's x (from the cell's left) and its columns, in a cell `w` wide with
    /// `n` number columns: the shared count (`code_cols`), never more than fits.
    fn code_of(&self, w: f32, n: u8) -> (f32, u16) {
        let num = review::number_col_w(self.layout.digits);
        let x = f32::from(n) * num + review::MARKER_W;
        let fits = ((w - x - review::CODE_PAD_RIGHT) / self.advance).floor();
        let shared = f32::from(review::code_cols(w, self.layout.digits, n));
        (x, shared.min(fits).max(1.0) as u16)
    }

    /// The number columns of a cell.
    fn numbers_in(&self, cell: Cell) -> u8 {
        if cell == Cell::Full && !self.split {
            self.layout.numbers
        } else {
            1
        }
    }

    /// How tall the lines are with gaps of these heights under some of them.
    pub fn height(&self, gaps: impl IntoIterator<Item = f32>) -> f32 {
        self.rows() as f32 * self.line_h + gaps.into_iter().sum::<f32>()
    }

    /// The visual rows.
    pub fn rows(&self) -> usize {
        self.bands.iter().map(|b| b.rows).sum()
    }

    /// The number of columns drawn: 2 side by side, else 1.
    pub fn columns(&self) -> u8 {
        if self.split { 2 } else { 1 }
    }

    /// Where line `k` is drawn in its band.
    fn cell_of(&self, k: usize) -> Cell {
        if !self.split {
            return Cell::Full;
        }
        let b = self.bands[self.band_of[k]];
        match (b.old == Some(k), b.new == Some(k)) {
            (true, true) => Cell::Full,
            (false, true) => Cell::New,
            _ => Cell::Old,
        }
    }

    /// A cell's x range in a band starting at `left`.
    fn cell_x(&self, left: f32, cell: Cell) -> (f32, f32) {
        let half = self.half();
        match cell {
            Cell::Full => (left, self.width),
            Cell::Old => (left, half),
            Cell::New => (left + half, self.width - half),
        }
    }
}

/// What a [`ReviewLines`] drew, for its owner's checks: visual rows, of which continuation
/// rows, and how far the widest wrapped text ran past its code column (0 when none did).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub rows: usize,
    pub continued: usize,
    pub overflow: f32,
}

/// What a [`ReviewLines`] did this frame.
pub struct ReviewOutput {
    /// The lines as one read-only text area, "Diff of {path}".
    pub response: Response,
    /// The line under the pointer.
    pub hovered: Option<usize>,
    pub pick: Option<Pick>,
    /// The gutter's comment button was used, on this line.
    pub comment: Option<usize>,
    /// Where the gaps opened, in the order given.
    pub gaps: Vec<Rect>,
    /// Each line's first row, on screen (drawn or not).
    pub rows: Vec<Rect>,
    pub drawn: Drawn,
}

/// The lines of one hunk as the Review tab draws them: visual rows of a [`Grid`], numbers
/// in one or two columns, `+` and `−` markers, tints across the width, word marks and
/// syntax colour; the line under the pointer offers the gutter's comment button; a click
/// selects a line, a drag or Shift and a click several. `lines` are the lines shown (a
/// filter may leave some out), without the hunk header.
pub struct ReviewLines<'a> {
    lines: &'a [DiffLine<'a>],
    grid: &'a Grid,
    path: &'a str,
    id: Id,
    gaps: &'a [(usize, f32, bool)],
    selected: Option<(usize, usize)>,
    classes: Option<&'a [LineClasses]>,
    marks: Option<&'a [Vec<Range<usize>>]>,
    commentable: bool,
}

impl<'a> ReviewLines<'a> {
    pub fn new(lines: &'a [DiffLine<'a>], grid: &'a Grid, path: &'a str, id: Id) -> Self {
        Self {
            lines,
            grid,
            path,
            id,
            gaps: &[],
            selected: None,
            classes: None,
            marks: None,
            commentable: true,
        }
    }

    /// Room under lines for what the caller draws there: `(line, height, old side)`, in
    /// line order. Side by side a gap takes its side's half.
    pub fn gaps(mut self, gaps: &'a [(usize, f32, bool)]) -> Self {
        self.gaps = gaps;
        self
    }

    /// The lines selected, first and last (inclusive, either order).
    pub fn selected(mut self, selected: Option<(usize, usize)>) -> Self {
        self.selected = selected.map(|(a, b)| (a.min(b), a.max(b)));
        self
    }

    /// The lines' syntax classes ([`classes_of`]), one entry a line.
    pub fn classes(mut self, classes: Option<&'a [LineClasses]>) -> Self {
        self.classes = classes;
        self
    }

    /// The lines' word marks ([`word_marks_of`]), one entry a line.
    pub fn marks(mut self, marks: Option<&'a [Vec<Range<usize>>]>) -> Self {
        self.marks = marks;
        self
    }

    /// Whether lines offer the comment button (not while the hunk is being reverted).
    pub fn commentable(mut self, on: bool) -> Self {
        self.commentable = on;
        self
    }

    pub fn show(self, ui: &mut Ui) -> ReviewOutput {
        let look = look(ui);
        let t = look.tokens();
        let c = look.colors();
        let ctx = ui.ctx().clone();
        let g = self.grid;
        let line_h = g.line_h;
        let w = g.width;
        // Each band's top, and the gaps after bands.
        let mut tops = Vec::with_capacity(g.bands.len() + 1);
        let mut gap_tops = vec![(0.0, 0.0, false); self.gaps.len()];
        let mut y = 0.0;
        for (b, band) in g.bands.iter().enumerate() {
            tops.push(y);
            y += band.rows as f32 * line_h;
            for (i, (k, h, old)) in self.gaps.iter().enumerate() {
                if g.band_of.get(*k).copied() == Some(b) {
                    gap_tops[i] = (y, *h, *old);
                    y += *h;
                }
            }
        }
        let total = y;
        tops.push(total);
        let (rect, resp) = ui.allocate_exact_size(vec2(w, total), Sense::click_and_drag());
        let band_rect = |b: usize, cell: Cell| {
            let (x, cw) = g.cell_x(rect.left(), cell);
            Rect::from_min_size(
                pos2(x, rect.top() + tops[b]),
                vec2(cw, g.bands[b].rows as f32 * line_h),
            )
        };
        let first_row = |k: usize| {
            let r = band_rect(g.band_of[k], g.cell_of(k));
            Rect::from_min_size(r.min, vec2(r.width(), line_h))
        };
        let rows: Vec<Rect> = (0..self.lines.len()).map(first_row).collect();
        let half = g.half();
        let line_at = |p: egui::Pos2| -> Option<usize> {
            let rel = p.y - rect.top();
            let b = tops.partition_point(|&top| top <= rel).checked_sub(1)?;
            let band = g.bands.get(b)?;
            if rel >= tops[b] + band.rows as f32 * line_h {
                return None;
            }
            if g.split && p.x >= rect.left() + half {
                band.new.or(band.old)
            } else {
                band.old.or(band.new)
            }
        };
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
        // With wrapping off the code column scrolls sideways: a sideways swipe, Shift and
        // the wheel, or Left and Right by four characters with the focus in the lines.
        let state_id = self.id.with("low-hunk-sideways");
        let mut sideways: f32 = ctx.data(|d| d.get_temp(state_id)).unwrap_or(0.0);
        let adv = g.advance;
        let code_w = |cell: Cell| {
            let (_, cw) = g.cell_x(0.0, cell);
            let (x, _) = g.code_of(cw, g.numbers_in(cell));
            (cw - x - review::CODE_PAD_RIGHT).max(0.0)
        };
        let mut max_sideways = 0.0_f32;
        if !g.layout.wrap {
            for (k, l) in self.lines.iter().enumerate() {
                if !is_code(l.kind) {
                    continue;
                }
                let r = g.wraps[k][0];
                let wide = f32::from(format::text_width(&l.text[r.start..r.end])) * adv;
                max_sideways = max_sideways.max(wide - code_w(g.cell_of(k)));
            }
            if max_sideways > 0.0 {
                if pointer.is_some() {
                    let dx = ui.input_mut(|i| std::mem::take(&mut i.smooth_scroll_delta.x));
                    sideways -= dx;
                }
                if resp.has_focus() {
                    let (left, right) = ui.input_mut(|i| {
                        (
                            i.consume_key(Modifiers::NONE, Key::ArrowLeft),
                            i.consume_key(Modifiers::NONE, Key::ArrowRight),
                        )
                    });
                    let step = SIDEWAYS_CHARS * adv;
                    sideways += step * (f32::from(u8::from(right)) - f32::from(u8::from(left)));
                }
            }
        }
        sideways = sideways.clamp(0.0, max_sideways.max(0.0));
        ctx.data_mut(|d| d.insert_temp(state_id, sideways));

        let mut drawn = Drawn::default();
        let clip = ui.clip_rect();
        if ui.is_rect_visible(rect) {
            let p = painter(ui);
            let first = tops
                .partition_point(|&top| rect.top() + top < clip.top())
                .saturating_sub(1)
                .min(g.bands.len());
            let last = tops
                .partition_point(|&top| rect.top() + top < clip.bottom())
                .min(g.bands.len());
            let paint = Paint {
                p: &p,
                look: &look,
                grid: g,
                clip,
                sideways,
            };
            for b in first..last {
                let band = g.bands[b];
                let cells: Vec<(Option<usize>, Cell)> = if !g.split {
                    vec![(band.old, Cell::Full)]
                } else {
                    vec![(band.old, Cell::Old), (band.new, Cell::New)]
                };
                for (line, cell) in cells {
                    let at = band_rect(b, cell);
                    let Some(k) = line else {
                        // A side with no line in a mixed hunk.
                        p.rect_filled(at, 0.0, c.surface.gamma_multiply(0.5));
                        continue;
                    };
                    let l = &self.lines[k];
                    let selected = self.selected.is_some_and(|(a, z)| (a..=z).contains(&k));
                    let lit = Motion::fade(
                        &ctx,
                        self.id.with(("low-row-lit", k)),
                        hovered == Some(k),
                        t.motion.micro_ms,
                    );
                    let number = match cell {
                        Cell::Old => l.old.or(l.new),
                        Cell::New => l.new.or(l.old),
                        Cell::Full => l.number(),
                    };
                    let d = paint.line(
                        l,
                        at,
                        cell,
                        &g.wraps[k],
                        LineLook {
                            lit,
                            selected,
                            number,
                            classes: self.classes.and_then(|c| c.get(k)),
                            marks: self.marks.and_then(|m| m.get(k)),
                        },
                    );
                    drawn.rows += d.rows;
                    drawn.continued += d.continued;
                    drawn.overflow = drawn.overflow.max(d.overflow);
                }
            }
            if g.split {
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
        }
        name_view(ui, &resp, self.path, spoken(self.lines));
        // The gutter's comment button: on the line under the pointer, or, with the focus in
        // the lines, on the last line selected.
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
            let row = first_row(k);
            let cell = g.cell_of(k);
            let (code_x, _) = g.code_of(row.width(), g.numbers_in(cell));
            let size = 16.0;
            let b = Rect::from_center_size(
                pos2(row.left() + code_x - review::MARKER_W / 2.0, row.center().y),
                vec2(size, size),
            );
            let bid = self.id.with(("low-comment-on", k));
            let br = ui.interact(b, bid, Sense::click());
            let press = Motion::press(&ctx, bid, br.hovered(), br.is_pointer_button_down_on());
            if ui.is_rect_visible(b) {
                let p = painter(ui);
                let r = press.rect(b);
                let fill = crate::ui::motion::mix(c.accent_soft, c.accent, press.hover * 0.35);
                p.circle_filled(r.center(), r.width() / 2.0, fill);
                icons::paint(&p, Icon::Plus, r.center(), 12.0 * press.scale, c.accent);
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
        ReviewOutput {
            gaps: gap_tops
                .iter()
                .map(|(top, h, old)| {
                    let cell = match (g.split, old) {
                        (false, _) => Cell::Full,
                        (true, true) => Cell::Old,
                        (true, false) => Cell::New,
                    };
                    let (x, cw) = g.cell_x(rect.left(), cell);
                    Rect::from_min_size(pos2(x, rect.top() + top), vec2(cw, *h))
                })
                .collect(),
            response: resp,
            hovered,
            pick,
            comment,
            rows,
            drawn,
        }
    }
}

/// How one line is lit and coloured.
struct LineLook<'a> {
    lit: f32,
    selected: bool,
    number: Option<u32>,
    classes: Option<&'a LineClasses>,
    marks: Option<&'a Vec<Range<usize>>>,
}

/// What draws a hunk's lines.
struct Paint<'a> {
    p: &'a Painter,
    look: &'a Look,
    grid: &'a Grid,
    clip: Rect,
    sideways: f32,
}

impl Paint<'_> {
    /// One line in its cell `at` (as tall as its band): its tint, selection, numbers or the
    /// continuation mark, marker, word marks and code, row by row.
    fn line(
        &self,
        l: &DiffLine<'_>,
        at: Rect,
        cell: Cell,
        wraps: &[WrapRow],
        lk: LineLook<'_>,
    ) -> Drawn {
        let look = self.look;
        let t = look.tokens();
        let c = look.colors();
        let ctx = self.p.ctx();
        let g = self.grid;
        let lay = g.layout;
        let line_h = g.line_h;
        let adv = g.advance;
        let plain = lay.plain || lay.muted;
        let fill = match (plain, l.kind) {
            (false, DiffKind::Added) => Some(c.diff_add_bg),
            (false, DiffKind::Removed) => Some(c.diff_del_bg),
            _ => None,
        };
        if let Some(fill) = fill {
            self.p.rect_filled(at, 0.0, fill);
        }
        if lk.selected {
            self.p.rect_filled(at, 0.0, c.selected);
            let rail = Rect::from_min_size(at.min, vec2(t.stroke.focus, at.height()));
            self.p.rect_filled(rail, 0.0, c.accent);
        }
        let mut drawn = Drawn::default();
        let numbers = g.numbers_in(cell);
        let (code_x, _) = g.code_of(at.width(), numbers);
        let num_w = review::number_col_w(lay.digits);
        let code_left = at.left() + code_x;
        let code_right = at.right() - review::CODE_PAD_RIGHT;
        let ink = if lk.selected || lk.lit > 0.5 {
            c.text_muted
        } else {
            c.text_disabled
        };
        if l.kind == DiffKind::NoNewline {
            let mut f = look.format(Type::CodeSmall, c.text_muted);
            f.italics = true;
            let room = Fit::Truncate((code_right - code_left).max(0.0));
            let gal = layout_format(ctx, l.text.to_string(), f, room);
            let y = at.top() + line_h / 2.0;
            self.p
                .galley(pos2(code_left, y - gal.size().y / 2.0), gal, c.text_muted);
            drawn.rows = 1;
            return drawn;
        }
        let code_ink = if lay.muted { c.text_muted } else { c.code };
        let code_clip =
            Rect::from_min_max(pos2(code_left, at.top()), pos2(at.right(), at.bottom()))
                .intersect(self.clip);
        let pc = self.p.with_clip_rect(code_clip);
        for (j, r) in wraps.iter().enumerate() {
            let top = at.top() + j as f32 * line_h;
            if top > self.clip.bottom() || top + line_h < self.clip.top() {
                continue;
            }
            drawn.rows += 1;
            let y = top + line_h / 2.0;
            if j == 0 {
                let nums: [Option<u32>; 2] = if numbers == 2 {
                    [l.old, l.new]
                } else {
                    [lk.number, None]
                };
                for (i, n) in nums.iter().enumerate() {
                    let Some(n) = n else { continue };
                    let gal =
                        look.layout_numbers(ctx, n.to_string(), Type::CodeSmall, ink, Fit::Extend);
                    let right = at.left() + num_w * (i as f32 + 1.0) - t.space.sp6;
                    self.p
                        .galley(pos2(right - gal.size().x, y - gal.size().y / 2.0), gal, ink);
                }
                if !plain && let Some(m) = marker(l.kind) {
                    let color = if l.kind == DiffKind::Added {
                        c.diff_add
                    } else {
                        c.diff_del
                    };
                    let gal = look.layout(ctx, m, Type::CodeSmall, color, Fit::Extend);
                    let x = code_left - review::MARKER_W / 2.0;
                    self.p.galley(
                        pos2(x - gal.size().x / 2.0, y - gal.size().y / 2.0),
                        gal,
                        color,
                    );
                }
            } else {
                // A continuation row: the wrap mark where the number would be.
                drawn.continued += 1;
                let s = 10.0;
                let x = at.left() + num_w * f32::from(numbers) - t.space.sp6 - s / 2.0;
                icons::paint(self.p, Glyph::Wrap, pos2(x, y), s, c.text_disabled);
            }
            let text_x = code_left + f32::from(r.indent) * adv - self.sideways;
            // Word marks under the text.
            if let Some(marks) = lk.marks {
                let mark_fill = if l.kind == DiffKind::Added {
                    theme::layer(look.palette.diff_add_word)
                } else {
                    theme::layer(look.palette.diff_del_word)
                };
                for m in marks {
                    let (a, b) = (m.start.max(r.start), m.end.min(r.end));
                    if a >= b || !l.text.is_char_boundary(a) || !l.text.is_char_boundary(b) {
                        continue;
                    }
                    let x0 = text_x + f32::from(format::text_width(&l.text[r.start..a])) * adv;
                    let x1 = x0 + f32::from(format::text_width(&l.text[a..b])) * adv;
                    let mr = Rect::from_min_max(pos2(x0, top + 1.0), pos2(x1, top + line_h - 1.0));
                    pc.rect_filled(mr, theme::corner(3.0), mark_fill);
                }
            }
            if r.end > r.start || r.cut {
                let gal = code_galley(look, ctx, l.text, r, lk.classes, code_ink);
                let text_w = gal.size().x;
                pc.galley(pos2(text_x, y - gal.size().y / 2.0), gal, code_ink);
                let right = text_x + text_w;
                if lay.wrap {
                    drawn.overflow = drawn.overflow.max(right - code_right);
                } else if right > code_right + 0.5 {
                    // A veil to the row's fill where the line goes on.
                    let base = opaque_fill(look, l.kind, plain);
                    veil(self.p, code_right, top, line_h, base, self.clip);
                }
            }
        }
        drawn
    }
}

/// A row's code from `r` of `text`, coloured by its syntax classes, with "…" when cut.
fn code_galley(
    look: &Look,
    ctx: &egui::Context,
    text: &str,
    r: &WrapRow,
    classes: Option<&LineClasses>,
    ink: egui::Color32,
) -> std::sync::Arc<egui::Galley> {
    let base = look.format(Type::CodeSmall, ink);
    let mut job = LayoutJob::default();
    let push = |job: &mut LayoutJob, s: &str, color| {
        if s.is_empty() {
            return;
        }
        let mut f = base.clone();
        f.color = color;
        job.append(&display(s), 0.0, f);
    };
    let mut at = r.start;
    for (range, class) in classes.into_iter().flatten() {
        let (start, end) = (range.start.max(r.start), range.end.min(r.end));
        if start >= end
            || start < at
            || !text.is_char_boundary(start)
            || !text.is_char_boundary(end)
        {
            continue;
        }
        push(&mut job, &text[at..start], ink);
        push(&mut job, &text[start..end], code::color(*class, look));
        at = end;
    }
    if at < r.end && text.is_char_boundary(at) && text.is_char_boundary(r.end) {
        push(&mut job, &text[at..r.end], ink);
    }
    if r.cut {
        push(&mut job, "\u{2026}", look.colors().text_muted);
    }
    ctx.fonts_mut(|f| f.layout_job(job))
}

/// A row's fill as one opaque colour, for the veil.
fn opaque_fill(look: &Look, kind: DiffKind, plain: bool) -> egui::Color32 {
    let p = &look.palette;
    let below = p.base.background;
    match (plain, kind) {
        (false, DiffKind::Added) => theme::over(p.diff_add_bg, below),
        (false, DiffKind::Removed) => theme::over(p.diff_del_bg, below),
        _ => theme::color(below),
    }
}

/// The veil over a line that goes on past the right edge `x`: 16 wide, from clear to the
/// row's fill.
fn veil(p: &Painter, x: f32, top: f32, h: f32, fill: egui::Color32, clip: Rect) {
    const W: f32 = 16.0;
    const STEPS: usize = 8;
    let p = p.with_clip_rect(clip);
    let step = W / STEPS as f32;
    for i in 0..STEPS {
        let a = (i + 1) as f32 / STEPS as f32;
        let r = Rect::from_min_size(pos2(x - W + i as f32 * step, top), vec2(step, h));
        p.rect_filled(r, 0.0, fill.gamma_multiply(a));
    }
    let r = Rect::from_min_size(pos2(x, top), vec2(review::CODE_PAD_RIGHT, h));
    p.rect_filled(r, 0.0, fill);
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
