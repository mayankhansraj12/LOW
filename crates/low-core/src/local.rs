//! Running local models: resolve, plan the memory fit, start or adopt llama-server.

use crate::config::{Config, LocalModel, Paths, SamplingProfiles, ThinkingProfile, ThinkingStyle};
use low_local::binary::{self, BinaryProbe};
use low_local::fit::{self, FitPlan, FitPrefs, Verdict};
use low_local::gguf;
use low_local::load::{LoadBook, LoadTimes};
use low_local::server::{LoadWatch, ServerManager, ServerRecord, ServerSpec};
use low_local::shape::{KvType, ModelShape};
use low_types::{ReasoningLevel, ServerEvent};
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum LocalSetupError {
    #[error("{0}")]
    Msg(String),
    /// The model does not fit in the memory free now; the words say why.
    #[error("{0}")]
    NoFit(String),
    /// The caller stopped waiting (its cancellation token). A load others share goes on.
    #[error("cancelled")]
    Cancelled,
    /// The model was stopped (Stop, or to make room) while it loaded or answered.
    #[error("{STOPPED}")]
    Stopped,
    #[error(transparent)]
    Local(#[from] low_local::LocalError),
    #[error("cannot read model metadata: {0}")]
    Gguf(#[from] gguf::GgufError),
}

/// What a session answering when its model is stopped is told.
pub const STOPPED: &str = "The model was stopped.";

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
    // A vision model's projector takes GPU memory beside the weights (plan-attachments 6.4).
    let projector = mc
        .and_then(|c| c.mmproj.as_deref())
        .and_then(|p| std::fs::metadata(p).ok())
        .map_or(0, |m| m.len());
    let plan = fit::plan_with(&shape, gpu_free_mib, &prefs, projector);
    Ok(Prepared {
        model,
        shape,
        probe,
        plan,
        gpu_free_mib,
    })
}

/// A running local model, ready for an OpenAI-compatible client.
#[derive(Clone, Debug)]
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
        .with_book(std::sync::Arc::new(LoadFile::new(paths)))
}

/// What LOW learnt about loading models (F4-02), in `<state>/models.toml`: the last load
/// of each model with each server configuration (a spec hash), stage by stage, and whether
/// each llama-server build reports load progress on `/models/sse`.
///
/// ```toml
/// [loads.bonsai-2-5-27b.a1b2c3d4e5f60718]
/// total_ms = 13648
/// stages_ms = [174, 56, 5042, 7636, 740]
///
/// [sse]
/// "12232 (f70247610)" = false
/// ```
///
/// A file that does not parse starts over; each change replaces it whole.
#[derive(Clone, Debug)]
pub struct LoadFile {
    path: PathBuf,
}

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct LoadData {
    #[serde(default)]
    loads: std::collections::BTreeMap<String, std::collections::BTreeMap<String, LoadTimes>>,
    #[serde(default)]
    sse: std::collections::BTreeMap<String, bool>,
}

