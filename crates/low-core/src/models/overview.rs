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

/// What llama-server said about the devices, by binary, and when. Keep one for the life of
/// the frontend, so the server is run at most every [`DEVICES_TTL`].
#[derive(Default)]
pub struct Devices {
    seen: Mutex<HashMap<PathBuf, (Instant, Vec<Gpu>)>>,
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
    if machine.is_none()
        && let Some(bin) = &binary
    {
        hw = low_local::hw::with_devices(hw, devices.of(bin).await);
    }
    let free_mib = match machine {
        Some(m) => m.free_mib,
        None => hw
            .gpu_free_mib()
            .unwrap_or(hw.ram_available / low_local::MIB),
    };
    let budget_mib = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
    let machine = wire_machine(&hw, budget_mib, binary.as_deref());
    let catalog = catalog_entries(cfg, paths, free_mib, budget_mib);
    // Headers of local files and the server records: off the runtime's threads.
    let (cfg, paths) = (cfg.clone(), paths.clone());
    let listed =
        tokio::task::spawn_blocking(move || (installed(&cfg, free_mib), running(&paths))).await;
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
    /// The devices llama-server reports, asked at most every [`DEVICES_TTL`].
    async fn of(&self, bin: &Path) -> Vec<Gpu> {
        if let Some((at, gpus)) = self.seen.lock().unwrap().get(bin)
            && at.elapsed() < DEVICES_TTL
        {
            return gpus.clone();
        }
        let gpus = match low_local::binary::probe(bin).await {
            Ok(p) => p.devices,
            Err(e) => {
                tracing::warn!("cannot ask {} for its devices: {e}", bin.display());
                Vec::new()
            }
        };
        self.seen
            .lock()
            .unwrap()
            .insert(bin.to_path_buf(), (Instant::now(), gpus.clone()));
        gpus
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
fn memory(p: &FitPlan) -> MemoryPlan {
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

/// The configured local models, each planned against `free_mib` from its own header.
fn installed(cfg: &Config, free_mib: u64) -> Vec<InstalledModel> {
    cfg.local
        .models
        .iter()
        .map(|m| {
            let plan = low_local::gguf::read_meta(&m.path)
                .ok()
                .map(|meta| fit::plan(&ModelShape::from_meta(&meta), free_mib, &prefs(cfg, m)));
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

    #[test]
    fn catalog_fits_follow_the_setup_guess() {
        let m = |gb: f64| CatalogModel {
            id: "m".into(),
            repo: "o/m".into(),
            name: "M".into(),
            about: String::new(),
            license: String::new(),
            smallest_gb: gb,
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
}
