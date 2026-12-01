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
//! | Dock | 1.45–1.90 s | Each dot glides on `in_out` to its place in the header's mark at the header's size for the screen (`mark::Size`), on a canvas of that mark's own dots: half blocks (1 x 2 sub-dots a cell) for the full lockup's mark, Braille (2 x 4) for the medium and the one-row marks; in the header's colours, the ring round the hole (in the one-row mark, into the light); "low" types in on its way to where the header has it (the lockup's wordmark, letter by letter); the last tenth holds the header's mark itself, cell for cell |
//! | Reveal | 1.90–2.00 s | The interface, dim, then normal on the last frame; the header's mark stays as it is |
//!
//! 30 frames a second (15 over SSH), 60 frames (30). Smaller than 64 x 20: the mini form,
//! the header's mark typing in over 6 frames on the interface. Smaller than 40 x 12:
//! nothing. In the mono theme (`NO_COLOR`) it plays in the terminal's colour with dim,
//! normal and bold; in ASCII the glyphs are `.`, `o`, `#` and the canvas is whole cells.
//! After a whole launch the header's sheen passes once (`TuiSession::animating`).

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
    /// The mark's top-left cell at full size, and its columns and rows there.
    origin: (u16, u16),
    extent: (u16, u16),
    flights: flight::Intro,
    /// The header's size on this screen: the mark the dots dock onto.
    header: crate::mark::Size,
    /// Sub-dots a cell on the dock's canvas: Braille's 2 x 4 (the one-row and the medium
    /// mark), half blocks' 1 x 2 (the full mark), or whole cells in ASCII.
    sub: (usize, usize),
    /// Each dot's dock, in sub-dots: from its place in the matrix to its place in the
    /// header's mark.
    dock: Vec<[[f32; 2]; 2]>,
    /// The places of the header's mark, and the one each dot lands on.
    targets: Vec<Target>,
    to: Vec<usize>,
    /// Cells the last frame wrote (the frame budget).
    writes: std::cell::Cell<usize>,
}

/// The lit dots next to a hole of the map (dark dots that no path of dark dots joins to
/// its edge): the ring that lights in `accent`.
fn ring(map: &DotMap) -> Vec<(usize, usize)> {
    let (w, h) = (map.cols, map.rows);
    let hole = crate::mark::enclosed(map);
    map.lit()
        .into_iter()
        .filter(|&(x, y)| {
            (x.saturating_sub(1)..=(x + 1).min(w - 1)).any(|nx| {
                (y.saturating_sub(1)..=(y + 1).min(h - 1)).any(|ny| hole.contains(&(nx, ny)))
            })
        })
        .collect()
}

/// The part of the mark a dot belongs to, and a place in the header's mark is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Upper,
    Lower,
    /// Round the hole: the light.
    Ring,
}

/// A place in the header's mark that dots land on: its sub-dot on the dock's canvas, where
/// it is in the mark's own unit (to find the dots nearest it), its part, and in ASCII the
/// glyph the header has there.
#[derive(Clone, Copy, Debug)]
struct Target {
    at: [f32; 2],
    key: [f32; 2],
    part: Part,
    glyph: char,
}

