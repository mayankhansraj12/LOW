//! [`overview`]: this machine, the configured local models (each planned against the GPU
//! budget from its own header), the llama-servers running now, and every catalog model
//! with the quick fit guess `low setup` makes before any header is read.
//!
//! The bridge answers `models.overview` with it and the desktop app's model manager draws
//! it, so both see the same thing.

use crate::catalog::{self, CatalogModel};
use crate::config::{Config, LocalModel, Paths};
use crate::local;
use crate::models::{Machine, PullPlan, model_dir};
use low_local::fit::{self, FitPlan, FitPrefs, Verdict};
use low_local::hw::{Backend, Gpu, Hardware};
use low_local::shape::{KvType, ModelShape};
use low_types::overview::{
    self as ov, CatalogEntry, Fit, InstalledModel, MemoryPlan, ModelsOverview, RepoFile, RepoFiles,
    RunningServer,
};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// llama-server's device list is asked for again after this long.
const DEVICES_TTL: Duration = Duration::from_secs(300);

/// What llama-server said about the devices and its version, by binary, and when. Keep one
/// for the life of the frontend, so the server is run at most every [`DEVICES_TTL`].
#[derive(Default)]
pub struct Devices {
    seen: Mutex<HashMap<PathBuf, (Instant, Probed)>>,
}

/// What one run of llama-server said: its devices, and its version as the machine line
/// shows it (`b6123`, else the version it printed).
#[derive(Clone, Default)]
struct Probed {
    gpus: Vec<Gpu>,
    version: Option<String>,
}

/// Why the overview could not be made.
#[derive(Debug, thiserror::Error)]
pub enum OverviewError {
    #[error("could not look at this machine")]
    Machine,
    #[error("could not read the local models")]
    Models,
}

/// The overview for `cfg`. With `machine` given (tests, `HostConfig::machine`) its free
/// memory is the budget's base and llama-server is not run; otherwise the hardware is
/// probed and llama-server, when one is found, is asked for its devices (cached in
/// `devices`). Blocking work runs off the runtime's threads.
pub async fn overview(
    cfg: &Config,
    paths: &Paths,
    machine: Option<&Machine>,
    devices: &Devices,
) -> Result<ModelsOverview, OverviewError> {
    let configured: Vec<&Path> = cfg.local.server_binary.as_deref().into_iter().collect();
    let binary = low_local::binary::discover(&configured);
    let Ok(mut hw) = tokio::task::spawn_blocking(low_local::hw::probe).await else {
        return Err(OverviewError::Machine);
    };
    // The devices llama-server lists are what the server will see. With a budget given the
    // server is not run.
    let mut server_version = None;
    if machine.is_none()
        && let Some(bin) = &binary
    {
        let probed = devices.of(bin).await;
        server_version = probed.version;
        hw = low_local::hw::with_devices(hw, probed.gpus);
    }
    let free_mib = match machine {
        Some(m) => m.free_mib,
        None => hw
            .gpu_free_mib()
            .unwrap_or(hw.ram_available / low_local::MIB),
    };
    let budget_mib = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
    let mut machine = wire_machine(&hw, budget_mib, binary.as_deref());
    machine.server_version = server_version;
    let catalog = catalog_entries(cfg, paths, free_mib, budget_mib);
    // Headers of local files and the server records: off the runtime's threads.
    let (cfg, paths) = (cfg.clone(), paths.clone());
    let listed =
        tokio::task::spawn_blocking(move || (installed(&cfg, &paths, free_mib), running(&paths)))
            .await;
    let Ok((installed, running)) = listed else {
        return Err(OverviewError::Models);
    };
    Ok(ModelsOverview {
        machine,
        installed,
        running,
        catalog,
    })
}

impl Devices {
    /// The devices llama-server listed, when a recent run is kept; never runs it.
    pub fn cached_gpus(&self) -> Option<Vec<Gpu>> {
        self.seen
            .lock()
            .unwrap()
            .values()
            .filter(|(at, _)| at.elapsed() < DEVICES_TTL)
            .map(|(_, p)| p.gpus.clone())
            .find(|g| !g.is_empty())
    }

