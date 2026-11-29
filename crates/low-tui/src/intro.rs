//! The terminal's launch (ui-spec.md 6.14, plan-frontier 2.4): LOW's mark as a dot matrix
//! whose 219 dots leave the four corners and spiral into the middle, lock, then travel to
//! the header's place while shrinking, where "low" types in beside it; the interface then
//! appears dim, then normal.
//!
//! The dots' flights are `low_view::motion::intro`, the same pure function the apps use;
//! this file only puts them on a grid of cells. One dot is two columns by one row.
//!
//! | Phase | Time | What |
//! |---|---|---|
//! | Assemble | 0–1.20 s | `·` below half way, `•` below 0.9, `●` after, with two trailing `·`; `text_disabled` → `text_muted` → `text` |
//! | Lock | 1.20–1.45 s | Every dot `●`, stepping `text_muted` → `text` → `text_strong`; the hole's ring lights in `accent` half way |
//! | Dock | 1.45–1.90 s | On a Braille canvas (2 x 4 sub-dots a cell) each dot glides on `in_out` to its place in the header's mark, in the header's colours, the ring into the light; "low" types in beside it; the last tenth holds the header's mark itself, cell for cell |
//! | Reveal | 1.90–2.00 s | The interface, dim, then normal on the last frame; the header's mark stays as it is |
//!
//! 30 frames a second (15 over SSH), 60 frames (30). Smaller than 64 x 20: the mini form,
//! the header's mark typing in over 6 frames on the interface. Smaller than 40 x 12:
//! nothing. In the mono theme (`NO_COLOR`) it plays in the terminal's colour with dim,
//! normal and bold; in ASCII the glyphs are `.`, `o`, `#` and the canvas is whole cells.

use crate::style::Palette;
use low_view::brand::DotMap;
use low_view::motion::{Curve, intro as flight};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use std::time::Duration;

/// The whole launch, in seconds (`motion.intro_ms`).
pub const LENGTH: f32 = 2.0;
/// The end of each phase, in seconds.
pub const ASSEMBLE: f32 = 1.20;
pub const LOCK: f32 = 1.45;
pub const DOCK: f32 = 1.90;
/// Frames a second, and over SSH.
pub const FPS: u32 = 30;
pub const FPS_SSH: u32 = 15;
/// The mini form's frames.
pub const MINI_FRAMES: usize = 6;
/// The smallest screen for the whole launch, and for the mini form.
pub const FULL_MIN: (u16, u16) = (64, 20);
pub const MINI_MIN: (u16, u16) = (40, 12);
/// The most cells a frame writes: every dot and its two trailing dots.
pub const MAX_WRITES: usize = 657;

/// Which launch a screen of some size gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// The dots, the lock, the dock and the reveal.
    Full,
    /// The header's mark types in over the interface.
    Mini,
    /// Nothing.
    None,
}

impl Form {
    pub fn for_size(width: u16, height: u16) -> Form {
        if width >= FULL_MIN.0 && height >= FULL_MIN.1 {
            Form::Full
        } else if width >= MINI_MIN.0 && height >= MINI_MIN.1 {
            Form::Mini
        } else {
            Form::None
        }
    }
}

/// What the environment says of the launch: the frame rate, and ASCII glyphs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Env {
    pub fps: u32,
    pub ascii: bool,
}

impl Env {
    /// Over SSH (`SSH_TTY` or `SSH_CONNECTION` set) 15 frames a second, else 30.
    pub fn from_env(var: impl Fn(&str) -> Option<String>, ascii: bool) -> Env {
        let ssh = ["SSH_TTY", "SSH_CONNECTION"]
            .iter()
            .any(|k| var(k).is_some_and(|v| !v.is_empty()));
        Env {
            fps: if ssh { FPS_SSH } else { FPS },
            ascii,
        }
    }
}

/// The launch being played: its form, the dots' flights and the frame shown.
pub struct Intro {
    form: Form,
    fps: u32,
    ascii: bool,
    frames: usize,
    frame: usize,
    /// The screen it was started for, in cells.
    size: (u16, u16),
    /// The map's lit dots, in the flights' order, and which are on the hole's ring.
    lit: Vec<(usize, usize)>,
    ring: Vec<bool>,
    /// The mark's top-left cell at full size.
    origin: (u16, u16),
    flights: flight::Intro,
    /// Sub-dots a cell on the dock's canvas: Braille's 2 x 4, or whole cells in ASCII.
    sub: (usize, usize),
    /// Each dot's dock, in sub-dots: from its place in the matrix to its place in the
    /// header's mark.
    dock: Vec<[[f32; 2]; 2]>,
    /// Cells the last frame wrote (the frame budget).
    writes: std::cell::Cell<usize>,
}

