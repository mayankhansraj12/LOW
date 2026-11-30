//! Files the user attaches to a message (plan-attachments 4).
//!
//! A file goes into the transcript by reference ([`crate::ContentBlock::File`] holding a
//! [`FileBlock`]): the bytes live once in the host's store (`<state>/files/`), keyed by
//! their SHA-256 ([`BlobId`]). The engine turns each `File` block into a label line and a
//! provider-neutral body ([`crate::ContentBlock::Media`] or text) just before a request,
//! by what the route takes ([`InputLimits`]).
//!
//! "File" in code, "attachment" in words for people. [`crate::Attachment`] is the older
//! type for a file an `@` mention attached as text.

use crate::{Handle, Level};
use serde::{Deserialize, Serialize};
use std::fmt;

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_auto(f: &FileForm) -> bool {
    *f == FileForm::Auto
}

/// The most files one message carries (`limits.files_per_message`).
pub const FILES_PER_MESSAGE: usize = 10;
/// The largest file LOW attaches, by default (`[attachments] max_file_mb`).
pub const FILE_MAX_BYTES: u64 = 30 * 1024 * 1024;
/// An image over this many pixels is refused before it is decoded.
pub const IMAGE_MAX_PIXELS: u64 = 50_000_000;
/// An image over this many pixels on a side is refused before it is decoded.
pub const IMAGE_MAX_SIDE: u32 = 16_384;
/// A PDF over this many pages is refused.
pub const PDF_MAX_PAGES: u32 = 2_000;

/// 64 lowercase hex digits: the SHA-256 of the stored bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlobId(pub String);

impl BlobId {
    /// `hex` when it is 64 lowercase hex digits.
    pub fn parse(hex: &str) -> Option<BlobId> {
        let ok = hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        ok.then(|| BlobId(hex.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The store's folder for it: its first two digits.
    pub fn shard(&self) -> &str {
        self.0.get(..2).unwrap_or("00")
    }
}

impl fmt::Display for BlobId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a file is, decided by its content (plan 3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    /// PNG, JPEG, GIF, WebP, BMP; HEIC on macOS.
    Image,
    Pdf,
    /// Text, code, Markdown, CSV, TSV, JSON, HTML, SVG source.
    Text,
    /// xlsx, xlsm, xls, ods.
    Sheet,
    /// docx.
    Doc,
    /// pptx.
    Slides,
}

impl FileKind {
    pub const ALL: [FileKind; 6] = [
        FileKind::Image,
        FileKind::Pdf,
        FileKind::Text,
        FileKind::Sheet,
        FileKind::Doc,
        FileKind::Slides,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            FileKind::Image => "image",
            FileKind::Pdf => "pdf",
            FileKind::Text => "text",
            FileKind::Sheet => "sheet",
            FileKind::Doc => "doc",
            FileKind::Slides => "slides",
        }
    }
}

/// What LOW learnt when the file was attached. It never changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileFacts {
    /// An image: of the stored copy, upright.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// A PDF's pages, a deck's slides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    /// Text kinds, and the extracted text of the others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// A spreadsheet: true counts, before the 1,000-row cut. `rows` is the longest sheet's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u32>,
    /// A PDF has a text layer: at least 200 characters a page on average over the pages
    /// that have any content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_layer: Option<bool>,
    /// A GIF with more than one frame: only the first is sent.
    #[serde(default, skip_serializing_if = "is_false")]
    pub animated: bool,
    /// Bytes of the extracted or decoded text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text_bytes: Option<u64>,
}

/// The form the user asked for. `Auto`: LOW picks per model (plan 3.2, 5.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileForm {
    #[default]
    Auto,
    /// The file itself: an image, a PDF.
    Native,
    /// Its text.
    Text,
    /// A PDF's pages as images.
    Pages,
}

/// A part of the file, when not all of it. Pages and lines count from 1, both ends
/// included.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilePart {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<[u32; 2]>,
}

