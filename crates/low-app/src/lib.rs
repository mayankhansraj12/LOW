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
pub mod fx_files;
pub mod fx_ipc;
pub mod fx_mcp;
pub mod fx_permissions;
pub mod fx_review;
pub mod fx_sandbox;
pub mod fx_usage;
pub mod icon;
pub mod paste;
pub mod persist;
pub mod placement;
pub mod selftest;
pub mod session_ui;
pub mod setup;
pub mod shell;
pub mod term;
pub mod ui;

#[cfg(feature = "native")]
pub mod native;

pub use session_ui::{GuiOptions, OpSink, SessionUi};
pub use shell::{Shell, ShellOptions, ShellParts};
pub use term::TerminalView;