    /// The devices and version llama-server reports, asked at most every [`DEVICES_TTL`].
    async fn of(&self, bin: &Path) -> Probed {
        if let Some((at, probed)) = self.seen.lock().unwrap().get(bin)
            && at.elapsed() < DEVICES_TTL
        {
            return probed.clone();
        }
        let probed = match low_local::binary::probe(bin).await {
            Ok(p) => Probed {
                version: p.build.map(|b| format!("b{b}")).or(p.version),
                gpus: p.devices,
            },
            Err(e) => {
                tracing::warn!("cannot ask {} for its devices: {e}", bin.display());
                Probed::default()
            }
        };
        self.seen
            .lock()
            .unwrap()
            .insert(bin.to_path_buf(), (Instant::now(), probed.clone()));
        probed
    }
}

fn backend_name(b: Backend) -> &'static str {
    match b {
        Backend::Metal => "metal",
        Backend::Cuda => "cuda",
        Backend::Vulkan => "vulkan",
        Backend::Rocm => "rocm",
        Backend::Sycl => "sycl",
        Backend::Cpu => "cpu",
        Backend::Other => "other",
    }
}

fn wire_machine(hw: &Hardware, budget_mib: u64, binary: Option<&Path>) -> ov::Machine {
    let mib = low_local::MIB;
    ov::Machine {
        os: hw.os.clone(),
        os_version: hw.os_version.clone(),
        arch: hw.arch.clone(),
        cpu: hw.cpu.clone(),
        cpu_threads: u32::try_from(hw.cpu_threads).unwrap_or(u32::MAX),
        ram_total_mb: hw.ram_total / mib,
        ram_available_mb: hw.ram_available / mib,
        apple_silicon: hw.apple_silicon,
        gpus: hw
            .gpus
            .iter()
            .map(|g| ov::Gpu {
                name: g.name.clone(),
                backend: backend_name(g.backend).to_string(),
                total_mb: g.total_mib,
                free_mb: g.free_mib,
                unified: g.unified,
            })
            .collect(),
        budget_mb: budget_mib,
        server_binary: binary.map(|p| p.display().to_string()),
        server_version: None,
    }
}

fn verdict(v: Verdict) -> Fit {
    match v {
        Verdict::Fits => Fit::Fits,
        Verdict::Tight => Fit::Tight,
        Verdict::NoFit => Fit::NoFit,
    }
}

/// The fit preferences `local::prepare` would use for this model.
fn prefs(cfg: &Config, m: &LocalModel) -> FitPrefs {
    FitPrefs {
        want_ctx: m.ctx.fixed(),
        kv: m.kv.as_deref().and_then(KvType::parse),
        read_tps: m.read_tps,
        headroom_mib: cfg.local.gpu_headroom_mib,
        flash_attn: true,
    }
}

/// A plan's memory by part: the KV cache with the sliding-window and recurrent state, so
/// the parts add up to what the plan puts on the GPU.
pub fn memory(p: &FitPlan) -> MemoryPlan {
    let e = &p.est;
    let mib = |v: f64| v.max(0.0).round() as u64;
    MemoryPlan {
        weights_mib: mib(e.weights_mib),
        kv_mib: mib(e.kv_mib + e.swa_mib + e.recurrent_mib),
        compute_mib: mib(e.compute_mib),
        budget_mib: p.budget_mib,
        ctx: p.n_ctx,
        kv: p.ctk.as_str().to_string(),
    }
}

/// Why a memory plan for a context size could not be made (`models.plan`).
#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    /// The request names no local model, or a KV type llama-server does not have.
    #[error("{0}")]
    Invalid(String),
    /// The model's header cannot be read.
    #[error("cannot read the header of {0}")]
    Unreadable(String),
    #[error("could not look at this machine")]
    Machine,
}

