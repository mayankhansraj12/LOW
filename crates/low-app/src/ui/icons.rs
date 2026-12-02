//! The 63 icons and the 14 status and to-do glyphs, drawn from the path data of the tokens
//! (ui-spec.md 3.9). No icon font and no image is shipped.
//!
//! Each path is flattened once per process, cubics with
//! `CubicBezierShape::flatten(Some(0.1))` in grid units. The shapes for one size, colour
//! and turn are built once per context and reused: drawing translates them to an origin
//! snapped to the pixel grid, so icons stay crisp at 1x and 2x.

use egui::epaint::{CubicBezierShape, PathShape, PathStroke, Shape};
use egui::{Color32, Context, Id, Painter, Pos2, Stroke, Vec2, pos2};
use low_view::tokens::{GLYPH_GRID, ICON_GRID, IconPaths, Segment, SubPath, Tokens};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

macro_rules! marks {
    ($(#[$meta:meta])* $name:ident, $count:literal, { $($variant:ident => $key:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($variant),*
        }

        impl $name {
            /// Every one, in the order of ui-spec.md 3.9.
            pub const ALL: [$name; $count] = [$($name::$variant),*];

            /// The key in the token file.
            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $key),*
                }
            }

            /// By the key in the token file.
            pub fn from_name(name: &str) -> Option<$name> {
                Self::ALL.into_iter().find(|m| m.name() == name)
            }
        }
    };
}

marks!(
    /// An icon of the set (`[icons.<name>]`, a 16 x 16 grid).
    Icon, 63, {
        Sidebar => "sidebar",
        Inspector => "inspector",
        Plus => "plus",
        Attach => "attach",
        Search => "search",
        Filter => "filter",
        Settings => "settings",
        ChevronRight => "chevron_right",
        ChevronDown => "chevron_down",
        ChevronLeft => "chevron_left",
        ChevronUp => "chevron_up",
        Close => "close",
        More => "more",
        Folder => "folder",
        File => "file",
        Chat => "chat",
        Terminal => "terminal",
        Chip => "chip",
        Cloud => "cloud",
        Server => "server",
        Laptop => "laptop",
        Offline => "offline",
        Download => "download",
        Play => "play",
        Stop => "stop",
        Pause => "pause",
        Refresh => "refresh",
        ArrowUp => "arrow_up",
        ArrowDown => "arrow_down",
        Enter => "enter",
        Check => "check",
        Alert => "alert",
        Error => "error",
        Info => "info",
        Question => "question",
        Copy => "copy",
        Undo => "undo",
        Edit => "edit",
        Trash => "trash",
        Pin => "pin",
        Archive => "archive",
        External => "external",
        Diff => "diff",
        Expand => "expand",
        Collapse => "collapse",
        Plan => "plan",
        Context => "context",
        Thought => "thought",
        Key => "key",
        Shield => "shield",
        Keyboard => "keyboard",
        Contrast => "contrast",
        Eye => "eye",
        EyeOff => "eye_off",
        Clock => "clock",
        Logo => "logo",
        Usage => "usage",
        Image => "image",
        Paperclip => "paperclip",
        Fork => "fork",
        Skill => "skill",
        Globe => "globe",
        Agents => "agents",
    }
);

marks!(
    /// A status or to-do glyph (`[glyphs.<name>]`, a 12 x 12 grid).
    Glyph, 14, {
        RingDot => "ring_dot",
        HalfRing => "half_ring",
        DiamondFilled => "diamond_filled",
        DiamondDot => "diamond_dot",
        Cross => "cross",
        Dot => "dot",
        Clock => "clock",
        Dash => "dash",
        Check => "check",
        TodoPending => "todo_pending",
        TodoProgress => "todo_progress",
        Spinner => "spinner",
        Wrap => "wrap",
        Agents => "agents",
    }
);

/// An icon or a glyph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Icon(Icon),
    Glyph(Glyph),
}

impl From<Icon> for Mark {
    fn from(i: Icon) -> Self {
        Mark::Icon(i)
    }
}

impl From<Glyph> for Mark {
    fn from(g: Glyph) -> Self {
        Mark::Glyph(g)
    }
}

