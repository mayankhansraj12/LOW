//! Changed files and their diffs (package R4): the session's changes as
//! [`crate::wire::ChangedFile`]s and `session.diff` as [`crate::wire::DiffLine`]s.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

/// Package R4: answer `session.diff`, `projects.update`, `sessions.rename` and
/// `sessions.archive`. It is offered `sessions.list` and `session.seen` first too; R1
/// answers those when this returns `None` (`dispatch.rs` says what a handler may use).
/// `None` for the others: not implemented yet, so the client gets `unsupported`.
pub(crate) async fn handle(_ctx: &Arc<Ctx>, _req: &Request) -> Option<Reply> {
    None
}