/// The memory `model` (a configured id, `local/<id>`, or a `.gguf` path) would take with a
/// context of `ctx` tokens and a KV cache of type `kv` (both left out: the model's
/// configured ones), planned as a start would plan it (F4-04). It reads only the model's
/// header (once per file version, see [`shape`]) and runs no program: the budget is
/// `machine`'s, else this machine's free GPU memory, with llama-server's device list when
/// `devices` has one cached.
pub async fn plan_for(
    cfg: &Config,
    paths: &Paths,
    machine: Option<&Machine>,
    devices: Option<&Devices>,
    model: &str,
    ctx: Option<u32>,
    kv: Option<&str>,
) -> Result<MemoryPlan, PlanError> {
    let id = model.strip_prefix("local/").unwrap_or(model);
    let resolved = local::resolve_model(cfg, id).map_err(|e| PlanError::Invalid(e.to_string()))?;
    let kv = match kv {
        Some(k) => Some(KvType::parse(k).ok_or_else(|| {
            PlanError::Invalid(format!("`{k}` is not a KV cache type (f16, q8_0, q4_0)"))
        })?),
        None => None,
    };
    if ctx == Some(0) {
        return Err(PlanError::Invalid(
            "the context must be at least one token".into(),
        ));
    }
    let free_mib = match machine {
        Some(m) => m.free_mib,
        None => {
            let hw = tokio::task::spawn_blocking(low_local::hw::probe)
                .await
                .map_err(|_| PlanError::Machine)?;
            let gpus = devices.and_then(|d| d.cached_gpus());
            let hw = match gpus {
                Some(g) => low_local::hw::with_devices(hw, g),
                None => hw,
            };
            hw.gpu_free_mib()
                .unwrap_or(hw.ram_available / low_local::MIB)
        }
    };
    let (p, path) = (paths.clone(), resolved.path.clone());
    let shape = tokio::task::spawn_blocking(move || shape(&p, &path))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| PlanError::Unreadable(resolved.path.display().to_string()))?;
    let mut prefs = match &resolved.config {
        Some(m) => self::prefs(cfg, m),
        None => FitPrefs {
            want_ctx: None,
            kv: None,
            read_tps: None,
            headroom_mib: cfg.local.gpu_headroom_mib,
            flash_attn: true,
        },
    };
    if ctx.is_some() {
        prefs.want_ctx = ctx;
    }
    if kv.is_some() {
        prefs.kv = kv;
    }
    Ok(memory(&fit::plan(&shape, free_mib, &prefs)))
}

