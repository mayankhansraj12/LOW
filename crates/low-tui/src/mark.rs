//! The header's mark (plan 2.3): LOW's two bars and the light, then "low", at the size
//! the screen has room for ([`Size`]).
//!
//! - Small (under 70 columns or 24 rows): one row, the bars as Braille dots from the
//!   brand's geometry (`low_view::brand::MARK`), then the light: `⠭⠭⠭⠤⠤◦ low`; in ASCII
//!   (`LOW_ASCII=1`, or a locale that is not UTF-8) `=-o low`.
//! - Medium: [`BIG`] as Braille, 9 columns by 2 rows; in ASCII, [`ASCII_BIG`].
//! - Full (100 x 30 and up): [`BIG`] as half blocks, one pixel a half cell, 18 columns by
//!   4 rows; in ASCII, [`ASCII_BIG`].
//!
//! In the big forms the hole is the light: open at rest, filled when it is on.

use low_view::brand::{DotMap, MARK};

/// Braille cells the lower bar spans.
pub const CELLS: usize = 5;

/// The light's state: off, working, waiting for the user, or after a failed turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Idle,
    Busy,
    Waiting,
    Failed,
}

/// The two bars, `cells` Braille cells wide (two dots a cell): the upper bar on the
/// cell's top row of dots, the lower bar on its third, each dot lit where its centre is
/// inside the bar in the mark's own box.
pub fn bars(cells: usize) -> String {
    let dots = 2 * cells;
    let lit = |bar: &low_view::brand::Bar, k: usize| {
        let x = (k as f32 + 0.5) / dots as f32 * MARK.mark.width;
        bar.x0 <= x && x <= bar.x1
    };
    (0..cells)
        .map(|c| {
            let (l, r) = (2 * c, 2 * c + 1);
            // Braille: dot 1 (0x01) and dot 4 (0x08) are the top row, dots 3 (0x04) and
            // 6 (0x20) the third.
            let mut bits = 0u32;
            if lit(&MARK.upper, l) {
                bits |= 0x01;
            }
            if lit(&MARK.upper, r) {
                bits |= 0x08;
            }
            if lit(&MARK.lower, l) {
                bits |= 0x04;
            }
            if lit(&MARK.lower, r) {
                bits |= 0x20;
            }
            char::from_u32(0x2800 + bits).unwrap_or(' ')
        })
        .collect()
}

/// The working light: the bars `cells` wide with the dot at `phase` (0 to 1) along the
/// lower bar, one half-cell thicker there (Braille dots 7 and 8 under dots 3 and 6), and
/// the cell it is in, which is drawn in `accent`.
pub fn working(cells: usize, phase: f32) -> (String, usize) {
    let halves = 2 * cells.max(1);
    let at = ((phase.clamp(0.0, 1.0) * (halves - 1) as f32).round() as usize).min(halves - 1);
    let out = bars(cells)
        .chars()
        .enumerate()
        .map(|(i, c)| {
            if i != at / 2 {
                return c;
            }
            let bit = if at.is_multiple_of(2) { 0x40 } else { 0x80 };
            char::from_u32(c as u32 | bit).unwrap_or(c)
        })
        .collect();
    (out, at / 2)
}

/// The light as one glyph: a ring at rest, a dot otherwise (its colour says which).
pub fn light(state: Light, ascii: bool) -> &'static str {
    match (state, ascii) {
        (Light::Idle, false) => "◦",
        (_, false) => "●",
        (Light::Idle, true) => "o",
        (_, true) => "*",
    }
}

/// The bars in ASCII: the upper one over the lower, as one column each.
pub const ASCII_BARS: &str = "=-";

/// Whether to draw the mark in ASCII: `LOW_ASCII=1`, or the locale says it is not UTF-8.
pub fn ascii_from_env(var: impl Fn(&str) -> Option<String>) -> bool {
    if var("LOW_ASCII").is_some_and(|v| v.trim() == "1") {
        return true;
    }
    // The first of these that is set names the character set.
    let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .filter_map(&var)
        .find(|v| !v.is_empty());
    match locale {
        Some(l) => {
            let l = l.to_ascii_lowercase();
            // "C" and "POSIX" are ASCII; anything that names UTF-8 is not.
            !(l.contains("utf-8") || l.contains("utf8"))
        }
        // Nothing set (an app's embedded view, most terminals on macOS): UTF-8.
        None => false,
    }
}

