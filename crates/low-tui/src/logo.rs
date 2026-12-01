//! The full header's lockup (plan 2.3): LOW's mark with the wordmark "low" beside it, as
//! the brand draws them (`docs/design/brand/mark.toml`), in half blocks: one pixel a half
//! cell, so pixels are square, 57 x 12 of them in 57 columns by 6 rows.
//!
//! - The vector is hinted to the pixel grid as `grid16` is: the ascender of "l" 2 pixels,
//!   the upper bar 4, the gap 1, the lower bar 5; the stems of "l" and "o" on whole
//!   pixels; the hole a circle of 1.45 pixels (the brand's 1.30 opened, as `grid16` opens
//!   it) on a pixel's centre, so it stays round and open.
//! - In true colour and 256 colours each pixel takes the ink by how much of it the shape
//!   covers (sampled 6 x 6), so the round ends and letters are smooth; a half block holds
//!   two pixels, its glyph's colour and the cell's. The ink is lit from above: lighter at
//!   the top of each bar and letter, `text_strong` at the top in a dark theme and at the
//!   bottom in a light one.
//! - The hole is the light: open at rest; lit, it fills with the light's colour and the bar
//!   round it glows in that colour.
//! - A sheen (the lit ink, `accent`) can pass across it, left to right, slanted.
//! - In 16 colours and in mono (`NO_COLOR`) the pixels are whole: lit where the shape
//!   covers half of one, so the shapes alone read; the lit hole fills.

use crate::style::Palette;
use low_view::Rgb;
use low_view::brand::MARK;
use ratatui::style::{Color, Style};
use std::sync::LazyLock;

/// The lockup's size in pixels, and its rows of cells.
pub const COLS: usize = 57;
pub const ROWS: usize = 12;
pub const CELL_ROWS: u16 = (ROWS / 2) as u16;
/// The pixel columns of the mark, and where each letter of the wordmark starts.
pub const MARK_COLS: usize = 23;
pub const LETTERS: [usize; 3] = [26, 30, 40];
/// The hole: its centre and radius, in pixels.
pub const HOLE: (f32, f32, f32) = (19.5, 9.5, 1.45);
/// Pixels a unit of the mark across (the hinted rows are in [`unit_y`]).
const SCALE: f32 = 22.4;

/// How much of a pixel each part covers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    pub upper: f32,
    pub lower: f32,
    pub hole: f32,
    pub word: f32,
}

impl Cover {
    /// The ink: the bars and the letters.
    pub fn ink(&self) -> f32 {
        self.upper + self.lower + self.word
    }

    /// A whole pixel of a bar (16 colours, mono, and the launch's places).
    pub fn bar(&self) -> bool {
        self.upper + self.lower >= 0.5
    }
}

/// Piecewise linear through `knots` (pixel, unit), straight on past either end.
fn through(knots: &[(f32, f32)], p: f32) -> f32 {
    let k = knots
        .windows(2)
        .position(|w| p <= w[1].0)
        .unwrap_or(knots.len() - 2);
    let ((p0, u0), (p1, u1)) = (knots[k], knots[k + 1]);
    u0 + (u1 - u0) * (p - p0) / (p1 - p0)
}

/// A pixel's place in the mark's unit: across, then down.
pub fn unit_x(p: f32) -> f32 {
    let w = &MARK.wordmark;
    let o = &w.o;
    let right = w.w.points.iter().map(|q| q[0]).fold(0.0, f32::max);
    through(
        &[
            (0.0, 0.0),
            (SCALE, 1.0),
            (LETTERS[0] as f32, w.l.x0),
            (29.0, w.l.x1),
            (LETTERS[1] as f32, o.outer.cx - o.outer.rx),
            (33.0, o.inner.cx - o.inner.rx),
            (37.0, o.inner.cx + o.inner.rx),
            (LETTERS[2] as f32, o.outer.cx + o.outer.rx),
            (56.0, right),
        ],
        p,
    )
}

pub fn unit_y(p: f32) -> f32 {
    let m = &*MARK;
    through(
        &[
            (0.0, m.wordmark.ascender_top),
            (2.0, m.upper.y0),
            (6.0, m.upper.y1),
            (7.0, m.lower.y0),
            (12.0, m.lower.y1),
        ],
        p,
    )
}

