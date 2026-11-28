//! `app.diagnostics`: what `low doctor` prints ([`low_core::diagnostics::report`]), for
//! Settings › Advanced's "Copy diagnostics". Only when the user clicks: it may run
//! llama-server and ask each configured server for its models. The mock host finds no
//! llama-server, so its tests run none.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{Diagnostics, Request};
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::AppDiagnostics(_) => {
            let (paths, cfg) = (ctx.host.paths(), ctx.host.config());
            let text = if ctx.mocked() {
                low_core::diagnostics::report_with(paths, &cfg, None).await
            } else {
                low_core::diagnostics::report(paths, &cfg).await
            };
            Reply::ok(&Diagnostics { text })
        }
        _ => return None,
    })
}
