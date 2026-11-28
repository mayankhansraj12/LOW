//! `models.list`, `models.run` and `models.stop`: the models to choose
//! (`Host::model_rows`), and starting and stopping a local model's llama-server through
//! the host's local models hub.
//!
//! - `models.list` is cheap (no program runs, no model file is read, nothing waits on the
//!   network); it reads which providers have a key, which may wait on the keychain, so it
//!   runs off the reader.
//! - `models.run` answers once the load has started; its progress goes out as `app.event`
//!   `server`. A model config.toml does not have is `bad_params`.
//! - `models.stop` answers once the server, or its load, has stopped. Stopping a model
//!   that is not running is not an error.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{ErrorKind, ModelRowList, Request};
use std::sync::Arc;

pub(crate) async fn handle(ctx: &Arc<Ctx>, req: &Request) -> Option<Reply> {
    use Request as R;
    Some(match req {
        R::ModelsList(_) => {
            let host = ctx.host.clone();
            match tokio::task::spawn_blocking(move || host.model_rows()).await {
                Ok(models) => Reply::ok(&ModelRowList { models }),
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        R::ModelsRun(p) => match ctx.host.run_local(&p.model).await {
            Ok(()) => Reply::empty(),
            Err(e) => Reply::error(ErrorKind::BadParams, e.to_string()),
        },
        R::ModelsStop(p) => match ctx.host.stop_local(&p.model).await {
            Ok(_) => Reply::empty(),
            Err(e) => Reply::error(ErrorKind::Io, format!("{e:#}")),
        },
        _ => return None,
    })
}
