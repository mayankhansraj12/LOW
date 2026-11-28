//! File chips (ui-spec.md 5.22), built on `widgets::Chip::file`: a neutral chip with the
//! `file` icon at 12 and the path, with an optional line range, in `code_small`
//! (`src/lexer.rs:40-52`). A click opens the file's diff in the inspector when the session
//! changed that file, else the file in the system's default application; which of the two
//! is the session view's to decide. The context menu: Open, Show in the file manager, Copy
//! path, Mention in the composer.

use crate::ui::theme::{Look, Type};
use crate::ui::widgets::{Chip, Menu, MenuEntry, MenuItem};
use egui::{Context, Direction, Id, Layout, Rect, Ui, UiBuilder, Vec2, vec2};

/// What the user did with a file chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipAction {
    Open,
    Reveal,
    CopyPath,
    Mention,
}

/// The chip's side padding, its icon and the gap after it (ui-spec.md 5.8).
pub(crate) fn lead(look: &Look) -> f32 {
    let t = look.tokens();
    t.space.sp6 + t.size.fixed.status_glyph + t.space.sp4
}

/// The padding after the label.
pub(crate) fn trail(look: &Look) -> f32 {
    look.tokens().space.sp6
}

/// The size of the chip of a path.
pub fn size(ctx: &Context, look: &Look, path: &str) -> Vec2 {
    let w = lead(look) + look.text_width(ctx, path, Type::CodeSmall) + trail(look);
    vec2(w, look.tokens().size.fixed.chip)
}

/// The file a chip names: its path without the line range (`src/lexer.rs:40-52`).
pub fn file_of(path: &str) -> &str {
    match path.rsplit_once(':') {
        Some((file, lines))
            if !file.is_empty()
                && !lines.is_empty()
                && lines.chars().all(|c| c.is_ascii_digit() || c == '-') =>
        {
            file
        }
        _ => path,
    }
}

/// Draw the chip of `path` in `rect` (of [`size`]); `id` keeps its menu's state.
pub fn show(ui: &mut Ui, rect: Rect, path: &str, id: Id) -> Option<ChipAction> {
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .id_salt(id)
            .layout(Layout::centered_and_justified(Direction::LeftToRight)),
    );
    let resp = child.add(Chip::file(path));
    let entries = [
        MenuEntry::from(MenuItem::new("Open")),
        MenuItem::new("Show in the file manager").into(),
        MenuItem::new("Copy path").into(),
        MenuItem::new("Mention in the composer").into(),
    ];
    let chosen = Menu::new(&entries).context(&mut child, &resp);
    match chosen {
        Some(0) => Some(ChipAction::Open),
        Some(1) => Some(ChipAction::Reveal),
        Some(2) => Some(ChipAction::CopyPath),
        Some(3) => Some(ChipAction::Mention),
        _ if resp.clicked() => Some(ChipAction::Open),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::file_of;

    #[test]
    fn a_line_range_is_not_part_of_the_file() {
        assert_eq!(file_of("src/lexer.rs:40-52"), "src/lexer.rs");
        assert_eq!(file_of("src/lexer.rs:7"), "src/lexer.rs");
        assert_eq!(file_of("src/lexer.rs"), "src/lexer.rs");
        assert_eq!(file_of("C:dir"), "C:dir");
    }
}
