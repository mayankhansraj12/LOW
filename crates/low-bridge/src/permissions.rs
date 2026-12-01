//! `permissions.allow_all_info`, `permissions.ack_allow_all`, `permissions.forget_acks` and
//! `permissions.acks`:
//! the "Allow everything" confirmation, one per project (`Host::allow_all_info`,
//! `Host::ack_allow_all`, `Host::forget_acks`; plan 3.1.3, ui-spec 6.15).

use crate::dispatch::{Ctx, Reply, host_error};
use crate::wire::Request;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::PermissionsAllowAllInfo(p) => match ctx.host.allow_all_info(&p.project) {
            Ok(info) => Reply::ok(&info),
            Err(e) => host_error(e),
        },
        R::PermissionsAckAllowAll(p) => match ctx.host.ack_allow_all(&p.project) {
            Ok(()) => Reply::empty(),
            Err(e) => host_error(e),
        },
        R::PermissionsForgetAcks(_) => match ctx.host.forget_acks() {
            Ok(()) => Reply::empty(),
            Err(e) => host_error(e),
        },
        R::PermissionsAcks(_) => Reply::ok(&crate::wire::AcksCount {
            count: ctx.host.acks_count(),
        }),
        _ => return None,
    })
}
