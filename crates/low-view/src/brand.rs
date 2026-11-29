//! LOW's mark: its geometry from `docs/design/brand/mark.toml` ([`MARK`]), the dot maps the
//! launch animations and the terminal header draw ([`DOTS_1X`], [`DOTS_2X`]), and the
//! convex pieces of the 16-grid icon (`[icons.logo]` in `tokens.toml`, from
//! [`logo_fill_path`]).
//!
//! The mark is two bars and a light: an upper pill, a wider lower bar, and a round hole cut
//! through the lower bar near its right end (ui-spec.md, 3.9). Everything here is pure;
//! `examples/design_tokens.rs -- brand` writes what the apps need from it.

use serde::Deserialize;
use std::sync::LazyLock;

/// `docs/design/brand/mark.toml`, as built into the program.
pub const SOURCE: &str = include_str!("../../../docs/design/brand/mark.toml");

/// The mark, parsed once.
pub static MARK: LazyLock<Mark> =
    LazyLock::new(|| Mark::parse(SOURCE).expect("docs/design/brand/mark.toml is valid"));

/// The terminal's map: 27 x 12 dots, `#` lit (one dot is two columns by one row, so the
/// map is square in dot space). Hand-tuned from the vector.
pub const DOTS_1X: &str = "\
..#############............
.###############...........
#################..........
.###############...........
..#############............
...........................
..#######################..
.#########################.
#######################..##
#######################..##
.#########################.
..#######################..";

/// The apps' map: 54 x 24 dots, rasterised from the vector at half coverage, then each bar
/// made symmetric about its own middle and the hole about its centre.
pub const DOTS_2X: &str = "\
...#############################......................
..###############################.....................
.#################################....................
.#################################....................
.#################################....................
.#################################....................
.#################################....................
.#################################....................
..###############################.....................
...#############################......................
......................................................
......................................................
...################################################...
..##################################################..
.####################################################.
#############################################....#####
############################################......####
############################################......####
############################################......####
############################################......####
#############################################....#####
.####################################################.
..##################################################..
...################################################...";

/// `mark.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Mark {
    pub version: u32,
    /// The brand's ink, `#rrggbb`.
    pub ink: String,
    /// The paper it is printed on.
    pub paper: String,
    /// The mark's box: width 1 and its height.
    pub mark: MarkBox,
    pub upper: Bar,
    pub lower: Bar,
    pub hole: Circle,
    /// The mark hinted to the 16 x 16 icon grid.
    pub grid16: Shape,
    pub wordmark: Wordmark,
}

/// The mark's box in its own unit.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct MarkBox {
    pub width: f32,
    pub height: f32,
}

/// A rounded rectangle: its edges and corner radius.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Bar {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub radius: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Circle {
    pub cx: f32,
    pub cy: f32,
    pub r: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Ellipse {
    pub cx: f32,
    pub cy: f32,
    pub rx: f32,
    pub ry: f32,
}

/// The mark's three parts in some unit: the bars and the hole through the lower one.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Shape {
    pub upper: Bar,
    pub lower: Bar,
    pub hole: Circle,
}

/// The wordmark "low": three paths in the mark's unit.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct Wordmark {
    pub baseline: f32,
    pub x_height_top: f32,
    pub ascender_top: f32,
    /// Left, top, right, bottom.
    #[serde(rename = "box")]
    pub bounds: [f32; 4],
    pub l: WordmarkL,
    pub o: WordmarkO,
    pub w: WordmarkW,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct WordmarkL {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
}

/// The o: the even-odd fill of its two ellipses.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct WordmarkO {
    pub outer: Ellipse,
    pub inner: Ellipse,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[cfg_attr(test, serde(deny_unknown_fields))]
pub struct WordmarkW {
    pub points: Vec<[f32; 2]>,
}

impl Mark {
    /// Parse the text of a mark file.
    pub fn parse(text: &str) -> Result<Mark, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// The mark at full size, in its own unit.
    pub fn shape(&self) -> Shape {
        Shape {
            upper: self.upper,
            lower: self.lower,
            hole: self.hole,
        }
    }

    /// The ink as channels.
    pub fn ink_rgb(&self) -> crate::Rgb {
        crate::Rgb::parse(&self.ink).expect("mark.toml: ink is #rrggbb")
    }
}

