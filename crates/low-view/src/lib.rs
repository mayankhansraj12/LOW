//! Shared view-model for the LOW interfaces: themes, design tokens, the brand's geometry,
//! markdown, transcript state and slash commands. Frontends (TUI, GUI) only translate input
//! and draw.

pub mod agents;
pub mod app;
pub mod attach;
pub mod brand;
// Also in this crate's own tests, for the measurements of `state` (`long_session`).
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
pub mod format;
pub mod fuzzy;
pub mod group;
pub mod highlight;
pub mod keymap;
pub mod markdown;
pub mod motion;
pub mod outline;
pub mod palette;
pub mod prefs;
pub mod procs;
pub mod sample;
pub mod sandbox;
pub mod search;
pub mod selftest;
pub mod slash;
pub mod state;
pub mod termgrid;
pub mod theme;
pub mod tokens;
pub mod usage;
pub mod words;

pub use prefs::UiPrefs;
pub use state::{AppState, Cell, CellKind, Loading, Phase, ShownDiff};
pub use theme::{Rgb, Theme};
pub use tokens::{Density, Layer, Palette, Tokens, contrast};
