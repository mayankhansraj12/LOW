//! The terminal view's grid (ui-spec.md 6.2): how many cells fit in the chat area.
//!
//! The grid sits 8 in from each side of the area. Columns and rows are what fits:
//! `floor((width − 16) / cell width)` by `floor((height − 16) / cell height)`. Below 20 x 5
//! cells the area shows "Make the window larger for the terminal view" instead.

use crate::tokens::Tokens;

/// The fewest columns the terminal view is shown with.
pub const MIN_COLS: u16 = 20;
/// The fewest rows the terminal view is shown with.
pub const MIN_ROWS: u16 = 5;
/// A bound for areas that are not bounded (inside a scroll area, say): room for a 4K screen
/// at a small text size. Not a value of the specification.
pub const MAX_COLS: u16 = 1000;
/// See [`MAX_COLS`].
pub const MAX_ROWS: u16 = 500;

/// The grid's size in cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
}

impl GridSize {
    /// Whether the terminal view is shown at this size (at least 20 x 5 cells).
    pub fn fits(self) -> bool {
        self.cols >= MIN_COLS && self.rows >= MIN_ROWS
    }
}

/// The space between the area's edges and the grid, on each side: 8.
pub fn pad() -> f32 {
    Tokens::get().space.sp8
}

/// The cells that fit in an area of `width` by `height` with cells of `cell_width` by
/// `cell_height` (all in points), 8 in from each side.
pub fn grid_size(width: f32, height: f32, cell_width: f32, cell_height: f32) -> GridSize {
    let fit = |room: f32, cell: f32, max: u16| -> u16 {
        if cell.is_nan() || cell <= 0.0 || !room.is_finite() {
            return 0;
        }
        let n = ((room - 2.0 * pad()) / cell).floor();
        if n > 0.0 {
            n.min(f32::from(max)) as u16
        } else {
            0
        }
    };
    GridSize {
        cols: fit(width, cell_width, MAX_COLS),
        rows: fit(height, cell_height, MAX_ROWS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_is_what_fits_8_in_from_each_side() {
        // (area width, height, cell width, height) -> (columns, rows, shown)
        type Row = ((f32, f32, f32, f32), (u16, u16, bool));
        let rows: &[Row] = &[
            // The mockup: 13 pt mono at 7.8 wide, 16 high; 100 x 54.
            ((796.0, 880.0, 7.8, 16.0), (100, 54, true)),
            // A point less on each side loses a column and a row.
            ((795.0, 879.0, 7.8, 16.0), (99, 53, true)),
            // Exactly the padding and one cell.
            ((24.0, 32.0, 8.0, 16.0), (1, 1, false)),
            // Just under one cell.
            ((23.9, 31.9, 8.0, 16.0), (0, 0, false)),
            // Smaller than the padding.
            ((10.0, 10.0, 8.0, 16.0), (0, 0, false)),
            ((0.0, 0.0, 8.0, 16.0), (0, 0, false)),
            ((-50.0, -50.0, 8.0, 16.0), (0, 0, false)),
            // 20 x 5 is the smallest shown; 19 or 4 is too small.
            ((176.0, 96.0, 8.0, 16.0), (20, 5, true)),
            ((175.9, 96.0, 8.0, 16.0), (19, 5, false)),
            ((176.0, 95.9, 8.0, 16.0), (20, 4, false)),
            // A larger text size: 16.25 pt (125 %) cells at 9.75 by 20.
            ((1000.0, 700.0, 9.75, 20.0), (100, 34, true)),
            // The view of the existing tests: 900 x 560 at 8 by 16.
            ((900.0, 560.0, 8.0, 16.0), (110, 34, true)),
            // Bounded when the area is not.
            ((1.0e7, 1.0e7, 8.0, 16.0), (MAX_COLS, MAX_ROWS, true)),
            ((f32::INFINITY, 400.0, 8.0, 16.0), (0, 24, false)),
            // A cell that could not be measured.
            ((800.0, 600.0, 0.0, 16.0), (0, 36, false)),
            ((800.0, 600.0, 8.0, f32::NAN), (98, 0, false)),
        ];
        for &((w, h, cw, ch), (cols, rows, shown)) in rows {
            let g = grid_size(w, h, cw, ch);
            assert_eq!(
                (g.cols, g.rows, g.fits()),
                (cols, rows, shown),
                "{w} x {h} with cells {cw} x {ch}"
            );
        }
    }

    #[test]
    fn the_padding_is_the_space_token() {
        assert_eq!(pad(), 8.0);
    }
}
