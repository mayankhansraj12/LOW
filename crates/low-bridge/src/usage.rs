//! `usage.*`: the usage history and the price book (docs/bridge-protocol.md 7.7).
//!
//! `usage.prices` answers from the price book now. `usage.update_prices` answers
//! `not_configured` while LOW has no prices address (`low_core::pricing::PRICES_URL`).
//! `usage.summary`, `usage.records` and `usage.export` answer `unsupported` until the
//! STORE lane fills them in from `Host::usage_summary`, `usage_records` and
//! `usage_export`; `usage.jsonl` is the reference conversation they must match.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{ErrorKind, Request, RpcError};
use low_core::pricing::UpdatePricesError;
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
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
