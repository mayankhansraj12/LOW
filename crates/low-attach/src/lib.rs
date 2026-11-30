//! Readers for files attached to a LOW message (plan-attachments 3, 5.1, 9).
//!
//! - [`sniff`] tells what a file is from its first 64 KiB and its name.
//! - [`plan`] and [`total`] say how a file would go to a route and what it costs: pure
//!   functions of the file's facts, the route's [`InputLimits`] and the [`Room`] left.
//! - [`label`] writes the line the model reads before a file's body (plan 3.3).
//! - [`text::decode`] turns a text file's bytes into UTF-8.
//! - [`worker`] runs every reader that parses a file in a short-lived child process: the
//!   release profile aborts on panic, so a reader that panics on a damaged file must not
//!   take the host with it (plan 9.1).
//!
//! The seam (AS-1) freezes these signatures; the ATTACH lane fills the bodies. Until it
//! does, they answer "not built yet": [`sniff`] refuses every file, [`plan`] sends
//! nothing, and the worker refuses every job.

#![forbid(unsafe_code)]

pub use low_types::{
    BlobId, FileBlock, FileFacts, FileForm, FileKind, FilePart, FilePlan, FileTotal, ImageTokens,
    InputLimits, Level, Room, Sent, SentAs, Unreadable,
};

pub mod text;
pub mod worker;

// The readers the ATTACH lane builds on, named so the seam's stubs build against them.
use calamine as _;
#[cfg(feature = "pdf-render")]
use hayro as _;
use image as _;
use low_view as _;
use pdf_extract as _;
use quick_xml as _;
use tokio as _;
use zip as _;

mod forms;
pub use forms::FormKey;

/// How many bytes of a file [`sniff`] looks at.
pub const SNIFF_BYTES: usize = 64 * 1024;

/// What [`sniff`] found a file to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sniffed {
    pub kind: FileKind,
    /// As sniffed: `image/png`, `application/pdf`, `text/markdown`, `text/csv`,
    /// `image/svg+xml` (SVG is text), `application/vnd.openxmlformats-…`.
    pub media_type: String,
}

/// What a file is, from its first [`SNIFF_BYTES`] and its name (plan 3.1). Content
/// decides; the name only breaks ties among text kinds and names a mismatch that matters
/// (`invoice.pdf` that is a ZIP).
pub fn sniff(head: &[u8], name: &str) -> Result<Sniffed, Unreadable> {
    let _ = (head, name);
    // Not built yet (ATTACH, step 1).
    Err(Unreadable::Unknown)
}

/// How `file` would go to a route that takes `limits`, with `room` left (plan 3.2, 5.1,
/// 5.3): the form, the tokens, the bytes each request carries, any note and choices, and
/// the tile's words. Pure: it reads nothing.
pub fn plan(file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
    let _ = (limits, room);
    // Not built yet (ATTACH, step 8).
    FilePlan {
        sent: SentAs::None,
        tokens: 0,
        bytes: 0,
        secs: None,
        width: None,
        height: None,
        part: None,
        facts: file.name.clone(),
        level: Level::Error,
        note: Some("not built yet".into()),
        short: Some("not built yet".into()),
        offers: Vec::new(),
    }
}

/// What a tray of planned files costs in all, and the status line's words (plan 7.7).
pub fn total(plans: &[FilePlan], room: &Room) -> FileTotal {
    let _ = room;
    // Not built yet (ATTACH, step 8).
    FileTotal {
        files: u32::try_from(plans.len()).unwrap_or(u32::MAX),
        tokens: plans.iter().map(|p| p.tokens).sum(),
        bytes: plans.iter().map(|p| p.bytes).sum(),
        secs: None,
        cost_usd: None,
        line: String::new(),
        fits: false,
    }
}

/// The tokens an image of `w` × `h` pixels, as sent, costs under `rule` (plan 2.1, 2.2).
pub fn image_tokens(w: u32, h: u32, rule: &ImageTokens) -> u32 {
    let _ = (w, h);
    // Not built yet (ATTACH, step 8).
    match *rule {
        ImageTokens::Patch { max_tokens, .. } => max_tokens,
        ImageTokens::Tiles { base, .. } => base,
        ImageTokens::Flat { tokens } => tokens,
    }
}

/// The size an image of `w` × `h` is sent at: within the long `edge`, and the way `rule`
/// says the provider would scale it, so the estimate is exact.
pub fn fit(w: u32, h: u32, edge: u32, rule: &ImageTokens) -> (u32, u32) {
    let _ = (edge, rule);
    // Not built yet (ATTACH, step 8).
    (w, h)
}

/// The line the model reads before a file's body (plan 3.3):
/// `[#6.f1] report.pdf (PDF, 12 pages)`. `turn` is the message's turn.
pub fn label(turn: u32, file: &FileBlock, sent: &Sent) -> String {
    let _ = sent;
    // Not built yet (ATTACH, step 8).
    format!("[#{turn}.f{}] {}", file.n, file.name)
}
