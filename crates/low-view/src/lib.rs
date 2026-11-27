//! Shared view-model for the LOW interfaces: themes, markdown, transcript state and
//! slash commands. Frontends (TUI, GUI) only translate input and draw.

pub mod app;
pub mod markdown;
pub mod prefs;
pub mod slash;
pub mod state;
pub mod theme;

pub use prefs::UiPrefs;
pub use state::{AppState, Cell, CellKind, Phase};
pub use theme::{Rgb, Theme};