/// The header's size, from the screen's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// [`BIG`] as half blocks, 4 rows (ASCII: [`ASCII_BIG`], 2 rows).
    Full,
    /// [`BIG`] as Braille, 2 rows (ASCII: [`ASCII_BIG`]).
    Medium,
    /// The one-row mark.
    Small,
}

/// The smallest screens for the full and the medium header.
pub const FULL_MIN: (u16, u16) = (100, 30);
pub const MEDIUM_MIN: (u16, u16) = (70, 24);

impl Size {
    pub fn for_screen(width: u16, height: u16) -> Size {
        if width >= FULL_MIN.0 && height >= FULL_MIN.1 {
            Size::Full
        } else if width >= MEDIUM_MIN.0 && height >= MEDIUM_MIN.1 {
            Size::Medium
        } else {
            Size::Small
        }
    }

    /// The size for a screen `width` x `height` whose rows under the header need `below`
    /// of them: a size down while the header would not leave them, so the message box is
    /// never pushed off the screen.
    pub fn fit(width: u16, height: u16, ascii: bool, below: u16) -> Size {
        let mut size = Size::for_screen(width, height);
        while size != Size::Small && size.rows(ascii) + below > height {
            size = size.smaller();
        }
        size
    }

    /// The rows the header takes.
    pub fn rows(self, ascii: bool) -> u16 {
        match (self, ascii) {
            (Size::Small, _) => 1,
            (Size::Full, false) => 4,
            _ => 2,
        }
    }

    /// The next size down.
    pub fn smaller(self) -> Size {
        match self {
            Size::Full => Size::Medium,
            _ => Size::Small,
        }
    }

    /// Where "low" starts: its column and row. The big marks start at column 1, with two
    /// columns before the words; the words take the middle rows of the full mark.
    pub fn word_at(self, ascii: bool) -> (u16, u16) {
        match (self, ascii) {
            (Size::Small, true) => (1 + ASCII_BARS.len() as u16 + 2, 0),
            (Size::Small, false) => (1 + CELLS as u16 + 2, 0),
            (_, true) => (1 + ASCII_BIG[1].len() as u16 + 2, 0),
            (Size::Full, false) => (1 + BIG_COLS as u16 + 2, 1),
            (Size::Medium, false) => (1 + BIG_COLS.div_ceil(2) as u16 + 2, 0),
        }
    }
}

/// The big mark: 18 x 8 square pixels (a half cell each, or a Braille dot), hinted from the
/// brand's vector as `grid16` is: the upper bar 12 wide (0.64 of the mark) and 3 high, the
/// gap a whole row, the lower bar 4 high, each bar's corners cut to round it, and the hole
/// 2 x 2 at (15.5, 5.5), its centre where the vector's is (15.8, 6.0) to the half pixel.
pub const BIG: &str = "\
.##########.......
############......
.##########.......
..................
.################.
###############..#
###############..#
.################.";

/// [`BIG`]'s size in pixels.
pub const BIG_COLS: usize = 18;
pub const BIG_ROWS: usize = 8;

/// The big mark in ASCII: the bars as `=` between round ends, the light an `o` in the lower
/// one. The upper bar is 8 of the lower's 13 columns, as the brand's is 0.64 of it.
pub const ASCII_BIG: [&str; 2] = ["(======)", "(==========o)"];

/// [`BIG`] as a map.
pub fn big_map() -> DotMap {
    DotMap::parse(BIG).expect("BIG is a map")
}

/// The dark dots of a map that no path of dark dots joins to its edge: its holes.
pub fn enclosed(map: &DotMap) -> Vec<(usize, usize)> {
    let (w, h) = (map.cols, map.rows);
    let mut outside = vec![false; w * h];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for x in 0..w {
        stack.push((x, 0));
        stack.push((x, h - 1));
    }
    for y in 0..h {
        stack.push((0, y));
        stack.push((w - 1, y));
    }
    while let Some((x, y)) = stack.pop() {
        if map.is_lit(x, y) || outside[y * w + x] {
            continue;
        }
        outside[y * w + x] = true;
        if x > 0 {
            stack.push((x - 1, y));
        }
        if x + 1 < w {
            stack.push((x + 1, y));
        }
        if y > 0 {
            stack.push((x, y - 1));
        }
        if y + 1 < h {
            stack.push((x, y + 1));
        }
    }
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if !map.is_lit(x, y) && !outside[y * w + x] {
                out.push((x, y));
            }
        }
    }
    out
}

