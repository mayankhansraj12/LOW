//! Paint a ratatui [`Buffer`] with egui.
//!
//! Drawing happens in two steps. [`plan`] turns the buffer into background fills (one per run
//! of cells with the same colour) and text runs (one per run of cells with the same style),
//! in cell coordinates; it is pure and only redone when the buffer, the selection or the
//! theme changes. [`paint`] draws a plan: every fill goes into one mesh, so neighbouring
//! cells meet without anti-aliased seams, and every run starts at `column * cell width`.
//!
//! A run only holds characters the font draws exactly one cell wide, so its glyphs line up
//! with the grid and nothing can drift. Wide glyphs (CJK, emoji) and characters that come
//! from a fallback font are placed one by one, centred on their cells and shrunk if they would
//! overflow them. Text goes through egui's fonts, so it uses the same fallbacks as the rest of
//! the app; braille patterns (the TUI's spinner), check marks and crosses are drawn as shapes
//! instead, because egui's own fonts have none of them, and so are the block elements of the
//! header's mark (`▀`, `▄`, `█`, `▌`, `▐`), which must fill their cells edge to edge. The cells that a wide glyph covers are
//! skipped, as a terminal would.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, Pos2, Rect, Stroke, Vec2};
use low_view::{Rgb, Theme};
use ratatui::buffer::{Buffer, Cell, CellWidth};
use ratatui::style::{Color, Modifier};
use std::sync::Arc;

/// One cell's size, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellSize {
    pub width: f32,
    pub height: f32,
}

impl CellSize {
    /// The font's advance (of `M`; the font is monospaced) and its row height.
    pub fn measure(fonts: &mut egui::epaint::text::FontsView<'_>, font: &FontId) -> Self {
        Self {
            width: fonts.glyph_width(font, 'M').max(1.0),
            height: fonts.row_height(font).max(1.0),
        }
    }

    /// The rectangle of `cols` cells from (`col`, `row`), with the grid's top-left at `origin`.
    pub fn rect(&self, origin: Pos2, col: u16, row: u16, cols: u16) -> Rect {
        Rect::from_min_size(
            origin + Vec2::new(f32::from(col) * self.width, f32::from(row) * self.height),
            Vec2::new(f32::from(cols) * self.width, self.height),
        )
    }
}

/// Whether one character, drawn with `font`, is exactly one cell wide (so it can share a run).
pub fn fits_one_cell(
    fonts: &mut egui::epaint::text::FontsView<'_>,
    font: &FontId,
    cell_width: f32,
    symbol: &str,
) -> bool {
    let mut chars = symbol.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => (fonts.glyph_width(font, c) - cell_width).abs() < 0.01,
        _ => false,
    }
}

/// Colours for cells that use the terminal's defaults (`Color::Reset`), and for the selection
/// and the cursor. They come from the same theme as the TUI's own colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridColors {
    pub fg: Color32,
    pub bg: Color32,
    pub selection: Color32,
    pub cursor: Color32,
}

fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c.0, c.1, c.2)
}

impl GridColors {
    pub fn from_theme(theme: &Theme) -> Self {
        let k = &theme.colors;
        Self {
            fg: rgb(k.text),
            bg: rgb(k.background),
            selection: rgb(k.selection),
            cursor: rgb(k.text),
        }
    }
}

/// The 16 ANSI colours, as xterm draws them.
const ANSI: [Color32; 16] = [
    Color32::from_rgb(0, 0, 0),
    Color32::from_rgb(205, 0, 0),
    Color32::from_rgb(0, 205, 0),
    Color32::from_rgb(205, 205, 0),
    Color32::from_rgb(0, 0, 238),
    Color32::from_rgb(205, 0, 205),
    Color32::from_rgb(0, 205, 205),
    Color32::from_rgb(229, 229, 229),
    Color32::from_rgb(127, 127, 127),
    Color32::from_rgb(255, 0, 0),
    Color32::from_rgb(0, 255, 0),
    Color32::from_rgb(255, 255, 0),
    Color32::from_rgb(92, 92, 255),
    Color32::from_rgb(255, 0, 255),
    Color32::from_rgb(0, 255, 255),
    Color32::from_rgb(255, 255, 255),
];

