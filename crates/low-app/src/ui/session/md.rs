//! Markdown blocks of assistant messages (ui-spec.md 5.19), laid out from low-view's blocks.
//!
//! [`layout`] turns a cell's [`MdBlock`]s into an [`MdLayout`]: one galley for each
//! paragraph, heading, list item and quote; a grid of galleys for each table; a
//! [`CodeLayout`] for each code block. It is a function of the blocks, the width and the
//! look only, so the transcript caches it by cell version and knows every height before it
//! draws anything. [`paint`] draws a layout. A link is found from the character under the
//! pointer: its index falls in one of the prose's [`SpanRange`]s, which carries the
//! block's `href`.

use super::code::{self, CodeLayout, CodeOutcome};
use crate::ui::theme::{self, Fit, Look, Type};
use crate::ui::widgets::tooltip;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, Context, CursorIcon, Galley, Id, Label, Pos2, Rect, Sense, Stroke, Ui, UiBuilder,
    pos2, vec2,
};
use low_view::markdown::{self as markdown, BlockKind, MdBlock, Ref, RefKind, Span, SpanStyle};
use std::ops::Range;
use std::sync::Arc;

/// Space between the elements of one message (ui-spec.md 5.19).
const PARAGRAPH_GAP: f32 = 10.0;
/// Above a heading (none when it comes first) and below it.
const HEADING_ABOVE: f32 = 16.0;
const HEADING_BELOW: f32 = 6.0;
/// Between the items of a list.
const ITEM_GAP: f32 = 4.0;
/// Above and below a rule.
const RULE_GAP: f32 = 12.0;
/// The indent of one level of a list.
const LIST_INDENT: f32 = 20.0;
/// Between a list marker and its text (the marker sits in the indent).
const MARKER_GAP: f32 = 6.0;
/// A quote: its line, and the padding after it.
const QUOTE_LINE: f32 = 2.0;
const QUOTE_PAD: f32 = 12.0;
/// Inline code: padding 1 x 4 (ui-spec.md 5.19).
const CODE_PAD_X: f32 = 4.0;
const CODE_PAD_Y: f32 = 1.0;
/// Table cells: padding 6 x 10.
const CELL_PAD_X: f32 = 10.0;
const CELL_PAD_Y: f32 = 6.0;

/// A message's markdown, laid out for one width.
pub struct MdLayout {
    pub pieces: Vec<Piece>,
    pub height: f32,
    /// Where streamed text ends, while it streams: the ink edge glides to it.
    pub edge: Option<InkEdge>,
}

/// The end of a streaming reply (1.7 #6): the transcript draws its ink edge, a veil over
/// the newest text, there. No caret blinks or stands at the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InkEdge {
    /// The end of the text at the middle of its last line, relative to the layout's origin.
    pub end: Pos2,
    /// Where that line starts.
    pub line_left: f32,
    /// The line's height.
    pub line_h: f32,
    /// The text is in a code block, on `surface`.
    pub on_code: bool,
}

/// One block of a message, at `y` below the message's top.
pub struct Piece {
    pub y: f32,
    pub height: f32,
    pub kind: PieceKind,
    /// The index of the first markdown block it shows.
    pub block: usize,
}

pub enum PieceKind {
    Prose(Prose),
    Rule,
    Table(Table),
    Code(CodeLayout),
}

/// What a run of prose is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProseKind {
    Paragraph,
    Heading(u8),
    Item {
        depth: u8,
    },
    Quote,
    /// A table cell.
    Cell {
        header: bool,
    },
}

/// A run of styled text as one galley.
pub struct Prose {
    pub kind: ProseKind,
    pub galley: Arc<Galley>,
    /// Where the text starts, from the message's left: a list's indent, a quote's padding.
    pub x: f32,
    /// A list item's marker and where it starts.
    pub marker: Option<(Arc<Galley>, f32)>,
    /// The spans as ranges of the galley's characters, with their style and link target.
    pub spans: Vec<SpanRange>,
    /// The fills behind inline code, relative to the galley.
    pub code_bg: Vec<Rect>,
    /// The reference chips (`#6.3`, `src/lexer.rs:40`), relative to the galley, with what
    /// each names.
    pub refs: Vec<(Rect, Ref)>,
}

/// A span of a prose galley.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanRange {
    pub chars: Range<usize>,
    pub style: SpanStyle,
    pub href: Option<String>,
    pub reference: Option<Ref>,
}

