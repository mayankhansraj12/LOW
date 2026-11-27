//! The LOW desktop app.
//!
//! Everything that draws is plain egui code that runs without a window; the tests use it
//! that way. The `native` feature adds the window: eframe, the renderer choice, the folder
//! picker, the `low-app` program and its self-test.
//!
//! - [`shell::Shell`]: projects and sessions in a sidebar, one [`SessionUi`] per open
//!   session, onboarding on first run. Its state lives in [`low_view::app::AppModel`].
//! - [`effects`] runs what the reducer asks for against the [`low_core::host::Host`].
//! - [`bus`] carries events to the UI thread and decides when the window draws.

pub mod bus;
pub mod effects;
pub mod persist;
pub mod session_ui;
pub mod setup;
pub mod shell;
pub mod spinner;
pub mod term;
pub mod ui;

#[cfg(feature = "native")]
pub mod native;

pub use session_ui::{GuiExit, GuiOptions, OpSink, SessionUi};
pub use shell::{Shell, ShellOptions, ShellParts};
pub use term::TerminalView;

#[cfg(feature = "native")]
pub use native::run_single;
