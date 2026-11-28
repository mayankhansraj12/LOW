//! `models.overview`: this machine, the configured local models (each planned against the
//! GPU budget from its own header), the llama-servers running now, and every catalog
//! model with the quick fit guess `low setup` makes before any header is read.
//!
//! The work is [`low_core::models::overview`], shared with the desktop app, with what the
//! host's local models hub knows of each running server (`Host::models_overview`): its
//! memory plan, the sessions that use it, the one whose turn has it and those waiting.
//! Only the model manager, onboarding's local step and "Check again" ask for it: it reads
//! model headers it has not read before and may run llama-server to list the GPUs.

use crate::dispatch::{Ctx, Reply};
use crate::wire::ErrorKind;
use low_core::models::Devices;
use std::sync::Arc;

pub(super) async fn overview(ctx: &Arc<Ctx>) -> Reply {
    // llama-server's device list, asked at most every five minutes by this host.
    let devices = ctx.state::<Devices>();
    // With a budget given (`HostConfig::machine`, for tests) the server is not run.
    match ctx
        .host
        .models_overview(ctx.machine.as_ref(), &devices)
        .await
    {
        Ok(o) => Reply::ok(&o),
        Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
    }
}
