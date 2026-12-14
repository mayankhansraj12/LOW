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
//! Readers that parse a file ([`worker::Job`]) write what they make beside it; the store
//! keeps those forms under the names [`FormKey`] gives them, and a text's parts under
//! [`TextIndex`].

#![forbid(unsafe_code)]

pub use low_types::{
    BlobId, FileBlock, FileFacts, FileForm, FileKind, FilePart, FilePlan, FileTotal, ImageTokens,
    InputLimits, Level, Room, Sent, SentAs, Unreadable,
};

pub mod jail;
pub mod text;
pub mod worker;

mod forms;
mod img;
mod office;
mod pdf;
mod plan;
mod sniff;

// The readers' jail on Linux and Windows (lane A7) holds them with these mechanisms.
use low_jail as _;

pub use forms::{FormKey, IndexPart, IndexUnit, TextIndex};
pub use plan::{PDF_NATIVE_MAX_BYTES, RENDERER};
pub use sniff::image_size;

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
    sniff::sniff(head, name)
}

/// How `file` would go to a route that takes `limits`, with `room` left (plan 3.2, 5.1,
/// 5.3): the form, the tokens, the bytes each request carries, any note and choices, and
/// the tile's words. Pure: it reads nothing.
pub fn plan(file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
    plan::plan(file, limits, room)
}

/// What a tray of planned files costs in all, and the status line's words (plan 7.7).
pub fn total(plans: &[FilePlan], room: &Room) -> FileTotal {
    plan::total(plans, room)
}

/// The tokens an image of `w` × `h` pixels, as sent, costs under `rule` (plan 2.1, 2.2).
pub fn image_tokens(w: u32, h: u32, rule: &ImageTokens) -> u32 {
    plan::image_tokens(w, h, rule)
}

/// The size an image of `w` × `h` is sent at: within the long `edge`, and the way `rule`
/// says the provider would scale it, so the estimate is exact. The reader's form for it is
/// `ImageForm { edge: w.max(h) }` of the answer.
pub fn fit(w: u32, h: u32, edge: u32, rule: &ImageTokens) -> (u32, u32) {
    plan::fit(w, h, edge, rule)
}

/// The line the model reads before a file's body (plan 3.3):
/// `[#6.f1] report.pdf (PDF, 12 pages)`. `turn` is the message's turn.
pub fn label(turn: u32, file: &FileBlock, sent: &Sent) -> String {
    plan::label(turn, file, sent)
}
