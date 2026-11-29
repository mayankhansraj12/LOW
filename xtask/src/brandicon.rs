//! The app icon, drawn from the brand's geometry (`docs/design/brand/mark.toml`), so no
//! image file is committed (decision D16 of the frontier plan): an ink tile with the mark
//! in paper.
//!
//! - The tile is today's rounded square (margin 100 and radius 185 at 1024 px), filled
//!   with a two-stop vertical gradient of ink, `#1c1c28` to `#111118`.
//! - The mark is `#f5f5fa`, 56 % of the tile's width, centred and raised by 1 % of the
//!   side. Its hole shows the tile through it.
//! - At 16 and 24 px the icon is drawn at that size, not averaged down from 1024: the tile
//!   nearly fills the square and the mark takes the hinted geometry of the 16 grid
//!   (`[grid16]`), which keeps the gap and the hole open.
//!
//! A 1024 x 1024 PNG at `apps/macos/Support/AppIcon.png`, `--png` or `LOW_ICON_PNG`
//! replaces the whole drawing.

/// `mark.toml`, as built into xtask.
const MARK_TOML: &str = include_str!("../../docs/design/brand/mark.toml");

/// Top and bottom of the tile's gradient.
const TOP: [f32; 3] = [0x1c as f32, 0x1c as f32, 0x28 as f32];
const BOTTOM: [f32; 3] = [0x11 as f32, 0x11 as f32, 0x18 as f32];
/// The mark.
pub const MARK: [u8; 3] = [0xf5, 0xf5, 0xfa];

/// The tile's margin and corner radius, as fractions of the side.
const MARGIN: f32 = 100.0 / 1024.0;
const RADIUS: f32 = 185.0 / 1024.0;
/// The mark's width as a fraction of the tile's, and how far it is raised, as a fraction
/// of the side.
const MARK_WIDTH: f32 = 0.56;
const RAISE: f32 = 0.01;

/// The largest size drawn with the small layout.
pub const SMALL_MAX: u32 = 24;
/// The small layout: the tile's margin and radius, and the mark's width, as fractions of
/// the side.
const SMALL_MARGIN: f32 = 1.0 / 16.0;
const SMALL_RADIUS: f32 = 3.5 / 16.0;
const SMALL_MARK_WIDTH: f32 = 0.75;

/// A rounded rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Circle {
    pub cx: f32,
    pub cy: f32,
    pub r: f32,
}

/// The mark's parts in some unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub upper: Bar,
    pub lower: Bar,
    pub hole: Circle,
}

impl Bar {
    /// Signed distance, negative inside.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0);
        let r = self.radius;
        let qx = (x - cx).abs() - ((self.x1 - self.x0) / 2.0 - r);
        let qy = (y - cy).abs() - ((self.y1 - self.y0) / 2.0 - r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }

    fn map(&self, f: impl Fn(f32, f32) -> (f32, f32), scale: f32) -> Bar {
        let (x0, y0) = f(self.x0, self.y0);
        let (x1, y1) = f(self.x1, self.y1);
        Bar {
            x0,
            y0,
            x1,
            y1,
            radius: self.radius * scale,
        }
    }
}

impl Shape {
    /// Signed distance, negative inside.
    pub fn distance(&self, x: f32, y: f32) -> f32 {
        let h = &self.hole;
        let in_hole = h.r - (x - h.cx).hypot(y - h.cy);
        self.upper
            .distance(x, y)
            .min(self.lower.distance(x, y).max(in_hole))
    }

    fn bounds(&self) -> (f32, f32, f32, f32) {
        let (u, l) = (&self.upper, &self.lower);
        (
            u.x0.min(l.x0),
            u.y0.min(l.y0),
            u.x1.max(l.x1),
            u.y1.max(l.y1),
        )
    }