impl Bar {
    /// The signed distance from a point to the rounded rectangle: negative inside.
    pub fn distance(&self, x: f32, y: f32) -> f32 {
        let (cx, cy) = ((self.x0 + self.x1) / 2.0, (self.y0 + self.y1) / 2.0);
        let r = self.radius;
        let qx = (x - cx).abs() - ((self.x1 - self.x0) / 2.0 - r);
        let qy = (y - cy).abs() - ((self.y1 - self.y0) / 2.0 - r);
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }

    /// The outline as a convex polygon, clockwise on screen (y down), with `segments` per
    /// quarter of each corner.
    pub fn polygon(&self, segments: usize) -> Vec<[f32; 2]> {
        let r = self.radius;
        // Corner centres, clockwise from the top right, with the angle each arc starts at.
        let corners = [
            (self.x1 - r, self.y0 + r, -90.0f32),
            (self.x1 - r, self.y1 - r, 0.0),
            (self.x0 + r, self.y1 - r, 90.0),
            (self.x0 + r, self.y0 + r, 180.0),
        ];
        let mut pts = Vec::with_capacity(4 * (segments + 1));
        for (cx, cy, start) in corners {
            for i in 0..=segments {
                let a = (start + 90.0 * i as f32 / segments as f32).to_radians();
                pts.push([cx + r * a.cos(), cy + r * a.sin()]);
            }
        }
        pts
    }
}

impl Shape {
    /// The signed distance from a point to the mark: negative inside. Exact outside the
    /// bars and inside the hole; a close bound elsewhere (enough for coverage and tests).
    pub fn distance(&self, x: f32, y: f32) -> f32 {
        let h = &self.hole;
        let in_hole = h.r - (x - h.cx).hypot(y - h.cy);
        self.upper
            .distance(x, y)
            .min(self.lower.distance(x, y).max(in_hole))
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.distance(x, y) < 0.0
    }

    /// The width and height the parts span.
    pub fn bounds(&self) -> [f32; 4] {
        let (u, l) = (&self.upper, &self.lower);
        [
            u.x0.min(l.x0),
            u.y0.min(l.y0),
            u.x1.max(l.x1),
            u.y1.max(l.y1),
        ]
    }
}

/// A dot map: which dots of a `cols` x `rows` grid are lit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DotMap {
    pub cols: usize,
    pub rows: usize,
    /// The map's rows, `#` lit and `.` dark.
    pub lines: Vec<String>,
}

impl DotMap {
    /// A map from rows of `#` and `.`. Every row must have the same length.
    pub fn parse(text: &str) -> Result<DotMap, String> {
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let cols = lines.first().map_or(0, |l| l.len());
        if cols == 0 {
            return Err("an empty map".into());
        }
        for (i, l) in lines.iter().enumerate() {
            if l.len() != cols {
                return Err(format!("row {i} has {} dots, not {cols}", l.len()));
            }
            if let Some(c) = l.chars().find(|c| !matches!(c, '#' | '.')) {
                return Err(format!("row {i}: `{c}` is not `#` or `.`"));
            }
        }
        Ok(DotMap {
            cols,
            rows: lines.len(),
            lines,
        })
    }

    /// The 1x map.
    pub fn one() -> DotMap {
        DotMap::parse(DOTS_1X).expect("DOTS_1X is a map")
    }

    /// The 2x map.
    pub fn two() -> DotMap {
        DotMap::parse(DOTS_2X).expect("DOTS_2X is a map")
    }

    pub fn is_lit(&self, col: usize, row: usize) -> bool {
        self.lines
            .get(row)
            .and_then(|l| l.as_bytes().get(col))
            .is_some_and(|c| *c == b'#')
    }