/// A reference chip's padding at each side of its text.
const REF_PAD_X: f32 = 6.0;

/// A table: a grid of cells, as wide as its columns (it scrolls sideways when wider than
/// the message).
pub struct Table {
    pub cols: Vec<f32>,
    pub rows: Vec<TableRow>,
    pub width: f32,
    pub height: f32,
}

pub struct TableRow {
    pub header: bool,
    pub height: f32,
    /// One per column; `None` past the row's last cell.
    pub cells: Vec<Option<Prose>>,
}

impl Prose {
    /// The link target at a character, if it is link text.
    pub fn link_at(&self, char_index: usize) -> Option<&str> {
        self.spans
            .iter()
            .find(|s| s.chars.contains(&char_index))
            .and_then(|s| s.href.as_deref())
    }

    /// The characters of the link that holds `char_index`: every span with that target
    /// that touches it, as one range.
    fn link_range(&self, char_index: usize) -> Option<Range<usize>> {
        let i = self
            .spans
            .iter()
            .position(|s| s.chars.contains(&char_index))?;
        let href = self.spans[i].href.as_ref()?;
        let mut lo = i;
        while lo > 0 && self.spans[lo - 1].href.as_ref() == Some(href) {
            lo -= 1;
        }
        let mut hi = i;
        while hi + 1 < self.spans.len() && self.spans[hi + 1].href.as_ref() == Some(href) {
            hi += 1;
        }
        Some(self.spans[lo].chars.start..self.spans[hi].chars.end)
    }
}

/// What a message's markdown is laid out with.
#[derive(Clone, Copy, Debug)]
pub struct MdParams {
    pub width: f32,
    /// The reply is still streaming: its last code block is not complete, and the ink edge
    /// ends it.
    pub streaming: bool,
    /// Settings › Appearance › Wrap code.
    pub wrap_code: bool,
}