/// The configured local models, each planned against `free_mib` from its own header (read
/// once per file version: see [`shape`]). The verdicts are kept for [`cached_fit`].
fn installed(cfg: &Config, paths: &Paths, free_mib: u64) -> Vec<InstalledModel> {
    cfg.local
        .models
        .iter()
        .map(|m| {
            let plan =
                shape(paths, &m.path).map(|shape| fit::plan(&shape, free_mib, &prefs(cfg, m)));
            remember_fit(paths, &m.path, plan.as_ref().map(|p| verdict(p.verdict)));
            let (fit, ctx) = match &plan {
                Some(p) => (
                    verdict(p.verdict),
                    (p.verdict != Verdict::NoFit).then_some(p.n_ctx),
                ),
                None => (Fit::Unknown, None),
            };
            InstalledModel {
                id: m.id.clone(),
                model: format!("local/{}", m.id),
                path: m.path.display().to_string(),
                bytes: std::fs::metadata(&m.path).map_or(0, |md| md.len()),
                source: m.source.clone(),
                fit,
                ctx,
                plan: plan.as_ref().map(memory),
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// GGUF headers, read once per file version
// ---------------------------------------------------------------------------------------

/// What a model file's header said, and the fit last planned from it, for one version of
/// the file (its size and modification time).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Meta {
    path: PathBuf,
    size: u64,
    /// Modification time, in nanoseconds since the Unix epoch.
    mtime: u128,
    shape: ModelShape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fit: Option<Fit>,
}

/// The headers known, by cache file (`<cache>/gguf-meta.json`), then by model file.
type MetaCache = HashMap<PathBuf, HashMap<PathBuf, Meta>>;

static METAS: Mutex<Option<MetaCache>> = Mutex::new(None);

fn meta_file(paths: &Paths) -> PathBuf {
    paths.cache.join("gguf-meta.json")
}

/// A file's size and modification time, which say whether a kept header is still its.
fn version(path: &Path) -> Option<(u64, u128)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((md.len(), mtime))
}

/// Run `f` on the kept headers of `paths`, read from the cache file the first time.
fn with_metas<R>(paths: &Paths, f: impl FnOnce(&mut HashMap<PathBuf, Meta>) -> R) -> R {
    let file = meta_file(paths);
    let mut all = METAS.lock().unwrap();
    let all = all.get_or_insert_with(HashMap::new);
    let metas = all.entry(file.clone()).or_insert_with(|| {
        std::fs::read_to_string(&file)
            .ok()
            .and_then(|t| serde_json::from_str::<Vec<Meta>>(&t).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|m| (m.path.clone(), m))
            .collect()
    });
    f(metas)
}

fn save_metas(paths: &Paths, metas: &HashMap<PathBuf, Meta>) {
    let mut list: Vec<&Meta> = metas.values().collect();
    list.sort_by(|a, b| a.path.cmp(&b.path));
    if let Ok(text) = serde_json::to_string(&list) {
        let _ = std::fs::create_dir_all(&paths.cache);
        let _ = std::fs::write(meta_file(paths), text);
    }
}

/// The shape of the model file at `path` as its header says, when it was read before and
/// the file has not changed since. Never reads the file itself.
pub fn cached_shape(paths: &Paths, path: &Path) -> Option<ModelShape> {
    let (size, mtime) = version(path)?;
    with_metas(paths, |m| {
        m.get(path)
            .filter(|k| k.size == size && k.mtime == mtime)
            .map(|k| k.shape.clone())
    })
}

/// The shape of the model file at `path`: read from its header once per version of the
/// file, then kept in memory and in `<cache>/gguf-meta.json`. `None` when it cannot be
/// read.
pub fn shape(paths: &Paths, path: &Path) -> Option<ModelShape> {
    if let Some(s) = cached_shape(paths, path) {
        return Some(s);
    }
    let (size, mtime) = version(path)?;
    let shape = ModelShape::from_meta(&low_local::gguf::read_meta(path).ok()?);
    with_metas(paths, |m| {
        m.insert(
            path.to_path_buf(),
            Meta {
                path: path.to_path_buf(),
                size,
                mtime,
                shape: shape.clone(),
                fit: None,
            },
        );
        save_metas(paths, m);
    });
    Some(shape)
}

/// Keep the fit last planned for the model file at `path` (`None`: its header could not
/// be read, so nothing is kept).
fn remember_fit(paths: &Paths, path: &Path, fit: Option<Fit>) {
    with_metas(paths, |m| {
        if let Some(k) = m.get_mut(path)
            && k.fit != fit
        {
            k.fit = fit;
            save_metas(paths, m);
        }
    });
}

/// The fit last planned for the model file at `path` (by the model overview), while the
/// file is unchanged. Reads no model file.
pub fn cached_fit(paths: &Paths, path: &Path) -> Option<Fit> {
    let (size, mtime) = version(path)?;
    with_metas(paths, |m| {
        m.get(path)
            .filter(|k| k.size == size && k.mtime == mtime)
            .and_then(|k| k.fit)
    })
}

/// The parent of a process, when it can be found.
fn parent_of(pid: u32) -> Option<u32> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};
    let pid = Pid::from_u32(pid);
    let mut sys = System::new_with_specifics(RefreshKind::nothing()).ok()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing(),
    );
    sys.process(pid)?.parent().map(|p| p.as_u32())
}

/// The last `n` lines of a log file, read from its last 64 KiB.
fn tail(path: &Path, n: usize) -> Vec<String> {
    const WINDOW: u64 = 64 * 1024;
    let read = || -> std::io::Result<(String, bool)> {
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(WINDOW)))?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        Ok((String::from_utf8_lossy(&buf).into_owned(), len > WINDOW))
    };
    let Ok((text, cut)) = read() else {
        return Vec::new();
    };
    let lines: Vec<&str> = text.lines().collect();
    // A window that starts inside the file may start inside a line.
    let from = lines.len().saturating_sub(n).max(usize::from(cut));
    lines
        .get(from..)
        .unwrap_or_default()
        .iter()
        .map(|l| l.to_string())
        .collect()
}

