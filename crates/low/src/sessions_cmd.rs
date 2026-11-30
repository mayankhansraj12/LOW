//! `low sessions`, `low sessions fork`, `low export`, and resolving `-c` / `--resume`.

use crate::cli::{Cli, ExportFormat};
use anyhow::{Context, bail};
use low_core::config::Paths;
use low_core::session::{self, LoadedSession};
use std::path::PathBuf;
use std::process::ExitCode;

pub fn project_dir(paths: &Paths) -> anyhow::Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    Ok(paths
        .sessions_dir()
        .join(low_core::engine::project_key(&cwd)))
}

fn find(paths: &Paths, id: &str) -> anyhow::Result<PathBuf> {
    let p = PathBuf::from(id);
    if p.extension().is_some_and(|x| x == "jsonl") && p.is_file() {
        return Ok(p);
    }
    let dir = project_dir(paths)?;
    let exact = dir.join(format!("{id}.jsonl"));
    if exact.is_file() {
        return Ok(exact);
    }
    // Unique prefix match.
    let matches: Vec<_> = session::list(&dir)
        .into_iter()
        .filter(|s| s.id.starts_with(id))
        .collect();
    match matches.len() {
        1 => Ok(matches[0].path.clone()),
        0 => bail!("no session `{id}` in this folder (see `low sessions`)"),
        n => bail!("`{id}` matches {n} sessions; give more of the id"),
    }
}

/// The session to resume for `-c` / `--resume`, if any.
pub fn resume_target(cli: &Cli, paths: &Paths) -> anyhow::Result<Option<LoadedSession>> {
    let path = if let Some(id) = &cli.resume {
        Some(find(paths, id)?)
    } else if cli.continue_last {
        match session::list(&project_dir(paths)?).into_iter().next() {
            Some(s) => Some(s.path),
            None => bail!("no previous session in this folder"),
        }
    } else {
        None
    };
    match path {
        Some(p) => Ok(Some(
            session::load(&p).with_context(|| format!("cannot read {}", p.display()))?,
        )),
        None => Ok(None),
    }
}

fn ago(t: std::time::SystemTime) -> String {
    let secs = t.elapsed().map(|d| d.as_secs()).unwrap_or(0);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

pub fn list(paths: &Paths) -> anyhow::Result<ExitCode> {
    let all = session::list(&project_dir(paths)?);
    if all.is_empty() {
        println!("no sessions in this folder yet");
        return Ok(ExitCode::SUCCESS);
    }
    for s in all.iter().take(30) {
        println!(
            "{:<24} {:>9}  {:>3} turns  {}",
            s.id,
            ago(s.modified),
            s.turns,
            s.title
        );
    }
    println!("\nresume with: low --resume <id>   (or `low -c` for the latest)");
    Ok(ExitCode::SUCCESS)
}

/// `low sessions fork ID [--at ITEM]`: a new session from a saved one, up to an item
/// (HOST fills `low_core::fork::fork`; until then it says it is not built).
pub fn fork(paths: &Paths, id: &str, at: Option<u64>) -> anyhow::Result<ExitCode> {
    let log = find(paths, id)?;
    let s = session::load(&log)?;
    let id = s
        .info
        .as_ref()
        .map(|i| i.id.clone())
        .with_context(|| format!("{} has no session header", log.display()))?;
    let cwd = std::env::current_dir()?;
    let project = low_types::ProjectId(low_core::engine::project_key(&cwd));
    let meta = low_core::fork::fork(paths, &project, &id, at.map(low_types::ItemId))
        .with_context(|| format!("cannot fork {id}"))?;
    println!("forked {id} as {}", meta.id);
    println!("resume with: low --resume {}", meta.id);
    Ok(ExitCode::SUCCESS)
}

pub fn export(paths: &Paths, id: &str, format: ExportFormat) -> anyhow::Result<ExitCode> {
    let s = session::load(&find(paths, id)?)?;
    match format {
        ExportFormat::Md => print!("{}", session::export_markdown(&s)),
        ExportFormat::Json => {
            let v = serde_json::json!({
                "id": s.info.as_ref().map(|i| i.id.0.clone()),
                "title": s.title(),
                "model": s.model,
                "items": s.items,
                "stats": s.stats,
            });
            println!("{}", serde_json::to_string_pretty(&v)?);
        }
    }
    Ok(ExitCode::SUCCESS)
}