/// Braille's bit for the sub-dot at `(dx, dy)` of a cell (2 x 4).
fn braille_bit(dx: usize, dy: usize) -> u32 {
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

/// The lit dots next to a hole of the map (dark dots that no path of dark dots joins to
/// its edge): the ring that lights in `accent`.
fn ring(map: &DotMap) -> Vec<(usize, usize)> {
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
    let hole = |x: usize, y: usize| !map.is_lit(x, y) && !outside[y * w + x];
    map.lit()
        .into_iter()
        .filter(|&(x, y)| {
            (x.saturating_sub(1)..=(x + 1).min(w - 1))
                .any(|nx| (y.saturating_sub(1)..=(y + 1).min(h - 1)).any(|ny| hole(nx, ny)))
        })
        .collect()
}

/// Each lit dot's way from the matrix (its cell from `origin`, two columns a dot) to the
/// header's mark, in sub-dots of `sub` a cell. In the header (columns 1 to 5, the light in
/// column 6) the upper bar is the first row of sub-dots and the lower bar the third, as
/// `mark::bars` draws them; the ring goes to the light. In ASCII, `=`, `-` and the light
/// are columns 1, 2 and 3.
fn dock_paths(
    map: &DotMap,
    lit: &[(usize, usize)],
    ring: &[(usize, usize)],
    origin: (u16, u16),
    sub: (usize, usize),
) -> Vec<[[f32; 2]; 2]> {
    let mark = &low_view::brand::MARK;
    let (sx, sy) = (sub.0 as f32, sub.1 as f32);
    let ascii = sub == (1, 1);
    // The ring's centre, to split it into the light's four sub-dots.
    let n = ring.len().max(1) as f32;
    let hole = [
        ring.iter().map(|d| d.0 as f32).sum::<f32>() / n,
        ring.iter().map(|d| d.1 as f32).sum::<f32>() / n,
    ];
    let split = (mark.upper.y1 + mark.lower.y0) / 2.0;
    let light = 1 + if ascii { 2 } else { crate::mark::CELLS };
    lit.iter()
        .map(|&(c, r)| {
            let from = if ascii {
                [
                    origin.0 as f32 + 2.0 * c as f32,
                    (origin.1 as usize + r) as f32,
                ]
            } else {
                // A 2 x 2 block in the middle rows of the dot's first column.
                [
                    sx * (origin.0 as f32 + 2.0 * c as f32),
                    sy * (origin.1 as usize + r) as f32 + 1.0,
                ]
            };
            let [x, y] = map.centre(mark, c, r);
            let upper = y < split;
            let to = if ring.contains(&(c, r)) {
                if ascii {
                    [light as f32, 0.0]
                } else {
                    [
                        sx * light as f32 + f32::from(c as f32 > hole[0]),
                        1.0 + f32::from(r as f32 > hole[1]),
                    ]
                }
            } else if ascii {
                [if upper { 1.0 } else { 2.0 }, 0.0]
            } else {
                // The header's sub-dot under the dot, kept inside the ones its bar lights,
                // so the last step is the header's glyphs exactly.
                let (lo, hi) = header_span(if upper { &mark.upper } else { &mark.lower });
                let k = ((x / mark.mark.width) * 2.0 * crate::mark::CELLS as f32).floor();
                [sx + k.clamp(lo, hi), if upper { 0.0 } else { 2.0 }]
            };
            [from, to]
        })
        .collect()
}

/// The first and last of the header's sub-dot columns that a bar lights, as
/// `mark::bars` decides it: those whose centre is inside the bar.
fn header_span(bar: &low_view::brand::Bar) -> (f32, f32) {
    let mark = &low_view::brand::MARK;
    let dots = 2 * crate::mark::CELLS;
    let lit: Vec<usize> = (0..dots)
        .filter(|&k| {
            let x = (k as f32 + 0.5) / dots as f32 * mark.mark.width;
            bar.x0 <= x && x <= bar.x1
        })
        .collect();
    let first = lit.first().copied().unwrap_or(0) as f32;
    (first, lit.last().copied().unwrap_or(dots - 1) as f32)
}

impl Intro {
    /// The launch for a screen `width` x `height`; `None` when it is too small for any.
    pub fn new(width: u16, height: u16, env: Env) -> Option<Intro> {
        let form = Form::for_size(width, height);
        if form == Form::None {
            return None;
        }
        let fps = env.fps.max(1);
        let map = DotMap::one();
        let lit = map.lit();
        let on_ring = ring(&map);
        let ring = lit.iter().map(|d| on_ring.contains(d)).collect();
        // The mark's cells: two columns a dot, centred.
        let (mw, mh) = (map.cols as u16 * 2, map.rows as u16);
        let origin = (width.saturating_sub(mw) / 2, height.saturating_sub(mh) / 2);
        // Dot space: x in dots (two columns), y in rows. A dot of column `c` lands at
        // `origin.0 / 2 + c + 0.5`, drawn at column `origin.0 + 2c`.
        let centre = [
            origin.0 as f32 / 2.0 + map.cols as f32 / 2.0,
            origin.1 as f32 + map.rows as f32 / 2.0,
        ];
        let (fw, fh) = (width as f32 / 2.0, height as f32);
        let corners = [[0.0, 0.0], [fw, 0.0], [fw, fh], [0.0, fh]];
        let targets = flight::targets(&map, centre);
        let flights = flight::Intro::new(&targets, centre, corners, ASSEMBLE, flight::SEED);
        let sub = if env.ascii { (1, 1) } else { (2, 4) };
        let dock = dock_paths(&map, &lit, &on_ring, origin, sub);
        let frames = match form {
            Form::Full => (LENGTH * fps as f32).round() as usize,
            _ => MINI_FRAMES,
        };
        Some(Intro {
            form,
            fps,
            ascii: env.ascii,
            frames,
            frame: 0,
            size: (width, height),
            lit,
            ring,
            origin,
            flights,
            sub,
            dock,
            writes: std::cell::Cell::new(0),
        })
    }

    #[cfg(test)]
    pub fn form(&self) -> Form {
        self.form
    }

    /// Frames in the whole launch.
    #[cfg(test)]
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// The frame shown, from 0.
    #[cfg(test)]
    pub fn frame(&self) -> usize {
        self.frame
    }

    /// The time between frames.
    pub fn interval(&self) -> Duration {
        Duration::from_secs_f64(1.0 / f64::from(self.fps))
    }

    /// The moment frame `k` shows, in seconds: the last frame is the end, the interface.
    pub fn time_of(&self, k: usize) -> f32 {
        match self.form {
            Form::Full => (k + 1) as f32 / self.fps as f32,
            _ => (k + 1) as f32 / self.frames as f32 * LENGTH,
        }
    }

    /// The next frame; `false` once the last was shown.
    #[cfg(test)]
    pub fn step(&mut self) -> bool {
        if self.frame + 1 >= self.frames {
            return false;
        }
        self.frame += 1;
        true
    }

    /// The frame due `elapsed` after the first; `false` once the launch is over.
    pub fn seek(&mut self, elapsed: Duration) -> bool {
        let k = (elapsed.as_secs_f64() * f64::from(self.fps)).floor() as usize;
        if k >= self.frames {
            return false;
        }
        self.frame = self.frame.max(k);
        true
    }

    /// Cells the last frame drawn wrote.
    #[cfg(test)]
    pub fn writes(&self) -> usize {
        self.writes.get()
    }

    /// Whether the frame shown draws the interface beneath (the reveal, the mini form).
    pub fn over_interface(&self) -> bool {
        self.form != Form::Full || self.time_of(self.frame) >= DOCK
    }

    /// The launch's part of the frame shown, into `buf` (the interface already drawn in
    /// it when [`over_interface`](Self::over_interface)).
    pub fn paint(&self, buf: &mut Buffer, pal: &Palette) {
        let t = self.time_of(self.frame);
        let area = buf.area;
        let mut out = Writes { buf, n: 0, area };
        match self.form {
            Form::Full if t < DOCK => {
                out.buf.set_style(area, pal.base());
                if t < ASSEMBLE {
                    self.draw_assemble(&mut out, pal, t);
                } else if t < LOCK {
                    self.draw_lock(&mut out, pal, (t - ASSEMBLE) / (LOCK - ASSEMBLE));
                } else {
                    self.draw_dock(&mut out, pal, (t - LOCK) / (DOCK - LOCK));
                }
            }
            // The reveal: dim until the last frame, but for the header's mark, which the
            // dock landed on its cells and which stays steady.
            Form::Full => {
                if t < LENGTH - 1e-4 {
                    out.buf
                        .set_style(area, Style::new().add_modifier(Modifier::DIM));
                    let n = self.header(pal).len() as u16;
                    let mark = Rect::new(area.x, area.y, n.min(area.width), 1.min(area.height));
                    out.buf
                        .set_style(mark, Style::new().remove_modifier(Modifier::DIM));
                }
            }
            Form::Mini => self.draw_mini(&mut out, self.frame + 1),
            Form::None => {}
        }
        debug_assert!(out.n <= MAX_WRITES, "{} cell writes", out.n);
        self.writes.set(out.n);
    }

    /// The glyph and style of a dot at progress `tau`.
    fn dot(&self, pal: &Palette, glyph: flight::Glyph) -> (char, Style) {
        use flight::Glyph;
        let c = if self.ascii {
            match glyph {
                Glyph::Faint => '.',
                Glyph::Mid => 'o',
                Glyph::Full => '#',
            }
        } else {
            glyph.char()
        };
        let st = if pal.mono() {
            match glyph {
                Glyph::Faint => Style::new().add_modifier(Modifier::DIM),
                Glyph::Mid => Style::new(),
                Glyph::Full => Style::new().add_modifier(Modifier::BOLD),
            }
        } else {
            match glyph {
                Glyph::Faint => pal.disabled(),
                Glyph::Mid => pal.muted(),
                Glyph::Full => pal.text(),
            }
        };
        (c, st.patch(bg(pal)))
    }

    /// A dot at `pos` in dot space, as its cell.
    fn cell_of(&self, pos: [f32; 2]) -> Option<(u16, u16)> {
        let x = (2.0 * pos[0] - 1.0).round();
        let y = (pos[1] - 0.5).round();
        (x >= 0.0 && y >= 0.0 && x < self.size.0 as f32 && y < self.size.1 as f32)
            .then_some((x as u16, y as u16))
    }

    fn draw_assemble(&self, out: &mut Writes, pal: &Palette, t: f32) {
        let trail = self.dot(pal, flight::Glyph::Faint);
        // Trails first, so the dots are drawn over them.
        for i in 0..self.lit.len() {
            for p in self.flights.trail(i, t) {
                if let Some((x, y)) = self.cell_of(p) {
                    out.put(x, y, trail.0, trail.1);
                }
            }
        }
        for i in 0..self.lit.len() {
            let s = self.flights.sample(i, t);
            if let Some((x, y)) = self.cell_of(s.pos) {
                let (c, st) = self.dot(pal, s.glyph);
                out.put(x, y, c, st);
            }
        }
    }

    /// Every dot in place, `frac` of the way through the lock.
    fn draw_lock(&self, out: &mut Writes, pal: &Palette, frac: f32) {
        let full = if self.ascii { '#' } else { '●' };
        let st = if pal.mono() {
            Style::new().add_modifier(Modifier::BOLD)
        } else if frac < 1.0 / 3.0 {
            pal.muted()
        } else if frac < 2.0 / 3.0 {
            pal.text()
        } else {
            pal.strong()
        }
        .patch(bg(pal));
        let ring = if pal.mono() {
            st
        } else {
            pal.accent().patch(bg(pal))
        };
        for (i, &(c, r)) in self.lit.iter().enumerate() {
            let (x, y) = (self.origin.0 + 2 * c as u16, self.origin.1 + r as u16);
            let lit_ring = self.ring[i] && frac >= 0.5;
            out.put(x, y, full, if lit_ring { ring } else { st });
        }
    }

    /// The mark on its way to the header, `frac` of the way through the dock: each dot
    /// glides from its place in the matrix to its place in the header's mark (the upper
    /// bar on the cell's first row of sub-dots, the lower on its third, the ring into the
    /// light's cell), drawn on a Braille canvas, large dots as 2 x 2 sub-dots, in the
    /// header's own colours. The last tenth holds the header's mark itself, cell for cell
    /// as the header draws it, so the reveal changes nothing under it.
    fn draw_dock(&self, out: &mut Writes, pal: &Palette, frac: f32) {
        let p = Curve::in_out().at((frac / 0.9).clamp(0.0, 1.0));
        if p >= 1.0 {
            for (x, c, st) in self.header(pal) {
                out.put(x, 0, c, st);
            }
            return;
        }
        self.glide(out, pal, p);
    }

    /// The header's mark at rest, as `render::draw_header` draws it: a space, the bars in
    /// `text`, the light's ring in `text_muted`, a space and "low" in bold `text`. Each
    /// cell's column, glyph and style.
    fn header(&self, pal: &Palette) -> Vec<(u16, char, Style)> {
        let bars = if self.ascii {
            crate::mark::ASCII_BARS.to_string()
        } else {
            crate::mark::bars(crate::mark::CELLS)
        };
        let text = pal.text().patch(bg(pal));
        let light = crate::mark::light(crate::mark::Light::Idle, self.ascii);
        let mut cells: Vec<(u16, char, Style)> = Vec::new();
        cells.push((0, ' ', text));
        cells.extend(bars.chars().map(|c| (0, c, text)));
        cells.extend(light.chars().map(|c| (0, c, pal.muted().patch(bg(pal)))));
        let word = text.add_modifier(Modifier::BOLD);
        cells.extend(" low ".chars().map(|c| (0, c, word)));
        for (x, cell) in cells.iter_mut().enumerate() {
            cell.0 = x as u16;
        }
        cells
    }

    /// The dots `p` of the way (0 to 1, eased) from the matrix to the header's mark.
    fn glide(&self, out: &mut Writes, pal: &Palette, p: f32) {
        let st = pal.text().patch(bg(pal));
        // The ring keeps the lock's `accent` for the first half, then takes the light's
        // colour at rest, so it lands as the header's light.
        let ring = if pal.mono() {
            st
        } else if p < 0.5 {
            pal.accent().patch(bg(pal))
        } else {
            pal.muted().patch(bg(pal))
        };
        let word = st.add_modifier(Modifier::BOLD);
        let (sx, sy) = self.sub;
        // Dots spaced four sub-dots apart at first: each a 2 x 2 block until they close up.
        let spacing = 2.0 * sx as f32 * (1.0 - p) + 0.4 * p;
        let k: isize = if !self.ascii && spacing >= 3.0 { 2 } else { 1 };
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        // Per cell: its bits, and whether a dot off the ring is among them.
        let mut bits = vec![0u32; w * h];
        let mut plain = vec![false; w * h];
        // In ASCII, which of the header's cells the dots in a cell are bound for (1 the
        // upper bar, 2 the lower, 4 the light), so they land as `=`, `-` and the light.
        let mut bound = vec![0u8; w * h];
        let (mut right, mut rows) = (0f32, 0f32);
        for (i, d) in self.dock.iter().enumerate() {
            let x = d[0][0] + (d[1][0] - d[0][0]) * p;
            let y = d[0][1] + (d[1][1] - d[0][1]) * p;
            right = right.max(x);
            rows += y;
            let (x, y) = (x.round() as isize, y.round() as isize);
            for dy in 0..k {
                for dx in 0..k {
                    let (px, py) = (x + dx, y + dy);
                    if px < 0 || py < 0 {
                        continue;
                    }
                    let (cx, cy) = (px as usize / sx, py as usize / sy);
                    if cx >= w || cy >= h {
                        continue;
                    }
                    let at = cy * w + cx;
                    bits[at] |= if self.ascii {
                        1
                    } else {
                        braille_bit(px as usize % sx, py as usize % sy)
                    };
                    plain[at] |= !self.ring[i];
                    bound[at] |= match d[1][0] as u32 {
                        1 => 1,
                        2 => 2,
                        _ => 4,
                    };
                }
            }
        }
        for (at, &b) in bits.iter().enumerate() {
            if b == 0 {
                continue;
            }
            let c = if !self.ascii {
                char::from_u32(0x2800 + b).unwrap_or(' ')
            } else {
                match bound[at] {
                    1 => '=',
                    2 => '-',
                    4 => 'o',
                    _ => '#',
                }
            };
            let style = if plain[at] { st } else { ring };
            out.put((at % w) as u16, (at / w) as u16, c, style);
        }
        // "low" types in beside the mark: "l" a sixth of the way, "o" half, "w" five sixths.
        let letters = ((p * 3.0 + 0.5).floor() as usize).min(3);
        let col = ((right + 1.0) / sx as f32).ceil() as u16 + 1;
        let row = (rows / self.dock.len().max(1) as f32 / sy as f32).floor() as u16;
        for (n, c) in "low".chars().take(letters).enumerate() {
            out.put(col + n as u16, row, c, word);
        }
    }

    /// The header's mark as typed by frame `n` of the mini form (1 to 6): the bars, the
    /// light and "low", a few a frame; the rest blank.
    fn draw_mini(&self, out: &mut Writes, n: usize) {
        let bars = if self.ascii {
            crate::mark::ASCII_BARS.chars().count()
        } else {
            crate::mark::CELLS
        } as u16;
        // Columns: the bars from 1, the light, a space, "low".
        let cells: Vec<u16> = (1..=bars + 1).chain(bars + 3..bars + 6).collect();
        let shown = (cells.len() * n).div_ceil(self.frames);
        for &x in cells.iter().skip(shown) {
            if x < out.area.right() && out.area.height > 0 {
                let st = out.buf[(x, out.area.y)].style();
                out.put(x, 0, ' ', st);
            }
        }
    }
}

/// The screen's background, so the launch sits on the interface's own.
fn bg(pal: &Palette) -> Style {
    match pal.base().bg {
        Some(c) => Style::new().bg(c),
        None => Style::new(),
    }
}

/// A buffer that counts the cells written into it.
struct Writes<'a> {
    buf: &'a mut Buffer,
    n: usize,
    area: Rect,
}