    /// The lit dots as `(col, row)`, row by row.
    pub fn lit(&self) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for (row, l) in self.lines.iter().enumerate() {
            for (col, c) in l.bytes().enumerate() {
                if c == b'#' {
                    out.push((col, row));
                }
            }
        }
        out
    }

    pub fn count(&self) -> usize {
        self.lines.iter().map(|l| l.matches('#').count()).sum()
    }

    /// The pitch of the map in the mark's unit: the mark's width over the columns.
    pub fn pitch(&self, mark: &Mark) -> f32 {
        mark.mark.width / self.cols as f32
    }

    /// A dot's centre in the mark's unit. The map's rows are centred on the mark's height.
    pub fn centre(&self, mark: &Mark, col: usize, row: usize) -> [f32; 2] {
        let p = self.pitch(mark);
        let top = (mark.mark.height - self.rows as f32 * p) / 2.0;
        [(col as f32 + 0.5) * p, top + (row as f32 + 0.5) * p]
    }
}

// ---------------------------------------------------------------------------------------
// The 16-grid icon as convex pieces

/// Steps around the hole: the ring is cut into this many pieces, each spanning two steps.
const RING_STEPS: usize = 24;
/// How far the ring's pieces reach left past the hole, over the lower bar's left part, on
/// the 16 grid.
const RING_OVERLAP: f32 = 1.0;
/// Points per quarter circle of a corner.
const CORNER_SEGMENTS: usize = 8;

/// The convex pieces that fill the hinted mark on the 16 grid, each a clockwise polygon.
///
/// egui fills only convex polygons (ui-spec.md 3.9), and anti-aliases each piece's edge,
/// so two pieces that merely touch leave a faint seam. Every edge between pieces therefore
/// lies inside another piece: the ring around the hole is cut into pieces that each span
/// two steps (so every point of it is covered twice), and it reaches over the lower bar's
/// left part. Only the mark's own outline is an outer edge.
pub fn logo_pieces(g: &Shape) -> Vec<Vec<[f32; 2]>> {
    let mut pieces = vec![simplify(g.upper.polygon(CORNER_SEGMENTS))];
    let lower = g.lower.polygon(CORNER_SEGMENTS);
    let h = g.hole;
    let left_edge = h.cx - h.r;
    // The lower bar up to the hole's left side.
    pieces.push(simplify(clip(&lower, [1.0, 0.0], left_edge)));
    // The ring: the lower bar from a little left of the hole, cut by wedges.
    let ring = clip(&lower, [-1.0, 0.0], -(left_edge - RING_OVERLAP));
    let step = std::f32::consts::TAU / RING_STEPS as f32;
    // Each piece's inner edge is a chord across two steps; the chords' points sit outside
    // the circle so the hole they leave has the circle's radius on average.
    let lo = h.r * step.cos();
    let hi = lo / (step / 2.0).cos();
    let inner = h.r * h.r / ((lo + hi) / 2.0);
    for k in 0..RING_STEPS {
        let (a, b) = (k as f32 * step, (k + 2) as f32 * step);
        let (ua, ub) = ([a.cos(), a.sin()], [b.cos(), b.sin()]);
        let mid = (a + b) / 2.0;
        let um = [mid.cos(), mid.sin()];
        // Left of the ray at a (clockwise on screen is increasing angle), right of b.
        let mut p = clip_line(&ring, [h.cx, h.cy], [-ua[1], ua[0]], 0.0, false);
        p = clip_line(&p, [h.cx, h.cy], [-ub[1], ub[0]], 0.0, true);
        // Beyond the chord.
        p = clip_line(&p, [h.cx, h.cy], um, inner * step.cos(), false);
        let p = simplify(p);
        if p.len() >= 3 {
            pieces.push(p);
        }
    }
    pieces
}

