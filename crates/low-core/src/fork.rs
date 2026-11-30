//! Forking a saved session (plan-frontier 3.3, F5-02): copy its log up to an item into a
//! new session with the same model and bytes, so the fork's first request reads the
//! parent's cache; `forked_from` and the profile go in the new log's header.
//!
//! A stub until HOST writes it.

use crate::config::Paths;
use low_types::{ItemId, ProjectId, SessionId, SessionMeta};
use std::io;

/// Fork session `id` of `project` after item `at` (all of it when `None`): the new
/// session's listing. Fails as unsupported until HOST builds it.
pub fn fork(
    paths: &Paths,
    project: &ProjectId,
    id: &SessionId,
    at: Option<ItemId>,
) -> io::Result<SessionMeta> {
    let _ = (paths, project, id, at);
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "forking a session is not built yet",
    ))
}