impl Writes<'_> {
    fn put(&mut self, x: u16, y: u16, c: char, st: Style) {
        if x < self.area.x || y < self.area.y || x >= self.area.right() || y >= self.area.bottom() {
            return;
        }
        self.buf[(x, y)].set_char(c).set_style(st);
        self.n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Env {
        Env {
            fps: FPS,
            ascii: false,
        }
    }

    #[test]
    fn the_form_follows_the_size() {
        assert_eq!(Form::for_size(80, 24), Form::Full);
        assert_eq!(Form::for_size(64, 20), Form::Full);
        assert_eq!(Form::for_size(63, 40), Form::Mini);
        assert_eq!(Form::for_size(200, 19), Form::Mini);
        assert_eq!(Form::for_size(40, 12), Form::Mini);
        assert_eq!(Form::for_size(39, 30), Form::None);
        assert_eq!(Form::for_size(80, 11), Form::None);
        assert!(Intro::new(39, 30, env()).is_none());
        assert_eq!(Intro::new(50, 15, env()).unwrap().frames(), MINI_FRAMES);
    }

    #[test]
    fn sixty_frames_or_thirty_over_ssh() {
        let it = Intro::new(80, 24, env()).unwrap();
        assert_eq!(it.frames(), 60);
        assert_eq!(it.interval(), Duration::from_secs_f64(1.0 / 30.0));
        assert!(
            (it.time_of(59) - LENGTH).abs() < 1e-6,
            "the last frame is the end"
        );
        let var = |k: &str| (k == "SSH_TTY").then(|| "/dev/ttys003".to_string());
        let ssh = Env::from_env(var, false);
        assert_eq!(ssh.fps, FPS_SSH);
        let it = Intro::new(80, 24, ssh).unwrap();
        assert_eq!(it.frames(), 30);
        assert!((it.time_of(29) - LENGTH).abs() < 1e-6, "the same length");
        assert_eq!(Env::from_env(|_| None, false).fps, FPS);
    }

    #[test]
    fn the_ring_is_round_the_hole() {
        let r = ring(&DotMap::one());
        assert_eq!(r.len(), 12, "{r:?}");
        assert!(r.contains(&(22, 8)) && r.contains(&(25, 9)) && r.contains(&(23, 7)));
        assert!(!r.contains(&(0, 8)));
    }

    #[test]
    fn seek_follows_the_clock_and_ends() {
        let mut it = Intro::new(80, 24, env()).unwrap();
        assert!(it.seek(Duration::from_millis(500)));
        assert_eq!(it.frame(), 15);
        // A late clock never goes back.
        assert!(it.seek(Duration::from_millis(100)));
        assert_eq!(it.frame(), 15);
        assert!(it.seek(Duration::from_millis(1990)));
        assert_eq!(it.frame(), 59);
        assert!(!it.seek(Duration::from_millis(2000)));
        let mut n = 1;
        let mut it = Intro::new(80, 24, env()).unwrap();
        while it.step() {
            n += 1;
        }
        assert_eq!(n, 60);
    }

    /// Every frame stays inside the budget, and the dots land where the map says.
    #[test]
    fn every_frame_keeps_to_the_budget() {
        let pal = Palette::new(low_view::theme::low_dark());
        for (w, h) in [(64, 20), (80, 24), (120, 40), (250, 70)] {
            for ascii in [false, true] {
                let mut it = Intro::new(w, h, Env { fps: FPS, ascii }).unwrap();
                loop {
                    let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
                    it.paint(&mut buf, &pal);
                    assert!(
                        it.writes() <= MAX_WRITES,
                        "{w}x{h} frame {}: {} writes",
                        it.frame(),
                        it.writes()
                    );
                    if !it.step() {
                        break;
                    }
                }
            }
        }
    }

    fn text(buf: &Buffer) -> Vec<String> {
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect()
            })
            .collect()
    }

    /// The last frame of the assemble and the lock show the 1x map, centred.
    #[test]
    fn the_dots_make_the_map() {
        let pal = Palette::new(low_view::theme::low_dark());
        let mut it = Intro::new(80, 24, env()).unwrap();
        // Frame 35 is 1.20 s: locked, every dot in place.
        while it.time_of(it.frame()) < ASSEMBLE {
            it.step();
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        it.paint(&mut buf, &pal);
        let rows = text(&buf);
        let map = DotMap::one();
        let (x0, y0) = (13usize, 6usize);
        for (r, line) in map.lines.iter().enumerate() {
            let drawn: String = rows[y0 + r]
                .chars()
                .skip(x0)
                .step_by(2)
                .take(27)
                .map(|c| if c == '●' { '#' } else { '.' })
                .collect();
            assert_eq!(&drawn, line, "row {r}");
        }
        assert_eq!(it.writes(), 219);
        // Half way through the lock the ring is accent.
        while it.time_of(it.frame()) < ASSEMBLE + 0.5 * (LOCK - ASSEMBLE) {
            it.step();
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        it.paint(&mut buf, &pal);
        assert_eq!(buf[(13 + 2 * 22, 6 + 8)].fg, pal.accent().fg.unwrap());
        assert_eq!(buf[(13, 6 + 8)].fg, pal.text().fg.unwrap());
    }

    /// Early on, the dots are at the corners and faint.
    #[test]
    fn the_dots_leave_the_corners() {
        let pal = Palette::new(low_view::theme::low_dark());
        let it = Intro::new(80, 24, env()).unwrap();
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        it.paint(&mut buf, &pal);
        let rows = text(&buf);
        let near = |x0: usize, y0: usize| {
            rows.iter().enumerate().any(|(y, l)| {
                l.chars()
                    .enumerate()
                    .any(|(x, c)| c != ' ' && x.abs_diff(x0) < 12 && y.abs_diff(y0) < 6)
            })
        };
        assert!(near(0, 0) && near(79, 0) && near(79, 23) && near(0, 23));
        assert!(!rows[12].contains('●'), "nothing has landed");
    }

    /// The dock ends on the header's place: the mark in the first columns of the top row,
    /// "low" after it.
    #[test]
    fn the_mark_docks_top_left() {
        let pal = Palette::new(low_view::theme::low_dark());
        for ascii in [false, true] {
            let mut it = Intro::new(80, 24, Env { fps: FPS, ascii }).unwrap();
            // The last dock frame.
            while it.time_of(it.frame() + 1) < DOCK {
                it.step();
            }
            let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
            it.paint(&mut buf, &pal);
            let rows = text(&buf);
            let word = if ascii { 5 } else { 8 };
            assert_eq!(
                &rows[0][..].chars().skip(word).take(3).collect::<String>(),
                "low"
            );
            assert!(
                rows[1..].iter().all(|l| l.trim().is_empty()),
                "only the top row: {rows:#?}"
            );
            assert_ne!(buf[(1, 0)].symbol(), " ");
        }
    }

    /// The glide's last step puts every dot on the header's own cells: the bars' Braille
    /// glyphs exactly, the ring in the light's cell, "low" where the header has it.
    #[test]
    fn the_glide_lands_on_the_header_s_cells() {
        let pal = Palette::new(low_view::theme::low_dark());
        for ascii in [false, true] {
            let it = Intro::new(80, 24, Env { fps: FPS, ascii }).unwrap();
            let header: String = it.header(&pal).iter().map(|c| c.1).collect();
            let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
            let area = buf.area;
            it.glide(
                &mut Writes {
                    buf: &mut buf,
                    n: 0,
                    area,
                },
                &pal,
                1.0,
            );
            let rows = text(&buf);
            let bars = header.chars().count() - " ◦ low ".chars().count();
            let landed: String = rows[0].chars().skip(1).take(bars).collect();
            let want: String = header.chars().skip(1).take(bars).collect();
            assert_eq!(landed, want, "ascii {ascii}");
            assert_ne!(buf[(1 + bars as u16, 0)].symbol(), " ", "the light's cell");
            let word: String = rows[0].chars().skip(bars + 3).take(3).collect();
            assert_eq!(word, "low");
            assert!(rows[1..].iter().all(|l| l.trim().is_empty()), "{rows:#?}");
        }
    }

    /// From the hold on, the header's mark cells are the header's, glyph and style: the
    /// reveal does not dim them, and the interface's own header row is the same cells.
    #[test]
    fn the_hold_is_the_header_cell_for_cell() {
        let pal = Palette::new(low_view::theme::low_dark());
        let mut it = Intro::new(80, 24, env()).unwrap();
        while it.time_of(it.frame() + 1) < DOCK {
            it.step();
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        it.paint(&mut buf, &pal);
        assert!(
            text(&buf)[0].starts_with(" ⠭⠭⠭⠤⠤◦ low "),
            "{:?}",
            text(&buf)[0]
        );
        let bg = bg(&pal);
        let look = |x: u16| {
            let c = &buf[(x, 0)];
            (c.fg, c.bg, c.modifier)
        };
        let want = |st: Style| (st.fg.unwrap(), st.bg.unwrap(), st.add_modifier);
        assert_eq!(look(1), want(pal.text().patch(bg)));
        assert_eq!(look(6), want(pal.muted().patch(bg)));
        assert_eq!(
            look(8),
            want(pal.text().patch(bg).add_modifier(Modifier::BOLD))
        );
    }

    /// Each glide frame's dots stay on the rows between the matrix and the header and
    /// move only towards it: none jumps back, none is lost between frames.
    #[test]
    fn the_glide_moves_steadily_to_the_header() {
        let pal = Palette::new(low_view::theme::low_dark());
        let it = Intro::new(120, 40, env()).unwrap();
        let mut last_top = u16::MAX;
        for k in 0..=20 {
            let mut buf = Buffer::empty(Rect::new(0, 0, 120, 40));
            let area = buf.area;
            it.glide(
                &mut Writes {
                    buf: &mut buf,
                    n: 0,
                    area,
                },
                &pal,
                k as f32 / 20.0,
            );
            let rows = text(&buf);
            let top = rows.iter().position(|l| !l.trim().is_empty()).unwrap() as u16;
            assert!(top <= last_top, "step {k}: the mark went down");
            last_top = top;
        }
        assert_eq!(last_top, 0);
    }

    #[test]
    fn mono_uses_dim_normal_and_bold() {
        let pal = Palette::new(low_view::theme::mono());
        let it = Intro::new(80, 24, env()).unwrap();
        let (_, faint) = it.dot(&pal, flight::Glyph::Faint);
        let (_, mid) = it.dot(&pal, flight::Glyph::Mid);
        let (_, full) = it.dot(&pal, flight::Glyph::Full);
        assert!(faint.add_modifier.contains(Modifier::DIM));
        assert_eq!(mid.add_modifier, Modifier::empty());
        assert!(full.add_modifier.contains(Modifier::BOLD));
        assert_eq!((faint.fg, mid.fg, full.fg), (None, None, None));
    }
}
