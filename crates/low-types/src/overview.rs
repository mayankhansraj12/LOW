//! What the model manager shows: this machine, the configured local models and how each
//! fits, the llama-servers running now, and the catalog with a quick fit guess.
//!
//! `low_core::models::overview` builds a [`ModelsOverview`]; the bridge answers
//! `models.overview` with it, so these types are written as protocol 1 says
//! (`docs/bridge-protocol.md` 12): every field that is not an `Option` is always present,
//! and an `Option` is left out when it is `None`. Fields marked `#[serde(skip)]` are for
//! frontends in the same process only; the protocol does not carry them (ui-spec.md 11.4).

use crate::ids::SessionId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelsOverview {
    pub machine: Machine,
    pub installed: Vec<InstalledModel>,
    pub running: Vec<RunningServer>,
    pub catalog: Vec<CatalogEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Machine {
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub cpu: String,
    pub cpu_threads: u32,
    pub ram_total_mb: u64,
    pub ram_available_mb: u64,
    pub apple_silicon: bool,
    pub gpus: Vec<Gpu>,
    /// Memory a local model may use, after the headroom left for the system.
    pub budget_mb: u64,
    /// The llama-server LOW would start, if one was found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_binary: Option<String>,
    /// That llama-server's version as the machine line shows it: `b6123` (its build), else
    /// the version it printed. Left out when unknown, e.g. no server was found or asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_version: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gpu {
    pub name: String,
    /// `metal`, `cuda`, `vulkan`, `rocm`, `sycl`, `cpu` or `other`.
    pub backend: String,
    pub total_mb: u64,
    pub free_mb: u64,
    /// Shares memory with the CPU.
    pub unified: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InstalledModel {
    /// The id in config.toml, e.g. `granite-4.2-3b`.
    pub id: String,
    /// The model to choose, e.g. `local/granite-4.2-3b`.
    pub model: String,
    pub path: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub fit: Fit,
    /// The context the fit planner would choose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<u32>,
    /// What it would take of the budget, by part, as starting it now would plan it; `None`
    /// when the file's header cannot be read (ui-spec.md 11.4 D8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<MemoryPlan>,
}

/// A fit plan's memory, in MiB, against the budget it was planned with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryPlan {
    pub weights_mib: u64,
    /// The KV cache, with the sliding-window and recurrent state.
    pub kv_mib: u64,
    pub compute_mib: u64,
    /// GPU memory free less the headroom.
    pub budget_mib: u64,
    pub ctx: u32,
    /// The KV cache type, e.g. `q8_0`.
    pub kv: String,
}

impl MemoryPlan {
    pub fn used_mib(&self) -> u64 {
        self.weights_mib + self.kv_mib + self.compute_mib
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunningServer {
    /// The local model id.
    pub model: String,
    pub pid: u32,
    pub port: u16,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<u32>,
    /// Unix seconds.
    pub started: i64,
    /// Started by this host, so it stops at shutdown (unless `keep_alive = "always"`).
    pub owned: bool,
    /// The server's log file. In process only.
    #[serde(skip)]
    pub log: Option<String>,
    /// Its last lines, oldest first (at most [`LOG_TAIL`]). In process only.
    #[serde(skip)]
    pub log_tail: Vec<String>,
    /// The memory it was planned with, by part (ui-spec.md 11.4 D8); `None` when not
    /// known, e.g. a server another process started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<MemoryPlan>,
    /// The open sessions that use this model, in the order they opened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<SessionId>,
    /// The session whose turn has the model now, when one has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holder: Option<SessionId>,
    /// Sessions waiting for the model, first in line first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<SessionId>,
}

/// How many lines of a server's log the overview keeps (ui-spec.md 6.5, Running).
pub const LOG_TAIL: usize = 50;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub about: String,
    pub license: String,
    /// Hugging Face repo, `owner/name`.
    pub repo: String,
    /// Smallest quantised file, in GB.
    pub smallest_gb: f64,
    pub fit: Fit,
    pub installed: bool,
    /// Filter tags: `small`, `coding`, `vision`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// The context size the catalog suggests, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<u32>,
}

/// Whether a model fits this machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Fits,
    /// Fits, with little room to spare.
    Tight,
    NoFit,
    /// Not checked yet (no header read).
    Unknown,
}

/// The files a repository offers and how each would run here: what opening a catalog row
/// shows (ui-spec.md 6.5, Catalog), and the answer to `models.files`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RepoFiles {
    pub repo: String,
    pub files: Vec<RepoFile>,
    /// The file LOW recommends, as an index into `files`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended: Option<usize>,
    /// The context LOW aims for with this model, when the header was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_ctx: Option<u32>,
}

/// One file (or set of split parts) of a repository.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RepoFile {
    /// `file.gguf`, or `first-part.gguf (3 parts)`.
    pub label: String,
    pub size: u64,
    /// `unknown` when the header could not be read.
    pub fit: Fit,
    /// The context it would run with; `None` when it does not fit or is not known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ctx: Option<u32>,
    /// The KV cache type, when it is not `f16`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kv: Option<String>,
}
