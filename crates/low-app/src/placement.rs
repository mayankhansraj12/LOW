//! Where the window opens: whole, on the screen, and in its middle.
//!
//! The window asks for its saved or default size, and eframe opens it centred on the
//! primary monitor (`NativeOptions::centered`). A size larger than the screen (a laptop
//! at 150 % scaling has about 1,280 × 720 points) or a position that runs off the screen's
//! right or bottom edge (Windows' default cascade) is put right on the first frames, once
//! the monitor's size is known: at most [`MAX_SHARE`] of the screen, centred.

use egui::{Pos2, Rect, Vec2, pos2, vec2};

/// The most of the screen's width and height the window takes when it has to shrink; the
/// rest leaves room for the taskbar or the Dock.
pub const MAX_SHARE: f32 = 0.9;

/// What to do with the window, or `None` when it is fine where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The inner size to set, when the window has to shrink.
    pub size: Option<Vec2>,
    /// Where its outer top-left corner goes.
    pub position: Pos2,
}

/// The placement for a window whose outer rectangle is `outer` and inner size `inner`, on
/// a monitor of `monitor` points whose top-left corner is at the origin (the primary
/// monitor, where eframe opens it). A window on another monitor (its corner outside this
/// one) is left alone.
pub fn place(outer: Rect, inner: Vec2, monitor: Vec2) -> Option<Placement> {
    if monitor.x <= 0.0 || monitor.y <= 0.0 {
        return None;
    }
    let on_this_monitor = (0.0..monitor.x).contains(&outer.min.x.max(0.0))
        && (0.0..monitor.y).contains(&outer.min.y.max(0.0))
        && outer.min.x > -outer.width()
        && outer.min.y > -outer.height();
    if !on_this_monitor {
        return None;
    }
    let frame = outer.size() - inner;
    let max = monitor * MAX_SHARE - frame;
    let too_big = inner.x > max.x || inner.y > max.y;
    let size = too_big.then(|| vec2(inner.x.min(max.x), inner.y.min(max.y)));
    let outer_size = size.unwrap_or(inner) + frame;
    let inside = outer.min.x >= 0.0
        && outer.min.y >= 0.0
        && outer.min.x + outer_size.x <= monitor.x
        && outer.min.y + outer_size.y <= monitor.y;
    if !too_big && inside {
        return None;
    }
    let position = pos2(
        ((monitor.x - outer_size.x) / 2.0).max(0.0).round(),
        ((monitor.y - outer_size.y) / 2.0).max(0.0).round(),
    );
    Some(Placement { size, position })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(pos2(x, y), vec2(w, h))
    }

    #[test]
    fn a_window_that_fits_stays_where_it_is() {
        let monitor = vec2(1920.0, 1080.0);
        assert_eq!(
            place(
                rect(400.0, 160.0, 1120.0, 790.0),
                vec2(1120.0, 760.0),
                monitor
            ),
            None
        );
    }

    #[test]
    fn a_window_off_the_bottom_right_is_centred() {
        // Windows' cascade: the corner at 1,000 × 500 on a 1,920 × 1,080 screen.
        let monitor = vec2(1920.0, 1080.0);
        let p = place(
            rect(1000.0, 500.0, 1120.0, 790.0),
            vec2(1120.0, 760.0),
            monitor,
        )
        .unwrap();
        assert_eq!(p.size, None);
        assert_eq!(p.position, pos2(400.0, 145.0));
    }

    #[test]
    fn a_window_larger_than_the_screen_shrinks_and_is_centred() {
        // 1,366 × 768 at 150 %: 911 × 512 points.
        let monitor = vec2(911.0, 512.0);
        let p = place(rect(0.0, 0.0, 911.0, 512.0), vec2(911.0, 482.0), monitor).unwrap();
        let size = p.size.unwrap();
        assert!(
            (size.x - 819.9).abs() < 0.1 && (size.y - 430.8).abs() < 0.1,
            "{size:?}"
        );
        let outer = size + vec2(0.0, 30.0);
        assert_eq!(
            p.position,
            pos2(
                ((911.0 - outer.x) / 2.0).round(),
                ((512.0 - outer.y) / 2.0).round()
            )
        );
    }

    #[test]
    fn a_window_on_another_monitor_is_left_alone() {
        let monitor = vec2(1920.0, 1080.0);
        assert_eq!(
            place(
                rect(2400.0, 100.0, 1120.0, 790.0),
                vec2(1120.0, 760.0),
                monitor
            ),
            None
        );
        assert_eq!(
            place(
                rect(-1800.0, 100.0, 1120.0, 790.0),
                vec2(1120.0, 760.0),
                monitor
            ),
            None
        );
        assert_eq!(
            place(rect(0.0, 0.0, 10.0, 10.0), vec2(10.0, 10.0), Vec2::ZERO),
            None
        );
    }
}
