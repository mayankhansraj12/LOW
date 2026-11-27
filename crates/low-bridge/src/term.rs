//! `term.*` and `term.frame` (package R3): the terminal interface (`TuiSession`) drawn into
//! a ratatui `TestBackend` on a second attach of the session's engine. Redraws when the
//! session, the size or the input changed, at most 25 times a second, and sends the rows
//! that differ from the last frame sent.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

/// Package R3: answer `term.open`, `term.input`, `term.resize` and `term.close`
/// (`dispatch.rs` says what a handler may use). `None`: not implemented yet, so the client
/// gets `unsupported`.
pub(crate) async fn handle(_ctx: &Arc<Ctx>, _req: &Request) -> Option<Reply> {
    None
}
