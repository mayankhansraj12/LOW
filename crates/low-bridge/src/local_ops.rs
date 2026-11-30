//! `models.list`, `models.run`, `models.stop`, `models.delete`, `models.add_file`,
//! `models.files` and `server.log`: the models to choose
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
//! - `models.delete` takes a model's entry out of config.toml, and its file when asked:
//!   `bad_params` while a session uses it or its server runs (the words say which), and
//!   for a model config.toml does not have; `io` when the file cannot be deleted.
//! - `models.add_file` adds a `.gguf` file to config.toml's `[[local.models]]`, keeping its
//!   comments, and answers its id; `app.event` `models_changed` follows. `bad_params` for a
//!   relative path or a file whose GGUF header does not read; `io` when config.toml cannot
//!   be written.
//! - `models.files` reads a repository's file list and each file's header, as the
//!   catalog's file table and "Add from Hugging Face…" show it; `io` when the network or
//!   the repository fails, with the words of the error.
//! - `server.log` sends the last lines of a model's server log, at most 500.
//! - `models.plan` answers the memory a local model would take with a given context and
//!   KV type ([`low_core::models::plan_for`]): it reads only the model's header and runs
//!   no program (llama-server's device list is used only when one is kept). `bad_params`
//!   for a model config.toml does not have or a KV type that does not exist; `io` when
//!   the header cannot be read.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{ErrorKind, ModelAdded, ModelRowList, Request, ServerLog};
use low_core::host::{HostError, SERVER_LOG_MAX};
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
        R::ModelsDelete(p) => match ctx.host.delete_model(&p.id, p.delete_file).await {
            Ok(()) => Reply::empty(),
            Err(e) => match e.downcast_ref::<HostError>() {
                Some(HostError::Invalid(words)) => {
                    Reply::error(ErrorKind::BadParams, words.clone())
                }
                _ => Reply::error(ErrorKind::Io, format!("{e:#}")),
            },
        },
        R::ModelsAddFile(p) => {
            let (host, path) = (ctx.host.clone(), std::path::PathBuf::from(&p.path));
            match tokio::task::spawn_blocking(move || host.add_local_file(&path)).await {
                Ok(Ok(id)) => Reply::ok(&ModelAdded { id }),
                Ok(Err(e)) => match e.downcast_ref::<HostError>() {
                    Some(HostError::Invalid(words)) => {
                        Reply::error(ErrorKind::BadParams, words.clone())
                    }
                    _ => Reply::error(ErrorKind::Io, format!("{e:#}")),
                },
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        R::ModelsFiles(p) => match ctx.host.plan_pull(&p.spec).await {
            Ok(plan) => Reply::ok(&low_core::models::repo_files(&plan)),
            Err(e) => Reply::error(ErrorKind::Io, format!("{e:#}")),
        },
        R::ModelsPlan(p) => {
            let devices = ctx.state::<low_core::models::Devices>();
            let host = &ctx.host;
            match low_core::models::plan_for(
                &host.config(),
                host.paths(),
                host.machine().as_ref(),
                Some(&devices),
                &p.model,
                p.ctx,
                p.kv.as_deref(),
            )
            .await
            {
                Ok(plan) => Reply::ok(&plan),
                Err(low_core::models::PlanError::Invalid(words)) => {
                    Reply::error(ErrorKind::BadParams, words)
                }
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        R::ServerLog(p) => {
            if ctx.host.config().local_model(&p.model).is_none() {
                return Some(Reply::error(
                    ErrorKind::BadParams,
                    format!("config.toml has no local model {}", p.model),
                ));
            }
            let (host, model) = (ctx.host.clone(), p.model.clone());
            let lines = (p.lines as usize).min(SERVER_LOG_MAX);
            match tokio::task::spawn_blocking(move || host.server_log(&model, lines)).await {
                Ok(lines) => Reply::ok(&ServerLog { lines }),
                Err(e) => Reply::error(ErrorKind::Io, e.to_string()),
            }
        }
        _ => return None,
    })
}