/// Lay out a message's blocks. `whole(block)` says whether a long code block is shown whole
/// (its "Show all" was used).
pub fn layout(
    ctx: &Context,
    look: &Look,
    blocks: &[MdBlock],
    params: MdParams,
    whole: &dyn Fn(usize) -> bool,
) -> MdLayout {
    let c = look.colors();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        let first = i;
        let kind = match &b.kind {
            BlockKind::TableRow { .. } => {
                let start = i;
                while i + 1 < blocks.len()
                    && matches!(blocks[i + 1].kind, BlockKind::TableRow { .. })
                {
                    i += 1;
                }
                PieceKind::Table(table(ctx, look, &blocks[start..=i]))
            }
            BlockKind::Rule => PieceKind::Rule,
            BlockKind::Code { lang } => {
                let last = i + 1 == blocks.len();
                let lines: Vec<&str> = b.spans.iter().map(|s| s.text.as_str()).collect();
                PieceKind::Code(code::layout(
                    ctx,
                    look,
                    code::CodeInput {
                        lang,
                        lines: &lines,
                        width: params.width,
                        complete: !(params.streaming && last),
                        whole: whole(i),
                        wrap: params.wrap_code,
                    },
                ))
            }
            BlockKind::Heading(level) => {
                let ty = match level {
                    1 => Type::Heading,
                    2 => Type::Subheading,
                    _ => Type::BodyStrong,
                };
                PieceKind::Prose(prose(
                    ctx,
                    look,
                    &b.spans,
                    ProseStyle {
                        kind: ProseKind::Heading(*level),
                        ty,
                        color: c.text_strong,
                        italic: false,
                    },
                    params.width,
                ))
            }
            BlockKind::Item { depth, marker } => {
                let text_x = LIST_INDENT * (f32::from(*depth) + 1.0);
                let mut p = prose(
                    ctx,
                    look,
                    &b.spans,
                    ProseStyle {
                        kind: ProseKind::Item { depth: *depth },
                        ty: Type::Body,
                        color: c.assistant,
                        italic: false,
                    },
                    params.width - text_x,
                );
                let m = look.layout(ctx, marker.as_str(), Type::Body, c.text_muted, Fit::Extend);
                let mx = (text_x - MARKER_GAP - m.size().x).max(0.0);
                p.x = text_x;
                p.marker = Some((m, mx));
                PieceKind::Prose(p)
            }
            BlockKind::Quote => {
                let x = QUOTE_LINE + QUOTE_PAD;
                let mut p = prose(
                    ctx,
                    look,
                    &b.spans,
                    ProseStyle {
                        kind: ProseKind::Quote,
                        ty: Type::Body,
                        color: c.text_muted,
                        italic: true,
                    },
                    params.width - x,
                );
                p.x = x;
                PieceKind::Prose(p)
            }
            BlockKind::Paragraph => PieceKind::Prose(prose(
                ctx,
                look,
                &b.spans,
                ProseStyle {
                    kind: ProseKind::Paragraph,
                    ty: Type::Body,
                    color: c.assistant,
                    italic: false,
                },
                params.width,
            )),
        };
        let height = match &kind {
            PieceKind::Prose(p) => p.galley.size().y,
            PieceKind::Rule => look.tokens().stroke.hairline,
            PieceKind::Table(t) => t.height,
            PieceKind::Code(c) => c.height,
        };
        let y = match pieces.last() {
            None => 0.0,
            Some(prev) => prev.y + prev.height + gap(&prev.kind, &kind),
        };
        pieces.push(Piece {
            y,
            height,
            kind,
            block: first,
        });
        i += 1;
    }
    let height = pieces.last().map_or(0.0, |p| p.y + p.height);
    let mut edge = None;
    let mut height = height;
    let line_h = look.size.body_line;
    if params.streaming {
        edge = Some(match pieces.last() {
            Some(Piece {
                y,
                kind: PieceKind::Prose(p),
                ..
            }) => {
                let end = text_end(&p.galley);
                let row = p.galley.rows.last();
                InkEdge {
                    end: pos2(p.x + end.x, y + end.y),
                    line_left: p.x + row.map_or(0.0, |r| r.pos.x),
                    line_h: row.map_or(line_h, |r| r.size.y),
                    on_code: false,
                }
            }
            Some(Piece {
                y,
                kind: PieceKind::Code(code),
                ..
            }) => {
                let end = code.end();
                InkEdge {
                    end: pos2(end.x, y + end.y),
                    line_left: code.body_left(),
                    line_h: code.line_height(),
                    on_code: true,
                }
            }
            Some(p) => {
                // After a rule or a table: on a line of its own.
                height = p.y + p.height + PARAGRAPH_GAP + line_h;
                InkEdge {
                    end: pos2(0.0, height - line_h / 2.0),
                    line_left: 0.0,
                    line_h,
                    on_code: false,
                }
            }
            None => {
                height = line_h;
                InkEdge {
                    end: pos2(0.0, line_h / 2.0),
                    line_left: 0.0,
                    line_h,
                    on_code: false,
                }
            }
        });
    }
    MdLayout {
        pieces,
        height,
        edge,
    }
}

/// The space between two pieces of a message.
fn gap(prev: &PieceKind, next: &PieceKind) -> f32 {
    let heading = |k: &PieceKind| {
        matches!(
            k,
            PieceKind::Prose(Prose {
                kind: ProseKind::Heading(_),
                ..
            })
        )
    };
    let item = |k: &PieceKind| {
        matches!(
            k,
            PieceKind::Prose(Prose {
                kind: ProseKind::Item { .. },
                ..
            })
        )
    };
    if heading(next) {
        HEADING_ABOVE
    } else if heading(prev) {
        HEADING_BELOW
    } else if matches!(prev, PieceKind::Rule) || matches!(next, PieceKind::Rule) {
        RULE_GAP
    } else if item(prev) && item(next) {
        ITEM_GAP
    } else {
        PARAGRAPH_GAP
    }
}

/// The end of a galley's last line: its right edge and its middle.
fn text_end(g: &Galley) -> Pos2 {
    match g.rows.last() {
        Some(row) => {
            let x = row.glyphs.last().map_or(0.0, |gl| gl.max_x());
            pos2(row.pos.x + x, row.pos.y + row.size.y / 2.0)
        }
        None => pos2(0.0, g.size().y / 2.0),
    }
}

/// How a run of prose is set.
#[derive(Clone, Copy)]
pub(crate) struct ProseStyle {
    pub kind: ProseKind,
    pub ty: Type,
    pub color: Color32,
    pub italic: bool,
}

