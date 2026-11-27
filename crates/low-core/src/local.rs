//! Running local models: resolve, plan the memory fit, start or adopt llama-server.

use crate::config::{Config, LocalModel, Paths, SamplingProfiles, ThinkingProfile, ThinkingStyle};
use low_local::binary::{self, BinaryProbe};
use low_local::fit::{self, FitPlan, FitPrefs, Verdict};
use low_local::gguf;
use low_local::server::{ServerManager, ServerRecord, ServerSpec};
use low_local::shape::{KvType, ModelShape};
use low_types::{ReasoningLevel, ServerEvent};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum LocalSetupError {
    #[error("{0}")]
    Msg(String),
    #[error(transparent)]
    Local(#[from] low_local::LocalError),
    #[error("cannot read model metadata: {0}")]
    Gguf(#[from] gguf::GgufError),
}

fn msg(s: impl Into<String>) -> LocalSetupError {
    LocalSetupError::Msg(s.into())
}

/// A model chosen by id (from `[[local.models]]`) or by path.
#[derive(Clone, Debug)]
pub struct ResolvedModel {
    pub id: String,
    pub path: PathBuf,
    pub config: Option<LocalModel>,
}

/// Turn `bonsai-2.5-27b` or `/path/to/model.gguf` into a model.
pub fn resolve_model(cfg: &Config, name: &str) -> Result<ResolvedModel, LocalSetupError> {
    if let Some(m) = cfg.local_model(name) {
        return Ok(ResolvedModel {
            id: m.id.clone(),
            path: m.path.clone(),
            config: Some(m.clone()),
        });
    }
    let p = Path::new(name);
    if p.is_file() {
        // A configured model with this path keeps its settings.
        if let Some(m) = cfg.local.models.iter().find(|m| m.path == p) {
            return Ok(ResolvedModel {
                id: m.id.clone(),
                path: m.path.clone(),
                config: Some(m.clone()),
            });
        }
        return Ok(ResolvedModel {
            id: id_from_path(p),
            path: p.to_path_buf(),
            config: None,
        });
    }
    let known: Vec<&str> = cfg.local.models.iter().map(|m| m.id.as_str()).collect();
    Err(msg(if known.is_empty() {
        format!("`{name}` is not a GGUF file and no local models are configured")
    } else {
        format!(
            "unknown local model `{name}` (configured: {})",
            known.join(", ")
        )
    }))
}

/// `Ternary-Bonsai-2.5-27B-PTQ1_0.gguf` -> `ternary-bonsai-2.5-27b-ptq1_0`
pub fn id_from_path(p: &Path) -> String {
    p.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("model")
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// Thinking controls inferred from the chat template when the config has none.
pub fn auto_thinking(shape: &ModelShape) -> Option<ThinkingProfile> {
    let t = &shape.template;
    if !t.reasoning_effort && !t.enable_thinking {
        return None;
    }
    let levels: Vec<ReasoningLevel> = t
        .effort_levels
        .iter()
        .filter_map(|l| l.parse().ok())
        .collect();
    let off = t.enable_thinking.then(|| {
        let mut m = crate::config::Kwargs::new();
        m.insert("enable_thinking".into(), serde_json::Value::Bool(false));
        m
    });
    Some(ThinkingProfile {
        style: ThinkingStyle::TemplateKwargs,
        levels,
        level_key: "reasoning_effort".into(),
        default: None,
        off,
    })
}

pub fn find_binary(cfg: &Config, model: &ResolvedModel) -> Result<PathBuf, LocalSetupError> {
    let mut candidates: Vec<&Path> = Vec::new();
    if let Some(b) = model.config.as_ref().and_then(|c| c.binary.as_deref()) {
        candidates.push(b);
    }
    if let Some(b) = cfg.local.server_binary.as_deref() {
        candidates.push(b);
    }
    binary::discover(&candidates).ok_or_else(|| {
        msg(
            "llama-server not found: set `local.server_binary` in config.toml, $LLAMA_SERVER, \
             or put llama-server on PATH",
        )
    })
}

/// GPU memory LOW can plan with on this machine (llama-server's own device list when a
/// binary is known) and a short description, e.g. `12123 MiB free on Apple M5`.
pub async fn machine_budget(cfg: &Config) -> (u64, String) {
    let mut hw = low_local::hw::probe();
    let configured: Vec<&Path> = cfg.local.server_binary.as_deref().into_iter().collect();
    if let Some(bin) = binary::discover(&configured)
        && let Ok(p) = binary::probe(&bin).await
    {
        hw = low_local::hw::with_devices(hw, p.devices);
    }
    let gpu = hw
        .gpus
        .iter()
        .filter(|g| g.backend != low_local::hw::Backend::Cpu)
        .max_by_key(|g| g.free_mib);
    match gpu {
        Some(g) => (g.free_mib, format!("{} MiB free on {}", g.free_mib, g.name)),
        None => {
            let m = hw.ram_available / low_local::MIB;
            (m, format!("{m} MiB of free RAM (no GPU found)"))
        }
    }
}

/// Fit preferences for a model without per-model settings.
pub fn base_prefs(cfg: &Config) -> FitPrefs {
    FitPrefs {
        want_ctx: None,
        kv: None,
        read_tps: None,
        headroom_mib: cfg.local.gpu_headroom_mib,
        flash_attn: true,
    }
}

#[derive(Clone, Debug, Default)]
pub struct FitOverrides {
    pub ctx: Option<u32>,
    pub kv: Option<KvType>,
}

/// Everything known about a model before it starts.
pub struct Prepared {
    pub model: ResolvedModel,
    pub shape: ModelShape,
    pub probe: BinaryProbe,
    pub plan: FitPlan,
    pub gpu_free_mib: u64,
}

pub async fn prepare(
    cfg: &Config,
    model: ResolvedModel,
    over: &FitOverrides,
) -> Result<Prepared, LocalSetupError> {
    let meta = gguf::read_meta(&model.path)?;
    let shape = ModelShape::from_meta(&meta);
    let bin = find_binary(cfg, &model)?;
    let probe = binary::probe(&bin).await?;
    let hw = low_local::hw::with_devices(low_local::hw::probe(), probe.devices.clone());
    let gpu_free_mib = hw
        .gpu_free_mib()
        .unwrap_or(hw.ram_available / low_local::MIB);
    let mc = model.config.as_ref();
    let prefs = FitPrefs {
        want_ctx: over.ctx.or_else(|| mc.and_then(|c| c.ctx.fixed())),
        kv: over
            .kv
            .or_else(|| mc.and_then(|c| c.kv.as_deref()).and_then(KvType::parse)),
        read_tps: mc.and_then(|c| c.read_tps),
        headroom_mib: cfg.local.gpu_headroom_mib,
        flash_attn: true,
    };
    let plan = fit::plan(&shape, gpu_free_mib, &prefs);
    Ok(Prepared {
        model,
        shape,
        probe,
        plan,
        gpu_free_mib,
    })
}

/// A running local model, ready for an OpenAI-compatible client.
pub struct LocalTarget {
    pub record: ServerRecord,
    /// This process started the server (so it may stop it at the end of the session).
    pub owned: bool,
    pub thinking: Option<ThinkingProfile>,
    pub sampling: SamplingProfiles,
    pub recurrent: bool,
    pub read_tps: Option<f32>,
}

pub fn manager(paths: &Paths) -> ServerManager {
    ServerManager::new(paths.servers_dir(), paths.logs_dir())
}

/// Start (or adopt) the server for a prepared model.
pub async fn start(
    paths: &Paths,
    prepared: &Prepared,
    port: Option<u16>,
    on_event: &(dyn Fn(ServerEvent) + Send + Sync),
) -> Result<(ServerRecord, bool), LocalSetupError> {
    if prepared.plan.verdict == Verdict::NoFit {
        let mut text = format!("{} does not fit on this machine.", prepared.model.id);
        for n in &prepared.plan.notes {
            text.push_str("\n  ");
            text.push_str(n);
        }
        return Err(msg(text));
    }
    let mut args = prepared
        .plan
        .server_args(&prepared.model.path, Some(&prepared.probe));
    if let Some(extra) = prepared.model.config.as_ref().map(|c| c.extra_args.clone()) {
        args.extend(extra);
    }
    let spec = ServerSpec {
        model_id: prepared.model.id.clone(),
        model_path: prepared.model.path.clone(),
        binary: prepared.probe.path.clone(),
        args,
        port,
        budget_mib: Some(prepared.plan.budget_mib),
    };
    Ok(manager(paths).ensure(&spec, on_event).await?)
}

/// Resolve `local/<id>`: adopt a running server, or prepare and start the model.
pub async fn ensure_local(
    paths: &Paths,
    cfg: &Config,
    name: &str,
    on_event: &(dyn Fn(ServerEvent) + Send + Sync),
) -> Result<LocalTarget, LocalSetupError> {
    let configured = cfg.local_model(name).cloned();
    let mgr = manager(paths);
    let (record, owned, shape) = match (mgr.get(name), configured.as_ref()) {
        // Running and either unconfigured or matching: adopt without reloading.
        (Some(rec), None) => {
            let shape = gguf::read_meta(&rec.model_path)
                .ok()
                .map(|m| ModelShape::from_meta(&m));
            on_event(ServerEvent::Ready {
                ctx: rec.n_ctx.unwrap_or(0),
                port: rec.port,
            });
            (rec, false, shape)
        }
        _ => {
            let model = resolve_model(cfg, name)?;
            let prepared = prepare(cfg, model, &FitOverrides::default()).await?;
            let (rec, started) = start(paths, &prepared, cfg.local.port, on_event).await?;
            (rec, started, Some(prepared.shape))
        }
    };
    let thinking = configured
        .as_ref()
        .and_then(|c| c.thinking.clone())
        .or_else(|| shape.as_ref().and_then(auto_thinking));
    Ok(LocalTarget {
        record,
        owned,
        thinking,
        sampling: configured
            .as_ref()
            .map(|c| c.sampling.clone())
            .unwrap_or_default(),
        recurrent: shape.as_ref().is_some_and(|s| s.is_recurrent()),
        read_tps: configured.as_ref().and_then(|c| c.read_tps),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_from_paths_are_tidy() {
        assert_eq!(
            id_from_path(Path::new("/m/Ternary-Bonsai-2.5-27B-PTQ1_0.gguf")),
            "ternary-bonsai-2.5-27b-ptq1_0"
        );
        assert_eq!(
            id_from_path(Path::new("My Model (v2).gguf")),
            "my-model--v2-"
        );
    }
}
