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
//! - [`Store`] stages a file (copy while hashing, the reader child, rename into place),
//!   keeps its forms and text, links it for a preview, removes it and sweeps what no log
//!   names ([`live_blobs`]).
//! - [`expand`] turns each `File` block of a request into its label and body by what the
//!   route takes; [`decide`] is the form it picks, from the file and the route alone, so a
//!   session sends the same bytes on every request and after a restart.
//! - [`Readers`] is what the store and the engine use of `low_attach`; a test gives fakes.

mod expand;
mod readers;
mod store;

pub use expand::{
    AUTO_PDF_MAX_BYTES, Expanded, Gone, decide, estimate_bytes, expand_items, expand_messages,
    image_for, pin, sent_bytes,
};
pub use readers::{LowAttach, Readers, Reading};
pub use store::{FORM_CACHE_BYTES, Store, sections};

use crate::config::Paths;
use low_types::{BlobId, FileFacts, FileKind, InputLimits, Message, TranscriptItem};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// The reader child: `low` and `low-app` answer as one first in `main`; a test binary
/// names itself with `worker::set_child_program`.
pub use low_attach::worker;
pub use low_attach::{FormKey, RENDERER, SNIFF_BYTES};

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

/// The request's messages from `items`: each `File` block becomes its label and its body
/// (a [`low_types::ContentBlock::Media`] or text) in the form `limits` allow, read from
/// `store` (plan 5.2). `model` names the model in a "left out" label.
pub async fn expand(
    items: &[TranscriptItem],
    limits: &InputLimits,
    model: &str,
    store: &Store,
) -> Vec<Message> {
    expand_items(items, limits, model, store).await.messages
}

/// Every blob some session log under `<state>/sessions/` names, archived ones and
/// sub-agents' included: a line scan for `"blob":"`, no JSON parsing.
pub fn live_blobs(paths: &Paths) -> HashSet<BlobId> {
    let mut out = HashSet::new();
    let mut dirs = vec![paths.sessions_dir()];
    while let Some(dir) = dirs.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => dirs.push(p),
                Ok(t) if t.is_file() => {
                    if let Ok(text) = std::fs::read_to_string(&p) {
                        blobs_in(&text, &mut out);
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// The blob ids `text` names as `"blob":"<64 hex>"`.
pub fn blobs_in(text: &str, out: &mut HashSet<BlobId>) {
    const KEY: &str = "\"blob\":\"";
    let mut rest = text;
    while let Some(at) = rest.find(KEY) {
        rest = &rest[at + KEY.len()..];
        if let Some(b) = rest.get(..64).and_then(BlobId::parse) {
            out.insert(b);
        }
    }
}

/// What a file is, for a person: `report.pdf (PDF, 12 pages)`.
pub fn described(file: &low_types::FileBlock) -> String {
    let facts = low_view::attach::card_facts(file, None).replace(low_view::attach::SEP, ", ");
    format!("{} ({facts})", file.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logs_are_scanned_for_the_blobs_they_name() {
        let a = "a".repeat(64);
        let b = "0b".repeat(32);
        let text = format!(
            "{{\"t\":\"item\",\"x\":{{\"type\":\"file\",\"blob\":\"{a}\"}}}}\n{{\"blob\":\"{b}\"}} {{\"blob\":\"short\"}}"
        );
        let mut out = HashSet::new();
        blobs_in(&text, &mut out);
        assert_eq!(out.len(), 2);
        assert!(out.contains(&BlobId(a)) && out.contains(&BlobId(b)));
    }
}
