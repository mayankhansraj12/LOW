//! Drawings in block characters for the model manager and Usage (plan-tui-settings 3.15,
//! 3.16): a sparkline, a bar of one share, a bar of parts, and the chart's columns. Each has
//! an ASCII form for `LOW_ASCII`, and each fills exactly the cells it is given.
//!
//! The chart: `usage::bars` gives whole-number rectangles for a width and a height; the
//! terminal asks for its width in cells and its height in eighths of a row, and draws each
//! column with `█` and one of `▁▂▃▄▅▆▇` on top. A bar is `clamp(round(slot × 0.6), 1, 6)`
//! cells wide.

// The screen calls these through the hooks TUI-CORE adds (models::open, key, hints,
// busy, tick); until then some are unused.
#![allow(dead_code)]

/// The eighths of a cell, from one eighth to a full cell.
const EIGHTHS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
const EIGHTHS_ASCII: [&str; 8] = [".", ".", ":", ":", "=", "=", "#", "#"];

/// The fills of a bar's parts or a stack's series, in order, then "Other" (`:`). A fill is
/// a different character, so no series is told by colour alone.
pub(crate) const FILLS: [&str; 5] = ["█", "▓", "▒", "░", "▞"];
pub(crate) const FILLS_ASCII: [&str; 5] = ["#", "=", "+", ".", "%"];
/// The fill of "Other" in a stack.
pub(crate) const OTHER: &str = ":";

/// The fill of part `i` (`i` past the five: "Other").
pub(crate) fn fill(i: usize, ascii: bool) -> &'static str {
    let set = if ascii { &FILLS_ASCII } else { &FILLS };
    set.get(i).copied().unwrap_or(OTHER)
}

/// The last `width` values as `▁▂▃▄▅▆▇█`, scaled to the largest; fewer values leave the
/// start blank. A value of 0 is a blank.
pub(crate) fn spark(values: &[f64], width: usize, ascii: bool) -> String {
    let set = if ascii { &EIGHTHS_ASCII } else { &EIGHTHS };
    let tail = &values[values.len().saturating_sub(width)..];
    let max = tail.iter().copied().fold(0.0_f64, f64::max);
    let mut out = " ".repeat(width - tail.len());
    for v in tail {
        if max <= 0.0 || *v <= 0.0 || !v.is_finite() {
            out.push(' ');
        } else {
            let i = ((v / max) * 8.0).ceil().clamp(1.0, 8.0) as usize - 1;
            out.push_str(set[i]);
        }
    }
    out
}

/// A bar `width` cells wide, `share` (0 to 1) of it full: `████░░░░`.
pub(crate) fn hbar(share: f64, width: usize, ascii: bool) -> String {
    let share = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let full = ((share * width as f64).round() as usize).min(width);
    let (a, b) = if ascii { ("#", ".") } else { ("█", "░") };
    format!("{}{}", a.repeat(full), b.repeat(width - full))
}

/// The cells each part takes of `width`, by the largest remainder, so they add up to
/// `width` exactly. `total` is the whole the parts are shares of (what is not a part is
/// left to the last cell group, which the caller draws as free).
pub(crate) fn shares(parts: &[u64], total: u64, width: usize) -> Vec<usize> {
    let total = total.max(parts.iter().sum::<u64>()).max(1);
    let exact: Vec<f64> = parts
        .iter()
        .map(|p| *p as f64 / total as f64 * width as f64)
        .collect();
    let mut cells: Vec<usize> = exact.iter().map(|e| e.floor() as usize).collect();
    let want = (parts.iter().sum::<u64>() as f64 / total as f64 * width as f64).round() as usize;
    let mut order: Vec<usize> = (0..parts.len()).collect();
    order.sort_by(|a, b| {
        (exact[*b] - exact[*b].floor()).total_cmp(&(exact[*a] - exact[*a].floor()))
    });
    let mut given: usize = cells.iter().sum();
    for i in order {
        if given >= want.min(width) {
            break;
        }
        if exact[i] > 0.0 {
            cells[i] += 1;
            given += 1;
        }
    }
    // A part that is there shows, at least one cell, when there is room.
    for i in 0..parts.len() {
        if parts[i] > 0 && cells[i] == 0 && cells.iter().sum::<usize>() < width {
            cells[i] = 1;
        }
    }
    cells
}

/// A bar of parts `width` cells wide: each part in its own fill (`█ ▓ ▒`), the rest of
/// `total` in `free` (`░`).
pub(crate) fn split(parts: &[u64], total: u64, width: usize, ascii: bool) -> String {
    let cells = shares(parts, total, width);
    let mut out = String::new();
    let mut used = 0;
    for (i, n) in cells.iter().enumerate() {
        let n = (*n).min(width - used);
        out.push_str(&fill(i, ascii).repeat(n));
        used += n;
    }
    out.push_str(&fill(3, ascii).repeat(width - used));
    out
}

