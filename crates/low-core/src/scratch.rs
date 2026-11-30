//! Scratch folders (plan-frontier 3.3): a General or Research session without a project
//! works in a new folder under `<data>/scratch/`, which the apps list under "No project".
//!
//! A stub until HOST writes it.

use crate::config::Paths;
use std::io;
use std::path::PathBuf;

/// Where scratch folders live.
pub fn root(paths: &Paths) -> PathBuf {
    paths.data.join("scratch")
}

/// Make a new scratch folder and say where. Fails as unsupported until HOST builds it.
pub fn create(paths: &Paths) -> io::Result<PathBuf> {
    let _ = root(paths);
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "scratch folders are not built yet",
    ))
}
