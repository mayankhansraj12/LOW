//! A stand-in icon until the owner chooses a real one: a dark rounded square with a
//! bold "L" and a low bar beside it, drawn in code so no image file is committed.
//! Drop a 1024 x 1024 PNG at `apps/macos/Support/AppIcon.png` (or pass `--png`, or set
//! `LOW_ICON_PNG`) and every package uses that instead.

/// Top and bottom of the background gradient.
const TOP: [f32; 3] = [43.0, 58.0, 85.0];
const BOTTOM: [f32; 3] = [20.0, 27.0, 43.0];
/// The mark.
const MARK: [f32; 3] = [242.0, 193.0, 78.0];

/// The square's margin and corner radius, as fractions of the side.
const MARGIN: f32 = 100.0 / 1024.0;
const RADIUS: f32 = 185.0 / 1024.0;

/// The mark's rectangles `(left, top, right, bottom)` as fractions of the side: the L's
/// stem and foot, and the low bar.
const RECTS: [(f32, f32, f32, f32); 3] = [
    (
        300.0 / 1024.0,
        250.0 / 1024.0,
        430.0 / 1024.0,
        770.0 / 1024.0,
    ),
    (
        300.0 / 1024.0,
        650.0 / 1024.0,
        620.0 / 1024.0,
        770.0 / 1024.0,
    ),
    (
        660.0 / 1024.0,
        650.0 / 1024.0,
        760.0 / 1024.0,
        770.0 / 1024.0,
    ),
];

/// The placeholder as `size` x `size` RGBA pixels.
pub fn draw(size: u32) -> Vec<u8> {
    let side = size as f32;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let shape = coverage_rounded(px, py, side);
            let t = py / side;
            let mut rgb = [0f32; 3];
            for c in 0..3 {
                rgb[c] = TOP[c] + (BOTTOM[c] - TOP[c]) * t;
            }
            let mark = RECTS
                .iter()
                .map(|r| coverage_rect(px, py, side, *r))
                .fold(0f32, f32::max);
            for c in 0..3 {
                rgb[c] += (MARK[c] - rgb[c]) * mark;
            }
            out.extend_from_slice(&[
                rgb[0].round() as u8,
                rgb[1].round() as u8,
                rgb[2].round() as u8,
                (shape * 255.0).round() as u8,
            ]);
        }
    }
    out
}

/// How much of the pixel centred at `(px, py)` the rounded square covers: 1 inside, 0
/// outside, and in between over the one-pixel edge, so the corners are smooth.
fn coverage_rounded(px: f32, py: f32, side: f32) -> f32 {
    let half = side * (0.5 - MARGIN);
    let radius = side * RADIUS;
    let (cx, cy) = (side / 2.0, side / 2.0);
    let qx = (px - cx).abs() - (half - radius);
    let qy = (py - cy).abs() - (half - radius);
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let distance = outside + qx.max(qy).min(0.0) - radius;
    (0.5 - distance).clamp(0.0, 1.0)
}

fn coverage_rect(px: f32, py: f32, side: f32, (l, t, r, b): (f32, f32, f32, f32)) -> f32 {
    let along = |p: f32, lo: f32, hi: f32| (p + 0.5 - lo).min(hi - (p - 0.5)).clamp(0.0, 1.0);
    along(px, l * side, r * side) * along(py, t * side, b * side)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    }

    #[test]
    fn a_rounded_square_with_the_mark_on_a_transparent_ground() {
        let size = 1024;
        let img = draw(size);
        assert_eq!(img.len(), (size * size * 4) as usize);
        // Corners and margins are transparent; the rounded corner cuts the square's corner.
        assert_eq!(at(&img, size, 0, 0)[3], 0);
        assert_eq!(at(&img, size, 1023, 1023)[3], 0);
        assert_eq!(at(&img, size, 110, 110)[3], 0, "outside the rounded corner");
        assert_eq!(at(&img, size, 512, 110)[3], 255, "inside the top edge");
        // The background, and the mark in its colour.
        let ground = at(&img, size, 200, 512);
        assert_eq!(ground[3], 255);
        assert!(ground[2] > ground[0], "a blue-grey ground: {ground:?}");
        assert_eq!(at(&img, size, 360, 500), [242, 193, 78, 255], "the stem");
        assert_eq!(at(&img, size, 700, 700), [242, 193, 78, 255], "the bar");
        assert_ne!(
            at(&img, size, 640, 700),
            [242, 193, 78, 255],
            "a gap before it"
        );
    }

    #[test]
    fn the_edge_is_smooth_and_the_drawing_repeats_exactly() {
        let size = 1024;
        let img = draw(size);
        let partial = (0..1024)
            .map(|x| at(&img, size, x, 150)[3])
            .filter(|a| *a > 0 && *a < 255)
            .count();
        assert!(partial >= 2, "anti-aliased corners");
        assert_eq!(img, draw(size), "deterministic");
    }
}