/// A column's cells, bottom up, for a height in eighths of a row: whole rows of `█`, then
/// one of `▁▂▃▄▅▆▇` on top.
pub(crate) fn column(eighths: u32, rows: usize, ascii: bool) -> Vec<&'static str> {
    let set = if ascii { &EIGHTHS_ASCII } else { &EIGHTHS };
    let mut out = Vec::with_capacity(rows);
    let mut left = eighths as usize;
    for _ in 0..rows {
        if left >= 8 {
            out.push(set[7]);
            left -= 8;
        } else if left > 0 {
            out.push(set[left - 1]);
            left = 0;
        } else {
            out.push(" ");
        }
    }
    out
}

/// A bar's width in cells for a slot of `slot` cells: `clamp(round(slot × 0.6), 1, 6)`.
pub(crate) fn bar_cells(slot: f64) -> usize {
    ((slot * f64::from(low_view::usage::BAR_SHARE)).round() as usize).clamp(1, 6)
}

/// The cells of a chart `cols` wide and `rows` high for bars of these heights (any unit,
/// none below 0): a line a row, top first. Each bar sits in the middle of its slot.
pub(crate) fn cells(bars: &[f64], cols: usize, rows: usize, ascii: bool) -> Vec<String> {
    let mut grid = vec![vec![" "; cols]; rows];
    if bars.is_empty() || cols == 0 || rows == 0 {
        return grid.into_iter().map(|r| r.concat()).collect();
    }
    let max = bars.iter().copied().fold(0.0_f64, f64::max);
    let slot = cols as f64 / bars.len() as f64;
    let w = bar_cells(slot).min(cols);
    for (i, v) in bars.iter().enumerate() {
        let start = (i as f64 * slot + (slot - w as f64) / 2.0).floor().max(0.0) as usize;
        let eighths = if max > 0.0 && *v > 0.0 {
            ((v / max) * (rows * 8) as f64).round().max(1.0) as u32
        } else {
            0
        };
        let col = column(eighths, rows, ascii);
        let end = (start + w).min(cols);
        for (r, c) in col.iter().enumerate() {
            for cell in &mut grid[rows - 1 - r][start.min(end)..end] {
                *cell = c;
            }
        }
    }
    grid.into_iter().map(|r| r.concat()).collect()
}

/// The glyphs of a state line in ASCII, for `LOW_ASCII`.
pub(crate) fn ascii(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '●' => "*".to_string(),
            '○' => "o".to_string(),
            '◌' => "~".to_string(),
            '✗' => "x".to_string(),
            '✓' => "v".to_string(),
            '◆' => "!".to_string(),
            '▸' => ">".to_string(),
            '▾' => "v".to_string(),
            '◷' => "~".to_string(),
            '‹' => "<".to_string(),
            '█' => "#".to_string(),
            '▓' => "=".to_string(),
            '▒' => "+".to_string(),
            '░' => ".".to_string(),
            '▞' => "%".to_string(),
            '…' => "...".to_string(),
            '—' => "-".to_string(),
            '·' => ".".to_string(),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use unicode_width::UnicodeWidthStr;

    #[test]
    fn a_split_bar_fills_its_width_and_shows_every_part() {
        for width in [10, 37, 60] {
            let bar = split(&[5530, 2150, 410], 10854, width, false);
            assert_eq!(bar.width(), width);
            for f in ["█", "▓", "▒", "░"] {
                assert!(bar.contains(f), "{bar}");
            }
            assert_eq!(split(&[5530, 2150, 410], 10854, width, true).len(), width);
        }
        // Past the budget: no free cells, still the width.
        assert_eq!(split(&[9000, 4000, 900], 10854, 20, false).width(), 20);
    }

    #[test]
    fn a_sparkline_scales_to_its_largest_value() {
        assert_eq!(spark(&[1.0, 2.0, 4.0, 8.0], 4, false), "▁▂▄█");
        assert_eq!(spark(&[8.0], 3, false), "  █");
        assert_eq!(spark(&[1.0, 8.0], 2, true), ".#");
    }

    #[test]
    fn a_column_is_whole_rows_then_an_eighth() {
        assert_eq!(column(19, 4, false), ["█", "█", "▃", " "]);
        assert_eq!(column(0, 2, false), [" ", " "]);
    }

    #[test]
    fn the_chart_fits_its_cells_at_every_count_of_bars() {
        for n in [7usize, 30, 92, 400] {
            let bars: Vec<f64> = (0..n).map(|i| (i % 9) as f64).collect();
            for (cols, rows) in [(60, 4), (100, 6), (20, 4)] {
                let c = cells(&bars, cols, rows, false);
                assert_eq!(c.len(), rows);
                assert!(c.iter().all(|r| r.width() == cols), "{n} bars at {cols}");
            }
        }
        assert_eq!(bar_cells(10.0), 6);
        assert_eq!(bar_cells(0.4), 1);
    }
}