/// Lay out spans as prose, wrapped at `width` (no wrapping when it is infinite).
pub(crate) fn prose(
    ctx: &Context,
    look: &Look,
    spans: &[Span],
    style: ProseStyle,
    width: f32,
) -> Prose {
    let c = look.colors();
    let mut job = LayoutJob::default();
    let mut ranges = Vec::new();
    let mut chars = 0;
    let mut pad_next = 0.0;
    for s in spans.iter().filter(|s| !s.text.is_empty()) {
        let st = s.style;
        // A reference is a neutral chip in `code_small` (ui-spec.md 5.19).
        if s.reference.is_some() {
            let mut f = look.format(Type::CodeSmall, c.text);
            f.line_height = look.line_height(style.ty);
            f.valign = egui::Align::Center;
            job.append(&s.text, pad_next + REF_PAD_X, f);
            pad_next = REF_PAD_X;
            let n = s.text.chars().count();
            ranges.push(SpanRange {
                chars: chars..chars + n,
                style: st,
                href: None,
                reference: s.reference.clone(),
            });
            chars += n;
            continue;
        }
        let ty = if st.code {
            Type::Code
        } else if st.bold && style.ty == Type::Body {
            Type::BodyStrong
        } else {
            style.ty
        };
        let color = if st.code {
            c.code
        } else if st.link {
            c.accent
        } else if st.bold {
            c.text_strong
        } else {
            style.color
        };
        let mut f = look.format(ty, color);
        if st.code {
            // Code keeps the line of the text around it.
            f.line_height = look.line_height(style.ty);
        }
        f.italics = style.italic || st.italic;
        if st.strike {
            f.strikethrough = Stroke::new(look.tokens().stroke.hairline, color);
        }
        let lead = pad_next + if st.code { CODE_PAD_X } else { 0.0 };
        pad_next = if st.code { CODE_PAD_X } else { 0.0 };
        job.append(&s.text, lead, f);
        let n = s.text.chars().count();
        ranges.push(SpanRange {
            chars: chars..chars + n,
            style: st,
            href: s.href.clone(),
            reference: None,
        });
        chars += n;
    }
    if job.text.is_empty() {
        // An empty block still takes a line.
        job.append("", 0.0, look.format(style.ty, style.color));
    }
    job.wrap = if width.is_finite() {
        TextWrapping::wrap_at_width(width.max(1.0))
    } else {
        TextWrapping::no_max_width()
    };
    let galley = ctx.fonts_mut(|f| f.layout_job(job));
    let code_bg = ranges
        .iter()
        .filter(|r| r.style.code)
        .flat_map(|r| code_rects(&galley, r.chars.clone()))
        .collect();
    let chip_h = look.tokens().size.fixed.chip;
    let refs = ranges
        .iter()
        .filter_map(|r| {
            let reference = r.reference.clone()?;
            let first = *char_rects(&galley, r.chars.clone()).first()?;
            let y = first.center().y;
            Some((
                Rect::from_min_max(
                    pos2(first.left() - REF_PAD_X, y - chip_h / 2.0),
                    pos2(first.right() + REF_PAD_X, y + chip_h / 2.0),
                ),
                reference,
            ))
        })
        .collect();
    Prose {
        kind: style.kind,
        galley,
        x: 0.0,
        marker: None,
        spans: ranges,
        code_bg,
        refs,
    }
}

/// The fills behind a range of inline code: the glyphs' boxes, 4 wider on each side and 1
/// taller above and below.
fn code_rects(g: &Galley, chars: Range<usize>) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut c = 0;
    for row in &g.rows {
        let mut x = (f32::INFINITY, f32::NEG_INFINITY);
        let mut y = (f32::INFINITY, f32::NEG_INFINITY);
        for gl in &row.glyphs {
            if chars.contains(&c) {
                x = (x.0.min(gl.pos.x), x.1.max(gl.max_x()));
                let top = gl.pos.y - gl.font_ascent;
                y = (y.0.min(top), y.1.max(top + gl.font_height));
            }
            c += 1;
        }
        if x.0 <= x.1 {
            out.push(Rect::from_min_max(
                pos2(row.pos.x + x.0 - CODE_PAD_X, row.pos.y + y.0 - CODE_PAD_Y),
                pos2(row.pos.x + x.1 + CODE_PAD_X, row.pos.y + y.1 + CODE_PAD_Y),
            ));
        }
        if row.ends_with_newline {
            c += 1;
        }
    }
    out
}

