//! The attached files' store and what the engine makes of a file before a request
//! (plan-attachments 4.3, 4.4, 5).
//!
//! One [`Store`] per host ([`crate::host::Host::files`]), shared by every session:
//!
//! ```text
//! <state>/files/                      mode 0700; every file in it 0600
//!   blobs/9f/9f2c…e1                  the stored bytes
//!   blobs/9f/9f2c…e1.json             StoredMeta
//!   forms/9f/9f2c…e1/                 what LOW made from it (low_attach::FormKey)
//!   tmp/                              the reader's output, before it is renamed into place
//! <cache>/preview/9f2c…e1/report.pdf  a link under the file's own name
//! ```
//!
//! The seam (AS-2) freezes these signatures; the ENG lane fills the bodies. Until it does,
//! [`Store::stage`] stages nothing and [`expand`] leaves files out.

use crate::config::{AttachConfig, Paths};
use low_types::{
    BlobId, ContentBlock, FileFacts, FileKind, FilePart, InputLimits, Message, StageProgress,
    StagedFile, TranscriptItem,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use low_attach::FormKey;

/// What the sidecar `blobs/<shard>/<blob>.json` says of a stored file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredMeta {
    /// The sidecar's version: 1.
    pub v: u32,
    pub name: String,
    pub media_type: String,
    pub kind: FileKind,
    pub bytes: u64,
    #[serde(default)]
    pub facts: FileFacts,
    /// When it was first stored, in milliseconds since the epoch.
    pub added_ms: u64,
    /// How it came: `picker`, `drop`, `paste`, `mention`, `cli`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// How to stage a file ([`Store::stage`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageOpts {
    /// The name to show, when not the file's own ("Pasted image").
    pub name: Option<String>,
    /// The file is LOW's own temporary copy (a paste): move it in, and remove it after.
    pub temp: bool,
    /// How it came, for the sidecar.
    pub source: Option<String>,
}

/// The store has no such file, or no such form of it.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} is not in the store")]
pub struct Missing(pub BlobId);

/// Some of a file's text (`attach.text`, `recall`): lines or pages `from` to `to` of `of`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextPart {
    pub text: String,
    pub from: u32,
    pub to: u32,
    pub of: u32,
}

/// What the store holds (`attach.usage`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreUsage {
    pub files: u32,
    pub bytes: u64,
    /// Files no session log names.
    pub unused_files: u32,
    pub unused_bytes: u64,
}

/// What a sweep removed (`attach.sweep`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Swept {
    pub removed: u32,
    pub bytes: u64,
}

/// The attached files' store, one per host.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    preview: PathBuf,
    cfg: AttachConfig,
}

impl Store {
    /// The store under `paths`. Nothing is created until a file is staged.
    pub fn open(paths: &Paths, cfg: &AttachConfig) -> Arc<Store> {
        Arc::new(Store {
            root: paths.files_dir(),
            preview: paths.preview_dir(),
            cfg: cfg.clone(),
        })
    }

    /// `<state>/files`.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The settings it was opened with.
    pub fn config(&self) -> &AttachConfig {
        &self.cfg
    }

    /// Copy `src` into the store while hashing it, read it in a reader child, and rename
    /// the results into place (plan 4.3). `on` hears the reader's progress. The error is
    /// the sentence the user reads (`low_view::attach::refused`).
    pub async fn stage(
        &self,
        src: &Path,
        opts: StageOpts,
        on: &(dyn Fn(StageProgress) + Send + Sync),
    ) -> Result<StagedFile, String> {
        let _ = (src, opts, on);
        // Not built yet (ENG, step 1).
        Err("Attaching files is not built yet.".into())
    }

    /// The sidecar of `blob`; `None` when the store does not have it.
    pub fn meta(&self, blob: &BlobId) -> Option<StoredMeta> {
        let _ = blob;
        None
    }

    /// The bytes of a form of `blob`, made once and kept (plan 4.3).
    pub async fn form(&self, blob: &BlobId, key: &FormKey) -> Result<Arc<[u8]>, Missing> {
        let _ = key;
        Err(Missing(blob.clone()))
    }

    /// `blob`'s text, or the lines or pages `part` names.
    pub fn text(&self, blob: &BlobId, part: Option<&FilePart>) -> Result<TextPart, Missing> {
        let _ = part;
        Err(Missing(blob.clone()))
    }

    /// A link to `blob` under `name` in `<cache>/preview/`, for Quick Look and "Open".
    pub fn preview_link(&self, blob: &BlobId, name: &str) -> io::Result<PathBuf> {
        let _ = (blob, name, &self.preview);
        Err(io::Error::new(io::ErrorKind::NotFound, "not built yet"))
    }

    /// Delete `blob` and its forms ("Remove from LOW…").
    pub fn remove(&self, blob: &BlobId) -> io::Result<()> {
        let _ = blob;
        Ok(())
    }

    /// What the store holds; `live` are the blobs some session log names.
    pub fn usage(&self, live: &HashSet<BlobId>) -> StoreUsage {
        let _ = live;
        StoreUsage::default()
    }

    /// Remove the blobs no log names and older than `keep_days` (plan 4.4).
    pub fn sweep(&self, live: &HashSet<BlobId>) -> Swept {
        let _ = live;
        Swept::default()
    }
}

/// The request's messages from `items`: each `File` block becomes its label and its body
/// (a [`ContentBlock::Media`] or text) in the form `limits` allow, read from `store`
/// (plan 5.2). `model` names the model in a "left out" label.
pub async fn expand(
    items: &[TranscriptItem],
    limits: &InputLimits,
    model: &str,
    store: &Store,
) -> Vec<Message> {
    let _ = (limits, model, store);
    // Not built yet (ENG, step 3): files are left out.
    items
        .iter()
        .map(|i| {
            let mut m = i.message.clone();
            m.content.retain(|b| !matches!(b, ContentBlock::File(_)));
            m
        })
        .collect()
}

/// Every blob some session log under `<state>/sessions/` names, archived ones included.
pub fn live_blobs(paths: &Paths) -> HashSet<BlobId> {
    let _ = paths;
    HashSet::new()
}