/// A mark's paths as polylines in grid units.
struct Flat {
    grid: f32,
    /// Stroked polylines, and whether each is closed.
    strokes: Vec<(Vec<Pos2>, bool)>,
    /// Filled convex polygons.
    fills: Vec<Vec<Pos2>>,
}

fn flatten_sub(sub: &SubPath) -> Vec<Pos2> {
    let p = |a: [f32; 2]| pos2(a[0], a[1]);
    let mut pts = vec![p(sub.start)];
    for seg in &sub.segments {
        let from = *pts.last().unwrap_or(&p(sub.start));
        match *seg {
            Segment::Line(to) => pts.push(p(to)),
            Segment::Cubic(a, b, to) => {
                let curve = CubicBezierShape::from_points_stroke(
                    [from, p(a), p(b), p(to)],
                    false,
                    Color32::TRANSPARENT,
                    Stroke::NONE,
                );
                pts.extend(curve.flatten(Some(0.1)).into_iter().skip(1));
            }
        }
    }
    // A closed sub-path that ends where it started: `closed_line` joins them.
    let joined = pts.len() > 2 && pts[0].distance(pts[pts.len() - 1]) < 1e-3;
    if sub.closed && joined {
        pts.pop();
    }
    pts
}

fn flatten(paths: &IconPaths, grid: f32) -> Flat {
    Flat {
        grid,
        strokes: paths
            .stroke_paths
            .iter()
            .map(|s| (flatten_sub(s), s.closed))
            .collect(),
        fills: paths.fill_paths.iter().map(flatten_sub).collect(),
    }
}

fn flat(mark: Mark) -> &'static Flat {
    static ICONS: OnceLock<Vec<Flat>> = OnceLock::new();
    static GLYPHS: OnceLock<Vec<Flat>> = OnceLock::new();
    let t = Tokens::get();
    match mark {
        Mark::Icon(i) => {
            let all = ICONS.get_or_init(|| {
                Icon::ALL
                    .iter()
                    .map(|i| {
                        let paths = t.icon(i.name()).expect("tokens.toml has every icon");
                        flatten(paths, ICON_GRID)
                    })
                    .collect()
            });
            &all[i as usize]
        }
        Mark::Glyph(g) => {
            let all = GLYPHS.get_or_init(|| {
                Glyph::ALL
                    .iter()
                    .map(|g| {
                        let paths = t.glyph(g.name()).expect("tokens.toml has every glyph");
                        flatten(paths, GLYPH_GRID)
                    })
                    .collect()
            });
            &all[g as usize]
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    mark: Mark,
    size: u32,
    color: Color32,
    /// Eighths of a turn clockwise (the spinner's steps).
    turn: u8,
}

#[derive(Clone, Default)]
struct Cache {
    shapes: HashMap<Key, Arc<[Shape]>>,
    built: u64,
}

/// Past this many shapes the cache starts again (a theme change leaves old colours behind).
const CACHE_MAX: usize = 2048;

fn cache_id() -> Id {
    Id::unique("low-icon-shapes")
}

/// The shapes of a mark at a size, colour and turn, with their origin at (0, 0).
fn build(key: Key) -> Arc<[Shape]> {
    let flat = flat(key.mark);
    let size = f32::from_bits(key.size);
    let scale = size / flat.grid;
    let mid = flat.grid / 2.0;
    let (sin, cos) = (f32::from(key.turn) * std::f32::consts::FRAC_PI_4).sin_cos();
    let place = |p: &Pos2| {
        let (x, y) = (p.x - mid, p.y - mid);
        pos2(
            (x * cos - y * sin + mid) * scale,
            (x * sin + y * cos + mid) * scale,
        )
    };
    let stroke = PathStroke::new(Tokens::get().stroke.icon * scale, key.color);
    let mut shapes: Vec<Shape> = Vec::with_capacity(flat.fills.len() + flat.strokes.len());
    for pts in &flat.fills {
        let pts = pts.iter().map(place).collect();
        shapes.push(PathShape::convex_polygon(pts, key.color, Stroke::NONE).into());
    }
    for (pts, closed) in &flat.strokes {
        let pts = pts.iter().map(place).collect();
        let path = if *closed {
            PathShape::closed_line(pts, stroke.clone())
        } else {
            PathShape::line(pts, stroke.clone())
        };
        shapes.push(path.into());
    }
    shapes.into()
}

fn shapes(ctx: &Context, key: Key) -> Arc<[Shape]> {
    ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<Cache>(cache_id());
        if let Some(s) = cache.shapes.get(&key) {
            return s.clone();
        }
        if cache.shapes.len() >= CACHE_MAX {
            cache.shapes.clear();
        }
        let s = build(key);
        cache.built += 1;
        cache.shapes.insert(key, s.clone());
        s
    })
}