/// The content block: a file by reference. This is what the transcript and the log hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileBlock {
    pub blob: BlobId,
    /// As shown: `report.pdf`, `Pasted image`. Cleaned (plan 9): no separators, control
    /// characters or direction overrides; at most 120 characters.
    pub name: String,
    /// As sniffed.
    pub media_type: String,
    pub kind: FileKind,
    /// Of the stored copy.
    pub bytes: u64,
    #[serde(default)]
    pub facts: FileFacts,
    /// Its place among the message's files, from 1: the handle's `f<n>`.
    pub n: u32,
    #[serde(default, skip_serializing_if = "is_auto")]
    pub form: FileForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<FilePart>,
    /// An image: a long edge the user chose, below the route's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<u32>,
}

/// What a frontend sends with a message ([`crate::Op::UserMessage::files`]): the engine
/// fills the rest from the store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSend {
    pub blob: BlobId,
    /// The name to show, when not the one it was staged under.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub form: FileForm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<FilePart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edge: Option<u32>,
}

impl FileSend {
    /// The whole file, in the form LOW picks.
    pub fn auto(blob: BlobId) -> FileSend {
        FileSend {
            blob,
            name: None,
            form: FileForm::Auto,
            part: None,
            edge: None,
        }
    }
}

/// `detail` on an OpenAI image or file part ([`crate::ContentBlock::Media`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaDetail {
    Low,
    High,
    Auto,
}

/// A file in the store, as `attach.stage` answers it (plan 8.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StagedFile {
    pub blob: BlobId,
    pub name: String,
    pub media_type: String,
    pub kind: FileKind,
    pub bytes: u64,
    #[serde(default)]
    pub facts: FileFacts,
    /// A path to a JPEG of at most 512 px: an image's, and a PDF's first page when the
    /// renderer is built in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
}

/// What staging a file is doing (`attach.progress`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StagePhase {
    /// Reading the file: its pages, sheets or slides.
    Reading,
    /// Making a form of it: a smaller image, rendered pages.
    Converting,
}

/// How far staging a file has got. `done` and `total` count pages, where there are any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StageProgress {
    pub phase: StagePhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub done: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u32>,
}

/// How a file goes in a request (`FilePlan::sent`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SentAs {
    /// The provider reads the file itself.
    #[default]
    Native,
    /// Its text.
    Text,
    /// A PDF's pages as images.
    Pages,
    /// Not at all: only its label, saying why.
    None,
}

/// Why a file is not sent at all (`Sent::LeftOut`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum LeftOut {
    /// The model does not read this kind (an image, a scan without vision).
    Unread { model: String },
    /// Removed from LOW by the user.
    Removed,
    /// No longer in the store on this computer.
    Missing,
}

/// What the model was given of a file, for its label line (plan 3.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "as", rename_all = "snake_case")]
pub enum Sent {
    /// The file itself; an image at the size it was sent.
    Native {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
    /// Its text, all of it or a part.
    Text {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        part: Option<FilePart>,
    },
    /// These pages of a PDF, as images.
    Pages {
        pages: [u32; 2],
    },
    LeftOut(LeftOut),
}

/// A choice a file offers (`FilePlan::offers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferId {
    /// Send the original.
    Original,
    /// Send as text.
    Text,
    /// Send some pages, or pages as images.
    Pages,
    /// Send the first lines.
    Head,
    /// Send the last lines.
    Tail,
    /// Send the image smaller.
    Smaller,
    /// Choose another model.
    Model,
    Remove,
}

/// One choice: its button's words, and the file as it would then be sent (none for
/// `model` and `remove`, which the frontend carries out itself).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub id: OfferId,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send: Option<FileSend>,
}