/// Whether a point (in the mark's unit) is on the wordmark.
fn on_word(x: f32, y: f32) -> bool {
    let w = &MARK.wordmark;
    let inside = |e: &low_view::brand::Ellipse| {
        ((x - e.cx) / e.rx).powi(2) + ((y - e.cy) / e.ry).powi(2) <= 1.0
    };
    if (w.l.x0..=w.l.x1).contains(&x) && (w.l.y0..=w.l.y1).contains(&y) {
        return true;
    }
    if inside(&w.o.outer) && !inside(&w.o.inner) {
        return true;
    }
    // The w's polygon, even-odd.
    let p = &w.w.points;
    let mut c = false;
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// Each pixel's cover, row by row.
pub static COVER: LazyLock<Vec<Cover>> = LazyLock::new(|| {
    const N: usize = 6;
    let m = &*MARK;
    let mut out = vec![Cover::default(); COLS * ROWS];
    for j in 0..ROWS {
        for i in 0..COLS {
            let c = &mut out[j * COLS + i];
            for sy in 0..N {
                for sx in 0..N {
                    let px = i as f32 + (sx as f32 + 0.5) / N as f32;
                    let py = j as f32 + (sy as f32 + 0.5) / N as f32;
                    let (x, y) = (unit_x(px), unit_y(py));
                    let share = 1.0 / (N * N) as f32;
                    if m.upper.distance(x, y) <= 0.0 {
                        c.upper += share;
                    } else if m.lower.distance(x, y) <= 0.0 {
                        if (px - HOLE.0).hypot(py - HOLE.1) <= HOLE.2 {
                            c.hole += share;
                        } else {
                            c.lower += share;
                        }
                    } else if on_word(x, y) {
                        c.word += share;
                    }
                }
            }
        }
    }
    out
});

/// A pixel's cover.
pub fn cover(i: usize, j: usize) -> Cover {
    COVER[j * COLS + i]
}

/// How the lockup is drawn: the light's colour when it is on, and the sheen's place (0 as
/// it enters on the left, 1 as it leaves on the right) while one passes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub light: Option<Rgb>,
    pub sheen: Option<f32>,
}

/// How many colours the pixels may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// True colour or 256: every pixel its own shade.
    Rich,
    /// 16 colours: whole pixels in the ink and the light.
    Flat,
    /// The terminal's own colours (`NO_COLOR`): whole pixels.
    Mono,
}

