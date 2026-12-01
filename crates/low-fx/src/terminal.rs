//! The terminal's settings area's own reads (`TerminalEffect`).

use crate::Env;
use low_core::config::Paths;
use low_view::app::{MemoryFile, StoreUsage, Swept, TerminalEffect, TerminalOutcome};
use std::path::Path;

/// About four characters a token, as the context meter counts a file before it is sent.
fn tokens_in(path: &Path) -> Option<u32> {
    let len = std::fs::metadata(path).ok()?.len();
    Some(u32::try_from(len.div_ceil(4)).unwrap_or(u32::MAX))
}

/// The memory files LOW would read in `cwd`, in its order: the global one (said "not
/// there" when missing), the folders' own, and `LOW.local.md` (said when missing).
fn memory_files(env: &Env, cwd: &Path) -> Vec<MemoryFile> {
    let paths = env.host.paths();
    let cfg = env.host.config();
    let global = paths.global_memory();
    let found = low_core::memory::discover(&global, cwd, &cfg.memory);
    let pretty = |p: &Path| match p.strip_prefix(cwd) {
        Ok(rel) if p != global => rel.display().to_string(),
        _ => Paths::pretty(p),
    };
    let mut out = Vec::new();
    if !found.contains(&global) {
        out.push(MemoryFile {
            path: Paths::pretty(&global),
            tokens: None,
        });
    }
    out.extend(found.iter().map(|p| MemoryFile {
        path: pretty(p),
        tokens: tokens_in(p),
    }));
    let local = cwd.join("LOW.local.md");
    if !found.contains(&local) {
        out.push(MemoryFile {
            path: "LOW.local.md".into(),
            tokens: None,
        });
    }
    out
}

pub(crate) fn run(env: &Env, effect: TerminalEffect) -> TerminalOutcome {
    let host = &env.host;
    let paths = host.paths();
    match effect {
        TerminalEffect::Layers(folder) => {
            let project = folder.or_else(|| env.project.clone());
            let mut layers = low_core::settings::layers(paths, project.as_deref());
            layers.flags = env.flags.clone();
            TerminalOutcome::Layers(Box::new(layers))
        }
        TerminalEffect::Storage => {
            let live = low_core::attach::live_blobs(paths);
            let u = host.files().usage(&live);
            TerminalOutcome::Storage(Ok(StoreUsage {
                files: u.files,
                bytes: u.bytes,
                unused_files: u.unused_files,
                unused_bytes: u.unused_bytes,
            }))
        }
        TerminalEffect::CleanUp => {
            let live = low_core::attach::live_blobs(paths);
            let s = host.files().sweep(&live);
            TerminalOutcome::CleanedUp(Ok(Swept {
                removed: s.removed,
                bytes: s.bytes,
            }))
        }
        TerminalEffect::MemoryFiles(cwd) => TerminalOutcome::MemoryFiles(memory_files(env, &cwd)),
        TerminalEffect::Acks => {
            TerminalOutcome::Acks(low_core::acks::Acks::load(paths).folders().count())
        }
        // Run on the runtime by the executor (it may start llama-server).
        TerminalEffect::Doctor => TerminalOutcome::Doctor(String::new()),
    }
}
