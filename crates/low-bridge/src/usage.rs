//! `usage.*`: the usage history and the price book (docs/bridge-protocol.md 7.7).
//!
//! - `usage.summary`, `usage.records` and `usage.export` answer from the host's usage
//!   store ([`low_core::host::Host::usage_summary`], `usage_records`, `usage_export`); a
//!   bad date or cursor is `bad_params`, a file that cannot be written `io`.
//! - `usage.prices` lists the price book.
//! - `usage.update_prices` asks LOW's price table once, only when called, and answers
//!   `not_configured` while LOW has no prices address (`low_core::pricing::PRICES_URL`),
//!   `offline` when it cannot be reached, `invalid` when the answer is refused.
//!
//! `tests/fixtures/bridge/usage.jsonl` is the reference conversation.

use crate::dispatch::{Ctx, Reply, host_error};
use crate::wire::{ErrorKind, Request, RpcError};
use low_core::pricing::UpdatePricesError;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::UsageSummary(q) => match ctx.host.usage_summary(q.clone()).await {
            Ok(s) => Reply::ok(&s),
            Err(e) => host_error(e),
        },
        R::UsageRecords(q) => match ctx.host.usage_records(q.clone()).await {
            Ok(p) => Reply::ok(&p),
            Err(e) => host_error(e),
        },
        R::UsageExport(p) => match ctx.host.usage_export(p.clone()).await {
            Ok(x) => Reply::ok(&x),
            Err(e) => host_error(e),
        },
        R::UsagePrices(_) => Reply::ok(&ctx.host.usage_prices()),
        R::UsageUpdatePrices(_) => match ctx.host.update_prices().await {
            Ok(updated) => Reply::ok(&updated),
            Err(e) => Reply::err(update_error(&e)),
        },
        _ => return None,
    })
}

/// `offline`, `not_configured` or `invalid`, with the error's words.
pub(crate) fn update_error(e: &UpdatePricesError) -> RpcError {
    let kind = match e {
        UpdatePricesError::Offline(_) => ErrorKind::Offline,
        UpdatePricesError::NotConfigured => ErrorKind::NotConfigured,
        UpdatePricesError::Invalid(_) => ErrorKind::Invalid,
    };
    RpcError::new(kind, e.to_string())
}