impl Depth {
    pub fn of(pal: &Palette) -> Depth {
        if pal.mono() {
            Depth::Mono
        } else if pal.flat() {
            Depth::Flat
        } else {
            Depth::Rich
        }
    }
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

/// The sheen's strength at pixel `(x, y)` (its centre), for a sheen at `at`: a soft band,
/// slanted like `/`, 3 pixels either side of its middle.
pub fn sheen_at(at: f32, x: f32, y: f32, cols: f32, slant: f32) -> f32 {
    let from = -8.0;
    let to = cols + slant * ROWS as f32 + 8.0;
    let mid = from + (to - from) * at.clamp(0.0, 1.0);
    let d = (x + slant * y - mid) / 3.2;
    let a = (-d * d).exp();
    if a < 0.02 { 0.0 } else { a }
}

/// The ink at the top and the bottom of each part, and the sheen's colour and strength.
pub struct Inks {
    pub background: Rgb,
    pub top: Rgb,
    pub bottom: Rgb,
    pub sheen: Rgb,
    pub sheen_strength: f32,
    /// The ink of whole pixels (16 colours).
    pub flat: Rgb,
}

impl Inks {
    pub fn of(pal: &Palette) -> Inks {
        let t = &pal.theme;
        let c = &t.colors;
        let strong = pal.derived().text_strong;
        let (top, bottom, sheen, strength) = if t.dark {
            (
                strong,
                mix(c.text, c.background, 0.16),
                mix(c.accent, strong, 0.4),
                0.6,
            )
        } else {
            (mix(c.text, c.background, 0.14), strong, c.accent, 0.45)
        };
        Inks {
            background: c.background,
            top,
            bottom,
            sheen,
            sheen_strength: strength,
            flat: c.text,
        }
    }
}

/// Each pixel's colour, row by row: `None` where the screen's background shows.
pub fn pixels(inks: &Inks, depth: Depth, look: Look) -> Vec<Option<Rgb>> {
    let m = &*MARK;
    let w = &m.wordmark;
    let mut out = Vec::with_capacity(COLS * ROWS);
    for j in 0..ROWS {
        let y = unit_y(j as f32 + 0.5);
        for i in 0..COLS {
            let c = cover(i, j);
            if depth != Depth::Rich {
                out.push(if c.ink() >= 0.5 {
                    Some(inks.flat)
                } else if c.hole >= 0.5 {
                    look.light
                } else {
                    None
                });
                continue;
            }
            // Lit from above: each part's own top to its bottom.
            let (y0, y1) = if c.upper >= c.lower.max(c.word) {
                (m.upper.y0, m.upper.y1)
            } else if c.lower >= c.word {
                (m.lower.y0, m.lower.y1)
            } else {
                (w.ascender_top, w.baseline)
            };
            let mut ink = mix(inks.top, inks.bottom, (y - y0) / (y1 - y0));
            if let Some(at) = look.sheen {
                let a = sheen_at(at, i as f32 + 0.5, j as f32 + 0.5, COLS as f32, 0.6);
                ink = mix(ink, inks.sheen, a * inks.sheen_strength);
            }
            // The pixel's parts over the background: the ink, and the lit hole's light.
            let hole = if look.light.is_some() { c.hole } else { 0.0 };
            let covered = c.ink() + hole;
            let mut col = match look.light {
                Some(light) if hole > 0.0 => mix(ink, light, hole / covered),
                _ => ink,
            };
            col = mix(inks.background, col, covered);
            if let Some(light) = look.light {
                // The glow: the bar round the hole takes the light, fading over 2.6 pixels.
                let d = (i as f32 + 0.5 - HOLE.0).hypot(j as f32 + 0.5 - HOLE.1);
                let glow = 0.55 * (1.0 - (d - HOLE.2) / 2.6).clamp(0.0, 1.0);
                col = mix(col, light, glow * (c.upper + c.lower));
            }
            out.push((covered >= 0.03).then_some(col));
        }
    }
    out
}

/// A grey's nearest of the 256 colours' greys (the ramp 232 to 255, black and white), or
/// `None` for a colour with a hue.
pub fn grey256(c: Rgb) -> Option<Color> {
    let (lo, hi) = (c.0.min(c.1).min(c.2), c.0.max(c.1).max(c.2));
    if hi - lo > 24 {
        return None;
    }
    let l = (u32::from(c.0) * 299 + u32::from(c.1) * 587 + u32::from(c.2) * 114) / 1000;
    Some(Color::Indexed(match l {
        0..4 => 16,
        247.. => 231,
        // The ramp: 8, 18, ..., 238.
        _ => 232 + ((l.saturating_sub(3)) / 10).min(23) as u8,
    }))
}

/// Two pixels as a half block: its glyph, and the colours of the glyph and of the cell
/// (`None`: the screen's own). Equal colours make a whole block.
pub fn half(
    top: Option<Color>,
    bottom: Option<Color>,
) -> Option<(char, Option<Color>, Option<Color>)> {
    match (top, bottom) {
        (None, None) => None,
        (Some(t), Some(b)) if t == b => Some(('█', Some(t), None)),
        (Some(t), None) => Some(('▀', Some(t), None)),
        (None, Some(b)) => Some(('▄', Some(b), None)),
        (Some(t), Some(b)) => Some(('▀', Some(t), Some(b))),
    }
}

/// The lockup's cells for `look` in the palette's colours: (column, row, glyph, style)
/// inside it, its blank cells left out. In mono the glyphs have no colours.
pub fn cells(pal: &Palette, look: Look) -> Vec<(u16, u16, char, Style)> {
    let depth = Depth::of(pal);
    let look = Look {
        sheen: look.sheen.filter(|_| depth == Depth::Rich),
        ..look
    };
    let px = pixels(&Inks::of(pal), depth, look);
    // In mono every lit pixel is one colour: the terminal's. In 256 colours the shades of
    // the ink are the greys (the nearest of the palette's would turn some blue).
    let color = |p: Option<Rgb>| {
        p.map(|c| match depth {
            Depth::Mono => Color::Reset,
            Depth::Rich if !pal.truecolor() => grey256(c).unwrap_or_else(|| pal.color(c)),
            _ => pal.color(c),
        })
    };
    let mut out = Vec::new();
    for row in 0..ROWS / 2 {
        for i in 0..COLS {
            let top = color(px[2 * row * COLS + i]);
            let bottom = color(px[(2 * row + 1) * COLS + i]);
            if let Some((c, fg, bg)) = half(top, bottom) {
                let mut st = Style::new();
                if depth != Depth::Mono {
                    if let Some(fg) = fg {
                        st = st.fg(fg);
                    }
                    if let Some(bg) = bg {
                        st = st.bg(bg);
                    }
                }
                out.push((i as u16, row as u16, c, st));
            }
        }
    }
    out
}

/// A pixel the launch's dots land on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Its column and row, in pixels.
    pub at: (usize, usize),
    /// Its middle in the mark's unit.
    pub key: [f32; 2],
    pub upper: bool,
    pub ring: bool,
}