    /// The shape scaled so its width is `width` and its box centred on `(cx, cy)`.
    fn placed(&self, width: f32, cx: f32, cy: f32) -> Shape {
        let (x0, y0, x1, y1) = self.bounds();
        let s = width / (x1 - x0);
        let (ox, oy) = (cx - s * (x0 + x1) / 2.0, cy - s * (y0 + y1) / 2.0);
        let f = |x: f32, y: f32| (ox + x * s, oy + y * s);
        let (hx, hy) = f(self.hole.cx, self.hole.cy);
        Shape {
            upper: self.upper.map(f, s),
            lower: self.lower.map(f, s),
            hole: Circle {
                cx: hx,
                cy: hy,
                r: self.hole.r * s,
            },
        }
    }
}

impl Shape {
    /// The shape with its edges on whole pixels, for the small sizes: each bar at least a
    /// pixel high, the gap a whole pixel, the lower bar tall enough to keep ink around the
    /// hole; the hole centred in the lower bar.
    pub fn snapped(&self) -> Shape {
        let (u, l) = (self.upper, self.lower);
        let top = u.y0.round();
        let u_h = (u.y1 - u.y0).round().max(1.0);
        let gap = (l.y0 - u.y1).round().max(1.0);
        let l_h = (l.y1 - l.y0).round().max(2.0);
        let upper = Bar {
            x0: u.x0.round(),
            y0: top,
            x1: u.x1.round(),
            y1: top + u_h,
            radius: u_h / 2.0,
        };
        let lower = Bar {
            x0: l.x0.round(),
            y0: top + u_h + gap,
            x1: l.x1.round(),
            y1: top + u_h + gap + l_h,
            radius: l.radius.min(l_h / 2.0),
        };
        Shape {
            upper,
            lower,
            hole: Circle {
                cx: self.hole.cx,
                cy: (lower.y0 + lower.y1) / 2.0,
                r: self.hole.r,
            },
        }
    }
}

/// The two shapes of `mark.toml`: the mark as traced, and hinted to the 16 grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub full: Shape,
    pub grid16: Shape,
}

/// The geometry built into xtask.
pub fn geometry() -> Geometry {
    parse(MARK_TOML).expect("docs/design/brand/mark.toml has the mark")
}

/// Read the mark's parts from the text of `mark.toml`: the `key = number` lines of
/// `[upper]`, `[lower]`, `[hole]` and `[grid16.*]`. Everything else (the wordmark, the
/// colours) is low-view's to read.
pub fn parse(text: &str) -> Result<Geometry, String> {
    let mut section = String::new();
    let mut values: Vec<(String, f32)> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.trim().to_string();
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && let Ok(v) = value.trim().parse::<f32>()
        {
            values.push((format!("{section}.{}", key.trim()), v));
        }
    }
    let get = |key: &str| {
        values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| *v)
            .ok_or_else(|| format!("mark.toml: no {key}"))
    };
    let bar = |name: &str| -> Result<Bar, String> {
        Ok(Bar {
            x0: get(&format!("{name}.x0"))?,
            y0: get(&format!("{name}.y0"))?,
            x1: get(&format!("{name}.x1"))?,
            y1: get(&format!("{name}.y1"))?,
            radius: get(&format!("{name}.radius"))?,
        })
    };
    let circle = |name: &str| -> Result<Circle, String> {
        Ok(Circle {
            cx: get(&format!("{name}.cx"))?,
            cy: get(&format!("{name}.cy"))?,
            r: get(&format!("{name}.r"))?,
        })
    };
    let shape = |prefix: &str| -> Result<Shape, String> {
        Ok(Shape {
            upper: bar(&format!("{prefix}upper"))?,
            lower: bar(&format!("{prefix}lower"))?,
            hole: circle(&format!("{prefix}hole"))?,
        })
    };
    Ok(Geometry {
        full: shape("")?,
        grid16: shape("grid16.")?,
    })
}