/// How many shapes this context has built (each size, colour and turn of a mark once).
pub fn shapes_built(ctx: &Context) -> u64 {
    ctx.data(|d| d.get_temp::<Cache>(cache_id()).map_or(0, |c| c.built))
}

/// Draw a mark of `size` points centred on `center`, turned by `turn` eighths of a turn.
pub fn paint_turned(
    painter: &Painter,
    mark: impl Into<Mark>,
    center: Pos2,
    size: f32,
    color: Color32,
    turn: u8,
) {
    let key = Key {
        mark: mark.into(),
        size: size.to_bits(),
        color,
        turn: turn % 8,
    };
    let ppp = painter.pixels_per_point();
    let origin = center - Vec2::splat(size / 2.0);
    let snap = |v: f32| (v * ppp).round() / ppp;
    let offset = Vec2::new(snap(origin.x), snap(origin.y));
    let shapes = shapes(painter.ctx(), key);
    painter.extend(shapes.iter().map(|s| {
        let mut s = s.clone();
        s.translate(offset);
        s
    }));
}

/// Draw a mark of `size` points centred on `center`.
pub fn paint(painter: &Painter, mark: impl Into<Mark>, center: Pos2, size: f32, color: Color32) {
    paint_turned(painter, mark, center, size, color, 0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_of_the_token_file_has_a_name() {
        let t = Tokens::get();
        let icons: Vec<&str> = Icon::ALL.iter().map(|i| i.name()).collect();
        let mut sorted = icons.clone();
        sorted.sort_unstable();
        assert_eq!(
            sorted,
            t.icons.keys().map(String::as_str).collect::<Vec<_>>()
        );
        let mut glyphs: Vec<&str> = Glyph::ALL.iter().map(|g| g.name()).collect();
        glyphs.sort_unstable();
        assert_eq!(
            glyphs,
            t.glyphs.keys().map(String::as_str).collect::<Vec<_>>()
        );
        assert_eq!(Icon::from_name("eye_off"), Some(Icon::EyeOff));
        assert_eq!(Glyph::from_name("ring_dot"), Some(Glyph::RingDot));
        for (state, style) in t.status.entries() {
            if let Some(g) = &style.glyph {
                assert!(Glyph::from_name(g).is_some(), "{state}: {g}");
            }
        }
    }

    #[test]
    fn curves_flatten_inside_the_grid() {
        for icon in Icon::ALL {
            let f = flat(icon.into());
            assert!(!f.strokes.is_empty() || !f.fills.is_empty(), "{icon:?}");
            for p in f
                .strokes
                .iter()
                .flat_map(|s| &s.0)
                .chain(f.fills.iter().flatten())
            {
                assert!((0.0..=ICON_GRID).contains(&p.x) && (0.0..=ICON_GRID).contains(&p.y));
            }
        }
        // A circle of radius 4.25 flattens to many points, all on the circle.
        let ring = flat(Glyph::TodoPending.into());
        let pts = &ring.strokes[0].0;
        assert!(pts.len() > 12 && ring.strokes[0].1, "{}", pts.len());
        for p in pts {
            let r = p.distance(pos2(6.0, 6.0));
            assert!((r - 4.25).abs() < 0.15, "{r}");
        }
    }

    #[test]
    fn a_turn_rotates_about_the_centre() {
        let key = |turn| Key {
            mark: Glyph::Dash.into(),
            size: 12f32.to_bits(),
            color: Color32::WHITE,
            turn,
        };
        let line = |s: &Shape| match s {
            Shape::Path(p) => p.points.clone(),
            _ => panic!("a path"),
        };
        let flat = line(&build(key(0))[0]);
        let upright = line(&build(key(2))[0]);
        assert!((flat[0].y - 6.0).abs() < 1e-4 && (upright[0].x - 6.0).abs() < 1e-4);
    }
}