/// The pixels the launch's dots land on: every whole pixel of the bars, with its place in
/// the mark's unit, whether it is on the upper bar, and whether it is round the hole (next
/// to one of its pixels, side by side: 8, fewer than the launch's 12 dots round its hole).
pub fn places() -> Vec<Place> {
    let hole: Vec<(usize, usize)> = (0..ROWS)
        .flat_map(|j| (0..COLS).map(move |i| (i, j)))
        .filter(|&(i, j)| cover(i, j).hole >= 0.5)
        .collect();
    let mut out = Vec::new();
    for j in 0..ROWS {
        for i in 0..MARK_COLS {
            let c = cover(i, j);
            if !c.bar() {
                continue;
            }
            let ring = hole
                .iter()
                .any(|&(hx, hy)| hx.abs_diff(i) + hy.abs_diff(j) == 1);
            let key = [unit_x(i as f32 + 0.5), unit_y(j as f32 + 0.5)];
            out.push(Place {
                at: (i, j),
                key,
                upper: c.upper >= c.lower,
                ring,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pal(theme: low_view::Theme) -> Palette {
        let mut p = Palette::new(theme);
        p.set_truecolor(true);
        p
    }

    /// The whole pixels draw the brand: two bars, a gap, the hole open in the lower one,
    /// "low" beside them; the stems land on whole pixels.
    #[test]
    fn the_lockup_is_the_brand_s() {
        let art: Vec<String> = (0..ROWS)
            .map(|j| {
                (0..COLS)
                    .map(|i| {
                        let c = cover(i, j);
                        if c.ink() >= 0.5 {
                            '#'
                        } else if c.hole >= 0.5 {
                            'o'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect();
        let want = [
            "..........................###............................",
            "..........................###............................",
            ".#############............###............................",
            "##############............###...######..###...###....###.",
            "##############............###..########.####..####..###..",
            ".#############............###.####..####.###..####..###..",
            "..........................###.###....###.###.#####..###..",
            ".####################.....###.###....###.#############...",
            "###################o##....###.###....###..#####.######...",
            "##################ooo#....###.####..####..#####..#####...",
            "###################o##....###..########...#####..####....",
            ".####################.....###...######.....###...####....",
        ];
        assert_eq!(art, want, "\n{}", art.join("\n"));
        // The hole is the hinted circle, open in the middle of the lower bar's right end.
        assert!(cover(19, 9).hole > 0.99);
        // The gap between the bars is clear under the mark.
        assert!((0..MARK_COLS).all(|i| cover(i, 6).ink() < 0.2));
        // Each hinted stem edge is within half a pixel of the vector's at the scale.
        let w = &MARK.wordmark;
        for (px, u) in [
            (26.0, w.l.x0),
            (29.0, w.l.x1),
            (40.0, w.o.outer.cx + w.o.outer.rx),
        ] {
            assert!((u * SCALE - px).abs() <= 0.65, "{px} {u}");
        }
    }

    /// 16 colours from `TERM`, unless `COLORTERM` or true colour says more.
    #[test]
    fn sixteen_colours_from_the_terminal() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        use crate::style::ansi16_from;
        assert!(ansi16_from(env(&[("TERM", "linux")])));
        assert!(ansi16_from(env(&[("TERM", "xterm-color")])));
        assert!(!ansi16_from(env(&[("TERM", "xterm-256color")])));
        assert!(!ansi16_from(env(&[])));
        assert!(!ansi16_from(env(&[
            ("TERM", "linux"),
            ("COLORTERM", "truecolor")
        ])));
        let mut p = Palette::new(low_view::theme::low_dark());
        p.set_ansi16(true);
        assert_eq!(Depth::of(&p), Depth::Flat);
        p.set_truecolor(true);
        assert_eq!(Depth::of(&p), Depth::Rich);
        assert_eq!(
            Depth::of(&Palette::new(low_view::theme::mono())),
            Depth::Mono
        );
    }

    #[test]
    fn half_blocks_hold_two_pixels() {
        let (a, b) = (Some(Color::Red), Some(Color::Blue));
        assert_eq!(half(None, None), None);
        assert_eq!(half(a, a), Some(('█', a, None)));
        assert_eq!(half(a, None), Some(('▀', a, None)));
        assert_eq!(half(None, b), Some(('▄', b, None)));
        assert_eq!(half(a, b), Some(('▀', a, b)));
    }

    /// In true colour the edges blend into the background and the ink is lit from above;
    /// the lit hole fills with the light and the bar round it glows.
    #[test]
    fn rich_pixels_shade_and_glow() {
        let p = pal(low_view::theme::low_dark());
        let inks = Inks::of(&p);
        let rest = pixels(&inks, Depth::Rich, Look::default());
        let at = |px: &[Option<Rgb>], i: usize, j: usize| px[j * COLS + i];
        // Lit from above: the upper bar's top row is lighter than its bottom row.
        let (top, bottom) = (at(&rest, 6, 2).unwrap(), at(&rest, 6, 5).unwrap());
        assert!(top.0 > bottom.0, "{top:?} {bottom:?}");
        // A round end is part covered: between the background and the ink.
        let end = at(&rest, 0, 2).unwrap();
        assert!(end.0 > inks.background.0 && end.0 < bottom.0, "{end:?}");
        // The hole is open at rest.
        assert_eq!(at(&rest, 19, 9), None);
        let light = p.theme.colors.accent;
        let lit = pixels(
            &inks,
            Depth::Rich,
            Look {
                light: Some(light),
                sheen: None,
            },
        );
        assert_eq!(at(&lit, 19, 9), Some(light));
        // The glow: next to the hole the bar leans to the light; far off, it does not.
        let near = at(&lit, 17, 9).unwrap();
        assert_ne!(near, at(&rest, 17, 9).unwrap());
        assert_eq!(at(&lit, 4, 9), at(&rest, 4, 9));
        // The sheen brightens the band it is on and nothing far from it.
        let shone = pixels(
            &inks,
            Depth::Rich,
            Look {
                light: None,
                sheen: Some(0.2),
            },
        );
        let changed: Vec<usize> = (0..COLS)
            .filter(|&i| (0..ROWS).any(|j| at(&shone, i, j) != at(&rest, i, j)))
            .collect();
        assert!(!changed.is_empty() && changed.len() < 16, "{changed:?}");
        // In 16 colours and mono, whole pixels only.
        let flat = pixels(&inks, Depth::Flat, Look::default());
        assert!(flat.iter().flatten().all(|&c| c == p.theme.colors.text));
        assert_eq!(at(&flat, 0, 2), None);
    }

    /// The cells: half blocks with the cell's colour for the lower pixel; in mono no
    /// colours at all, and the lit hole filled.
    #[test]
    fn cells_pack_the_pixels() {
        let p = pal(low_view::theme::low_dark());
        let cells = cells(&p, Look::default());
        assert!(
            cells
                .iter()
                .all(|&(x, y, ..)| (x as usize) < COLS && y < CELL_ROWS)
        );
        assert!(cells.iter().any(|(.., st)| st.bg.is_some()));
        let mono = pal(low_view::theme::mono());
        let rest = super::cells(&mono, Look::default());
        assert!(rest.iter().all(|(.., st)| *st == Style::new()));
        let glyph = |cells: &[(u16, u16, char, Style)], x: u16, y: u16| {
            cells.iter().find(|c| (c.0, c.1) == (x, y)).map(|c| c.2)
        };
        // The hole's middle column: open at rest, whole when lit.
        assert_eq!(glyph(&rest, 19, 4), None);
        assert_eq!(glyph(&rest, 19, 5), Some('▄'));
        let lit = super::cells(
            &mono,
            Look {
                light: Some(Rgb(1, 2, 3)),
                sheen: None,
            },
        );
        assert_eq!(glyph(&lit, 19, 4), Some('█'));
        assert_eq!(glyph(&lit, 19, 5), Some('█'));
    }

    #[test]
    fn places_are_the_bars_whole_pixels() {
        let places = places();
        let upper = places.iter().filter(|p| p.upper).count();
        let ring = places.iter().filter(|p| p.ring).count();
        assert!(places.iter().all(|p| p.at.0 < MARK_COLS));
        assert!(
            upper > 40 && places.len() - upper > 80,
            "{upper} {}",
            places.len()
        );
        assert_eq!(ring, 8);
    }
}
