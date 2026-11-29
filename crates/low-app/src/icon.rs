//! The window's icon: the app icon `cargo xtask icon` draws (`xtask/src/brandicon.rs`),
//! drawn here the same way from LOW's mark (`low_view::brand::MARK`) so the window has it
//! without `dist/` or an image file: the mark in paper on an ink tile. The installed
//! packages carry the icon files themselves, and on Linux the desktop finds them by the
//! app id (`low`).

use low_view::brand::{MARK, Shape};

/// The size the window's icon is drawn at, in pixels.
pub const SIZE: u32 = 256;

/// Top and bottom of the tile's gradient.
const TOP: [f32; 3] = [28.0, 28.0, 40.0];
const BOTTOM: [f32; 3] = [17.0, 17.0, 24.0];
/// The mark.
const PAPER: [u8; 3] = [0xf5, 0xf5, 0xfa];

/// The tile's margin and corner radius, as fractions of the side.
const MARGIN: f32 = 100.0 / 1024.0;
const RADIUS: f32 = 185.0 / 1024.0;
/// The mark's width as a fraction of the tile's, and how far it is raised, as a fraction
/// of the side.
const MARK_WIDTH: f32 = 0.56;
const RAISE: f32 = 0.01;

/// The icon as `size` x `size` RGBA pixels.
pub fn draw(size: u32) -> Vec<u8> {
    let side = size as f32;
    let shape = MARK.shape();
    // The mark's unit to pixels: its width is 56 % of the tile, its box centred and raised.
    let scale = side * (1.0 - 2.0 * MARGIN) * MARK_WIDTH / MARK.mark.width;
    let (ox, oy) = (
        side / 2.0 - scale * MARK.mark.width / 2.0,
        side * (0.5 - RAISE) - scale * MARK.mark.height / 2.0,
    );
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let tile = coverage_rounded(px, py, side);
            let t = py / side;
            let ink = coverage_mark(&shape, (px - ox) / scale, (py - oy) / scale, scale);
            let mut rgb = [0f32; 3];
            for c in 0..3 {
                let ground = TOP[c] + (BOTTOM[c] - TOP[c]) * t;
                rgb[c] = ground + (f32::from(PAPER[c]) - ground) * ink;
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

/// The window's icon for eframe.
pub fn icon_data() -> egui::IconData {
    egui::IconData {
        rgba: draw(SIZE),
        width: SIZE,
        height: SIZE,
    }
}

/// How much of the pixel centred at `(x, y)` (in the mark's unit) the mark covers, from
/// its signed distance over one pixel of `scale` units.
fn coverage_mark(shape: &Shape, x: f32, y: f32, scale: f32) -> f32 {
    (0.5 - shape.distance(x, y) * scale).clamp(0.0, 1.0)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        rgba[i..i + 4].try_into().unwrap()
    }

    /// The same picture as `cargo xtask icon`'s, at the window's size.
    #[test]
    fn the_window_icon_is_the_mark_on_an_ink_tile() {
        let icon = icon_data();
        assert_eq!((icon.width, icon.height), (SIZE, SIZE));
        let img = icon.rgba;
        assert_eq!(img.len(), (SIZE * SIZE * 4) as usize);
        assert_eq!(at(&img, SIZE, 0, 0)[3], 0, "a transparent corner");
        assert_eq!(at(&img, SIZE, 128, 28)[3], 255, "inside the top edge");
        let ground = at(&img, SIZE, 50, 128);
        assert_eq!(ground[3], 255);
        assert!(ground[2] > ground[0] && ground[2] < 0x30, "ink: {ground:?}");
        // The mark is 115 px wide: the bars in paper, the hole and the gap in ink.
        let paper = [PAPER[0], PAPER[1], PAPER[2], 255];
        let s = 256.0 * (1.0 - 2.0 * MARGIN) * MARK_WIDTH;
        let (left, top) = (128.0 - s / 2.0, 128.0 - 2.56 - s * MARK.mark.height / 2.0);
        let px = |x: f32, y: f32| at(&img, SIZE, (left + s * x) as u32, (top + s * y) as u32);
        assert_eq!(px(0.3, 0.09), paper, "the upper bar");
        assert_eq!(px(0.3, 0.33), paper, "the lower bar");
        assert_ne!(px(0.3, 0.2075), paper, "the gap");
        let hole = px(MARK.hole.cx, MARK.hole.cy);
        assert!(hole[0] < 0x30, "the hole: {hole:?}");
        assert_eq!(img, draw(SIZE), "deterministic");
    }
}
