//! The model manager's effects: the overview (with the catalogue to discover), a model's
//! server, its removal, a repository's files and a fit plan, as `low-app` runs them.
//! Downloads and benchmarks are host jobs (`Effect::StartJob`), whose progress comes as
//! the host's events.

use crate::Sink;
use low_core::host::Host;
use low_types::AppEvent;
use low_view::app::{AppAction, ModelsAction, Outcome, UiAction};
use std::sync::OnceLock;

/// What llama-server said about this machine's devices, kept for the life of the process
/// so the overview asks it at most every few minutes.
fn devices() -> &'static low_core::models::Devices {
    static DEVICES: OnceLock<low_core::models::Devices> = OnceLock::new();
    DEVICES.get_or_init(Default::default)
}

/// The overview, as the bridge's `models.overview` makes it: the hub adds sessions,
/// memory, the holder and the queue.
pub(crate) async fn overview(host: Host) -> Option<Outcome> {
    let cfg = host.config();
    let machine = host.machine();
    let overview = host
        .models_overview(machine.as_ref(), devices())
        .await
        .map(Box::new)
        .map_err(|e| e.to_string());
    Some(Outcome::Models {
        overview,
        default_model: cfg.default_model.clone(),
        models_dir: low_core::config::Paths::pretty(&host.paths().models_dir()),
    })
}

pub(crate) async fn run(host: Host, model: String) -> Option<Outcome> {
    let result = host.run_local(&model).await.map_err(|e| e.to_string());
    Some(Outcome::Server {
        model,
        started: true,
        result,
    })
}

pub(crate) async fn stop(host: Host, model: String) -> Option<Outcome> {
    let result = host
        .stop_local(&model)
        .await
        .map(|_| ())
        .map_err(|e| format!("{e:#}"));
    Some(Outcome::Server {
        model,
        started: false,
        result,
    })
}

/// Remove a model and its file; the overview is read again after, and a refusal is said.
pub(crate) async fn delete(host: Host, out: Sink, model: String) -> Option<Outcome> {
    match host.delete_model(&model, true).await {
        Ok(()) => out(AppAction::Ui(UiAction::Models(ModelsAction::Load))),
        Err(e) => out(AppAction::Host(AppEvent::Notice {
            level: low_types::Level::Error,
            text: format!("Could not remove {model}: {e:#}"),
        })),
    }
    None
}

/// A repository's files and how each would run here ("Add from Hugging Face…", a
/// catalogue row opened).
pub(crate) async fn files(host: Host, key: String, spec: String) -> Option<Outcome> {
    let result = host
        .plan_pull(&spec)
        .await
        .map(|p| low_core::models::repo_files(&p))
        .map_err(|e| format!("{e:#}"));
    Some(Outcome::Files { key, result })
}

/// A local model's memory at a context size and KV cache type.
pub(crate) async fn plan(
    host: Host,
    model: String,
    ctx: Option<u32>,
    kv: Option<String>,
) -> Option<Outcome> {
    let plan = host
        .plan_local(&model, ctx, kv.as_deref())
        .await
        .map_err(|e| e.to_string());
    Some(Outcome::ModelPlan { model, ctx, plan })
}
