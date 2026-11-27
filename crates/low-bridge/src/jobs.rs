//! `jobs.*` and `job.event` (package R2): the host's background jobs (downloads, key
//! checks, model lists) as [`crate::wire::Job`]s, progress limited to four a second.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

/// Package R2: answer `jobs.start`, `jobs.cancel` and `jobs.list` (`dispatch.rs` says what a
/// handler may use). `None`: not implemented yet, so the client gets `unsupported`.
pub(crate) async fn handle(_ctx: &Arc<Ctx>, _req: &Request) -> Option<Reply> {
    None
}
