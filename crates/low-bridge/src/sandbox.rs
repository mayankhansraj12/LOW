//! `sandbox.status` and `sandbox.check`: the OS sandbox's status (`Host::sandbox_status`),
//! and its probes run again (`Host::sandbox_check`, which `app.event` `sandbox` follows).

use crate::dispatch::{Ctx, Reply};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::SandboxStatus(_) => Reply::ok(&ctx.host.sandbox_status()),
        R::SandboxCheck(_) => Reply::ok(&ctx.host.sandbox_check().await),
        _ => return None,
    })
}