/// The llama-servers running now. A server this process started is its child; one a
/// terminal `low` started, or one left by a process that has quit, is not.
fn running(paths: &Paths) -> Vec<RunningServer> {
    let me = std::process::id();
    local::manager(paths)
        .list()
        .into_iter()
        .map(|r| RunningServer {
            owned: parent_of(r.pid) == Some(me),
            model: r.model_id,
            pid: r.pid,
            port: r.port,
            ctx: r.n_ctx,
            started: i64::try_from(r.started_unix).unwrap_or(i64::MAX),
            log_tail: tail(&r.log, ov::LOG_TAIL),
            log: Some(r.log.display().to_string()),
            memory: None,
            sessions: Vec::new(),
            holder: None,
            queued: Vec::new(),
        })
        .collect()
}

/// The quick guess `low setup` makes before any header is read
/// ([`CatalogModel::likely_fits`]), `tight` when it would not fit in 95% of the budget,
/// the margin the fit planner calls tight, and `unknown` when nothing is known of the
/// memory.
fn quick_fit(m: &CatalogModel, free_mib: u64, budget_mib: u64) -> Fit {
    if free_mib == 0 {
        Fit::Unknown
    } else if !m.likely_fits(budget_mib) {
        Fit::NoFit
    } else if !m.likely_fits(budget_mib * 95 / 100) {
        Fit::Tight
    } else {
        Fit::Fits
    }
}

/// A catalog model is installed when a configured model came from its repo.
fn from_repo(paths: &Paths, m: &LocalModel, repo: &str) -> bool {
    let marker = format!("/{repo}/");
    m.path.starts_with(model_dir(paths, repo))
        || m.source.as_deref().is_some_and(|s| s.contains(&marker))
}

fn catalog_entries(
    cfg: &Config,
    paths: &Paths,
    free_mib: u64,
    budget_mib: u64,
) -> Vec<CatalogEntry> {
    catalog::models()
        .iter()
        .map(|m| CatalogEntry {
            ctx: m.ctx,
            tags: m.tags(),
            id: m.id.clone(),
            name: m.name.clone(),
            about: m.about.clone(),
            license: m.license.clone(),
            repo: m.repo.clone(),
            smallest_gb: m.smallest_gb,
            fit: quick_fit(m, free_mib, budget_mib),
            installed: cfg
                .local
                .models
                .iter()
                .any(|l| from_repo(paths, l, &m.repo)),
        })
        .collect()
}

