//! `settings.*`, `prefs.set`, `themes.*`, `keys.*`, `rules.check` and `models.overview`
//! (package R2). Keys passed to `keys.set` are never logged or echoed.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

/// Package R2: answer `models.overview`, `settings.get`, `settings.set`, `prefs.set`,
/// `themes.list`, `themes.get`, `keys.status`, `keys.set`, `keys.remove` and `rules.check`
/// (`dispatch.rs` says what a handler may use). `None`: not implemented yet, so the client
/// gets `unsupported`.
pub(crate) async fn handle(_ctx: &Arc<Ctx>, _req: &Request) -> Option<Reply> {
    None
}
