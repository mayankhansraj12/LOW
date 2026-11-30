//! `attach.*`: attached files (plan-attachments 8). The seam (AS-4) routes the methods
//! here; the BRIDGE lane answers them through `Host::files()`. Until it does, every one
//! answers `unsupported`.

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    let _ = (ctx, req);
    None
}