/// The places of the header's mark for a screen whose header is `size`, on a canvas of
/// `sub` sub-dots a cell. The mark starts at column 1 of row 0.
///
/// - The one-row mark: the sub-dots `mark::bars` lights (the upper bar on the first row
///   of sub-dots, the lower on the third) and the light's cell, 2 x 2 sub-dots in its
///   middle; in ASCII, `=`, `-` and the light in columns 1, 2 and 3.
/// - The full lockup: its mark's whole pixels ([`logo::places`](crate::logo::places)),
///   one a sub-dot of half blocks, the ring the pixels round its hole.
/// - The medium mark: [`mark::BIG`](crate::mark::BIG)'s lit pixels, one a Braille sub-dot,
///   the ring the pixels round its hole.
/// - ASCII: the cells of [`mark::ASCII_BIG`](crate::mark::ASCII_BIG), the ring its `o`.
fn targets(size: crate::mark::Size, sub: (usize, usize)) -> Vec<Target> {
    use crate::mark::{self, Size};
    let m = &low_view::brand::MARK;
    let sx = sub.0 as f32;
    let ascii = sub == (1, 1);
    let upper_y = (m.upper.y0 + m.upper.y1) / 2.0;
    let lower_y = (m.lower.y0 + m.lower.y1) / 2.0;
    let hole = [m.hole.cx, m.hole.cy];
    let t = |at: [f32; 2], key: [f32; 2], part: Part, glyph: char| Target {
        at,
        key,
        part,
        glyph,
    };
    let mut out = Vec::new();
    match (size, ascii) {
        (Size::Small, true) => {
            let light = mark::light(mark::Light::Idle, true)
                .chars()
                .next()
                .unwrap_or('o');
            out.push(t([1.0, 0.0], [m.upper.x1 / 2.0, upper_y], Part::Upper, '='));
            out.push(t([2.0, 0.0], [0.5, lower_y], Part::Lower, '-'));
            out.push(t([3.0, 0.0], hole, Part::Ring, light));
        }
        (Size::Small, false) => {
            let dots = 2 * mark::CELLS;
            for k in 0..dots {
                let x = (k as f32 + 0.5) / dots as f32 * m.mark.width;
                let at = |row: f32| [sx + k as f32, row];
                if m.upper.x0 <= x && x <= m.upper.x1 {
                    out.push(t(at(0.0), [x, upper_y], Part::Upper, ' '));
                }
                if m.lower.x0 <= x && x <= m.lower.x1 {
                    out.push(t(at(2.0), [x, lower_y], Part::Lower, ' '));
                }
            }
            let light = sx * (1 + mark::CELLS) as f32;
            for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                let key = [
                    hole[0] + (dx - 0.5) * m.hole.r,
                    hole[1] + (dy - 0.5) * m.hole.r,
                ];
                out.push(t([light + dx, 1.0 + dy], key, Part::Ring, ' '));
            }
        }
        (_, true) => {
            let cols = mark::ASCII_BIG[1].len() as f32;
            for (r, row) in mark::ASCII_BIG.iter().enumerate() {
                for (c, g) in row.chars().enumerate() {
                    let key = [
                        (c as f32 + 0.5) / cols * m.mark.width,
                        if r == 0 { upper_y } else { lower_y },
                    ];
                    let part = match (r, g) {
                        (_, 'o') => Part::Ring,
                        (0, _) => Part::Upper,
                        _ => Part::Lower,
                    };
                    out.push(t([1.0 + c as f32, r as f32], key, part, g));
                }
            }
        }
        (Size::Full, false) => {
            for p in crate::logo::places() {
                let (i, j) = p.at;
                let part = if p.ring {
                    Part::Ring
                } else if p.upper {
                    Part::Upper
                } else {
                    Part::Lower
                };
                out.push(t([sx + i as f32, j as f32], p.key, part, ' '));
            }
        }
        (_, false) => {
            let map = mark::big_map();
            let ring = ring(&map);
            let (w, h) = (mark::BIG_COLS as f32, mark::BIG_ROWS as f32);
            let split = (m.upper.y1 + m.lower.y0) / 2.0;
            for (i, j) in map.lit() {
                let key = [
                    (i as f32 + 0.5) / w * m.mark.width,
                    (j as f32 + 0.5) / h * m.mark.height,
                ];
                let part = if ring.contains(&(i, j)) {
                    Part::Ring
                } else if key[1] < split {
                    Part::Upper
                } else {
                    Part::Lower
                };
                out.push(t([sx + i as f32, j as f32], key, part, ' '));
            }
        }
    }
    out
}

