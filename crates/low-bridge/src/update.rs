//! `app.check_updates`: one request to LOW's releases page, only when the user asks
//! (`Host::check_updates`). Without a releases address it answers the current version
//! alone; `io` when the request fails.
//!
//! `app.update_restart`: the client quits next so that a ready update is put in place
//! (`Host::restart_after_update`); `bad_params` while none is ready.

use crate::dispatch::{Ctx, Reply, host_error};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::AppCheckUpdates(_) => match ctx.host.check_updates().await {
            Ok(info) => Reply::ok(&info),
            Err(e) => host_error(e),
        },
        R::AppUpdateRestart(_) => match ctx.host.restart_after_update() {
            Ok(()) => Reply::empty(),
            Err(e) => host_error(e),
        },
        _ => return None,
    })
}
