//! The session on screen in the rich view: transcript, composer, status line and the cards
//! that wait for the user (ui-spec.md 6.1.3, 5.17 to 5.25), the sheets over it (6.16, 6.18),
//! and the terminal view in its place (6.2).

pub mod agent_sheet;
pub mod allow_all;
pub mod approval;
pub mod cells;
pub mod code;
pub mod completion;
pub mod composer;
pub mod filechip;
pub mod files;
pub mod files_view;
pub mod jump;
pub mod md;
pub mod meter;
pub mod new_session;
pub mod pickers;
pub mod plan_strip;
pub mod png;
pub mod preview;
pub mod queued;
pub mod reasoning;
pub mod search;
pub mod status_line;
pub mod terminal;
pub mod tool;
pub mod transcript;
pub mod tray;
