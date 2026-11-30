//! Attached files in `low` (plan-attachments 7.13): the terminal interface's
//! [`low_tui::FileHost`] over the attached-files store, and `low -p --attach`.

use low_core::attach::{StageOpts, Store};
use low_tui::{FileHost, Staging};
use low_types::{
    FileBlock, FileForm, FileKind, FilePart, FilePlan, FileSend, FileTotal, InputLimits, Level,
    Room, StagedFile,
};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The terminal's files: the store stages on the runtime, the readers plan.
pub struct CliFiles {
    pub store: Arc<Store>,
    pub rt: tokio::runtime::Handle,
}

impl FileHost for CliFiles {
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let store = self.store.clone();
        self.rt.spawn(async move {
            let on: Arc<dyn Fn(Staging) + Send + Sync> = Arc::from(on);
            let progress = {
                let on = on.clone();
                move |p| on(Staging::Progress(p))
            };
            let opts = StageOpts {
                source: Some("cli".into()),
                ..Default::default()
            };
            let done = store.stage(&path, opts, &progress).await;
            on(Staging::Done(done));
        });
    }

    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
        low_attach::plan(file, limits, room)
    }

    fn total(&self, plans: &[FilePlan], room: &Room) -> FileTotal {
        low_attach::total(plans, room)
    }

    fn sniff(&self, path: &Path) -> Option<FileKind> {
        sniff(path)
    }
}

/// What `path` is, from its first bytes; `None` when LOW would not attach it.
pub fn sniff(path: &Path) -> Option<FileKind> {
    let mut head = Vec::with_capacity(low_attach::SNIFF_BYTES);
    std::fs::File::open(path)
        .ok()?
        .take(low_attach::SNIFF_BYTES as u64)
        .read_to_end(&mut head)
        .ok()?;
    let name = path.file_name()?.to_string_lossy();
    low_attach::sniff(&head, &name).ok().map(|s| s.kind)
}

/// `--attach PATH` or `--attach PATH:3-5`: the path, and the pages (or lines) asked for.
/// A file whose own name ends in `:3-5` is that file.
pub fn parse_arg(arg: &str, cwd: &Path) -> (PathBuf, Option<[u32; 2]>) {
    let whole = resolve(arg, cwd);
    if whole.exists() {
        return (whole, None);
    }
    match arg.rsplit_once(':') {
        Some((p, r)) => match range(r) {
            Some(r) => (resolve(p, cwd), Some(r)),
            None => (whole, None),
        },
        None => (whole, None),
    }
}

/// `3-5` or `7`, from 1.
fn range(r: &str) -> Option<[u32; 2]> {
    let (a, b) = r.split_once('-').unwrap_or((r, r));
    let (a, b) = (a.parse::<u32>().ok()?, b.parse::<u32>().ok()?);
    (a >= 1 && b >= a).then_some([a, b])
}

fn resolve(word: &str, cwd: &Path) -> PathBuf {
    let p = match word.strip_prefix("~/") {
        Some(rest) => std::env::home_dir().unwrap_or_default().join(rest),
        None => PathBuf::from(word),
    };
    if p.is_absolute() { p } else { cwd.join(p) }
}

/// The files of one `low -p`, staged and planned.
#[derive(Debug, Default)]
pub struct Attached {
    pub blocks: Vec<FileBlock>,
    pub plans: Vec<FilePlan>,
}

impl Attached {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// What `Op::UserMessage` sends.
    pub fn sends(&self) -> Vec<FileSend> {
        self.blocks
            .iter()
            .map(|b| FileSend {
                blob: b.blob.clone(),
                name: None,
                form: b.form,
                part: b.part,
                edge: b.edge,
            })
            .collect()
    }

    /// `--output-format json`'s `files`: `[{"name", "kind", "sent", "tokens"}]`.
    pub fn json(&self) -> serde_json::Value {
        let files: Vec<serde_json::Value> = self
            .blocks
            .iter()
            .zip(&self.plans)
            .map(|(b, p)| {
                serde_json::json!({
                    "name": b.name,
                    "kind": b.kind,
                    "sent": p.sent,
                    "tokens": p.tokens,
                })
            })
            .collect();
        serde_json::Value::Array(files)
    }
}

/// The part `range` names of `file`: pages of a PDF or a deck, lines of the rest.
fn part_of(file: &StagedFile, range: Option<[u32; 2]>) -> Option<FilePart> {
    let r = range?;
    Some(match file.kind {
        FileKind::Pdf | FileKind::Slides => FilePart {
            pages: Some(r),
            lines: None,
        },
        _ => FilePart {
            pages: None,
            lines: Some(r),
        },
    })
}