/// The rectangles a range of characters covers, one per row, relative to the galley.
pub(crate) fn char_rects(g: &Galley, chars: Range<usize>) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut c = 0;
    for row in &g.rows {
        let mut x = (f32::INFINITY, f32::NEG_INFINITY);
        for gl in &row.glyphs {
            if chars.contains(&c) {
                x = (x.0.min(gl.pos.x), x.1.max(gl.max_x()));
            }
            c += 1;
        }
        if x.0 <= x.1 {
            out.push(Rect::from_min_max(
                pos2(row.pos.x + x.0, row.pos.y),
                pos2(row.pos.x + x.1, row.pos.y + row.size.y),
            ));
        }
        if row.ends_with_newline {
            c += 1;
        }
    }
    out
}

/// The character under a point relative to the galley, if the point is on one.
pub fn char_at(g: &Galley, p: Pos2) -> Option<usize> {
    let mut c = 0;
    for row in &g.rows {
        let r = row.rect();
        if p.y >= r.top() && p.y < r.bottom() {
            return row
                .glyphs
                .iter()
                .position(|gl| {
                    let x0 = row.pos.x + gl.pos.x;
                    p.x >= x0 && p.x < x0 + gl.advance_width
                })
                .map(|i| c + i);
        }
        c += row.glyphs.len() + usize::from(row.ends_with_newline);
    }
    None
}

/// A table from its rows. Rows without cells (an older parser) fall back to their joined
/// text in the monospace face.
fn table(ctx: &Context, look: &Look, rows: &[MdBlock]) -> Table {
    let c = look.colors();
    let ncols = rows.iter().map(|r| r.cells.len().max(1)).max().unwrap_or(1);
    let mut laid: Vec<TableRow> = Vec::new();
    let mut cols = vec![0.0f32; ncols];
    for r in rows {
        let header = matches!(r.kind, BlockKind::TableRow { header: true });
        let style = |kind| ProseStyle {
            kind,
            ty: if header { Type::BodyStrong } else { Type::Body },
            color: if header { c.text_strong } else { c.assistant },
            italic: false,
        };
        let cells: Vec<Option<Prose>> = if r.cells.is_empty() {
            let mono: Vec<Span> = r
                .spans
                .iter()
                .map(|s| Span {
                    style: SpanStyle {
                        code: true,
                        ..s.style
                    },
                    ..s.clone()
                })
                .collect();
            let mut v = vec![Some(prose(
                ctx,
                look,
                &mono,
                style(ProseKind::Cell { header }),
                f32::INFINITY,
            ))];
            v.resize_with(ncols, || None);
            v
        } else {
            let mut v: Vec<Option<Prose>> = r
                .cells
                .iter()
                .map(|spans| {
                    Some(prose(
                        ctx,
                        look,
                        spans,
                        style(ProseKind::Cell { header }),
                        f32::INFINITY,
                    ))
                })
                .collect();
            v.resize_with(ncols, || None);
            v
        };
        let mut h = look.line(Type::Body);
        for (i, cell) in cells.iter().enumerate() {
            if let Some(p) = cell {
                cols[i] = cols[i].max(p.galley.size().x);
                h = h.max(p.galley.size().y);
            }
        }
        laid.push(TableRow {
            header,
            height: h + 2.0 * CELL_PAD_Y,
            cells,
        });
    }
    let cols: Vec<f32> = cols.iter().map(|w| w + 2.0 * CELL_PAD_X).collect();
    let line = look.tokens().stroke.hairline;
    let width = cols.iter().sum::<f32>() + line;
    let height = laid.iter().map(|r| r.height).sum::<f32>() + line;
    Table {
        cols,
        rows: laid,
        width,
        height,
    }
}

// ---------------------------------------------------------------------------------------
// Painting

/// What the user did in a message's markdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MdOutcome {
    /// A code block's Copy button: the block's index and its text.
    CopyCode(usize, String),
    /// A code block's "Show all n lines".
    ShowAll(usize),
    /// A reference chip, or a link to a local file (as a [`RefKind::Path`] reference to the
    /// file and its lines): go to the block it names, or open the file.
    Ref(Ref),
}