/// A terminal colour; `Reset` is `default`.
pub fn color(c: Color, default: Color32) -> Color32 {
    match c {
        Color::Reset => default,
        Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        Color::Indexed(i) => indexed(i),
        Color::Black => ANSI[0],
        Color::Red => ANSI[1],
        Color::Green => ANSI[2],
        Color::Yellow => ANSI[3],
        Color::Blue => ANSI[4],
        Color::Magenta => ANSI[5],
        Color::Cyan => ANSI[6],
        Color::Gray => ANSI[7],
        Color::DarkGray => ANSI[8],
        Color::LightRed => ANSI[9],
        Color::LightGreen => ANSI[10],
        Color::LightYellow => ANSI[11],
        Color::LightBlue => ANSI[12],
        Color::LightMagenta => ANSI[13],
        Color::LightCyan => ANSI[14],
        Color::White => ANSI[15],
    }
}

/// xterm's 256-colour palette (the inverse of `Rgb::to_ansi256`).
fn indexed(i: u8) -> Color32 {
    match i {
        0..=15 => ANSI[usize::from(i)],
        16..=231 => {
            let i = i - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + 40 * v };
            Color32::from_rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => {
            let v = 8 + 10 * (i - 232);
            Color32::from_rgb(v, v, v)
        }
    }
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

/// A cell's foreground and background, after `REVERSED` and `DIM`.
pub fn cell_colors(cell: &Cell, colors: &GridColors) -> (Color32, Color32) {
    let mut fg = color(cell.fg, colors.fg);
    let mut bg = color(cell.bg, colors.bg);
    if cell.modifier.contains(Modifier::REVERSED) {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.modifier.contains(Modifier::DIM) {
        fg = mix(fg, bg, 0.45);
    }
    (fg, bg)
}

/// A linear selection of cells in reading order, both ends included. Cells are (column, row).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (u16, u16),
    pub head: (u16, u16),
}

impl Selection {
    /// The first and the last selected cell.
    pub fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        let key = |(col, row): (u16, u16)| (row, col);
        if key(self.anchor) <= key(self.head) {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn contains(&self, col: u16, row: u16) -> bool {
        let ((c0, r0), (c1, r1)) = self.ordered();
        (row, col) >= (r0, c0) && (row, col) <= (r1, c1)
    }
}

/// A rectangle of one background colour: `cols` cells from (`col`, `row`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fill {
    pub col: u16,
    pub row: u16,
    pub cols: u16,
    pub color: Color32,
}

/// Text in one style from cell (`col`, `row`), covering `cols` cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub col: u16,
    pub row: u16,
    pub cols: u16,
    pub text: String,
    pub color: Color32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// One glyph placed on its own (wide, or from a fallback font): centred on its cells.
    pub alone: bool,
}

/// Everything to draw for one buffer, in cell coordinates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Backgrounds that differ from the default one (the view fills that first).
    pub fills: Vec<Fill>,
    pub runs: Vec<Run>,
}

#[derive(Clone, Copy, PartialEq)]
struct Look {
    color: Color32,
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
}

impl Run {
    /// One plain glyph placed on its own (the cursor uses it).
    pub fn glyph(col: u16, row: u16, cols: u16, text: &str, color: Color32) -> Self {
        Self {
            col,
            row,
            cols,
            text: text.to_string(),
            color,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            alone: true,
        }
    }

    fn start(col: u16, row: u16, cols: u16, text: &str, look: Look, alone: bool) -> Self {
        Self {
            col,
            row,
            cols,
            text: text.to_string(),
            color: look.color,
            bold: look.bold,
            italic: look.italic,
            underline: look.underline,
            strike: look.strike,
            alone,
        }
    }

    fn look(&self) -> Look {
        Look {
            color: self.color,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            strike: self.strike,
        }
    }
}

fn finish_run(run: Option<Run>, runs: &mut Vec<Run>) {
    if let Some(mut run) = run {
        // Trailing blanks were only kept to join words.
        let kept = run.text.trim_end_matches(' ').len();
        run.cols -= (run.text.len() - kept) as u16;
        run.text.truncate(kept);
        if !run.text.is_empty() {
            runs.push(run);
        }
    }
}

fn finish_fill(fill: Option<Fill>, default: Color32, fills: &mut Vec<Fill>) {
    if let Some(fill) = fill
        && fill.color != default
    {
        fills.push(fill);
    }
}

