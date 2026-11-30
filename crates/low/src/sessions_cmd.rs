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

/// `low sessions fork ID [--at ITEM]`: a new session from a saved one in this folder, up
/// to an item (all of it without `--at`), with the same model and profile, so its first
/// request reads the parent's cache.
pub fn fork(paths: &Paths, id: &str, at: Option<u64>) -> anyhow::Result<ExitCode> {
    let log = find(paths, id)?;
    let s = session::load(&log)?;
    let id = s
        .info
        .as_ref()
        .map(|i| i.id.clone())
        .with_context(|| format!("{} has no session header", log.display()))?;
    let meta = low_core::fork::fork_log(&log, at.map(low_types::ItemId))
        .with_context(|| format!("cannot fork {id}"))?;
    println!("forked {id} as {} ({} turns)", meta.id, meta.turns);
    println!("resume with: low --resume {}", meta.id);
    Ok(ExitCode::SUCCESS)
}

pub fn export(
    paths: &Paths,
    cfg: &low_core::config::Config,
    id: &str,
    format: ExportFormat,
    files: Option<&std::path::Path>,
) -> anyhow::Result<ExitCode> {
    let s = session::load(&find(paths, id)?)?;
    if let Some(dir) = files {
        let store = low_core::attach::Store::open(paths, &cfg.attachments);
        let copied = copy_files(&s.items, &store, dir)?;
        eprintln!(
            "copied {copied} attached {} to {}",
            if copied == 1 { "file" } else { "files" },
            dir.display()
        );
    }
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

/// `--files DIR`: copy every file the session's messages attached into `dir`, named by
/// turn and number (`6-1-report.pdf`), from `store` (plan-attachments 4.3, 4.4). A file
/// the store no longer has is said on stderr. Returns how many were copied.
pub fn copy_files(
    items: &[low_types::TranscriptItem],
    store: &low_core::attach::Store,
    dir: &std::path::Path,
) -> anyhow::Result<usize> {
    std::fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let mut copied = 0;
    for item in items {
        for b in &item.message.content {
            let low_types::ContentBlock::File(f) = b else {
                continue;
            };
            let src = store.blob_path(&f.blob);
            if !src.is_file() {
                eprintln!("{}", low_view::attach::missing_notice(&f.name));
                continue;
            }
            let name = low_view::attach::clean_name(&f.name);
            let dest = dir.join(format!("{}-{}-{name}", item.turn, f.n));
            std::fs::copy(&src, &dest)
                .with_context(|| format!("cannot copy {} to {}", f.name, dest.display()))?;
            copied += 1;
        }
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{
        BlobId, ContentBlock, FileBlock, FileKind, ItemId, Message, Origin, Role, TranscriptItem,
    };

    fn item(turn: u32, files: &[(&str, &str)]) -> TranscriptItem {
        let mut content: Vec<ContentBlock> = files
            .iter()
            .enumerate()
            .map(|(i, (blob, name))| {
                ContentBlock::File(FileBlock {
                    blob: BlobId(blob.to_string()),
                    name: name.to_string(),
                    media_type: "application/pdf".into(),
                    kind: FileKind::Pdf,
                    bytes: 3,
                    facts: Default::default(),
                    n: i as u32 + 1,
                    form: Default::default(),
                    part: None,
                    edge: None,
                })
            })
            .collect();
        content.push(ContentBlock::Text { text: "x".into() });
        TranscriptItem {
            id: ItemId(turn as u64),
            epoch: 0,
            turn,
            origin: Origin::User,
            message: Message::new(Role::User, content),
            tokens: Default::default(),
            shown: Default::default(),
        }
    }

    #[test]
    fn exported_files_are_named_by_turn_and_number() {
        let tmp = std::env::temp_dir().join(format!("low-export-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (a, b) = ("ab".repeat(32), "cd".repeat(32));
        let home = tmp.join("home");
        let paths =
            low_core::config::Paths::from_env(|k| (k == "LOW_HOME").then(|| home.clone()), None);
        let store = low_core::attach::Store::open(&paths, &Default::default());
        let src = store.blob_path(&BlobId(a.clone()));
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, b"pdf").unwrap();
        let items = [
            item(6, &[(&a, "report.pdf"), (&b, "gone.pdf")]),
            item(7, &[(&a, "again.pdf")]),
        ];
        let out = tmp.join("out");
        let n = copy_files(&items, &store, &out).unwrap();
        assert_eq!(n, 2, "the missing one is said, not copied");
        assert_eq!(std::fs::read(out.join("6-1-report.pdf")).unwrap(), b"pdf");
        assert!(out.join("7-1-again.pdf").is_file());
        assert!(!out.join("6-2-gone.pdf").exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