/// Draw a layout with its top left at `origin`. `copied(block)` says whether a code block's
/// Copy button shows its "Copied" check.
pub fn paint(
    ui: &mut Ui,
    origin: Pos2,
    md: &MdLayout,
    id: Id,
    copied: &dyn Fn(usize) -> bool,
    out: &mut Vec<MdOutcome>,
) {
    let look = theme::look(ui);
    let c = look.colors();
    let t = look.tokens();
    let clip = ui.clip_rect();
    for (n, piece) in md.pieces.iter().enumerate() {
        let top = origin.y + piece.y;
        let rect = Rect::from_min_size(
            pos2(origin.x, top),
            vec2(ui.max_rect().right() - origin.x, piece.height),
        );
        if !clip.intersects(rect.expand(1.0)) {
            continue;
        }
        let pid = id.with(("piece", n));
        match &piece.kind {
            PieceKind::Prose(p) => {
                if p.kind == ProseKind::Quote {
                    let line = Rect::from_min_size(rect.min, vec2(QUOTE_LINE, piece.height));
                    ui.painter().rect_filled(line, 0.0, c.border_strong);
                }
                if let Some((m, mx)) = &p.marker {
                    ui.painter()
                        .galley(pos2(origin.x + mx, top), m.clone(), c.text_muted);
                }
                if let Some(r) = prose_paint(ui, pos2(origin.x + p.x, top), p, pid, c.surface) {
                    out.push(MdOutcome::Ref(r));
                }
            }
            PieceKind::Rule => {
                ui.painter().hline(
                    rect.x_range(),
                    top + t.stroke.hairline / 2.0,
                    Stroke::new(t.stroke.hairline, c.border_subtle),
                );
            }
            PieceKind::Table(table) => {
                if let Some(r) = table_paint(ui, rect, table, pid) {
                    out.push(MdOutcome::Ref(r));
                }
            }
            PieceKind::Code(code) => {
                let r = Rect::from_min_size(rect.min, vec2(rect.width(), code.height));
                match code::paint(ui, r, code, pid, copied(piece.block)) {
                    Some(CodeOutcome::Copy) => {
                        out.push(MdOutcome::CopyCode(piece.block, code.code.clone()))
                    }
                    Some(CodeOutcome::ShowAll) => out.push(MdOutcome::ShowAll(piece.block)),
                    None => {}
                }
            }
        }
    }
}

/// What a click on a link does: a link to a local file (`low:file:`) is a reference to
/// the file, opened as a chip's is; any other address opens in the browser (`None`).
pub fn link_ref(href: &str) -> Option<Ref> {
    let f = markdown::file_of_href(href)?;
    let target = match f.lines {
        Some((a, Some(b))) => format!("{}:{a}-{b}", f.path),
        Some((a, None)) => format!("{}:{a}", f.path),
        None => f.path,
    };
    Some(Ref {
        kind: RefKind::Path,
        target,
    })
}

/// Draw a prose galley at `pos`: the fills of its inline code, the text as a selectable
/// label, and its links (underlined under the pointer, with the address in a tooltip; a
/// click opens a web address in the browser). `fill` is what inline code sits on. Its
/// reference chips are links of their own: returns the one clicked, or the local file of
/// the link clicked ([`link_ref`]).
pub(crate) fn prose_paint(
    ui: &mut Ui,
    pos: Pos2,
    p: &Prose,
    id: Id,
    code_fill: Color32,
) -> Option<Ref> {
    let look = theme::look(ui);
    let c = look.colors();
    let radius = theme::corner(look.tokens().radius.xs);
    for r in &p.code_bg {
        ui.painter()
            .rect_filled(r.translate(pos.to_vec2()), radius, code_fill);
    }
    for (r, _) in &p.refs {
        let r = r.translate(pos.to_vec2());
        ui.painter().rect(
            r,
            theme::corner(look.tokens().radius.sm),
            c.control,
            Stroke::new(look.tokens().stroke.hairline, c.border_subtle),
            egui::StrokeKind::Inside,
        );
    }
    let rect = Rect::from_min_size(pos, p.galley.size());
    let resp = ui
        .new_child(UiBuilder::new().max_rect(rect).id_salt(id))
        .add(Label::new(p.galley.clone()).selectable(true));
    let mut went = None;
    for (k, (r, reference)) in p.refs.iter().enumerate() {
        let r = r.translate(pos.to_vec2());
        let chip = ui.interact(r, id.with(("ref", k)), Sense::click());
        let name = crate::ui::a11y::names::REFERENCE.replace("{target}", &reference.target);
        let target = reference.target.clone();
        chip.widget_info(|| egui::WidgetInfo {
            label: Some(name.clone()),
            current_text_value: Some(target.clone()),
            ..egui::WidgetInfo::new(egui::Role::Link)
        });
        if chip.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            ui.painter()
                .rect_filled(r, theme::corner(look.tokens().radius.sm), c.hover);
        }
        if chip.clicked() {
            went = Some(reference.clone());
        }
    }
    if p.spans.iter().all(|s| s.href.is_none()) {
        return went;
    }
    // Under the pointer: the hand, the underline and the address.
    let hover = ui
        .ctx()
        .pointer_hover_pos()
        .filter(|at| ui.rect_contains_pointer(rect) && rect.contains(*at));
    if let Some(i) = hover.and_then(|at| char_at(&p.galley, (at - pos).to_pos2()))
        && let (Some(href), Some(range)) = (p.link_at(i), p.link_range(i))
    {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        for r in char_rects(&p.galley, range) {
            let r = r.translate(pos.to_vec2());
            ui.painter().hline(
                r.x_range(),
                r.bottom() - 2.0,
                Stroke::new(look.tokens().stroke.hairline, c.accent),
            );
        }
        match link_ref(href) {
            Some(r) => tooltip::show(&resp, &r.target, None),
            None => tooltip::show(&resp, href, None),
        }
    }
    // A click on link text opens it: the character clicked decides which link.
    if resp.clicked()
        && let Some(at) = resp.interact_pointer_pos()
        && let Some(i) = char_at(&p.galley, (at - pos).to_pos2())
        && let Some(href) = p.link_at(i)
    {
        match link_ref(href) {
            Some(r) => went = Some(r),
            None => ui.ctx().open_url(egui::OpenUrl::new_tab(href)),
        }
    }
    went
}