/// Plan the drawing of `buf`. `fits` says whether a (non-ASCII) single-cell symbol is drawn
/// exactly one cell wide by the font; see [`fits_one_cell`].
pub fn plan(
    buf: &Buffer,
    colors: &GridColors,
    selection: Option<&Selection>,
    fits: &mut dyn FnMut(&str) -> bool,
) -> Plan {
    let area = buf.area;
    let mut out = Plan::default();
    for row in 0..area.height {
        let mut fill: Option<Fill> = None;
        let mut run: Option<Run> = None;
        // Cells still covered by the last wide glyph, and that glyph's background.
        let mut covered = 0u16;
        let mut covering_bg = colors.bg;
        for col in 0..area.width {
            let cell = &buf[(area.x + col, area.y + row)];
            let (fg, own_bg) = cell_colors(cell, colors);
            let hidden = covered > 0;
            let base_bg = if hidden { covering_bg } else { own_bg };
            let bg = if selection.is_some_and(|s| s.contains(col, row)) {
                colors.selection
            } else {
                base_bg
            };
            match &mut fill {
                Some(f) if f.color == bg => f.cols += 1,
                _ => {
                    finish_fill(fill.take(), colors.bg, &mut out.fills);
                    fill = Some(Fill {
                        col,
                        row,
                        cols: 1,
                        color: bg,
                    });
                }
            }
            if hidden {
                covered -= 1;
                finish_run(run.take(), &mut out.runs);
                continue;
            }
            let width = cell.cell_width().max(1);
            if width > 1 {
                covered = width - 1;
                covering_bg = base_bg;
            }
            let m = cell.modifier;
            let look = Look {
                color: fg,
                bold: m.contains(Modifier::BOLD),
                italic: m.contains(Modifier::ITALIC),
                underline: m.contains(Modifier::UNDERLINED),
                strike: m.contains(Modifier::CROSSED_OUT),
            };
            let symbol = if m.contains(Modifier::HIDDEN) {
                " "
            } else {
                cell.symbol()
            };
            let blank = symbol.chars().all(|c| c == ' ') && !look.underline && !look.strike;
            if blank {
                // Invisible, whatever its colour: it may join the words on either side.
                match &mut run {
                    Some(r) if width == 1 => {
                        r.text.push(' ');
                        r.cols += 1;
                    }
                    _ => finish_run(run.take(), &mut out.runs),
                }
                continue;
            }
            let ascii = symbol.len() == 1 && symbol.as_bytes()[0].is_ascii_graphic();
            if width == 1 && (ascii || fits(symbol)) && drawn(symbol).is_none() {
                match &mut run {
                    Some(r) if r.look() == look => {
                        r.text.push_str(symbol);
                        r.cols += 1;
                    }
                    _ => {
                        finish_run(run.take(), &mut out.runs);
                        run = Some(Run::start(col, row, 1, symbol, look, false));
                    }
                }
            } else {
                finish_run(run.take(), &mut out.runs);
                out.runs
                    .push(Run::start(col, row, width, symbol, look, true));
            }
        }
        finish_fill(fill, colors.bg, &mut out.fills);
        finish_run(run, &mut out.runs);
    }
    out
}

fn layout(painter: &egui::Painter, font: FontId, run: &Run) -> Arc<egui::Galley> {
    let line = |on: bool| {
        if on {
            Stroke::new(1.0, run.color)
        } else {
            Stroke::NONE
        }
    };
    painter.layout_job(LayoutJob::single_section(
        run.text.clone(),
        TextFormat {
            font_id: font,
            color: run.color,
            italics: run.italic,
            underline: line(run.underline),
            strikethrough: line(run.strike),
            ..Default::default()
        },
    ))
}

/// Symbols the painter draws itself, so they look the same whatever fonts the system has
/// (egui's own fonts have none of them): braille patterns, which the TUI's spinner uses, the
/// check marks and crosses of tool results, and the block elements of the header's mark,
/// which a font's glyph would leave gaps between rows in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drawn {
    Braille(u8),
    Check,
    Cross,
    /// The part of the cell filled: left, top, right, bottom, as fractions of it.
    Block([f32; 4]),
}

fn drawn(text: &str) -> Option<Drawn> {
    let mut chars = text.chars();
    let (Some(c), None) = (chars.next(), chars.next()) else {
        return None;
    };
    match c {
        '\u{2800}'..='\u{28ff}' => Some(Drawn::Braille((u32::from(c) - 0x2800) as u8)),
        '✓' | '✔' => Some(Drawn::Check),
        '✗' | '✘' => Some(Drawn::Cross),
        '█' => Some(Drawn::Block([0.0, 0.0, 1.0, 1.0])),
        '▀' => Some(Drawn::Block([0.0, 0.0, 1.0, 0.5])),
        '▄' => Some(Drawn::Block([0.0, 0.5, 1.0, 1.0])),
        '▌' => Some(Drawn::Block([0.0, 0.0, 0.5, 1.0])),
        '▐' => Some(Drawn::Block([0.5, 0.0, 1.0, 1.0])),
        _ => None,
    }
}