/// Stage each `--attach` and plan it for a route that takes `limits`. `Err` is the sentence
/// of the first file that cannot go (plan 7.4, 7.9): the run stops before any request.
pub async fn stage_all(
    store: &Store,
    args: &[String],
    cwd: &Path,
    limits: &InputLimits,
    room: &Room,
) -> Result<Attached, String> {
    if args.len() > low_types::FILES_PER_MESSAGE {
        return Err(low_view::attach::too_many(
            (args.len() - low_types::FILES_PER_MESSAGE) as u32,
        ));
    }
    let mut out = Attached::default();
    for arg in args {
        let (path, range) = parse_arg(arg, cwd);
        let word = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| arg.clone());
        match std::fs::metadata(&path) {
            Ok(m) if m.is_file() => {}
            Ok(_) => {
                return Err(low_view::attach::refused(
                    &word,
                    &low_types::Unreadable::NotAFile,
                ));
            }
            Err(_) => return Err(format!("{arg} was not found.")),
        }
        let opts = StageOpts {
            source: Some("cli".into()),
            ..Default::default()
        };
        let staged = store.stage(&path, opts, &|_| {}).await?;
        if out.blocks.iter().any(|b| b.blob == staged.blob) {
            continue;
        }
        let part = part_of(&staged, range);
        let form = match (staged.kind, staged.facts.text_layer, part) {
            // Pages of a scan go as images.
            (FileKind::Pdf, Some(false), Some(_)) => FileForm::Pages,
            _ => FileForm::Auto,
        };
        out.blocks.push(FileBlock {
            blob: staged.blob,
            name: staged.name,
            media_type: staged.media_type,
            kind: staged.kind,
            bytes: staged.bytes,
            facts: staged.facts,
            n: out.blocks.len() as u32 + 1,
            form,
            part,
            edge: None,
        });
    }
    let mut room = room.clone();
    for b in &out.blocks {
        let p = low_attach::plan(b, limits, &room);
        if matches!(p.level, Level::Warn | Level::Error) {
            let why = p
                .note
                .clone()
                .or_else(|| p.short.clone().map(|s| format!("{}: {s}", b.name)))
                .unwrap_or_else(|| format!("{} cannot go to this model as it is.", b.name));
            return Err(why);
        }
        room.free_tokens = room.free_tokens.saturating_sub(p.tokens);
        room.files_bytes += p.bytes;
        out.plans.push(p);
    }
    Ok(out)
}

/// The room a new session has, from its snapshot.
pub fn room(snapshot: &low_types::Snapshot, limits: &InputLimits, read_tps: Option<f32>) -> Room {
    let m = &snapshot.meter;
    let free = if m.free > 0 {
        m.free
    } else {
        m.window.saturating_sub(m.used + m.reserved_output)
    };
    Room {
        model: snapshot.model.model.clone(),
        free_tokens: free,
        bytes_per_token: 4.0,
        read_tps,
        input_usd_per_mtok: snapshot.price.as_ref().map(|r| r.input),
        files_bytes: m.files_bytes,
        files_room: limits.files_room,
    }
}

/// Whether an engine notice is the engine refusing a message with these files.
pub fn refuses(text: &str, attached: &Attached) -> bool {
    text.contains("attached files") || attached.blocks.iter().any(|b| text.contains(&b.name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attach_argument_names_pages_after_a_colon() {
        let cwd = std::env::temp_dir().join(format!("low-attach-arg-{}", std::process::id()));
        std::fs::create_dir_all(&cwd).unwrap();
        assert_eq!(
            parse_arg("report.pdf:3-5", &cwd),
            (cwd.join("report.pdf"), Some([3, 5]))
        );
        assert_eq!(
            parse_arg("report.pdf:7", &cwd),
            (cwd.join("report.pdf"), Some([7, 7]))
        );
        assert_eq!(
            parse_arg("report.pdf", &cwd),
            (cwd.join("report.pdf"), None)
        );
        assert_eq!(
            parse_arg("/abs/r.pdf:5-3", &cwd),
            (PathBuf::from("/abs/r.pdf:5-3"), None),
            "a backward range is part of the name"
        );
        // A file whose own name ends like a range is that file.
        std::fs::write(cwd.join("odd:1-2"), "x").unwrap();
        assert_eq!(parse_arg("odd:1-2", &cwd), (cwd.join("odd:1-2"), None));
        let _ = std::fs::remove_dir_all(&cwd);
    }

    #[test]
    fn a_range_is_pages_of_a_pdf_and_lines_of_text() {
        let file = |kind| StagedFile {
            blob: low_types::BlobId("a".repeat(64)),
            name: "f".into(),
            media_type: String::new(),
            kind,
            bytes: 1,
            facts: Default::default(),
            thumb: None,
        };
        assert_eq!(
            part_of(&file(FileKind::Pdf), Some([3, 5])).unwrap().pages,
            Some([3, 5])
        );
        assert_eq!(
            part_of(&file(FileKind::Text), Some([3, 5])).unwrap().lines,
            Some([3, 5])
        );
        assert_eq!(part_of(&file(FileKind::Pdf), None), None);
    }
}