/// Draw a table: header cells on `surface`, a hairline grid, scrolling sideways when wider
/// than the message. Returns the reference or local file clicked in a cell.
fn table_paint(ui: &mut Ui, rect: Rect, table: &Table, id: Id) -> Option<Ref> {
    let mut went = None;
    let look = theme::look(ui);
    let c = look.colors();
    let line = look.tokens().stroke.hairline;
    let area = Rect::from_min_size(rect.min, vec2(rect.width(), table.height));
    let mut draw = |ui: &mut Ui, origin: Pos2| {
        let stroke = Stroke::new(line, c.border_subtle);
        let mut y = origin.y;
        for (ri, row) in table.rows.iter().enumerate() {
            let mut x = origin.x;
            if row.header {
                ui.painter().rect_filled(
                    Rect::from_min_size(pos2(x, y), vec2(table.width, row.height)),
                    0.0,
                    c.surface,
                );
            }
            for (ci, cell) in row.cells.iter().enumerate() {
                let w = table.cols[ci];
                if let Some(p) = cell {
                    let fill = if row.header { c.hover } else { c.surface };
                    if let Some(r) = prose_paint(
                        ui,
                        pos2(x + CELL_PAD_X, y + CELL_PAD_Y + line),
                        p,
                        id.with(("cell", ri, ci)),
                        fill,
                    ) {
                        went = Some(r);
                    }
                }
                x += w;
            }
            ui.painter()
                .hline(origin.x..=origin.x + table.width, y + line / 2.0, stroke);
            y += row.height;
        }
        ui.painter()
            .hline(origin.x..=origin.x + table.width, y + line / 2.0, stroke);
        let mut x = origin.x;
        for w in std::iter::once(&0.0).chain(table.cols.iter()) {
            x += w;
            ui.painter()
                .vline(x + line / 2.0, origin.y..=origin.y + table.height, stroke);
        }
    };
    let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(id));
    if table.width <= area.width() {
        draw(&mut child, area.min);
    } else {
        egui::ScrollArea::horizontal()
            .id_salt(id.with("x"))
            .auto_shrink([false, true])
            .show(&mut child, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(table.width, table.height), Sense::hover());
                draw(ui, r.min);
            });
    }
    went
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_view::markdown::parse;

    fn look() -> Look {
        Look::new(&low_view::theme::low_dark())
    }

    fn laid(md: &str) -> MdLayout {
        laid_streaming(md, false)
    }

    fn laid_streaming(md: &str, streaming: bool) -> MdLayout {
        laid_at(md, streaming, 600.0)
    }

    fn laid_at(md: &str, streaming: bool, width: f32) -> MdLayout {
        let ctx = Context::default();
        let mut out = None;
        let mut frame = ctx.run_ui(Default::default(), |ui| {
            out = Some(layout(
                ui.ctx(),
                &look(),
                &parse(md),
                MdParams {
                    width,
                    streaming,
                    wrap_code: false,
                },
                &|_| false,
            ));
        });
        frame.textures_delta.clear();
        out.unwrap()
    }

    #[test]
    fn links_are_found_from_the_character_under_the_pointer() {
        let md = laid("See [the docs](https://docs.rs/x) now.");
        let PieceKind::Prose(p) = &md.pieces[0].kind else {
            panic!("prose")
        };
        assert_eq!(p.galley.text(), "See the docs now.");
        assert_eq!(p.link_at(0), None);
        assert_eq!(p.link_at(4), Some("https://docs.rs/x"));
        assert_eq!(p.link_at(11), Some("https://docs.rs/x"));
        assert_eq!(p.link_at(12), None);
        // A point on the link's first letter maps to its character.
        let r = char_rects(&p.galley, 4..5)[0];
        assert_eq!(char_at(&p.galley, r.center()), Some(4));
        assert_eq!(p.link_range(6), Some(4..12));
    }

    #[test]
    fn gaps_follow_the_message_rules() {
        let md = laid("# Title\n\nText.\n\n- one\n- two\n\n---\n\nEnd.");
        let ys: Vec<f32> = md.pieces.iter().map(|p| p.y).collect();
        let hs: Vec<f32> = md.pieces.iter().map(|p| p.height).collect();
        // heading, paragraph, item, item, rule, paragraph
        assert_eq!(md.pieces.len(), 6);
        assert_eq!(ys[1] - (ys[0] + hs[0]), HEADING_BELOW);
        assert_eq!(ys[2] - (ys[1] + hs[1]), PARAGRAPH_GAP);
        assert_eq!(ys[3] - (ys[2] + hs[2]), ITEM_GAP);
        assert_eq!(ys[4] - (ys[3] + hs[3]), RULE_GAP);
        assert_eq!(ys[5] - (ys[4] + hs[4]), RULE_GAP);
    }

    #[test]
    fn finished_code_blocks_are_highlighted_and_the_open_one_waits() {
        let text = "```rust\nfn a() {}\n```\n\nThen:\n\n```py\ndef b(): pass";
        let colored = |md: &MdLayout| -> Vec<bool> {
            md.pieces
                .iter()
                .filter_map(|p| match &p.kind {
                    PieceKind::Code(c) => Some(c.colored),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(colored(&laid_streaming(text, true)), [true, false]);
        assert_eq!(colored(&laid(text)), [true, true]);
    }

    /// A click on a link to a local file is a reference to the file, its path decoded;
    /// any other address is left to the browser.
    #[test]
    fn a_file_link_is_a_reference_to_the_file() {
        let path = |href: &str| link_ref(href).map(|r| (r.kind, r.target));
        assert_eq!(
            path("low:file:out%20dir/my%20clip.mp4"),
            Some((RefKind::Path, "out dir/my clip.mp4".into()))
        );
        assert_eq!(
            path("low:file:src/a.rs:12-20"),
            Some((RefKind::Path, "src/a.rs:12-20".into()))
        );
        assert_eq!(path("https://docs.rs"), None);
        assert_eq!(path("mailto:a@b.example"), None);
        assert_eq!(path("low:#6.3"), None);
    }

    #[test]
    fn opening_punctuation_stays_with_the_reference_chip() {
        let text = "The report mentions it once, on page 3 (#1.f3:p3), as planned work.";
        let mut widths_seen = 0;
        for w in (120..=600).step_by(2) {
            let md = laid_at(text, false, w as f32);
            let PieceKind::Prose(p) = &md.pieces[0].kind else {
                panic!("prose")
            };
            assert_eq!(p.refs.len(), 1);
            let rows: Vec<String> = p
                .galley
                .rows
                .iter()
                .map(|r| r.glyphs.iter().map(|g| g.chr).collect::<String>())
                .collect();
            for (i, row) in rows.iter().enumerate() {
                assert!(
                    !row.trim_end().ends_with('('),
                    "at {w} px row {i} ends with the chip's opening bracket: {rows:?}"
                );
                if row.starts_with("#1") {
                    widths_seen += 1;
                }
            }
        }
        assert_eq!(
            widths_seen, 0,
            "the chip never starts a row without its bracket"
        );
    }
}
