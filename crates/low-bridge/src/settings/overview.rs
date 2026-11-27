//! `models.overview`: this machine, the configured local models (each planned against the
//! GPU budget from its own header), the llama-servers running now, and every catalog
//! model with the quick fit guess `low setup` makes before any header is read.

use crate::dispatch::{Ctx, Reply};
use crate::wire::{
    self, CatalogEntry, ErrorKind, Fit, InstalledModel, ModelsOverview, RunningServer,
};
use low_core::catalog::{self, CatalogModel};
use low_core::config::{Config, LocalModel, Paths};
use low_core::{local, models};
use low_local::fit::{self, FitPrefs, Verdict};
use low_local::hw::{Backend, Gpu, Hardware};
use low_local::shape::{KvType, ModelShape};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// llama-server's device list is asked for again after this long.
const DEVICES_TTL: Duration = Duration::from_secs(300);

/// What llama-server said about the devices, by binary, and when.
#[derive(Default)]
struct Devices {
    seen: Mutex<HashMap<PathBuf, (Instant, Vec<Gpu>)>>,
}

pub(super) async fn overview(ctx: &Arc<Ctx>) -> Reply {
    let cfg = ctx.host.config();
    let paths = ctx.host.paths().clone();
    let configured: Vec<&Path> = cfg.local.server_binary.as_deref().into_iter().collect();
    let binary = low_local::binary::discover(&configured);
    let Ok(mut hw) = tokio::task::spawn_blocking(low_local::hw::probe).await else {
        return Reply::error(ErrorKind::Io, "could not look at this machine");
    };
    // The devices llama-server lists are what the server will see. With a budget given
    // (`HostConfig::machine`, for tests) the server is not run.
    if ctx.machine.is_none()
        && let Some(bin) = &binary
    {
        hw = low_local::hw::with_devices(hw, devices(ctx, bin).await);
    }
    let free_mib = match &ctx.machine {
        Some(m) => m.free_mib,
        None => hw
            .gpu_free_mib()
            .unwrap_or(hw.ram_available / low_local::MIB),
    };
    let budget_mib = free_mib.saturating_sub(cfg.local.gpu_headroom_mib);
    let machine = wire_machine(&hw, budget_mib, binary.as_deref());
    let catalog = catalog_entries(&cfg, &paths, free_mib, budget_mib);
    // Headers of local files and the server records: off the runtime's threads.
    let listed =
        tokio::task::spawn_blocking(move || (installed(&cfg, free_mib), running(&paths))).await;
    let Ok((installed, running)) = listed else {
        return Reply::error(ErrorKind::Io, "could not read the local models");
    };
    Reply::ok(&ModelsOverview {
        machine,
        installed,
        running,
        catalog,
    })
}

/// The devices llama-server reports, asked at most every [`DEVICES_TTL`].
async fn devices(ctx: &Ctx, bin: &Path) -> Vec<Gpu> {
    let cache = ctx.state::<Devices>();
    if let Some((at, gpus)) = cache.seen.lock().unwrap().get(bin)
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
    cache
        .seen
        .lock()
        .unwrap()
        .insert(bin.to_path_buf(), (Instant::now(), gpus.clone()));
    gpus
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

fn wire_machine(hw: &Hardware, budget_mib: u64, binary: Option<&Path>) -> wire::Machine {
    let mib = low_local::MIB;
    wire::Machine {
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
            .map(|g| wire::Gpu {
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

/// The llama-servers running now. A server this host started is its child process; one a
/// terminal `low` started, or one left by a host that has quit, is not.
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
    m.path.starts_with(models::model_dir(paths, repo))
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
}
