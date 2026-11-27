//! The terminal view: LOW's real terminal interface (`low-tui`) inside the app.
//!
//! The TUI draws into ratatui's own in-memory buffer ([`ratatui::backend::TestBackend`]) and
//! [`grid`] paints that buffer with egui; [`input`] turns egui events into the keys and pastes
//! the TUI expects. No terminal and no pseudo-terminal are involved, and the standalone `low`
//! TUI is the same code.

pub mod grid;
pub mod input;