/// The big mark as the header draws it: its rows of glyphs, and the cells that hold the
/// light (the hole), as (column, row) inside the mark.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Big {
    pub rows: Vec<String>,
    pub light: Vec<(u16, u16)>,
}

/// The big mark for `size` (full or medium), the hole `filled` or open. Half blocks are
/// one pixel a half cell (`▀`, `▄`, `█`); Braille two by four a cell.
pub fn big(size: Size, ascii: bool, filled: bool) -> Big {
    if ascii || size == Size::Small {
        let light = ASCII_BIG[1].find('o').unwrap_or(0) as u16;
        let mut rows: Vec<String> = ASCII_BIG.iter().map(|r| r.to_string()).collect();
        if filled {
            rows[1] = rows[1].replace('o', "*");
        }
        return Big {
            rows,
            light: vec![(light, 1)],
        };
    }
    let map = big_map();
    let hole = enclosed(&map);
    let lit = |x: usize, y: usize| map.is_lit(x, y) || (filled && hole.contains(&(x, y)));
    let (sx, sy) = if size == Size::Full { (1, 2) } else { (2, 4) };
    let (cols, rows) = (BIG_COLS.div_ceil(sx), BIG_ROWS.div_ceil(sy));
    let mut light: Vec<(u16, u16)> = hole
        .iter()
        .map(|&(x, y)| ((x / sx) as u16, (y / sy) as u16))
        .collect();
    light.sort();
    light.dedup();
    let rows = (0..rows)
        .map(|cy| {
            (0..cols)
                .map(|cx| {
                    let mut bits = 0u32;
                    for dy in 0..sy {
                        for dx in 0..sx {
                            if lit(cx * sx + dx, cy * sy + dy) {
                                bits |= if sx == 1 {
                                    1 << dy
                                } else {
                                    braille_bit(dx, dy)
                                };
                            }
                        }
                    }
                    if bits == 0 {
                        ' '
                    } else if sx == 1 {
                        [' ', '▀', '▄', '█'][bits as usize]
                    } else {
                        char::from_u32(0x2800 + bits).unwrap_or(' ')
                    }
                })
                .collect()
        })
        .collect();
    Big { rows, light }
}

