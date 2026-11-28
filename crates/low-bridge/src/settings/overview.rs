//! `models.overview`: this machine, the configured local models (each planned against the
//! GPU budget from its own header), the llama-servers running now, and every catalog
//! model with the quick fit guess `low setup` makes before any header is read.
//!
//! The work is [`low_core::models::overview`], shared with the desktop app; this answers
//! with it.

use crate::dispatch::{Ctx, Reply};
use crate::wire::ErrorKind;
use low_core::models::{self, Devices};
use std::sync::Arc;

pub(super) async fn overview(ctx: &Arc<Ctx>) -> Reply {
    let cfg = ctx.host.config();
    let paths = ctx.host.paths().clone();
    // llama-server's device list, asked at most every five minutes by this host.
    let devices = ctx.state::<Devices>();
    // With a budget given (`HostConfig::machine`, for tests) the server is not run.
    match models::overview(&cfg, &paths, ctx.machine.as_ref(), &devices).await {
        Ok(o) => Reply::ok(&o),
        Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}
