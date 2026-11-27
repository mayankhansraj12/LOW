//! The LOW desktop app.
//!
//! Everything that draws is plain egui code that runs without a window; the tests use it
//! that way. The `native` feature adds the window: eframe, the renderer choice, the
//! `low-app` program and its self-test.

pub mod bus;
pub mod effects;
pub mod persist;
pub mod session_ui;
pub mod setup;
pub mod spinner;
pub mod term;
pub mod ui;

#[cfg(feature = "native")]
pub mod native;

pub use session_ui::{GuiExit, GuiOptions, OpSink, SessionUi};
pub use term::TerminalView;

#[cfg(feature = "native")]
pub use native::run_single;