/// Braille's bit for the sub-dot at `(dx, dy)` of a cell (2 x 4).
pub fn braille_bit(dx: usize, dy: usize) -> u32 {
    match (dx, dy) {
        (0, 0) => 0x01,
        (0, 1) => 0x02,
        (0, 2) => 0x04,
        (0, 3) => 0x40,
        (1, 0) => 0x08,
        (1, 1) => 0x10,
        (1, 2) => 0x20,
        _ => 0x80,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_follows_the_screen() {
        assert_eq!(Size::for_screen(120, 40), Size::Full);
        assert_eq!(Size::for_screen(100, 30), Size::Full);
        assert_eq!(Size::for_screen(99, 40), Size::Medium);
        assert_eq!(Size::for_screen(200, 29), Size::Medium);
        assert_eq!(Size::for_screen(80, 24), Size::Medium);
        assert_eq!(Size::for_screen(70, 24), Size::Medium);
        assert_eq!(Size::for_screen(69, 40), Size::Small);
        assert_eq!(Size::for_screen(200, 23), Size::Small);
        assert_eq!(Size::for_screen(60, 20), Size::Small);
        assert_eq!((Size::Full.rows(false), Size::Full.rows(true)), (4, 2));
        assert_eq!((Size::Medium.rows(false), Size::Small.rows(false)), (2, 1));
        // The rows under it come first: a full screen whose composer and attachments need
        // 27 rows gets the medium header, and with 29 the one-row one.
        assert_eq!(Size::fit(100, 30, false, 26), Size::Full);
        assert_eq!(Size::fit(100, 30, false, 27), Size::Medium);
        assert_eq!(Size::fit(100, 30, false, 29), Size::Small);
        assert_eq!(Size::fit(100, 30, true, 28), Size::Full);
        assert_eq!(Size::fit(80, 24, false, 23), Size::Small);
    }

    /// The big mark from `BIG`: half blocks for the full size, Braille for the medium, the
    /// hole open at rest and filled when the light is on; the light's cells hold the hole.
    #[test]
    fn the_big_mark_is_the_brand_s() {
        let full = big(Size::Full, false, false);
        assert_eq!(
            full.rows,
            [
                "▄██████████▄      ",
                " ▀▀▀▀▀▀▀▀▀▀       ",
                "▄██████████████▀▀▄",
                "▀██████████████▄▄▀",
            ]
        );
        assert_eq!(full.light, [(15, 2), (15, 3), (16, 2), (16, 3)]);
        let lit = big(Size::Full, false, true);
        assert_eq!(&lit.rows[2][15 * 3..17 * 3], "██");
        assert_eq!(&lit.rows[3][15 * 3..17 * 3], "██");
        let medium = big(Size::Medium, false, false);
        assert_eq!(medium.rows, ["⠺⠿⠿⠿⠿⠗   ", "⢾⣿⣿⣿⣿⣿⣿⣏⡱"]);
        assert_eq!(medium.light, [(7, 1), (8, 1)]);
        assert_eq!(big(Size::Medium, false, true).rows[1], "⢾⣿⣿⣿⣿⣿⣿⣿⡷");
        let ascii = big(Size::Full, true, false);
        assert_eq!(ascii.rows, ["(======)", "(==========o)"]);
        assert_eq!(ascii.light, [(11, 1)]);
        assert_eq!(big(Size::Medium, true, true).rows[1], "(==========*)");
        // Every lit pixel is inside the brand's vector, and every dark one off it, but for
        // the hinted gap and corners: with half a pixel to spare.
        let map = big_map();
        let shape = MARK.shape();
        let px = MARK.mark.width / BIG_COLS as f32;
        let py = MARK.mark.height / BIG_ROWS as f32;
        for y in 0..BIG_ROWS {
            for x in 0..BIG_COLS {
                let (cx, cy) = ((x as f32 + 0.5) * px, (y as f32 + 0.5) * py);
                let d = shape.distance(cx, cy);
                if map.is_lit(x, y) {
                    assert!(d < 0.5 * px, "({x}, {y}) is lit off the mark: {d}");
                } else {
                    assert!(d > -0.5 * px, "({x}, {y}) is dark on the mark: {d}");
                }
            }
        }
        assert_eq!(enclosed(&map), [(15, 5), (16, 5), (15, 6), (16, 6)]);
    }

    #[test]
    fn the_bars_come_from_the_mark() {
        assert_eq!(bars(CELLS), "⠭⠭⠭⠤⠤");
        // Wider, the same proportions: the upper bar is about 0.63 of the lower.
        let wide = bars(10);
        assert_eq!(wide.chars().count(), 10);
        let upper = wide
            .chars()
            .map(|c| (c as u32 - 0x2800).count_ones() - ((c as u32 - 0x2800) & 0x24).count_ones())
            .sum::<u32>();
        assert_eq!(upper, 13, "{wide}");
    }

    #[test]
    fn the_working_dot_glides_along_the_lower_bar() {
        let (s, at) = working(CELLS, 0.0);
        assert_eq!((s.as_str(), at), ("⡭⠭⠭⠤⠤", 0));
        let (s, at) = working(CELLS, 1.0);
        assert_eq!((s.as_str(), at), ("⠭⠭⠭⠤⢤", 4));
        let (s, at) = working(CELLS, 0.5);
        assert_eq!(at, 2);
        assert_eq!(s.chars().count(), CELLS);
    }

    #[test]
    fn the_light_and_ascii() {
        assert_eq!(light(Light::Idle, false), "◦");
        assert_eq!(light(Light::Busy, false), "●");
        assert_eq!(light(Light::Idle, true), "o");
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |k: &str| {
                pairs
                    .iter()
                    .find(|(n, _)| *n == k)
                    .map(|(_, v)| v.to_string())
            }
        };
        assert!(!ascii_from_env(env(&[])));
        assert!(!ascii_from_env(env(&[("LANG", "en_GB.UTF-8")])));
        assert!(ascii_from_env(env(&[("LANG", "C")])));
        assert!(ascii_from_env(env(&[
            ("LC_ALL", "POSIX"),
            ("LANG", "en_US.UTF-8")
        ])));
        assert!(!ascii_from_env(env(&[
            ("LC_ALL", ""),
            ("LANG", "en_US.utf8")
        ])));
        assert!(ascii_from_env(env(&[
            ("LOW_ASCII", "1"),
            ("LANG", "en_US.UTF-8")
        ])));
    }
}
