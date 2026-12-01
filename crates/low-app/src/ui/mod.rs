//! The app's drawing: plain egui, testable without a window (ui-spec.md 11.3).
//!
//! The foundation every screen draws with: [`theme`] (the [`theme::Look`] applied to egui),
//! [`fonts`], [`icons`], [`a11y`] (names and announcements) and [`widgets`] (the
//! components of ui-spec.md 5). Each screen has its module; a screen draws from the model,
//! never changes it, and reports what the user did as actions:
//!
//! ```ignore
//! fn sidebar(ui: &mut egui::Ui, model: &AppModel, cache: &mut UiCache, out: &mut Vec<UiAction>)
//! ```
//!
//! Until their packages replace them, the A1 shell's views draw the window: [`frame`],
//! [`sidebar`], [`header`], [`toasts`] and [`pages::onboarding`].

pub mod a11y;
pub mod banners;
pub mod broad;
pub mod failure;
pub mod fonts;
pub mod frame;
pub mod header;
pub mod icons;
pub mod inspector;
pub mod intro;
pub mod motion;
pub mod pages;
pub mod palette;
pub mod panes;
pub mod problems;
pub mod session;
pub mod sidebar;
pub mod sidebar_foot;
pub mod switcher;
pub mod theme;
pub mod thumbs;
pub mod toasts;
pub mod trust;
pub mod widgets;

pub use frame::{frame, shortcuts};

use std::any::{Any, TypeId};
use std::collections::HashMap;

/// What the screens keep between frames that is not the model's: laid-out text, measured
/// heights, scroll anchors. Each screen keeps its own type here, created on first use, so
/// no screen needs a field in another's struct.
#[derive(Default)]
pub struct UiCache {
    slots: HashMap<TypeId, Box<dyn Any + Send>>,
}

impl UiCache {
    /// A screen's own part of the cache.
    pub fn get<T: Default + Send + 'static>(&mut self) -> &mut T {
        self.slots
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()))
            .downcast_mut::<T>()
            .expect("the slot of a type holds that type")
    }

    /// Drop everything, e.g. when the look changes.
    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

/// End a frame: put the look's visuals back if a view replaced them, note which glyph atlas
/// egui draws from, and keep the hidden node that carries announcements in the
/// accessibility tree.
pub fn end_frame(ctx: &egui::Context) {
    theme::ensure(ctx);
    // The probe is laid out every frame, so its galley stays in egui's cache while no
    // transcript is drawn, and only a new atlas moves the epoch on.
    fonts::atlas_epoch(ctx);
    a11y::live_region(ctx);
}

#[cfg(test)]
mod tests {
    use super::UiCache;

    #[derive(Default)]
    struct Heights(Vec<f32>);

    #[test]
    fn each_screen_keeps_its_own_cache() {
        let mut cache = UiCache::default();
        cache.get::<Heights>().0.push(28.0);
        assert_eq!(cache.get::<Heights>().0, vec![28.0]);
        assert_eq!(*cache.get::<u32>(), 0);
        cache.clear();
        assert!(cache.get::<Heights>().0.is_empty());
    }
}
