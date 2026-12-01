//! Usage's chart as cells (plan-tui-settings 3.16): lane TUI-USAGE. A bar is
//! `clamp(round(slot × 0.6), 1, 6)` cells wide; a column is `█` rows and one of `▁▂▃▄▅▆▇`
//! on top.

#![allow(dead_code)]

/// The cells of a chart `cols` wide and `rows` high for bars of these heights (any unit):
/// a line a row, top first.
pub(crate) fn cells(bars: &[f64], cols: usize, rows: usize, ascii: bool) -> Vec<String> {
    let _ = (bars, ascii);
    vec![" ".repeat(cols); rows]
}