fn paint_drawn(painter: &egui::Painter, cells: Rect, what: Drawn, color: Color32, bold: bool) {
    if let Drawn::Block([l, t, r, b]) = what {
        // A mesh, not a feathered rectangle: blocks in neighbouring cells meet without seams.
        let at = |x: f32, y: f32| cells.min + cells.size() * Vec2::new(x, y);
        let mut mesh = egui::Mesh::default();
        mesh.add_colored_rect(Rect::from_min_max(at(l, t), at(r, b)), color);
        painter.add(egui::Shape::mesh(mesh));
        return;
    }
    // A box half as wide as it is tall, centred on the cell.
    let size = Vec2::new((cells.height() / 2.0).min(cells.width()), cells.height());
    let r = Rect::from_center_size(cells.center(), size);
    let at = |x: f32, y: f32| Pos2::new(r.left() + r.width() * x, r.top() + r.height() * y);
    let stroke = Stroke::new((r.width() / if bold { 4.5 } else { 6.5 }).max(1.0), color);
    match what {
        Drawn::Braille(bits) => {
            // Dots 1-3 and 7 down the left column, 4-6 and 8 down the right.
            const DOTS: [(f32, f32); 8] = [
                (0.0, 0.0),
                (0.0, 1.0),
                (0.0, 2.0),
                (1.0, 0.0),
                (1.0, 1.0),
                (1.0, 2.0),
                (0.0, 3.0),
                (1.0, 3.0),
            ];
            let radius = (r.width() / 4.0).min(r.height() / 8.0) * 0.7;
            for (bit, (col, row)) in DOTS.iter().enumerate() {
                if bits & (1 << bit) != 0 {
                    let centre = at(0.27 + 0.46 * col, 0.17 + 0.22 * row);
                    painter.circle_filled(centre, radius, color);
                }
            }
        }
        Drawn::Check => {
            let points = vec![at(0.12, 0.55), at(0.4, 0.75), at(0.9, 0.3)];
            painter.add(egui::Shape::line(points, stroke));
        }
        Drawn::Cross => {
            painter.line_segment([at(0.15, 0.32), at(0.85, 0.76)], stroke);
            painter.line_segment([at(0.85, 0.32), at(0.15, 0.76)], stroke);
        }
        Drawn::Block(_) => {}
    }
}

/// Draw one run with the grid's top-left at `origin`.
pub fn paint_run(painter: &egui::Painter, origin: Pos2, cell: CellSize, font: &FontId, run: &Run) {
    let cells = cell.rect(origin, run.col, run.row, run.cols);
    if run.alone
        && let Some(what) = drawn(&run.text)
    {
        paint_drawn(painter, cells, what, run.color, run.bold);
        return;
    }
    let mut galley = layout(painter, font.clone(), run);
    let mut pos = cells.min;
    if run.alone {
        let width = galley.size().x;
        if width > cells.width() + 0.5 {
            // A fallback glyph wider than its cells: shrink it rather than overlap the next.
            let size = font.size * cells.width() / width;
            galley = layout(painter, FontId::new(size, font.family.clone()), run);
        }
        pos.x += ((cells.width() - galley.size().x) / 2.0).max(0.0);
        pos.y += ((cells.height() - galley.size().y) / 2.0).max(0.0);
    }
    painter.galley(pos, galley.clone(), run.color);
    if run.bold {
        // No bold monospace face ships with egui: draw twice, one pixel apart.
        let px = 1.0 / painter.pixels_per_point();
        painter.galley(pos + Vec2::new(px, 0.0), galley, run.color);
    }
}

/// Draw a plan with the grid's top-left at `origin`. Fill the default background first.
pub fn paint(painter: &egui::Painter, origin: Pos2, cell: CellSize, font: &FontId, plan: &Plan) {
    let mut mesh = egui::Mesh::default();
    for f in &plan.fills {
        mesh.add_colored_rect(cell.rect(origin, f.col, f.row, f.cols), f.color);
    }
    if !mesh.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
    for run in &plan.runs {
        paint_run(painter, origin, cell, font, run);
    }
}