/// The icon as `size` x `size` RGBA pixels: the small layout up to [`SMALL_MAX`], else the
/// large one.
pub fn draw(size: u32) -> Vec<u8> {
    let g = geometry();
    let side = size as f32;
    if size <= SMALL_MAX {
        let mark = g
            .grid16
            .placed(side * SMALL_MARK_WIDTH, side / 2.0, side / 2.0)
            .snapped();
        paint(size, SMALL_MARGIN, SMALL_RADIUS, &mark)
    } else {
        let tile = side * (1.0 - 2.0 * MARGIN);
        let mark = g
            .full
            .placed(tile * MARK_WIDTH, side / 2.0, side * (0.5 - RAISE));
        paint(size, MARGIN, RADIUS, &mark)
    }
}

/// The small sizes drawn at their size instead of averaged down from 1024.
pub fn small(size: u32) -> Option<Vec<u8>> {
    (size <= SMALL_MAX).then(|| draw(size))
}

fn paint(size: u32, margin: f32, radius: f32, mark: &Shape) -> Vec<u8> {
    let side = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let tile = coverage_rounded(px, py, side, margin, radius);
            let t = py / side;
            let ink = mark_coverage(mark, px, py);
            let mut rgb = [0f32; 3];
            for c in 0..3 {
                let ground = TOP[c] + (BOTTOM[c] - TOP[c]) * t;
                rgb[c] = ground + (f32::from(MARK[c]) - ground) * ink;
            }
            out.extend_from_slice(&[
                rgb[0].round() as u8,
                rgb[1].round() as u8,
                rgb[2].round() as u8,
                (tile * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// How much of the pixel at `(px, py)` the mark covers, from 4 x 4 samples of its signed
/// distance, each anti-aliased over a quarter pixel.
fn mark_coverage(mark: &Shape, px: f32, py: f32) -> f32 {
    const N: usize = 4;
    let mut sum = 0.0;
    for j in 0..N {
        for i in 0..N {
            let x = px - 0.5 + (i as f32 + 0.5) / N as f32;
            let y = py - 0.5 + (j as f32 + 0.5) / N as f32;
            sum += (0.5 - mark.distance(x, y) * N as f32).clamp(0.0, 1.0);
        }
    }
    sum / (N * N) as f32
}

/// How much of the pixel centred at `(px, py)` the rounded square covers: 1 inside, 0
/// outside, and in between over the one-pixel edge, so the corners are smooth.
fn coverage_rounded(px: f32, py: f32, side: f32, margin: f32, radius: f32) -> f32 {
    let half = side * (0.5 - margin);
    let radius = side * radius;
    let (cx, cy) = (side / 2.0, side / 2.0);
    let qx = (px - cx).abs() - (half - radius);
    let qy = (py - cy).abs() - (half - radius);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let distance = outside + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    }

    fn is_mark(p: [u8; 4]) -> bool {
        p == [MARK[0], MARK[1], MARK[2], 255]
    }

    #[test]
    fn the_geometry_is_mark_toml() {
        let g = geometry();
        assert_eq!(g.full.upper.x1, 0.6372);
        assert_eq!(g.full.hole.r, 0.0579);
        assert_eq!(g.grid16.lower.x1, 16.0);
        assert_eq!(g.grid16.hole.r, 1.1);
        assert!(parse("[upper]\nx0 = 1\n").unwrap_err().contains("upper.y0"));
    }

    #[test]
    fn an_ink_tile_with_the_mark_in_paper() {
        let size = 1024;
        let img = draw(size);
        assert_eq!(img.len(), (size * size * 4) as usize);
        // Corners and margins are transparent; the rounded corner cuts the square's corner.
        assert_eq!(at(&img, size, 0, 0)[3], 0);
        assert_eq!(at(&img, size, 1023, 1023)[3], 0);
        assert_eq!(at(&img, size, 110, 110)[3], 0, "outside the rounded corner");
        assert_eq!(at(&img, size, 512, 110)[3], 255, "inside the top edge");
        // The ground is ink, darker at the bottom.
        let (top, bottom) = (at(&img, size, 512, 120), at(&img, size, 512, 900));
        assert!(
            top[2] > top[0] && top[2] < 0x30,
            "a blue-black ink: {top:?}"
        );
        assert!(bottom[0] < top[0], "{top:?} over {bottom:?}");
        // The mark: 56 % of the 824 px tile, so 461 px wide, centred, raised 10 px.
        let g = geometry().full;
        let s = 824.0 * MARK_WIDTH;
        let left = 512.0 - s / 2.0;
        let top_y = 512.0 - 10.24 - s * g.lower.y1 / 2.0;
        let px = |x: f32, y: f32| at(&img, size, (left + s * x) as u32, (top_y + s * y) as u32);
        let lower_mid = (g.lower.y0 + g.lower.y1) / 2.0;
        assert!(is_mark(px(0.02, lower_mid)) && is_mark(px(0.98, lower_mid)));
        assert!(!is_mark(px(-0.02, lower_mid)) && !is_mark(px(1.02, lower_mid)));
        assert!(is_mark(px(0.3, 0.09)), "the upper bar");
        assert!(
            !is_mark(px(0.3, (g.upper.y1 + g.lower.y0) / 2.0)),
            "the gap"
        );
        assert!(!is_mark(px(0.8, 0.09)), "right of the upper bar");
        let hole = px(g.hole.cx, g.hole.cy);
        assert_eq!(hole[3], 255);
        assert!(hole[0] < 0x30, "the hole shows the tile: {hole:?}");
        assert!(is_mark(px(g.hole.cx + 2.0 * g.hole.r, g.hole.cy)));
    }

    #[test]
    fn small_sizes_are_drawn_at_their_size_with_the_hinted_mark() {
        assert!(small(16).is_some() && small(24).is_some() && small(32).is_none());
        for size in [16u32, 24] {
            let img = draw(size);
            assert_eq!(img.len(), (size * size * 4) as usize);
            // The tile nearly fills the square: only the corners are cut.
            assert_eq!(at(&img, size, 0, 0)[3], 0);
            assert_eq!(at(&img, size, size / 2, 2)[3], 255);
            let side = size as f32;
            let m = geometry()
                .grid16
                .placed(side * SMALL_MARK_WIDTH, side / 2.0, side / 2.0)
                .snapped();
            // Whole-pixel bars with a whole-pixel gap between them.
            for v in [m.upper.y0, m.upper.y1, m.lower.y0, m.lower.y1] {
                assert_eq!(v, v.round(), "{size}: {m:?}");
            }
            assert!(m.lower.y0 - m.upper.y1 >= 1.0);
            let x = (m.upper.x0 + m.upper.x1) as u32 / 2;
            assert!(is_mark(at(&img, size, x, m.upper.y0 as u32)));
            assert!(!is_mark(at(&img, size, x, m.upper.y1 as u32)), "the gap");
            assert!(is_mark(at(&img, size, x, m.lower.y0 as u32)));
            // The hole is darker than the bar beside it.
            let lum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
            let (hx, hy) = (m.hole.cx as u32, m.hole.cy as u32);
            assert!(
                lum(at(&img, size, hx, hy)) < lum(at(&img, size, x, hy)),
                "{size}"
            );
        }
    }

    #[test]
    fn the_drawing_repeats_exactly_and_its_edges_are_smooth() {
        let size = 1024;
        let img = draw(size);
        let partial = (0..1024)
            .map(|x| at(&img, size, x, 150)[3])
            .filter(|a| *a > 0 && *a < 255)
            .count();
        assert!(partial >= 2, "anti-aliased corners");
        let edge = (0..1024)
            .map(|x| at(&img, size, x, 600))
            .filter(|p| p[3] == 255 && p[0] > 0x30 && p[0] < 0xf0)
            .count();
        assert!(edge >= 2, "anti-aliased mark");
        assert_eq!(img, draw(size), "deterministic");
    }
}
