//! Shared view-model for the LOW interfaces: themes, design tokens, markdown, transcript
//! state and slash commands. Frontends (TUI, GUI) only translate input and draw.

pub mod app;
pub mod format;
pub mod fuzzy;
pub mod group;
pub mod highlight;
pub mod keymap;
pub mod markdown;
pub mod palette;
pub mod prefs;
pub mod slash;
pub mod state;
pub mod termgrid;
pub mod theme;
pub mod tokens;

pub use prefs::UiPrefs;
pub use state::{AppState, Cell, CellKind, Loading, Phase};
pub use theme::{Rgb, Theme};
pub use tokens::{Density, Layer, Palette, Tokens, contrast};