/// How one file would go to a session's model, and what it costs (`attach.plan`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilePlan {
    pub sent: SentAs,
    /// Estimated tokens of the file as sent, its label included.
    pub tokens: u32,
    /// Bytes the file adds to each request, before base64.
    pub bytes: u64,
    /// A local model's seconds to read it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<f32>,
    /// An image, or one page as an image: its size as sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The part that is sent, when not all of it (pages 1 to 58).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<FilePart>,
    /// The tile's line, written by the host (`low_view::attach::facts`).
    pub facts: String,
    /// `info`: it goes as shown. `warn`: it waits for a choice. `error`: it cannot go as
    /// it is.
    pub level: Level,
    /// The tooltip, or the choice row's sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The tile's short reason ("too long for this chat").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
    #[serde(default)]
    pub offers: Vec<Offer>,
}

/// What a tray of files costs in all (`attach.plan`'s `total`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FileTotal {
    pub files: u32,
    pub tokens: u32,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
    /// The status line's words: "3 files · ≈ 45K tokens · about $0.18 to read once".
    pub line: String,
    /// Everything fits the room left and the route's byte room.
    pub fits: bool,
}

/// A file that is no longer there to send (`FileCard::state`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileState {
    /// The store no longer has it (a synced log, a cleaned disk).
    Missing,
    /// The user removed it from LOW.
    Removed,
}

/// A sent file as a transcript shows it (a user cell's `files`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileCard {
    pub n: u32,
    /// `#6.f1`.
    pub handle: Handle,
    pub blob: BlobId,
    pub name: String,
    pub kind: FileKind,
    /// Words, with the form it was sent in: "PDF · 12 pages · as text".
    pub facts: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<FileState>,
}

/// The room a session has for files, as its meter and model say.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Room {
    /// The model's name, for the words ("bonsai-2.5-27b does not read images").
    #[serde(default)]
    pub model: String,
    /// `ContextMeter::free`.
    pub free_tokens: u32,
    /// As measured so far; 4.0 before anything is.
    pub bytes_per_token: f32,
    /// A local model's reading speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_tps: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_usd_per_mtok: Option<f64>,
    /// What the epoch's files already add to each request.
    #[serde(default)]
    pub files_bytes: u64,
    /// The route's byte room ([`InputLimits::files_room`]), for the totals' words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_room: Option<u64>,
}

/// Which kind of route a session's model is on, for the words that name it ("Claude
/// reads at most 600 pages at once", "the ChatGPT plan route takes about 0.7 MB").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Anthropic,
    /// OpenAI with an API key (Chat Completions).
    OpenAi,
    /// The ChatGPT plan (Responses).
    ChatgptPlan,
    /// OpenRouter, Ollama, a generic OpenAI-compatible server.
    Compatible,
    LlamaServer,
    /// Not known: text only.
    #[default]
    Other,
}

/// How a route counts an image's tokens (plan 2.1, 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "rule", rename_all = "snake_case")]
pub enum ImageTokens {
    /// `ceil(w / px) × ceil(h / px)` patches, at most `max_tokens`, times `times_1000`
    /// over 1,000. Claude: 28, 1,568 or 4,784, 1,000. OpenAI patch models: 32, 3,000,
    /// 1,200.
    Patch {
        px: u32,
        max_tokens: u32,
        times_1000: u32,
    },
    /// A base plus a cost per 512 px tile (GPT-4o: 85, 170).
    Tiles { base: u32, tile: u32 },
    /// A server LOW knows nothing of.
    Flat { tokens: u32 },
}

impl Default for ImageTokens {
    fn default() -> Self {
        ImageTokens::Flat { tokens: 1_500 }
    }
}

/// What a route takes (plan 4.2). The default takes text only.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputLimits {
    #[serde(default)]
    pub route: Route,
    /// It reads images.
    pub vision: bool,
    /// The provider reads a PDF itself.
    pub pdf: bool,
    /// Media types it takes as they are; others are converted.
    #[serde(default)]
    pub image_types: Vec<String>,
    /// LOW downscales to this long edge.
    pub image_edge: u32,
    /// Per image, as sent, before base64.
    pub image_max_bytes: u64,
    pub image_tokens: ImageTokens,
    /// In one request, pages as images included.
    pub max_images: u32,
    pub pdf_max_pages: u32,
    pub pdf_max_bytes: u64,
    /// The image share of a native PDF page.
    pub pdf_page_tokens: u32,
    /// The route takes `detail` on a file.
    #[serde(default)]
    pub pdf_detail: bool,
    /// Bytes of files one request may carry; `None`: no such limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files_room: Option<u64>,
}

