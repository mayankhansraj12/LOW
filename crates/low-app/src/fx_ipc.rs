//! One app per user: `low-app` started a second time, `low app` and `/app` in a terminal
//! reach the app that runs (`low_core::ipc`).
//!
//! Before its window opens, the app offers what it was started with to an app already
//! running ([`forward`]) and exits when that one answers. While it runs it listens
//! ([`listen`]), and each request reaches the model as `AppAction::External`.
//!
//! Seam S2: LAUNCH builds both. Until then no request is forwarded and none is heard.

use crate::bus::Bus;
use low_core::config::Paths;
use low_core::ipc::Listener;
use std::path::Path;

/// Hand `folder` (or a plain "come to the front") to an app already running. `true`: it
/// answered, and this process should exit.
pub fn forward(_rt: &tokio::runtime::Runtime, _paths: &Paths, _folder: Option<&Path>) -> bool {
    false
}

/// Listen for other processes while the app runs; dropping the listener stops it.
pub fn listen(_rt: &tokio::runtime::Handle, _paths: &Paths, _bus: Bus) -> Option<Listener> {
    None
}
