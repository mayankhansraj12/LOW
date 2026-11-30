//! Attached files over the host's store (plan-attachments 4.3, 8.2): what the egui app
//! asks of `Host::files()`, the in-process form of the `attach.*` methods.
//!
//! [`HostFiles`] stages on the runtime (the reader is a child process, never this one),
//! plans with `low_attach`, and answers the transcript's, the preview's and Settings'
//! questions: thumbnails, a file that is gone, text by pages or lines, a drawn page, a
//! path under the file's own name, removing a file, the store's usage and its sweep. It is
//! also the terminal view's [`low_tui::FileHost`].

use crate::ui::session::files::{AttachHost, Staging};
use low_core::attach::{FormKey, StageOpts, Store, StoreUsage, Swept, TextPart};
use low_core::config::Paths;
use low_types::{
    BlobId, FileBlock, FileKind, FilePart, FilePlan, FileState, FileTotal, InputLimits, Room,
    StagedFile,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The egui app's files: the host's store, the runtime that stages on it, and the paths
/// the sweep reads every session log under.
pub struct HostFiles {
    pub store: Arc<Store>,
    pub rt: tokio::runtime::Handle,
    pub paths: Paths,
    /// For what another model takes of files (the model picker's line).
    pub host: Option<low_core::host::Host>,
}

impl HostFiles {
    pub fn new(host: &low_core::host::Host, rt: tokio::runtime::Handle) -> Arc<HostFiles> {
        Arc::new(HostFiles {
            store: host.files(),
            rt,
            paths: host.paths().clone(),
            host: Some(host.clone()),
        })
    }
}

impl low_tui::FileHost for HostFiles {
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let opts = StageOpts {
            source: Some("terminal".into()),
            ..Default::default()
        };
        self.stage_as(path, opts, on);
    }

    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
        self.store.readers().plan(file, limits, room)
    }

    fn total(&self, plans: &[FilePlan], room: &Room) -> FileTotal {
        self.store.readers().total(plans, room)
    }

    fn sniff(&self, path: &Path) -> Option<FileKind> {
        use std::io::Read;
        let mut head = Vec::with_capacity(low_attach::SNIFF_BYTES);
        std::fs::File::open(path)
            .ok()?
            .take(low_attach::SNIFF_BYTES as u64)
            .read_to_end(&mut head)
            .ok()?;
        let name = path.file_name()?.to_string_lossy();
        low_attach::sniff(&head, &name).ok().map(|s| s.kind)
    }
}

impl AttachHost for HostFiles {
    fn stage_as(&self, path: PathBuf, opts: StageOpts, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let store = self.store.clone();
        self.rt.spawn(async move {
            let on: Arc<dyn Fn(Staging) + Send + Sync> = Arc::from(on);
            let progress = {
                let on = on.clone();
                move |p| on(Staging::Progress(p))
            };
            let done = store.stage(&path, opts, &progress).await;
            on(Staging::Done(done));
        });
    }

    fn thumb(&self, blob: &BlobId) -> Option<PathBuf> {
        self.store.thumb_path(blob)
    }

    fn gone(&self, blob: &BlobId) -> Option<FileState> {
        if self.store.is_removed(blob) {
            Some(FileState::Removed)
        } else if !self.store.has(blob) {
            Some(FileState::Missing)
        } else {
            None
        }
    }

    fn staged(&self, blob: &BlobId) -> Option<StagedFile> {
        let m = self.store.meta(blob)?;
        Some(StagedFile {
            blob: blob.clone(),
            name: m.name,
            media_type: m.media_type,
            kind: m.kind,
            bytes: m.bytes,
            facts: m.facts,
            thumb: self.store.thumb_path(blob).map(|p| p.display().to_string()),
        })
    }

    fn preview_path(&self, blob: &BlobId, name: &str) -> Result<PathBuf, String> {
        self.store
            .preview_link(blob, name)
            .map_err(|_| low_view::attach::missing_notice(name))
    }

    fn text(&self, blob: &BlobId, part: Option<&FilePart>) -> Result<TextPart, String> {
        if let Ok(t) = self.store.text(blob, part) {
            return Ok(t);
        }
        // The text form is made on demand (a PDF read before its text was asked for).
        let store = self.store.clone();
        let b = blob.clone();
        let made = std::thread::scope(|s| {
            s.spawn(|| self.rt.block_on(store.form(&b, &FormKey::Text)).is_ok())
                .join()
                .unwrap_or(false)
        });
        if made && let Ok(t) = self.store.text(blob, part) {
            return Ok(t);
        }
        Err("This file has no text LOW can show.".into())
    }

    fn page(
        &self,
        blob: &BlobId,
        page: u32,
        edge: u32,
        done: Box<dyn FnOnce(Result<PathBuf, String>) + Send>,
    ) {
        let store = self.store.clone();
        let blob = blob.clone();
        self.rt.spawn(async move {
            let key = FormKey::Page { page, edge };
            let r = match store.form(&blob, &key).await {
                Ok(_) => store
                    .form_path(&blob, &key)
                    .ok_or_else(|| "LOW could not draw this page.".to_string()),
                Err(_) => Err("LOW could not draw this page.".to_string()),
            };
            done(r);
        });
    }

    fn remove(&self, blob: &BlobId) -> Result<(), String> {
        self.store
            .remove(blob)
            .map_err(|e| format!("LOW could not remove the file: {e}."))
    }

    fn usage(&self) -> StoreUsage {
        let live = low_core::attach::live_blobs(&self.paths);
        self.store.usage(&live)
    }

    fn sweep(&self) -> Swept {
        match &self.host {
            Some(h) => h.sweep_files(),
            None => {
                let live = low_core::attach::live_blobs(&self.paths);
                self.store.sweep(&live)
            }
        }
    }

    fn model_inputs(&self, model: &str) -> Option<(InputLimits, Option<u32>)> {
        self.host.as_ref().map(|h| h.model_inputs(model))
    }
}
