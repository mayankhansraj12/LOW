//! The app's fonts (ui-spec.md 3.5).
//!
//! The interface face is `LowUI`: a Latin subset of the Inter variable font (Inter 4.1, by
//! the Inter Project Authors, under the SIL Open Font License 1.1, `assets/fonts/
//! LowUI-OFL.txt`), its `opsz` axis pinned at 14 and its `wght` axis kept from 400 to 600,
//! about 90 KB. egui's bundled Ubuntu-Light stays after it as the fallback for what the
//! subset leaves out, and Hack is the monospace face. Other scripts and emoji come from
//! the system's fonts on demand: in the window, eframe's `system_fonts` feature adds a
//! font provider for characters no installed face has
//! (`NativeOptions::system_font_fallback`, on by default).
//!
//! The subset is Basic Latin, Latin-1, Latin Extended-A, general punctuation, the arrows
//! (so ⇥, ⇧ and ← → draw in the capture harness too), ⌘ ⌥ ⌃ ⏎ ⌫ ⎋, and a few symbols
//! the views use (− × ≈ ≤ ≥ ✓ ● ▾). Decision D10 took it (ui-spec.md 13 question 3);
//! setting [`BUNDLED_UI`] to `None` goes back to egui's faces.

use egui::text::{LayoutJob, TextFormat};
use egui::{Context, FontData, FontDefinitions, FontFamily, FontId, Id};
use std::sync::Arc;

/// The name the bundled interface face is installed under (`[font.egui]` of the tokens).
pub const BUNDLED_UI_NAME: &str = "LowUI";

/// The bundled interface face: weights 500 and 600 are drawn through its `wght` axis
/// (`TextFormat::coords`, `Look::weights`).
pub const BUNDLED_UI: Option<&'static [u8]> = Some(include_bytes!("../../assets/fonts/LowUI.ttf"));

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

/// Which glyph atlas egui draws text from: a number that moves on whenever egui starts a
/// new one. A galley holds the atlas places of its glyphs, so one kept across frames
/// (the transcript's row layouts) must be laid out again when this changes, or it draws
/// pieces of other glyphs. egui starts a new atlas when the fonts change (the bundled face
/// installed after the first frame), when the atlas is 80% full, and when the text
/// options, rasterizers or font providers change.
///
/// egui empties its own galley cache at those moments and keeps a galley that was laid out
/// in the frame before, so a small probe laid out every frame comes back as the same
/// galley until the atlas is replaced (or the scale changes, which lays out every galley
/// again anyway). Cheap: the probe is a cache hit. Called by
/// [`super::end_frame`] each frame, so a view that is not drawn for a while does not see a
/// false change.
pub fn atlas_epoch(ctx: &Context) -> u64 {
    let probe = ctx.fonts_mut(|f| {
        f.layout_job(LayoutJob::single_section(
            "low atlas probe".to_owned(),
            TextFormat::simple(FontId::proportional(11.0), egui::Color32::WHITE),
        ))
    });
    let id = Id::unique("low-font-atlas-epoch").with(ctx.viewport_id());
    ctx.data_mut(|d| {
        let seen = d.get_temp_mut_or_insert_with(id, || (Arc::clone(&probe), 0u64));
        if !Arc::ptr_eq(&seen.0, &probe) {
            *seen = (probe, seen.1.wrapping_add(1));
        }
        seen.1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_face_comes_first_and_egui_faces_stay_as_fallbacks() {
        let defs = definitions();
        let ui = &defs.families[&FontFamily::Proportional];
        let mono = &defs.families[&FontFamily::Monospace];
        assert_eq!(ui.first().map(String::as_str), Some(BUNDLED_UI_NAME));
        assert_eq!(ui.get(1).map(String::as_str), Some("Ubuntu-Light"));
        assert_eq!(mono.first().map(String::as_str), Some("Hack"));
        assert!(has_weights());
        assert!(!has_tabular_figures());
    }

    #[test]
    fn the_atlas_epoch_moves_on_only_with_a_new_atlas() {
        let ctx = Context::default();
        let run = |ctx: &Context, f: &mut dyn FnMut(&Context)| {
            let mut out = ctx.run_ui(Default::default(), |ui| f(ui.ctx()));
            out.textures_delta.clear();
        };
        let pass = |ctx: &Context| {
            let mut e = 0;
            run(ctx, &mut |c| e = atlas_epoch(c));
            e
        };
        let first = pass(&ctx);
        assert_eq!(pass(&ctx), first, "a frame with the same atlas");
        assert_eq!(pass(&ctx), first, "and another");
        // The bundled face installed after text was laid out: egui starts a new atlas.
        run(&ctx, &mut |c| {
            let _ = atlas_epoch(c);
            install(c);
        });
        let after = pass(&ctx);
        assert_ne!(after, first, "new fonts, new atlas");
        assert_eq!(pass(&ctx), after, "and it stays");
    }

    #[test]
    fn the_face_is_a_small_subset_with_the_key_glyphs() {
        let bytes = BUNDLED_UI.expect("bundled");
        assert!(bytes.len() <= 260 * 1024, "{} bytes", bytes.len());
        let ctx = Context::default();
        install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
        let id = egui::FontId::proportional(13.0);
        ctx.fonts_mut(|f| {
            for ch in [
                'a', 'É', '·', '…', '—', '−', '⇥', '⇧', '←', '→', '⌘', '⌥', '⏎',
            ] {
                assert!(f.has_glyph(&id, ch), "{ch}");
            }
        });
    }
}
