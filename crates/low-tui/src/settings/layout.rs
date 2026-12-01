//! The breakpoints of plan-tui-settings 2.3 and the parts' rectangles. They are numbers of
//! cells, not design tokens (`tokens.toml` is in points, for the apps).

use ratatui::layout::Rect;

/// The sections' column at 100 columns and more.
pub const NAV_WIDE: u16 = 24;
/// The sections' column from 72 to 99.
pub const NAV: u16 = 20;
/// The inspector's column.
pub const INSPECTOR: u16 = 36;
/// From this width: sections, rows and the inspector.
pub const THREE_PARTS: u16 = 100;
/// From this width: sections and rows, with a two-line foot.
pub const TWO_PARTS: u16 = 72;
/// The smallest screen the area draws on.
pub const MIN: (u16, u16) = (40, 10);

/// How many parts the body has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Parts {
    Three,
    Two,
    One,
}

/// Where everything goes on a screen of `area`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub parts: Parts,
    pub header: Rect,
    /// The rule under the header.
    pub top_rule: Rect,
    pub nav: Rect,
    pub rows: Rect,
    pub inspector: Rect,
    pub bottom_rule: Rect,
    /// The status line (three parts), or the help and facts lines (two parts and one).
    pub foot: Rect,
    pub hints: Rect,
}

/// Too small for the area: the two lines that say so instead.
pub fn too_small(area: Rect) -> bool {
    area.width < MIN.0 || area.height < MIN.1
}

/// The parts of `area`. `screen` (the model manager, Usage) is full width.
pub fn frame(area: Rect, screen: bool) -> Frame {
    let parts = if area.width >= THREE_PARTS {
        Parts::Three
    } else if area.width >= TWO_PARTS {
        Parts::Two
    } else {
        Parts::One
    };
    // The foot: one status line with an inspector; two lines without one, one line under
    // 16 rows.
    let foot_rows = match parts {
        Parts::Three => 1,
        _ if area.height < 16 => 1,
        _ => 2,
    };
    let row = |y: u16, h: u16| Rect::new(area.x, area.y + y, area.width, h);
    let body_h = area.height.saturating_sub(3 + foot_rows + 1);
    let header = row(0, 1);
    let top_rule = row(1, 1);
    let body = row(2, body_h);
    let bottom_rule = row(2 + body_h, 1);
    let foot = row(3 + body_h, foot_rows);
    let hints = row(3 + body_h + foot_rows, 1);
    let empty = Rect::new(body.x, body.y, 0, body.height);
    let (nav, rows, inspector) = match (parts, screen) {
        (_, true) | (Parts::One, _) => (empty, body, empty),
        (Parts::Two, false) => {
            let nav = Rect::new(body.x, body.y, NAV, body.height);
            let rows = Rect::new(body.x + NAV + 1, body.y, body.width - NAV - 1, body.height);
            (nav, rows, empty)
        }
        (Parts::Three, false) => {
            let nav = Rect::new(body.x, body.y, NAV_WIDE, body.height);
            let rows_w = body.width - NAV_WIDE - INSPECTOR - 2;
            let rows = Rect::new(body.x + NAV_WIDE + 1, body.y, rows_w, body.height);
            let inspector = Rect::new(
                body.x + NAV_WIDE + rows_w + 2,
                body.y,
                INSPECTOR,
                body.height,
            );
            (nav, rows, inspector)
        }
    };
    Frame {
        parts,
        header,
        top_rule,
        nav,
        rows,
        inspector,
        bottom_rule,
        foot,
        hints,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_fill_the_screen_at_each_breakpoint() {
        let f = frame(Rect::new(0, 0, 120, 40), false);
        assert_eq!(f.parts, Parts::Three);
        assert_eq!((f.nav.width, f.rows.width, f.inspector.width), (24, 58, 36));
        assert_eq!((f.rows.height, f.hints.y), (35, 39));
        let f = frame(Rect::new(0, 0, 80, 24), false);
        assert_eq!(f.parts, Parts::Two);
        assert_eq!((f.nav.width, f.rows.width, f.rows.height), (20, 59, 18));
        assert_eq!((f.foot.height, f.hints.y), (2, 23));
        assert_eq!(frame(Rect::new(0, 0, 60, 20), false).parts, Parts::One);
        assert!(too_small(Rect::new(0, 0, 39, 30)));
    }
}
