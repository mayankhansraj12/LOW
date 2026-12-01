//! The model manager (plan-tui-settings 3.15): lane TUI-MODELS. Not built yet.

use super::{Chrome, Screen};
use crate::style::Palette;
use low_view::words;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

pub(crate) fn draw(_s: &mut Screen, f: &mut Frame, area: Rect, pal: &Palette, _chrome: &Chrome) {
    f.render_widget(
        Paragraph::new(format!(" {}", words::NOT_BUILT)).style(pal.muted()),
        Rect::new(area.x, area.y, area.width, 1.min(area.height)),
    );
}
