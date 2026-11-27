//! Hardware probe.
//!
//! The GPU budget comes from `llama-server --list-devices` whenever a binary is known:
//! that is exactly what the server will see on Metal, CUDA or Vulkan. Fallbacks are
//! `nvidia-smi` and, on Apple Silicon, a fraction of RAM adjusted by `iogpu.wired_limit_mb`.
//! LOW never runs `sudo`; when a plan needs a higher wired limit it prints the command.

use serde::{Deserialize, Serialize};
use sysinfo::{CpuRefreshKind, MemoryRefreshKind, RefreshKind, System};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    Metal,
    Cuda,
    Vulkan,
    Rocm,
    Sycl,
    Cpu,
    Other,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    /// Device id as llama.cpp names it, e.g. `MTL0`, `CUDA0`.
    pub id: String,
    pub name: String,
    pub backend: Backend,
    pub total_mib: u64,
    pub free_mib: u64,
    /// Shares memory with the CPU (Apple Silicon, integrated GPUs).
    pub unified: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hardware {
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub cpu: String,
    pub cpu_threads: usize,
    pub ram_total: u64,
    pub ram_available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub apple_silicon: bool,
    pub gpus: Vec<Gpu>,
}

impl Hardware {
    /// Largest single-device GPU budget in MiB (free memory).
    pub fn gpu_free_mib(&self) -> Option<u64> {
        self.gpus
            .iter()
            .filter(|g| g.backend != Backend::Cpu)
            .map(|g| g.free_mib)
            .max()
    }
}

/// Probe CPU, RAM and swap. GPUs are filled in by [`with_devices`] or [`fallback_gpus`].
pub fn probe() -> Hardware {
    let sys = System::new_with_specifics(
        RefreshKind::nothing()
            .with_memory(MemoryRefreshKind::everything())
            .with_cpu(CpuRefreshKind::nothing()),
    )
    .ok();
    let cpus = sys.as_ref().map(|s| s.cpus()).unwrap_or_default();
    let cpu = cpus
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();
    let arch = std::env::consts::ARCH.to_string();
    let os = std::env::consts::OS.to_string();
    let apple_silicon = os == "macos" && arch == "aarch64";
    let mem = |f: fn(&System) -> u64| sys.as_ref().map(f).unwrap_or(0);
    let mut hw = Hardware {
        os_version: System::long_os_version().unwrap_or_else(|_| os.clone()),
        os,
        arch,
        cpu,
        cpu_threads: cpus
            .len()
            .max(std::thread::available_parallelism().map_or(1, |n| n.get())),
        ram_total: mem(System::total_memory),
        ram_available: mem(System::available_memory),
        swap_total: mem(System::total_swap),
        swap_used: mem(System::used_swap),
        apple_silicon,
        gpus: Vec::new(),
    };
    hw.gpus = fallback_gpus(&hw);
    hw
}

/// Replace the GPU list with what the llama.cpp binary reported.
pub fn with_devices(mut hw: Hardware, devices: Vec<Gpu>) -> Hardware {
    if !devices.is_empty() {
        hw.gpus = devices;
    }
    hw
}

/// GPU guesses when no llama.cpp binary is available.
pub fn fallback_gpus(hw: &Hardware) -> Vec<Gpu> {
    if hw.apple_silicon {
        let ram_mib = hw.ram_total / crate::MIB;
        let wired = sysctl_u64("iogpu.wired_limit_mb").filter(|&v| v > 0);
        let total = wired.unwrap_or(ram_mib * 70 / 100);
        return vec![Gpu {
            id: "MTL0".into(),
            name: if hw.cpu.is_empty() {
                "Apple GPU".into()
            } else {
                hw.cpu.clone()
            },
            backend: Backend::Metal,
            total_mib: total,
            free_mib: total,
            unified: true,
        }];
    }
    nvidia_smi().unwrap_or_default()
}

fn sysctl_u64(name: &str) -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .arg("-n")
        .arg(name)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

fn nvidia_smi() -> Option<Vec<Gpu>> {
    let out = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=name,memory.total,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let gpus = text
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let mut parts = line.split(',').map(str::trim);
            let name = parts.next()?.to_string();
            let total = parts.next()?.parse().ok()?;
            let free = parts.next()?.parse().ok()?;
            Some(Gpu {
                id: format!("CUDA{i}"),
                name,
                backend: Backend::Cuda,
                total_mib: total,
                free_mib: free,
                unified: false,
            })
        })
        .collect();
    Some(gpus)
}

/// Parse `llama-server --list-devices` output, e.g.
/// `  MTL0: Apple M5 (12124 MiB, 12123 MiB free)`.
pub fn parse_list_devices(text: &str) -> Vec<Gpu> {
    text.lines().filter_map(parse_device_line).collect()
}

fn parse_device_line(line: &str) -> Option<Gpu> {
    let line = line.trim();
    let (id, rest) = line.split_once(':')?;
    let id = id.trim();
    if id.is_empty() || id.contains(' ') || !id.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let open = rest.rfind('(')?;
    let name = rest[..open].trim().to_string();
    let inner = rest[open + 1..].trim_end().strip_suffix(')')?;
    let (total, free) = inner.split_once(',')?;
    let total_mib = total.trim().strip_suffix("MiB")?.trim().parse().ok()?;
    let free_mib = free
        .trim()
        .strip_suffix("free")?
        .trim()
        .strip_suffix("MiB")?
        .trim()
        .parse()
        .ok()?;
    let upper = id.to_ascii_uppercase();
    let backend = if upper.starts_with("MTL") || upper.starts_with("METAL") {
        Backend::Metal
    } else if upper.starts_with("CUDA") {
        Backend::Cuda
    } else if upper.starts_with("VULKAN") {
        Backend::Vulkan
    } else if upper.starts_with("ROCM") || upper.starts_with("HIP") {
        Backend::Rocm
    } else if upper.starts_with("SYCL") {
        Backend::Sycl
    } else if upper.starts_with("CPU") {
        Backend::Cpu
    } else {
        Backend::Other
    };
    let unified = backend == Backend::Metal;
    Some(Gpu {
        id: id.to_string(),
        name,
        backend,
        total_mib,
        free_mib,
        unified,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_metal_and_cuda_device_lines() {
        let out = "Available devices:\n  MTL0: Apple M5 (12124 MiB, 12123 MiB free)\n  CUDA0: NVIDIA GeForce RTX 3080 (10240 MiB, 9800 MiB free)\nsomething else: (x)\n";
        let gpus = parse_list_devices(out);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].id, "MTL0");
        assert_eq!(gpus[0].name, "Apple M5");
        assert_eq!(gpus[0].backend, Backend::Metal);
        assert_eq!(gpus[0].total_mib, 12124);
        assert_eq!(gpus[0].free_mib, 12123);
        assert!(gpus[0].unified);
        assert_eq!(gpus[1].backend, Backend::Cuda);
        assert_eq!(gpus[1].free_mib, 9800);
    }

    #[test]
    fn probe_reports_memory() {
        let hw = probe();
        assert!(hw.ram_total > 0);
        assert!(hw.cpu_threads > 0);
    }
}
