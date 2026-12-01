//! Small drawings in block characters (plan-tui-settings 2.9, 3.2, 3.15): a bar, a bar of
//! parts, a sparkline, a model's load stages, the theme preview. Signatures for the lanes
//! (TUI-CORE, TUI-MODELS); the bar is built.

#![allow(dead_code)]

use super::shell::g;

/// A bar `width` cells wide, `fill` of it (0 to 1) full: `██████░░░░`.
pub(crate) fn bar(fill: f32, width: usize, ascii: bool) -> String {
    let full = ((fill.clamp(0.0, 1.0) * width as f32).round() as usize).min(width);
    format!(
        "{}{}",
        g(ascii, "█", "#").repeat(full),
        g(ascii, "░", ".").repeat(width - full)
    )
}

/// A bar of parts, each a fill of its own (`█ ▓ ▒ ░`), the cells adding up to `width`.
pub(crate) fn split_bar(parts: &[f32], width: usize, ascii: bool) -> String {
    let _ = (parts, ascii);
    " ".repeat(width)
}

/// The last values as `▁▂▃▄▅▆▇█`, `width` cells.
pub(crate) fn sparkline(values: &[f64], width: usize, ascii: bool) -> String {
    let _ = (values, ascii);
    " ".repeat(width)
}

/// A model's four load stages: "[ Start ████│ Read ████│ Load ██░░░░│ Warm ░░░░ ]".
pub(crate) fn stages(done: &[f32; 4], width: usize, ascii: bool) -> String {
    let _ = (done, ascii);
    " ".repeat(width)
}
