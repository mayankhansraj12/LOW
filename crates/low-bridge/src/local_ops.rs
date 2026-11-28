//! `models.list`, `models.run` and `models.stop`: the models to choose
//! (`Host::model_rows`), and starting and stopping a local model's llama-server through
//! the host's local models hub.
//!
//! Seam S1: not answered yet, so the client gets `unsupported` (`dispatch.rs` says what a
//! handler may use).

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(_ctx: &Arc<Ctx>, _req: &Request) -> Option<Reply> {
    None
}