/// The word under a cell (a run of non-blank cells in its row), for double-click selection.
pub fn word_at(buf: &Buffer, (col, row): (u16, u16)) -> Option<Selection> {
    let area = buf.area;
    if col >= area.width || row >= area.height {
        return None;
    }
    let blank = |c: u16| buf[(area.x + c, area.y + row)].symbol().trim().is_empty();
    if blank(col) {
        return None;
    }
    let mut start = col;
    while start > 0 && !blank(start - 1) {
        start -= 1;
    }
    let mut end = col;
    while end + 1 < area.width && !blank(end + 1) {
        end += 1;
    }
    Some(Selection {
        anchor: (start, row),
        head: (end, row),
    })
}

/// The text of the selected cells: one line per row, without trailing spaces.
pub fn selected_text(buf: &Buffer, selection: &Selection) -> String {
    text_of(buf, Some(selection))
}

/// The text on screen: one line per row, without trailing spaces, skipping the cells that wide
/// glyphs cover.
pub fn buffer_text(buf: &Buffer) -> String {
    text_of(buf, None)
}

fn text_of(buf: &Buffer, selection: Option<&Selection>) -> String {
    let area = buf.area;
    if area.is_empty() {
        return String::new();
    }
    let (first, last) = match selection {
        Some(s) => {
            let (a, b) = s.ordered();
            (a.1, b.1.min(area.height - 1))
        }
        None => (0, area.height - 1),
    };
    let mut lines = Vec::new();
    for row in first..=last {
        let mut line = String::new();
        let mut covered = 0u16;
        for col in 0..area.width {
            let cell = &buf[(area.x + col, area.y + row)];
            if covered > 0 {
                covered -= 1;
                continue;
            }
            covered = cell.cell_width().saturating_sub(1);
            if selection.is_none_or(|s| s.contains(col, row)) {
                line.push_str(cell.symbol());
            }
        }
        lines.push(line.trim_end().to_string());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect as TRect;
    use ratatui::style::Style;
    use std::collections::HashMap;

    const FG: Color32 = Color32::from_rgb(200, 200, 200);
    const BG: Color32 = Color32::from_rgb(10, 10, 10);
    const SEL: Color32 = Color32::from_rgb(40, 60, 90);

    fn colors() -> GridColors {
        GridColors {
            fg: FG,
            bg: BG,
            selection: SEL,
            cursor: FG,
        }
    }

    fn buffer(width: u16, height: u16) -> Buffer {
        Buffer::empty(TRect::new(0, 0, width, height))
    }

    /// Every non-ASCII symbol is drawn one cell wide, as with a font that has them all.
    fn all_fit(_: &str) -> bool {
        true
    }

    fn texts(plan: &Plan) -> Vec<(u16, u16, u16, &str)> {
        plan.runs
            .iter()
            .map(|r| (r.col, r.row, r.cols, r.text.as_str()))
            .collect()
    }

    #[test]
    fn runs_follow_styles_and_skip_blanks() {
        let mut buf = buffer(20, 2);
        buf.set_string(0, 0, "hello world", Style::new());
        buf.set_string(12, 0, "red", Style::new().fg(Color::Rgb(255, 0, 0)));
        buf.set_string(2, 1, "  x  ", Style::new());
        let plan = plan(&buf, &colors(), None, &mut all_fit);
        assert_eq!(
            texts(&plan),
            vec![(0, 0, 11, "hello world"), (12, 0, 3, "red"), (4, 1, 1, "x")]
        );
        assert_eq!(plan.runs[0].color, FG);
        assert_eq!(plan.runs[1].color, Color32::from_rgb(255, 0, 0));
        // Everything is on the default background: nothing to fill.
        assert!(plan.fills.is_empty(), "{:?}", plan.fills);
    }

    #[test]
    fn backgrounds_are_one_fill_per_run_of_cells() {
        let mut buf = buffer(10, 2);
        let blue = Color::Rgb(0, 0, 200);
        buf.set_string(2, 0, "abc", Style::new().bg(blue));
        buf.set_string(0, 1, "  ", Style::new().bg(Color::Indexed(196)));
        let plan = plan(&buf, &colors(), None, &mut all_fit);
        assert_eq!(
            plan.fills,
            vec![
                Fill {
                    col: 2,
                    row: 0,
                    cols: 3,
                    color: Color32::from_rgb(0, 0, 200)
                },
                Fill {
                    col: 0,
                    row: 1,
                    cols: 2,
                    color: Color32::from_rgb(255, 0, 0)
                },
            ]
        );
    }

    #[test]
    fn reverse_dim_and_text_attributes() {
        let mut buf = buffer(12, 1);
        let rev = Style::new()
            .fg(Color::Rgb(0, 200, 0))
            .add_modifier(Modifier::REVERSED | Modifier::BOLD);
        buf.set_string(0, 0, "LOW", rev);
        buf.set_string(4, 0, "dim", Style::new().add_modifier(Modifier::DIM));
        let decorated = Modifier::ITALIC | Modifier::UNDERLINED | Modifier::CROSSED_OUT;
        buf.set_string(8, 0, "u", Style::new().add_modifier(decorated));
        buf.set_string(10, 0, "h", Style::new().add_modifier(Modifier::HIDDEN));
        let plan = plan(&buf, &colors(), None, &mut all_fit);
        let low = &plan.runs[0];
        assert_eq!((low.text.as_str(), low.color, low.bold), ("LOW", BG, true));
        assert_eq!(
            plan.fills[0],
            Fill {
                col: 0,
                row: 0,
                cols: 3,
                color: Color32::from_rgb(0, 200, 0)
            }
        );
        let dim = &plan.runs[1];
        assert_eq!(dim.text, "dim");
        assert_eq!(dim.color, mix(FG, BG, 0.45));
        let u = &plan.runs[2];
        assert!(u.italic && u.underline && u.strike && !u.bold);
        // Hidden text is not drawn.
        assert_eq!(plan.runs.len(), 3);
    }

    #[test]
    fn wide_glyphs_take_two_cells_and_hide_the_next() {
        let mut buf = buffer(10, 1);
        buf.set_string(0, 0, "ab界cd", Style::new().bg(Color::Rgb(1, 2, 3)));
        // What a terminal keeps behind a wide glyph must not show.
        buf[(3, 0)].set_symbol("x");
        let plan = plan(&buf, &colors(), None, &mut all_fit);
        assert_eq!(
            texts(&plan),
            vec![(0, 0, 2, "ab"), (2, 0, 2, "界"), (4, 0, 2, "cd")]
        );
        assert!(plan.runs[1].alone);
        // One fill across the glyph and the cell it covers.
        assert_eq!(plan.fills.len(), 1);
        assert_eq!(plan.fills[0].cols, 6);
        assert_eq!(buffer_text(&buf), "ab界cd");
    }

    #[test]
    fn glyphs_the_font_cannot_fit_are_placed_alone() {
        let mut buf = buffer(10, 1);
        buf.set_string(0, 0, "a✓b──", Style::new());
        let mut wide_check = |s: &str| s != "✓";
        let plan = plan(&buf, &colors(), None, &mut wide_check);
        assert_eq!(
            texts(&plan),
            vec![(0, 0, 1, "a"), (1, 0, 1, "✓"), (2, 0, 3, "b──")]
        );
        assert!(plan.runs[1].alone && !plan.runs[2].alone);
    }

    #[test]
    fn colours_map_like_a_terminal() {
        assert_eq!(color(Color::Reset, FG), FG);
        assert_eq!(color(Color::Rgb(1, 2, 3), FG), Color32::from_rgb(1, 2, 3));
        assert_eq!(color(Color::Red, FG), Color32::from_rgb(205, 0, 0));
        assert_eq!(color(Color::Indexed(16), FG), Color32::from_rgb(0, 0, 0));
        assert_eq!(color(Color::Indexed(21), FG), Color32::from_rgb(0, 0, 255));
        assert_eq!(
            color(Color::Indexed(244), FG),
            Color32::from_rgb(128, 128, 128)
        );
        // The 256-colour fallback round-trips a theme colour to its nearest neighbour.
        let accent = Rgb(0x5f, 0xbf, 0xa6);
        let back = indexed(accent.to_ansi256());
        assert!(back.r().abs_diff(accent.0) < 40 && back.g().abs_diff(accent.1) < 40);
        let theme = low_view::theme::low_dark();
        let c = GridColors::from_theme(&theme);
        assert_eq!(c.bg, rgb(theme.colors.background));
        assert_eq!(c.selection, rgb(theme.colors.selection));
    }

    #[test]
    fn selection_highlights_and_copies_in_reading_order() {
        let mut buf = buffer(8, 3);
        buf.set_string(0, 0, "first", Style::new());
        buf.set_string(0, 1, "second", Style::new());
        buf.set_string(0, 2, "third", Style::new());
        // Dragged backwards: from row 2 col 2 up to row 0 col 3.
        let sel = Selection {
            anchor: (2, 2),
            head: (3, 0),
        };
        assert!(sel.contains(7, 0) && sel.contains(0, 1) && !sel.contains(3, 2));
        assert_eq!(selected_text(&buf, &sel), "st\nsecond\nthi");
        let plan = plan(&buf, &colors(), Some(&sel), &mut all_fit);
        assert_eq!(
            plan.fills,
            vec![
                Fill {
                    col: 3,
                    row: 0,
                    cols: 5,
                    color: SEL
                },
                Fill {
                    col: 0,
                    row: 1,
                    cols: 8,
                    color: SEL
                },
                Fill {
                    col: 0,
                    row: 2,
                    cols: 3,
                    color: SEL
                },
            ]
        );
        // Selecting changes backgrounds only.
        assert_eq!(texts(&plan)[1], (0, 1, 6, "second"));
    }

    #[test]
    fn double_click_picks_the_word() {
        let mut buf = buffer(20, 1);
        buf.set_string(0, 0, "run cargo test now", Style::new());
        let word = word_at(&buf, (6, 0)).unwrap();
        assert_eq!(selected_text(&buf, &word), "cargo");
        assert_eq!(word_at(&buf, (3, 0)), None);
        assert_eq!(word_at(&buf, (40, 0)), None);
    }

    const ORIGIN: Pos2 = Pos2::new(10.0, 20.0);

    /// Paint `buf` at `ORIGIN` through egui's real font pipeline; returns the cell size and the
    /// shapes. With `strict`, a glyph that no font has panics instead of drawing a box.
    fn paint_once(buf: &Buffer, strict: bool) -> (CellSize, Vec<egui::Shape>) {
        let ctx = egui::Context::default();
        if strict {
            ctx.set_missing_glyph_policy(egui::MissingGlyphPolicy::Panic);
        }
        let font = FontId::monospace(13.0);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 200.0))),
            ..Default::default()
        };
        let mut cell = None;
        let mut out = ctx.run_ui(input, |ui| {
            let c = ui.ctx().fonts_mut(|f| CellSize::measure(f, &font));
            let p = ui.ctx().fonts_mut(|f| {
                plan(buf, &colors(), None, &mut |s| {
                    fits_one_cell(f, &font, c.width, s)
                })
            });
            paint(ui.painter(), ORIGIN, c, &font, &p);
            cell = Some(c);
        });
        // No renderer takes the font atlas here.
        out.textures_delta.clear();
        let shapes = out.shapes.into_iter().map(|c| c.shape).collect();
        (cell.unwrap(), shapes)
    }

    /// Where each character's glyph starts, the first time it is drawn.
    fn glyph_x(shapes: &[egui::Shape]) -> HashMap<char, f32> {
        let mut seen = HashMap::new();
        for shape in shapes {
            if let egui::Shape::Text(t) = shape {
                for placed in &t.galley.rows {
                    for g in &placed.row.glyphs {
                        seen.entry(g.chr)
                            .or_insert(t.pos.x + placed.pos.x + g.pos.x);
                    }
                }
            }
        }
        seen
    }

    /// Every glyph lands on its cell, after a wide glyph too (a box here: egui bundles no CJK
    /// font; the app finds one among the system fonts).
    #[test]
    fn painted_glyphs_stay_on_the_grid() {
        let mut buf = buffer(24, 2);
        buf.set_string(0, 0, "abc界defghijklmnop", Style::new());
        buf.set_string(0, 1, "x─────y", Style::new().add_modifier(Modifier::BOLD));
        let (cell, shapes) = paint_once(&buf, false);
        let seen = glyph_x(&shapes);
        let cols: [(char, u16); 6] = [('a', 0), ('c', 2), ('d', 5), ('p', 17), ('x', 0), ('y', 6)];
        for (chr, col) in cols {
            let want = ORIGIN.x + f32::from(col) * cell.width;
            let got = seen[&chr];
            // Glyphs are rounded to whole pixels, one point here.
            assert!(
                (got - want).abs() <= 1.01,
                "{chr}: at {got}, cell starts at {want}"
            );
        }
        // The wide glyph is centred on its two cells.
        let wide = seen[&'界'];
        let (left, right) = (ORIGIN.x + 3.0 * cell.width, ORIGIN.x + 5.0 * cell.width);
        assert!(wide >= left - 0.01 && wide < right, "界 at {wide}");
    }

    /// egui's own fonts have no braille (the TUI's spinner) and no check mark: the grid draws
    /// them, so nothing falls back to a box.
    #[test]
    fn the_spinner_and_marks_need_no_font() {
        let mut buf = buffer(10, 1);
        buf.set_string(0, 0, "⠙ ✓ ✗", Style::new().add_modifier(Modifier::BOLD));
        let (cell, shapes) = paint_once(&buf, true);
        // ⠙ is dots 1, 4 and 5, all inside its cell.
        let spinner = cell.rect(ORIGIN, 0, 0, 1);
        let dots: Vec<Pos2> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Circle(circle) => Some(circle.center),
                _ => None,
            })
            .collect();
        assert_eq!(dots.len(), 3, "{dots:?}");
        assert!(
            dots.iter().all(|d| spinner.contains(*d)),
            "{dots:?} in {spinner:?}"
        );
        // The check mark is one path and the cross two segments, each inside its cell.
        let (check, cross) = (cell.rect(ORIGIN, 2, 0, 1), cell.rect(ORIGIN, 4, 0, 1));
        let mut strokes = 0;
        for s in &shapes {
            match s {
                egui::Shape::Path(p) => {
                    assert!(p.points.iter().all(|q| check.contains(*q)), "{p:?}");
                    strokes += 1;
                }
                egui::Shape::LineSegment { points, .. } => {
                    assert!(points.iter().all(|q| cross.contains(*q)), "{points:?}");
                    strokes += 1;
                }
                _ => {}
            }
        }
        assert_eq!(strokes, 3);
        assert!(glyph_x(&shapes).is_empty(), "no text laid out");
    }

    #[test]
    fn symbols_without_a_font_are_recognised() {
        assert_eq!(drawn("⠋"), Some(Drawn::Braille(0b0000_1011)));
        assert_eq!(drawn("\u{2800}"), Some(Drawn::Braille(0)));
        assert_eq!(drawn("✓"), Some(Drawn::Check));
        assert_eq!(drawn("✗"), Some(Drawn::Cross));
        assert_eq!(drawn("a"), None);
        assert_eq!(drawn("✓✓"), None);
        assert_eq!(drawn("▀"), Some(Drawn::Block([0.0, 0.0, 1.0, 0.5])));
        assert_eq!(drawn("█"), Some(Drawn::Block([0.0, 0.0, 1.0, 1.0])));
    }

    /// The header's mark: half blocks fill their halves of the cell edge to edge, as meshes,
    /// whatever the font has, so the bars meet across rows and columns without gaps.
    #[test]
    fn half_blocks_fill_their_cells() {
        let mut buf = buffer(4, 2);
        buf.set_string(0, 0, "▄█", Style::new());
        buf.set_string(0, 1, "▀▀", Style::new());
        let (cell, shapes) = paint_once(&buf, false);
        let mut rects: Vec<Rect> = shapes
            .iter()
            .filter_map(|s| match s {
                egui::Shape::Mesh(m) if m.vertices.len() == 4 => {
                    let mut r = Rect::NOTHING;
                    for v in &m.vertices {
                        r.extend_with(v.pos);
                    }
                    Some(r)
                }
                _ => None,
            })
            .collect();
        rects.sort_by(|a, b| (a.min.y, a.min.x).partial_cmp(&(b.min.y, b.min.x)).unwrap());
        let half = cell.height / 2.0;
        let want = [
            (1, 0.0, 1, cell.height),
            (0, half, 1, half),
            (0, cell.height, 1, half),
            (1, cell.height, 1, half),
        ];
        assert_eq!(rects.len(), want.len(), "{rects:?}");
        for (r, (col, top, cols, height)) in rects.iter().zip(want) {
            let x = ORIGIN.x + col as f32 * cell.width;
            assert!((r.min.x - x).abs() < 0.01, "{r:?}");
            assert!((r.width() - cols as f32 * cell.width).abs() < 0.01, "{r:?}");
            assert!((r.min.y - (ORIGIN.y + top)).abs() < 0.01, "{r:?}");
            assert!((r.height() - height).abs() < 0.01, "{r:?}");
        }
        assert!(glyph_x(&shapes).is_empty(), "no text laid out");
    }
}