/// Which target each dot lands on: the nearest of its part, then every target left empty
/// takes the nearest dot of its part from a target that has more than one, so the dots
/// land on every place of the mark and nowhere else.
fn assign(dots: &[([f32; 2], Part)], targets: &[Target]) -> Vec<usize> {
    let dist = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let mut to: Vec<usize> = dots
        .iter()
        .map(|&(key, part)| {
            (0..targets.len())
                .filter(|&k| targets[k].part == part)
                .min_by(|&a, &b| dist(key, targets[a].key).total_cmp(&dist(key, targets[b].key)))
                .unwrap_or(0)
        })
        .collect();
    let mut count = vec![0usize; targets.len()];
    for &k in &to {
        count[k] += 1;
    }
    for k in 0..targets.len() {
        if count[k] > 0 {
            continue;
        }
        let take = (0..dots.len())
            .filter(|&i| dots[i].1 == targets[k].part && count[to[i]] > 1)
            .min_by(|&a, &b| {
                dist(dots[a].0, targets[k].key).total_cmp(&dist(dots[b].0, targets[k].key))
            });
        if let Some(i) = take {
            count[to[i]] -= 1;
            to[i] = k;
            count[k] += 1;
        }
    }
    to
}

/// Each lit dot's way from the matrix (its cell from `origin`, two columns a dot) to its
/// place in the header's mark, in sub-dots of `sub` a cell, and that place.
fn dock_paths(
    map: &DotMap,
    lit: &[(usize, usize)],
    ring: &[(usize, usize)],
    origin: (u16, u16),
    sub: (usize, usize),
    size: crate::mark::Size,
) -> (Vec<[[f32; 2]; 2]>, Vec<Target>, Vec<usize>) {
    let mark = &low_view::brand::MARK;
    let (sx, sy) = (sub.0 as f32, sub.1 as f32);
    let split = (mark.upper.y1 + mark.lower.y0) / 2.0;
    let dots: Vec<([f32; 2], Part)> = lit
        .iter()
        .map(|&(c, r)| {
            let key = map.centre(mark, c, r);
            let part = if ring.contains(&(c, r)) {
                Part::Ring
            } else if key[1] < split {
                Part::Upper
            } else {
                Part::Lower
            };
            (key, part)
        })
        .collect();
    let targets = targets(size, sub);
    let to = assign(&dots, &targets);
    let paths = lit
        .iter()
        .zip(&to)
        .map(|(&(c, r), &k)| {
            // On Braille, a 2 x 2 block in the middle rows of the dot's first column; on
            // half blocks and in ASCII, the dot's first cell (its top half).
            let from = [
                sx * (origin.0 as f32 + 2.0 * c as f32),
                sy * (origin.1 as usize + r) as f32 + if sy >= 4.0 { 1.0 } else { 0.0 },
            ];
            [from, targets[k].at]
        })
        .collect();
    (paths, targets, to)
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
        let header = crate::mark::Size::for_screen(width, height);
        let sub = match (env.ascii, header) {
            (true, _) => (1, 1),
            (false, crate::mark::Size::Full) => (1, 2),
            _ => (2, 4),
        };
        let (dock, targets, to) = dock_paths(&map, &lit, &on_ring, origin, sub, header);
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
            extent: (mw, mh),
            flights,
            header,
            sub,
            dock,
            targets,
            to,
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

    /// The whole launch onto a big mark that a sheen can pass over (the lockup, the medium
    /// mark; not ASCII's): the header's sheen passes once it has played.
    pub fn docks(&self) -> bool {
        self.form == Form::Full && self.header != crate::mark::Size::Small && !self.ascii
    }

    /// The header is the full lockup, whose wordmark is drawn, not typed.
    fn lockup(&self) -> bool {
        self.header == crate::mark::Size::Full && !self.ascii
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
                    for (x, y, _, _) in self.header(pal) {
                        if x < area.width && y < area.height {
                            let cell = Rect::new(area.x + x, area.y + y, 1, 1);
                            out.buf
                                .set_style(cell, Style::new().remove_modifier(Modifier::DIM));
                        }
                    }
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
            for (x, y, c, st) in self.header(pal) {
                out.put(x, y, c, st);
            }
            return;
        }
        self.glide(out, pal, p);
    }

    /// The header's mark at rest, as `render::draw_header` draws it for the header's size,
    /// and "low" in bold `text`: each cell's column, row, glyph and style.
    ///
    /// - One row: a space, the bars in `text`, the light's ring in `text_muted`, a space
    ///   and "low", and a space after it.
    /// - Big: `mark::header_cells` at rest, the hole open; "low" beside the medium and the
    ///   ASCII marks (the lockup draws its own). Only the mark's glyphs, not its blank cells.
    fn header(&self, pal: &Palette) -> Vec<(u16, u16, char, Style)> {
        use crate::mark::{self, Light, Size};
        let text = pal.text().patch(bg(pal));
        let muted = pal.muted().patch(bg(pal));
        let word = text.add_modifier(Modifier::BOLD);
        let mut cells: Vec<(u16, u16, char, Style)> = Vec::new();
        if self.header == Size::Small {
            let bars = if self.ascii {
                mark::ASCII_BARS.to_string()
            } else {
                mark::bars(mark::CELLS)
            };
            let light = mark::light(Light::Idle, self.ascii);
            let mut row: Vec<(char, Style)> = vec![(' ', text)];
            row.extend(bars.chars().map(|c| (c, text)));
            row.extend(light.chars().map(|c| (c, muted)));
            row.extend(" low ".chars().map(|c| (c, word)));
            return row
                .into_iter()
                .enumerate()
                .map(|(x, (c, st))| (x as u16, 0, c, st))
                .collect();
        }
        for (x, y, c, st) in mark::header_cells(self.header, self.ascii, pal, Light::Idle, None) {
            cells.push((x, y, c, bg(pal).patch(st)));
        }
        if self.lockup() {
            return cells;
        }
        let (wx, wy) = self.header.word_at(self.ascii);
        for (n, c) in "low".chars().enumerate() {
            cells.push((wx + n as u16, wy, c, word));
        }
        cells
    }

    /// The dots `p` of the way (0 to 1, eased) from the matrix to the header's mark.
    fn glide(&self, out: &mut Writes, pal: &Palette, p: f32) {
        use crate::mark::Size;
        let st = pal.text().patch(bg(pal));
        // The ring keeps the lock's `accent` for the first half, then takes the colour it
        // has in the header: the light at rest (`text_muted`) in the one-row mark and in
        // ASCII, the bar's ink round the open hole in the big one.
        let rest = if self.header == Size::Small || self.ascii {
            pal.muted()
        } else {
            pal.text()
        };
        let ring = if pal.mono() {
            st
        } else if p < 0.5 {
            pal.accent().patch(bg(pal))
        } else {
            rest.patch(bg(pal))
        };
        let word = st.add_modifier(Modifier::BOLD);
        let (sx, sy) = self.sub;
        // On Braille the dots are 2 x 2 sub-dots at first, four apart, until they close up.
        let early = sy == 4 && 4.0 * (1.0 - p) + 0.4 * p >= 3.0;
        let k: isize = if early { 2 } else { 1 };
        let (w, h) = (self.size.0 as usize, self.size.1 as usize);
        // Per cell: its bits, and whether a dot off the ring is among them.
        let mut bits = vec![0u32; w * h];
        let mut plain = vec![false; w * h];
        // In ASCII, the glyph of the header's cell the dots in a cell are bound for, so
        // they land as the header's glyphs; `#` where they are bound for several.
        let mut bound: Vec<Option<char>> = vec![None; w * h];
        for (i, d) in self.dock.iter().enumerate() {
            let x = d[0][0] + (d[1][0] - d[0][0]) * p;
            let y = d[0][1] + (d[1][1] - d[0][1]) * p;
            let (x, y) = (x.round() as isize, y.round() as isize);
            let glyph = self.targets[self.to[i]].glyph;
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
                    let (bx, by) = (px as usize % sx, py as usize % sy);
                    bits[at] |= match self.sub {
                        (1, 1) => 1,
                        (1, _) => 1 << by,
                        _ => crate::mark::braille_bit(bx, by),
                    };
                    plain[at] |= !self.ring[i];
                    bound[at] = match bound[at] {
                        None => Some(glyph),
                        Some(g) if g == glyph => Some(g),
                        Some(_) => Some('#'),
                    };
                }
            }
        }
        for (at, &b) in bits.iter().enumerate() {
            if b == 0 {
                continue;
            }
            let c = match self.sub {
                (1, 1) => bound[at].unwrap_or('#'),
                (1, _) => [' ', '▀', '▄', '█'][b as usize & 3],
                _ => char::from_u32(0x2800 + b).unwrap_or(' '),
            };
            let style = if plain[at] { st } else { ring };
            out.put((at % w) as u16, (at / w) as u16, c, style);
        }
        // "low" types in beside the mark as it travels from the matrix's right to its place
        // in the header: "l" a sixth of the way, "o" half, "w" five sixths.
        let letters = ((p * 3.0 + 0.5).floor() as usize).min(3);
        let from = [
            (self.origin.0 + self.extent.0 + 1) as f32,
            self.origin.1 as f32 + (self.extent.1 as f32 - 1.0) / 2.0,
        ];
        if self.lockup() {
            // The lockup's wordmark as the header draws it, its letters coming in the same
            // way, its middle row level with the matrix's.
            use crate::logo::{CELL_ROWS, LETTERS};
            let to = [(1 + LETTERS[0]) as f32, 0.0];
            let from = [from[0], from[1] - (CELL_ROWS / 2) as f32];
            let dx = ((from[0] - to[0]) * (1.0 - p)).round() as i32;
            let dy = ((from[1] - to[1]) * (1.0 - p)).round() as i32;
            for (x, y, c, cell) in crate::logo::cells(pal, crate::logo::Look::default()) {
                let letter = LETTERS.iter().filter(|&&l| x as usize >= l).count();
                let (x, y) = (1 + x as i32 + dx, y as i32 + dy);
                if (1..=letters).contains(&letter) && x >= 0 && y >= 0 {
                    out.put(x as u16, y as u16, c, bg(pal).patch(cell));
                }
            }
            return;
        }
        let (wx, wy) = self.header.word_at(self.ascii);
        let col = (from[0] + (wx as f32 - from[0]) * p).round() as u16;
        let row = (from[1] + (wy as f32 - from[1]) * p).round() as u16;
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

    /// A screen of each header size, the full launch on each: the one-row mark, the
    /// medium (Braille) and the full lockup (half blocks).
    const SIZES: [(u16, u16, crate::mark::Size); 3] = [
        (64, 20, crate::mark::Size::Small),
        (80, 24, crate::mark::Size::Medium),
        (120, 40, crate::mark::Size::Full),
    ];

    /// The last dock frame of a launch.
    fn hold(w: u16, h: u16, ascii: bool) -> (Intro, Buffer) {
        let pal = Palette::new(low_view::theme::low_dark());
        let mut it = Intro::new(w, h, Env { fps: FPS, ascii }).unwrap();
        while it.time_of(it.frame() + 1) < DOCK {
            it.step();
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
        it.paint(&mut buf, &pal);
        (it, buf)
    }

    /// The glide's last step, `glide(1.0)`, on its own.
    fn landed(it: &Intro, pal: &Palette) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, it.size.0, it.size.1));
        let area = buf.area;
        it.glide(
            &mut Writes {
                buf: &mut buf,
                n: 0,
                area,
            },
            pal,
            1.0,
        );
        buf
    }

    /// The dock ends on the header's place for every size: the mark from column 1 of the
    /// top rows, "low" where the header has it (the lockup's own "l" from column 27),
    /// nothing under the header.
    #[test]
    fn the_mark_docks_top_left() {
        for (w, h, size) in SIZES {
            for ascii in [false, true] {
                let (it, buf) = hold(w, h, ascii);
                assert_eq!(it.header, size);
                let rows = text(&buf);
                if it.lockup() {
                    let l = rows[0].chars().skip(27).take(3).collect::<String>();
                    assert_eq!(l, "███", "{rows:#?}");
                    assert!(rows[0].chars().take(27).all(|c| c == ' '), "{rows:#?}");
                } else {
                    let (wx, wy) = size.word_at(ascii);
                    let word: String = rows[wy as usize]
                        .chars()
                        .skip(wx as usize)
                        .take(3)
                        .collect();
                    assert_eq!(word, "low", "{w}x{h} ascii {ascii}: {rows:#?}");
                }
                let under = size.rows(ascii) as usize;
                assert!(
                    rows[under..].iter().all(|l| l.trim().is_empty()),
                    "{w}x{h} ascii {ascii}, only the header's rows: {rows:#?}"
                );
                assert_ne!(buf[(1, u16::from(it.lockup()))].symbol(), " ");
            }
        }
    }

    /// Every dot lands on a place of the header's mark, and every place gets one: for the
    /// big marks, the dots' last sub-dots are the lit pixels exactly (the lockup's whole
    /// bar pixels, `mark::BIG`'s), the ring's round the hole.
    #[test]
    fn the_dots_land_on_the_mark_s_dots() {
        use std::collections::BTreeSet;
        for (w, h, size) in SIZES {
            for ascii in [false, true] {
                let it = Intro::new(w, h, Env { fps: FPS, ascii }).unwrap();
                let key = |p: [f32; 2]| (p[0] as i32, p[1] as i32);
                let landed: BTreeSet<_> = it.dock.iter().map(|d| key(d[1])).collect();
                let places: BTreeSet<_> = it.targets.iter().map(|t| key(t.at)).collect();
                assert_eq!(
                    landed,
                    places,
                    "{w}x{h} ascii {ascii}: missed {:?}, off {:?}",
                    places.difference(&landed).collect::<Vec<_>>(),
                    landed.difference(&places).collect::<Vec<_>>()
                );
                for (i, &k) in it.to.iter().enumerate() {
                    assert_eq!(it.ring[i], it.targets[k].part == Part::Ring);
                }
            }
            if size != crate::mark::Size::Small {
                let it = Intro::new(w, h, env()).unwrap();
                let sx = it.sub.0 as i32;
                let want: BTreeSet<_> = if size == crate::mark::Size::Full {
                    crate::logo::places()
                        .into_iter()
                        .map(|p| (sx + p.at.0 as i32, p.at.1 as i32))
                        .collect()
                } else {
                    crate::mark::big_map()
                        .lit()
                        .into_iter()
                        .map(|(x, y)| (sx + x as i32, y as i32))
                        .collect()
                };
                let got: BTreeSet<_> = it
                    .dock
                    .iter()
                    .map(|d| (d[1][0] as i32, d[1][1] as i32))
                    .collect();
                assert_eq!(got, want, "{size:?}");
            }
        }
    }

    /// The glide's last step puts every dot on the header's own cells: the big mark's
    /// glyphs and colours exactly, and "low" where the header has it; in the one-row mark the
    /// bars' Braille glyphs exactly and the ring in the light's cell. On the lockup the dots
    /// are whole pixels in the ink on the shaded mark's cells, its wordmark exactly.
    #[test]
    fn the_glide_lands_on_the_header_s_cells() {
        for theme in [low_view::theme::low_dark(), low_view::theme::low_light()] {
            let pal = Palette::new(theme);
            for (w, h, size) in SIZES {
                for ascii in [false, true] {
                    let it = Intro::new(w, h, Env { fps: FPS, ascii }).unwrap();
                    let buf = landed(&it, &pal);
                    let header = it.header(&pal);
                    if it.lockup() {
                        let at: Vec<(u16, u16)> = header.iter().map(|c| (c.0, c.1)).collect();
                        for (x, y) in (0..w).flat_map(|x| (0..h).map(move |y| (x, y))) {
                            let cell = &buf[(x, y)];
                            if cell.symbol() == " " {
                                continue;
                            }
                            assert!(at.contains(&(x, y)), "({x}, {y}) is off the header");
                            if usize::from(x) > crate::logo::LETTERS[0] {
                                let c = header.iter().find(|c| (c.0, c.1) == (x, y)).unwrap();
                                let st = c.3;
                                assert_eq!(
                                    (cell.symbol(), cell.fg, cell.bg, cell.modifier),
                                    (
                                        c.2.to_string().as_str(),
                                        st.fg.unwrap(),
                                        st.bg.unwrap(),
                                        st.add_modifier
                                    )
                                );
                            }
                        }
                        // Every cell with a whole pixel of a bar has a dot.
                        for p in crate::logo::places() {
                            let (i, j) = p.at;
                            assert_ne!(
                                buf[(1 + i as u16, j as u16 / 2)].symbol(),
                                " ",
                                "({i}, {j})"
                            );
                        }
                        continue;
                    }
                    let light = (size == crate::mark::Size::Small && !ascii)
                        .then(|| (1 + crate::mark::CELLS as u16, 0u16));
                    for &(x, y, c, st) in &header {
                        if c == ' ' {
                            continue;
                        }
                        let cell = &buf[(x, y)];
                        if Some((x, y)) == light {
                            assert_ne!(cell.symbol(), " ", "the light's cell");
                            continue;
                        }
                        assert_eq!(
                            cell.symbol(),
                            c.to_string(),
                            "{w}x{h} ascii {ascii} ({x}, {y})"
                        );
                        assert_eq!(cell.style().fg, st.fg, "{w}x{h} ascii {ascii} ({x}, {y})");
                        assert_eq!(cell.modifier, st.add_modifier, "({x}, {y})");
                    }
                    // Nothing else.
                    let drawn = buf.content.iter().filter(|c| c.symbol() != " ").count();
                    let want = header.iter().filter(|c| c.2 != ' ').count();
                    assert_eq!(drawn, want, "{w}x{h} ascii {ascii}: {:#?}", text(&buf));
                }
            }
        }
    }

    /// From the hold on, the header's mark cells are the header's, glyph and style: the
    /// reveal does not dim them (the interface's own header is the same cells; `lib.rs`).
    #[test]
    fn the_hold_is_the_header_cell_for_cell() {
        let pal = Palette::new(low_view::theme::low_dark());
        let (it, buf) = hold(80, 24, false);
        assert_eq!(it.header, crate::mark::Size::Medium);
        let rows = text(&buf);
        assert!(rows[0].starts_with(" ⠺⠿⠿⠿⠿⠗     low"), "{:?}", rows[0]);
        assert!(rows[1].starts_with(" ⢾⣿⣿⣿⣿⣿⣿⣏⡱"), "{:?}", rows[1]);
        let bg = bg(&pal);
        let look = |x: u16, y: u16| {
            let c = &buf[(x, y)];
            (c.fg, c.bg, c.modifier)
        };
        let want = |st: Style| (st.fg.unwrap(), st.bg.unwrap(), st.add_modifier);
        assert_eq!(look(1, 0), want(pal.text().patch(bg)));
        assert_eq!(look(9, 1), want(pal.text().patch(bg)));
        assert_eq!(
            look(12, 0),
            want(pal.text().patch(bg).add_modifier(Modifier::BOLD))
        );
        // The one-row mark: the light's ring in `text_muted`.
        let (_, buf) = hold(64, 20, false);
        assert!(
            text(&buf)[0].starts_with(" ⠭⠭⠭⠤⠤◦ low "),
            "{:?}",
            text(&buf)[0]
        );
        assert_eq!(buf[(6, 0)].fg, pal.muted().fg.unwrap());
        // The full lockup: its shaded cells, glyph and colours, from column 1.
        let (it, buf) = hold(120, 40, false);
        let header = it.header(&pal);
        assert_eq!(
            header.len(),
            crate::logo::cells(&pal, Default::default()).len()
        );
        for (x, y, c, st) in header {
            let cell = &buf[(x, y)];
            assert_eq!(
                (cell.symbol(), cell.fg, cell.bg, cell.modifier),
                (
                    c.to_string().as_str(),
                    st.fg.unwrap(),
                    st.bg.unwrap(),
                    st.add_modifier
                )
            );
        }
        assert_eq!(
            text(&buf)[0].chars().skip(27).take(3).collect::<String>(),
            "███"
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