impl InputLimits {
    /// A route that takes text only.
    pub fn text_only() -> InputLimits {
        InputLimits {
            route: Route::Other,
            vision: false,
            pdf: false,
            image_types: Vec::new(),
            image_edge: 1_568,
            image_max_bytes: 5 * 1024 * 1024,
            image_tokens: ImageTokens::default(),
            max_images: 0,
            pdf_max_pages: 0,
            pdf_max_bytes: 0,
            pdf_page_tokens: 0,
            pdf_detail: false,
            files_room: None,
        }
    }
}

impl Default for InputLimits {
    fn default() -> Self {
        InputLimits::text_only()
    }
}

/// What an old Office format was (`Unreadable::OldOffice`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OldOffice {
    /// `.doc`: save it as `.docx`.
    Word,
    /// `.ppt`: save it as `.pptx`.
    PowerPoint,
}

/// What a file's content looks like, when its name says otherwise
/// (`Unreadable::Mismatch`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Looks {
    Zip,
    Archive,
    Pdf,
    Image,
    Text,
    Office,
    Audio,
    Video,
    Program,
    Unknown,
}

/// Why LOW will not attach a file at all (plan 3.1, 7.9). `low_view::attach::refused`
/// words each one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Unreadable {
    /// Audio or video; `video` says which.
    AudioVideo {
        video: bool,
    },
    /// ZIP, tar, gzip, 7z, rar that is not an Office file.
    Archive,
    /// Unknown, binary, a program, Pages, Numbers, Keynote, TIFF, PSD, RAW.
    Unknown,
    OldOffice {
        format: OldOffice,
    },
    /// Over the size cap.
    TooBig {
        bytes: u64,
        limit: u64,
    },
    /// A password-protected PDF.
    Encrypted,
    Damaged,
    /// The reader took longer than its time limit.
    TimedOut,
    /// HEIC off the Mac.
    Heic,
    /// Not what its name says, in a way that matters (`invoice.pdf` that is a ZIP).
    Mismatch {
        claimed: FileKind,
        looks: Looks,
    },
    TooManyPixels {
        width: u32,
        height: u32,
    },
    TooManyPages {
        pages: u32,
    },
    /// A folder, a device, a pipe or a socket.
    NotAFile,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ContentBlock, Message, Role};

    fn blob() -> BlobId {
        BlobId::parse(&"9f2c".repeat(16)).unwrap()
    }

    #[test]
    fn a_blob_id_is_64_lowercase_hex_digits() {
        assert!(BlobId::parse(&"a".repeat(64)).is_some());
        assert!(BlobId::parse(&"A".repeat(64)).is_none());
        assert!(BlobId::parse(&"a".repeat(63)).is_none());
        assert!(BlobId::parse(&"g".repeat(64)).is_none());
        assert_eq!(blob().shard(), "9f");
        assert_eq!(serde_json::to_string(&blob()).unwrap().len(), 66);
    }

    #[test]
    fn a_file_block_is_logged_as_the_plan_shows_it() {
        let m = Message::new(
            Role::User,
            vec![
                ContentBlock::File(FileBlock {
                    blob: blob(),
                    name: "report.pdf".into(),
                    media_type: "application/pdf".into(),
                    kind: FileKind::Pdf,
                    bytes: 1_843_200,
                    facts: FileFacts {
                        pages: Some(12),
                        text_layer: Some(true),
                        text_bytes: Some(31_880),
                        ..FileFacts::default()
                    },
                    n: 1,
                    form: FileForm::Auto,
                    part: None,
                    edge: None,
                }),
                ContentBlock::Text {
                    text: "Summarise the findings.".into(),
                },
            ],
        );
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(
            s,
            format!(
                r#"{{"role":"user","content":[{{"type":"file","blob":"{}","name":"report.pdf","media_type":"application/pdf","kind":"pdf","bytes":1843200,"facts":{{"pages":12,"text_layer":true,"text_bytes":31880}},"n":1}},{{"type":"text","text":"Summarise the findings."}}]}}"#,
                blob()
            )
        );
        assert_eq!(serde_json::from_str::<Message>(&s).unwrap(), m);
        assert!(s.len() < 400, "{}", s.len());
    }

    #[test]
    fn a_media_block_round_trips() {
        let b = ContentBlock::Media {
            media_type: "application/pdf".into(),
            data: "JVBERi0x".into(),
            name: Some("report.pdf".into()),
            detail: Some(MediaDetail::Low),
        };
        let s = serde_json::to_string(&b).unwrap();
        assert_eq!(
            s,
            r#"{"type":"media","media_type":"application/pdf","data":"JVBERi0x","name":"report.pdf","detail":"low"}"#
        );
        assert_eq!(serde_json::from_str::<ContentBlock>(&s).unwrap(), b);
    }

    #[test]
    fn plans_and_refusals_are_written_in_snake_case() {
        let plan = FilePlan {
            sent: SentAs::Text,
            tokens: 96_000,
            bytes: 318_800,
            secs: None,
            width: None,
            height: None,
            part: None,
            facts: "PDF · 120 pages · as text · ≈ 96K tok".into(),
            level: Level::Info,
            note: None,
            short: None,
            offers: vec![Offer {
                id: OfferId::Original,
                label: "Send the original (284K tok)".into(),
                send: Some(FileSend {
                    form: FileForm::Native,
                    ..FileSend::auto(blob())
                }),
            }],
        };
        let s = serde_json::to_string(&plan).unwrap();
        assert!(s.starts_with(r#"{"sent":"text","tokens":96000"#), "{s}");
        assert!(s.contains(r#""offers":[{"id":"original""#), "{s}");
        assert_eq!(serde_json::from_str::<FilePlan>(&s).unwrap(), plan);

        let why = Unreadable::Mismatch {
            claimed: FileKind::Pdf,
            looks: Looks::Zip,
        };
        let s = serde_json::to_string(&why).unwrap();
        assert_eq!(s, r#"{"why":"mismatch","claimed":"pdf","looks":"zip"}"#);
        assert_eq!(serde_json::from_str::<Unreadable>(&s).unwrap(), why);

        let sent = Sent::LeftOut(LeftOut::Unread {
            model: "bonsai-2.5-27b".into(),
        });
        let s = serde_json::to_string(&sent).unwrap();
        assert_eq!(
            s,
            r#"{"as":"left_out","why":"unread","model":"bonsai-2.5-27b"}"#
        );
        assert_eq!(serde_json::from_str::<Sent>(&s).unwrap(), sent);
    }

    #[test]
    fn the_default_limits_take_text_only() {
        let l = InputLimits::default();
        assert!(!l.vision && !l.pdf && l.max_images == 0);
        let s = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<InputLimits>(&s).unwrap(), l);
        let rule = ImageTokens::Patch {
            px: 28,
            max_tokens: 4_784,
            times_1000: 1_000,
        };
        assert_eq!(
            serde_json::to_string(&rule).unwrap(),
            r#"{"rule":"patch","px":28,"max_tokens":4784,"times_1000":1000}"#
        );
    }

    #[test]
    fn a_send_leaves_out_what_is_default() {
        let s = serde_json::to_string(&FileSend::auto(blob())).unwrap();
        assert_eq!(s, format!(r#"{{"blob":"{}","form":"auto"}}"#, blob()));
        let back: FileSend = serde_json::from_str(&format!(r#"{{"blob":"{}"}}"#, blob())).unwrap();
        assert_eq!(back, FileSend::auto(blob()));
    }
}
