//! The app's fonts (ui-spec.md 3.5).
//!
//! The interface face is egui's bundled Ubuntu-Light and the monospace face its bundled
//! Hack. Other scripts and emoji come from the system's fonts on demand: in the window,
//! eframe's `system_fonts` feature adds a font provider for characters no installed face
//! has (`NativeOptions::system_font_fallback`, on by default). Nothing else is bundled.
//!
//! Whether LOW bundles a Latin subset of Inter as `LowUI` is still open (ui-spec.md 13,
//! question 3). [`BUNDLED_UI`] is where that face plugs in.

use egui::{Context, FontData, FontDefinitions, FontFamily, Id};
use std::sync::Arc;

/// The name the bundled interface face is installed under (`[font.egui]` of the tokens).
pub const BUNDLED_UI_NAME: &str = "LowUI";

// ----------------------------------------------------------------------------------------
// THE BUNDLED INTERFACE FACE PLUGS IN HERE.
//
// When `crates/low-app/assets/fonts/LowUI.ttf` (a Latin subset of the Inter variable font,
// weights 400 to 600, at most 260 KB, with its OFL licence beside it) is accepted, replace
// `None` with:
//
//     Some(include_bytes!("../../assets/fonts/LowUI.ttf"))
//
// It then goes first in the proportional family, egui's Ubuntu-Light stays as its fallback,
// and `Look::weights` turns on: weights 500 and 600 are drawn through the face's `wght`
// axis (`TextFormat::coords`).
// ----------------------------------------------------------------------------------------
pub const BUNDLED_UI: Option<&'static [u8]> = None;

/// Whether the interface face has a weight axis (only a bundled `LowUI` has one).
pub fn has_weights() -> bool {
    BUNDLED_UI.is_some()
}

/// Whether the interface face draws tabular figures. egui's Ubuntu-Light does not, so
/// numbers that change in place are set in the monospace family (ui-spec.md 3.5); a
/// bundled face with `tnum` would turn this on.
pub fn has_tabular_figures() -> bool {
    false
}

/// The font definitions: egui's own faces, with the bundled interface face first when
/// there is one.
pub fn definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    if let Some(bytes) = BUNDLED_UI {
        defs.font_data.insert(
            BUNDLED_UI_NAME.to_owned(),
            Arc::new(FontData::from_static(bytes)),
        );
        if let Some(family) = defs.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, BUNDLED_UI_NAME.to_owned());
        }
    }
    defs
}

/// Install the fonts, once per context (comparing font definitions is costly).
pub fn install(ctx: &Context) {
    let id = Id::unique("low-fonts-installed");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    if BUNDLED_UI.is_some() {
        ctx.set_fonts(definitions());
    }
    ctx.data_mut(|d| d.insert_temp(id, true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egui_faces_are_used_until_a_face_is_bundled() {
        let defs = definitions();
        let ui = &defs.families[&FontFamily::Proportional];
        let mono = &defs.families[&FontFamily::Monospace];
        assert_eq!(ui.first().map(String::as_str), Some("Ubuntu-Light"));
        assert_eq!(mono.first().map(String::as_str), Some("Hack"));
        assert!(!has_weights());
    }
}