/// The `fill` path data of `[icons.logo]`: [`logo_pieces`] of the hinted mark, with three
/// decimals.
pub fn logo_fill_path(mark: &Mark) -> String {
    let num = |v: f32| {
        let s = format!("{:.3}", (v * 1000.0).round() / 1000.0 + 0.0);
        let s = s.trim_end_matches('0').trim_end_matches('.').to_string();
        if s == "-0" { "0".to_string() } else { s }
    };
    logo_pieces(&mark.grid16)
        .iter()
        .map(|piece| {
            let mut d = String::new();
            for (i, [x, y]) in piece.iter().enumerate() {
                d.push_str(if i == 0 { "M" } else { " L" });
                d.push_str(&format!("{} {}", num(*x), num(*y)));
            }
            d.push_str(" Z");
            d
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Keep the part of a convex polygon where `n · p <= d`.
fn clip(poly: &[[f32; 2]], n: [f32; 2], d: f32) -> Vec<[f32; 2]> {
    clip_line(poly, [0.0, 0.0], n, d, true)
}

/// Keep the part of a convex polygon on one side of a line: with `below`, where
/// `n · (p - origin) <= d`; else where it is `>= d`.
fn clip_line(
    poly: &[[f32; 2]],
    origin: [f32; 2],
    n: [f32; 2],
    d: f32,
    below: bool,
) -> Vec<[f32; 2]> {
    let side = |p: [f32; 2]| {
        let v = n[0] * (p[0] - origin[0]) + n[1] * (p[1] - origin[1]) - d;
        if below { -v } else { v }
    };
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sa, sb) = (side(a), side(b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            let t = sa / (sa - sb);
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    out
}

/// Drop repeated points and points on a straight line between their neighbours.
fn simplify(mut pts: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3);
    while pts.len() > 1 {
        let (f, l) = (pts[0], pts[pts.len() - 1]);
        if (f[0] - l[0]).abs() < 1e-3 && (f[1] - l[1]).abs() < 1e-3 {
            pts.pop();
        } else {
            break;
        }
    }
    let mut i = 0;
    while pts.len() > 3 && i < pts.len() {
        let n = pts.len();
        let (a, b, c) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross.abs() < 1e-4 {
            pts.remove(i);
        } else {
            i += 1;
        }
    }
    pts
}

// ---------------------------------------------------------------------------------------
// The status light (ui-spec.md 6.1.1, 5.9)

/// The mark's hole as the app's status light, in the sidebar's brand row and the terminal
/// header: a ring at rest, filled `accent` while a session works, `warning` while one
/// needs the user, `error` after a failure not yet seen. Needing the user wins over a
/// failure, and a failure over work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Rest,
    /// This many sessions work (starting, running or queued for a local model).
    Working(usize),
    /// This many wait for an approval or an answer.
    NeedsYou(usize),
    /// This many ended their last turn with an error the user has not seen.
    Failed(usize),
}

impl Light {
    /// The light for the sessions' states (the sidebar rows').
    pub fn of(statuses: impl IntoIterator<Item = low_types::SessionStatus>) -> Light {
        use low_types::SessionStatus as S;
        let (mut working, mut needs, mut failed) = (0, 0, 0);
        for s in statuses {
            match s {
                S::NeedsApproval | S::Asked => needs += 1,
                S::Failed => failed += 1,
                S::Starting | S::Running | S::Queued => working += 1,
                S::Idle | S::Finished => {}
            }
        }
        match (needs, failed, working) {
            (n, _, _) if n > 0 => Light::NeedsYou(n),
            (_, n, _) if n > 0 => Light::Failed(n),
            (_, _, n) if n > 0 => Light::Working(n),
            _ => Light::Rest,
        }
    }

    /// The brand row's accessible value (its name is "LOW", ui-spec.md 8.3): "1 session
    /// needs you", "2 sessions working", "1 session failed"; `None` at rest.
    pub fn words(self) -> Option<String> {
        let sessions = |n: usize| match n {
            1 => "1 session".to_string(),
            n => format!("{n} sessions"),
        };
        match self {
            Light::Rest => None,
            Light::Working(n) => Some(format!("{} working", sessions(n))),
            Light::NeedsYou(1) => Some("1 session needs you".into()),
            Light::NeedsYou(n) => Some(format!("{} need you", sessions(n))),
            Light::Failed(n) => Some(format!("{} failed", sessions(n))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_parses_with_every_key_read() {
        let m = Mark::parse(SOURCE).unwrap_or_else(|e| panic!("mark.toml: {e}"));
        assert_eq!(m.version, 1);
        assert_eq!(&m, &*MARK);
        assert_eq!(m.ink, "#15151f");
        assert_eq!(m.ink_rgb(), crate::Rgb(0x15, 0x15, 0x1f));
        let added = SOURCE.replacen("[hole]", "[hole]\nzz_new = 1", 1);
        assert!(Mark::parse(&added).unwrap_err().contains("zz_new"));
        assert_eq!(m.wordmark.w.points.len(), 14);
    }

    #[test]
    fn the_measured_geometry_holds_together() {
        let m = &*MARK;
        // The upper bar is a full pill; the lower one is a little squarer.
        assert!((m.upper.radius * 2.0 - (m.upper.y1 - m.upper.y0)).abs() < 1e-3);
        assert!(m.lower.radius < (m.lower.y1 - m.lower.y0) / 2.0);
        // The bars fill the box, the gap between them is open, and the hole sits inside
        // the lower bar with ink around it.
        assert_eq!(m.shape().bounds(), [0.0, 0.0, 1.0, m.mark.height]);
        assert!(m.upper.y1 < m.lower.y0);
        let h = m.hole;
        assert!(m.lower.distance(h.cx, h.cy) < -h.r);
        let s = m.shape();
        assert!(s.contains(0.3, 0.09) && s.contains(0.3, 0.33));
        assert!(!s.contains(h.cx, h.cy) && !s.contains(0.3, 0.2075));
        assert!(!s.contains(0.8, 0.09), "right of the upper bar");
        // The hinted grid has the same parts on 16 units.
        let g = m.grid16;
        assert_eq!(g.bounds(), [0.0, 4.5, 16.0, 11.75]);
        assert!(g.lower.distance(g.hole.cx, g.hole.cy) < -g.hole.r);
    }

    #[test]
    fn the_maps_have_their_sizes() {
        let (one, two) = (DotMap::one(), DotMap::two());
        assert_eq!((one.cols, one.rows, one.count()), (27, 12, 219));
        assert_eq!((two.cols, two.rows, two.count()), (54, 24, 910));
        assert_eq!(one.lit().len(), one.count());
        assert!(one.is_lit(0, 2) && !one.is_lit(23, 8) && !one.is_lit(99, 0));
        assert!(DotMap::parse("#.\n#").is_err() && DotMap::parse("#x").is_err());
    }

    #[test]
    fn the_logo_pieces_are_convex_and_cover_the_hinted_mark() {
        let g = MARK.grid16;
        let pieces = logo_pieces(&g);
        assert_eq!(pieces.len(), 2 + RING_STEPS);
        let inside = |poly: &[[f32; 2]], x: f32, y: f32| {
            (0..poly.len()).all(|i| {
                let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
                (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0]) >= -1e-4
            })
        };
        for p in &pieces {
            for i in 0..p.len() {
                let (a, b, c) = (p[i], p[(i + 1) % p.len()], p[(i + 2) % p.len()]);
                let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
                assert!(cross > 0.0, "a clockwise convex piece: {p:?}");
            }
        }
        // On a fine grid, a point is covered exactly when it is in the hinted mark, away
        // from the outline (the ring's chords leave the hole a little polygonal).
        let mut checked = 0;
        for j in 0..160 {
            for i in 0..160 {
                let (x, y) = ((i as f32 + 0.5) / 10.0, (j as f32 + 0.5) / 10.0);
                let d = g.distance(x, y);
                if d.abs() < 0.08 {
                    continue;
                }
                let covered = pieces.iter().any(|p| inside(p, x, y));
                assert_eq!(covered, d < 0.0, "({x}, {y}), distance {d}");
                checked += 1;
            }
        }
        assert!(checked > 20_000);
    }

    #[test]
    fn the_light_says_who_needs_you_first_then_failures_then_work() {
        use low_types::SessionStatus as S;
        assert_eq!(Light::of([S::Idle, S::Finished]), Light::Rest);
        assert_eq!(Light::of([S::Running, S::Queued]), Light::Working(2));
        assert_eq!(Light::of([S::Running, S::Failed]), Light::Failed(1));
        assert_eq!(
            Light::of([S::Running, S::Failed, S::Asked]),
            Light::NeedsYou(1)
        );
        assert_eq!(Light::Rest.words(), None);
        assert_eq!(
            Light::NeedsYou(1).words().as_deref(),
            Some("1 session needs you")
        );
        assert_eq!(
            Light::NeedsYou(2).words().as_deref(),
            Some("2 sessions need you")
        );
        assert_eq!(
            Light::Working(2).words().as_deref(),
            Some("2 sessions working")
        );
        assert_eq!(
            Light::Failed(1).words().as_deref(),
            Some("1 session failed")
        );
    }
}