/// A pull plan as the catalog's file table shows it.
pub fn repo_files(plan: &PullPlan) -> RepoFiles {
    RepoFiles {
        repo: plan.repo.clone(),
        files: plan
            .choices
            .iter()
            .map(|c| {
                let (fit, ctx, kv) = match &c.fit {
                    Some(p) => (
                        verdict(p.verdict),
                        (p.verdict != Verdict::NoFit).then_some(p.n_ctx),
                        (p.ctk != KvType::F16).then(|| p.ctk.as_str().to_string()),
                    ),
                    None => (Fit::Unknown, None, None),
                };
                RepoFile {
                    label: c.label.clone(),
                    size: c.size,
                    fit,
                    ctx,
                    kv,
                }
            })
            .collect(),
        recommended: plan.recommended,
        target_ctx: plan.assessment.as_ref().map(|a| a.target_ctx),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_plan_for_a_context_reads_only_the_header() {
        let home = std::env::temp_dir().join(format!("low-plan-for-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join("tiny.gguf");
        std::fs::write(&file, crate::testserver::model_bytes(0)).unwrap();
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        let cfg: Config = toml::from_str(&format!(
            "[[local.models]]\nid = \"tiny\"\npath = {}\n",
            toml::Value::String(file.display().to_string())
        ))
        .unwrap();
        let machine = Machine {
            free_mib: 8_000,
            about: "a test machine".into(),
        };
        let plan = |ctx, kv| plan_for(&cfg, &paths, Some(&machine), None, "local/tiny", ctx, kv);
        let small = plan(Some(1024), None).await.unwrap();
        let large = plan(Some(4096), None).await.unwrap();
        assert_eq!((small.ctx, large.ctx), (1024, 4096));
        assert!(large.kv_mib > small.kv_mib, "{small:?} {large:?}");
        assert_eq!(small.weights_mib, large.weights_mib);
        assert_eq!(small.budget_mib, 8_000 - cfg.local.gpu_headroom_mib);
        let q8 = plan(Some(4096), Some("q8_0")).await.unwrap();
        assert_eq!(q8.kv, "q8_0");
        assert!(q8.kv_mib <= large.kv_mib);
        assert!(matches!(
            plan(None, Some("q3")).await,
            Err(PlanError::Invalid(_))
        ));
        assert!(matches!(
            plan_for(&cfg, &paths, Some(&machine), None, "nonesuch", None, None).await,
            Err(PlanError::Invalid(_))
        ));
        std::fs::write(&file, b"not a model").unwrap();
        assert!(matches!(
            plan(Some(1024), None).await,
            Err(PlanError::Unreadable(_))
        ));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn catalog_fits_follow_the_setup_guess() {
        let m = |gb: f64| CatalogModel {
            id: "m".into(),
            repo: "o/m".into(),
            name: "M".into(),
            about: String::new(),
            license: String::new(),
            smallest_gb: gb,
            tags: Vec::new(),
            ctx: None,
            mmproj: None,
            mmproj_gb: None,
        };
        // An 8 GB Mac: 5461 MiB for the GPU, 1024 of it kept free.
        let (free, budget) = (5461, 4437);
        assert_eq!(quick_fit(&m(1.5), free, budget), Fit::Fits);
        assert_eq!(quick_fit(&m(2.0), free, budget), Fit::Fits);
        assert_eq!(quick_fit(&m(3.0), free, budget), Fit::Tight);
        assert_eq!(quick_fit(&m(3.4), free, budget), Fit::NoFit);
        assert_eq!(quick_fit(&m(1.5), 0, 0), Fit::Unknown);
    }

    #[test]
    fn a_header_is_read_once_per_version_of_the_file() {
        let home = std::env::temp_dir().join(format!("low-gguf-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let h = home.clone();
        let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
        std::fs::create_dir_all(&home).unwrap();
        let file = home.join("tiny.gguf");
        std::fs::write(&file, crate::testserver::model_bytes(0)).unwrap();

        assert!(cached_shape(&paths, &file).is_none(), "never read yet");
        let s = shape(&paths, &file).expect("a header");
        assert_eq!(cached_shape(&paths, &file), Some(s.clone()));
        assert!(meta_file(&paths).is_file(), "kept on disk");
        remember_fit(&paths, &file, Some(Fit::Fits));
        assert_eq!(cached_fit(&paths, &file), Some(Fit::Fits));

        // Another process (the cache file only) knows it too.
        METAS
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .remove(&meta_file(&paths));
        assert_eq!(cached_shape(&paths, &file), Some(s));
        assert_eq!(cached_fit(&paths, &file), Some(Fit::Fits));

        // A changed file is read again.
        std::fs::write(&file, crate::testserver::model_bytes(1000)).unwrap();
        assert!(cached_shape(&paths, &file).is_none());
        assert!(cached_fit(&paths, &file).is_none());
        assert!(shape(&paths, &file).is_some());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_log_tail_keeps_the_last_lines() {
        let dir = std::env::temp_dir().join(format!("low-tail-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("m.log");
        let text: String = (1..=80).map(|i| format!("line {i}\n")).collect();
        std::fs::write(&log, text).unwrap();
        let got = tail(&log, 50);
        assert_eq!(got.len(), 50);
        assert_eq!(got[0], "line 31");
        assert_eq!(got[49], "line 80");
        assert!(tail(&dir.join("none.log"), 50).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The version the machine line shows comes from the same run as the devices, and is
    /// kept as long as they are.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_server_version_is_asked_with_the_devices_and_kept() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("low-devices-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let runs = dir.join("runs");
        let bin = dir.join("llama-server");
        std::fs::write(
            &bin,
            format!(
                "#!/bin/sh\necho x >> '{}'\n[ \"$1\" = --version ] && echo 'version: 6123 (abc1234)'\nexit 0\n",
                runs.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let devices = Devices::default();
        let first = devices.of(&bin).await;
        assert_eq!(first.version.as_deref(), Some("b6123"));
        let asked = std::fs::read_to_string(&runs).unwrap().lines().count();
        assert_eq!(devices.of(&bin).await.version.as_deref(), Some("b6123"));
        assert_eq!(
            std::fs::read_to_string(&runs).unwrap().lines().count(),
            asked,
            "not run again"
        );
        assert_eq!(devices.of(&dir.join("missing")).await.version, None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