impl LoadFile {
    pub fn new(paths: &Paths) -> Self {
        Self {
            path: paths.state.join("models.toml"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn read(&self) -> LoadData {
        std::fs::read_to_string(&self.path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn change(&self, f: impl FnOnce(&mut LoadData)) {
        let mut data = self.read();
        f(&mut data);
        let write = || -> std::io::Result<()> {
            let text = toml::to_string(&data).map_err(std::io::Error::other)?;
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = self
                .path
                .with_extension(format!("toml.{}.tmp", std::process::id()));
            std::fs::write(&tmp, text)?;
            std::fs::rename(&tmp, &self.path)
        };
        if let Err(e) = write() {
            tracing::warn!(path = %self.path.display(), "cannot keep load times: {e}");
        }
    }
}

impl LoadBook for LoadFile {
    fn last(&self, model: &str, settings: &str) -> Option<LoadTimes> {
        self.read().loads.get(model)?.get(settings).copied()
    }

    fn record(&self, model: &str, settings: &str, times: LoadTimes) {
        self.change(|d| {
            d.loads
                .entry(model.to_string())
                .or_default()
                .insert(settings.to_string(), times);
        });
    }

    fn sse(&self, build: &str) -> Option<bool> {
        self.read().sse.get(build).copied()
    }

    fn set_sse(&self, build: &str, works: bool) {
        if self.sse(build) != Some(works) {
            self.change(|d| {
                d.sse.insert(build.to_string(), works);
            });
        }
    }
}

/// The build string of a probed llama-server, `12232 (f70247610)`, for what it reports.
pub fn build_of(probe: &BinaryProbe) -> Option<String> {
    match (probe.build, probe.commit.as_deref()) {
        (Some(b), Some(c)) => Some(format!("{b} ({c})")),
        (Some(b), None) => Some(b.to_string()),
        (None, _) => probe.version.clone(),
    }
}

/// Start (or adopt) the server for a prepared model.
pub async fn start(
    paths: &Paths,
    prepared: &Prepared,
    port: Option<u16>,
    on_event: &(dyn Fn(ServerEvent) + Send + Sync),
) -> Result<(ServerRecord, bool), LocalSetupError> {
    let never = low_providers::CancellationToken::new();
    start_cancellable(paths, prepared, port, on_event, &never).await
}

/// [`start`], given up when `cancel` is cancelled ([`LocalSetupError::Cancelled`]); a
/// server still loading is killed then.
pub async fn start_cancellable(
    paths: &Paths,
    prepared: &Prepared,
    port: Option<u16>,
    on_event: &(dyn Fn(ServerEvent) + Send + Sync),
    cancel: &low_providers::CancellationToken,
) -> Result<(ServerRecord, bool), LocalSetupError> {
    struct Events<'a>(&'a (dyn Fn(ServerEvent) + Send + Sync));
    impl LoadWatch for Events<'_> {
        fn event(&self, event: ServerEvent) {
            (self.0)(event)
        }
    }
    start_watched(paths, prepared, port, &Events(on_event), cancel).await
}

/// [`start_cancellable`], reporting the server's memory breakdown to `watch` too.
pub async fn start_watched(
    paths: &Paths,
    prepared: &Prepared,
    port: Option<u16>,
    watch: &dyn LoadWatch,
    cancel: &low_providers::CancellationToken,
) -> Result<(ServerRecord, bool), LocalSetupError> {
    if prepared.plan.verdict == Verdict::NoFit {
        let mut text = format!("{} does not fit on this machine.", prepared.model.id);
        for n in &prepared.plan.notes {
            text.push_str("\n  ");
            text.push_str(n);
        }
        return Err(LocalSetupError::NoFit(text));
    }
    // `--mmproj <path>`; a missing file is the manager's start error, in plain words.
    let mmproj = prepared
        .model
        .config
        .as_ref()
        .and_then(|c| c.mmproj.clone());
    let mut args = prepared.plan.server_args_with(
        &prepared.model.path,
        mmproj.as_deref(),
        Some(&prepared.probe),
    );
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
        build: build_of(&prepared.probe),
    };
    match manager(paths).ensure_watched(&spec, watch, cancel).await {
        Err(low_local::LocalError::Other(m)) if m == low_local::server::CANCELLED => {
            Err(LocalSetupError::Cancelled)
        }
        r => Ok(r?),
    }
}

/// A local target for a server record: the config's thinking and sampling (the chat
/// template's thinking controls when the config has none), and the shape's facts.
pub fn target_of(
    cfg: &Config,
    record: ServerRecord,
    owned: bool,
    shape: Option<&ModelShape>,
) -> LocalTarget {
    let configured = cfg.local_model(&record.model_id).cloned();
    let thinking = configured
        .as_ref()
        .and_then(|c| c.thinking.clone())
        .or_else(|| shape.and_then(auto_thinking));
    LocalTarget {
        owned,
        thinking,
        sampling: configured
            .as_ref()
            .map(|c| c.sampling.clone())
            .unwrap_or_default(),
        recurrent: shape.is_some_and(|s| s.is_recurrent()),
        read_tps: configured.as_ref().and_then(|c| c.read_tps),
        record,
    }
}

/// The context a local model's session plans with before its server is up, in this
/// order: the running server's `n_ctx`; a fixed `ctx` in `[[local.models]]`; the last
/// `n_ctx` a server of the model had (`<state>/local-ctx.json`); 8192. The real one
/// replaces it before any request is built.
pub fn provisional_window(
    cfg: &Config,
    paths: &Paths,
    id: &str,
    running: Option<&ServerRecord>,
) -> u32 {
    running
        .and_then(|r| r.n_ctx)
        .or_else(|| cfg.local_model(id).and_then(|m| m.ctx.fixed()))
        .or_else(|| last_ctx(paths, id))
        .filter(|n| *n > 0)
        .unwrap_or(8192)
}

fn ctx_file(paths: &Paths) -> PathBuf {
    paths.state.join("local-ctx.json")
}

fn read_ctx(paths: &Paths) -> std::collections::BTreeMap<String, u32> {
    std::fs::read_to_string(ctx_file(paths))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The last `n_ctx` a server of `id` had, as [`remember_ctx`] kept it.
pub fn last_ctx(paths: &Paths, id: &str) -> Option<u32> {
    read_ctx(paths).get(id).copied()
}

/// Keep the `n_ctx` a server of `id` came up with, for [`provisional_window`].
pub fn remember_ctx(paths: &Paths, id: &str, n_ctx: u32) {
    let mut all = read_ctx(paths);
    if n_ctx == 0 || all.get(id) == Some(&n_ctx) {
        return;
    }
    all.insert(id.to_string(), n_ctx);
    let _ = std::fs::create_dir_all(&paths.state);
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(ctx_file(paths), text);
    }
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
    Ok(target_of(cfg, record, owned, shape.as_ref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_provisional_window_prefers_what_is_known_best() {
        let home = std::env::temp_dir().join(format!("low-local-ctx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let mut cfg: Config =
            toml::from_str("[[local.models]]\nid = \"m\"\npath = \"/m.gguf\"\n").unwrap();
        assert_eq!(provisional_window(&cfg, &paths, "m", None), 8192);
        remember_ctx(&paths, "m", 16384);
        assert_eq!(last_ctx(&paths, "m"), Some(16384));
        assert_eq!(provisional_window(&cfg, &paths, "m", None), 16384);
        cfg.local.models[0].ctx = crate::config::CtxSetting::Fixed(4096);
        assert_eq!(provisional_window(&cfg, &paths, "m", None), 4096);
        let rec = ServerRecord {
            model_id: "m".into(),
            pid: 1,
            port: 1,
            api_key: String::new(),
            base_url: String::new(),
            model_path: "/m.gguf".into(),
            spec_hash: String::new(),
            log: "/m.log".into(),
            started_unix: 0,
            n_ctx: Some(32768),
        };
        assert_eq!(provisional_window(&cfg, &paths, "m", Some(&rec)), 32768);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn load_times_and_builds_are_kept_in_models_toml() {
        let home = std::env::temp_dir().join(format!("low-local-loads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let book = LoadFile::new(&paths);
        assert_eq!(book.last("bonsai-2.5-27b", "a1b2"), None);
        let t = LoadTimes {
            total_ms: 13_648,
            stages_ms: [174, 56, 5_042, 7_636, 740],
        };
        book.record("bonsai-2.5-27b", "a1b2", t);
        book.set_sse("12232 (f70247610)", false);
        // Another value over the same file, as the next process has.
        let again = LoadFile::new(&paths);
        assert_eq!(again.last("bonsai-2.5-27b", "a1b2"), Some(t));
        assert_eq!(again.last("bonsai-2.5-27b", "other"), None);
        assert_eq!(again.sse("12232 (f70247610)"), Some(false));
        assert_eq!(again.sse("13000"), None);
        let text = std::fs::read_to_string(again.path()).unwrap();
        assert!(text.contains("total_ms = 13648"), "{text}");
        // A broken file starts over.
        std::fs::write(again.path(), "[loads\n").unwrap();
        assert_eq!(again.last("bonsai-2.5-27b", "a1b2"), None);
        let _ = std::fs::remove_dir_all(&home);
    }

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
