//! The words of attached files (plan-attachments 7): a tile's facts line, a card's, the
//! tray's total, the drop target's words, the choice row's sentences and buttons, why a
//! file is not added, and the names assistive technology reads.
//!
//! The host writes these (`FilePlan.facts`, `note`, `Offer.label`, `FileTotal.line`), so
//! the two apps and the terminal say the same things; `tests/fixtures/ui/attach-format.json`
//! holds the vectors.
//!
//! Sizes of files are in units of 1,024 (`412 KB`, `4.2 MB`), as the 30 MB cap is.
//! Ranges use an en dash where they are shown (`pages 1–58`) and "to" where they are
//! spoken ([`spoken`]).

use crate::format;
use low_types::{
    FileBlock, FileCard, FileFacts, FileKind, FileKind as K, FilePart, FilePlan, FileState, Handle,
    LeftOut, Looks, OldOffice, Route, Sent, SentAs, Unreadable,
};

/// The middle dot that joins the parts of a facts line.
pub const SEP: &str = " · ";

/// The status line's idle hint gains this last part, the first to go when space is short.
pub const IDLE_HINT: &str = "drop or paste files";

/// The longest name LOW keeps, in characters (plan 9).
pub const NAME_MAX: usize = 120;

// ---------------------------------------------------------------------------------------
// Numbers

/// A file's size in units of 1,024: `412 KB` below a megabyte, `4.2 MB` below ten,
/// `48 MB` from there; `0 KB` rounds up to `1 KB` for a file with any bytes.
pub fn size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if bytes < MB {
        let kb = bytes.div_ceil(KB).max(u64::from(bytes > 0));
        if kb < 1024 {
            return format!("{kb} KB");
        }
    }
    let tenths = (bytes * 10 + MB / 2) / MB;
    if tenths < 100 {
        format!("{}.{} MB", tenths / 10, tenths % 10)
    } else {
        format!("{} MB", (bytes + MB / 2) / MB)
    }
}

/// A byte room in MB with one decimal, rounded down, as a limit is quoted: `0.7`.
pub fn room_mb(bytes: u64) -> String {
    let tenths = bytes * 10 / (1024 * 1024);
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// An amount in MB with one decimal, rounded half up, at least `0.1` for any bytes:
/// `0.6`.
pub fn mb(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    let tenths = ((bytes * 10 + MB / 2) / MB).max(u64::from(bytes > 0));
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// What reading the files once costs: `$0.18`, and below a cent `$0.004`.
pub fn cost(usd: f64) -> String {
    if usd >= 0.01 {
        let cents = (usd * 100.0 + 0.5).floor() as u64;
        format!("${}.{:02}", cents / 100, cents % 100)
    } else {
        format::money(usd)
    }
}

/// Tokens of a file: `0.4K` below a thousand, then as [`format::tokens`] (`1.6K`, `41K`),
/// and `1.9M` from a million.
pub fn tok(n: u32) -> String {
    let n = u64::from(n);
    if n < 1000 {
        let tenths = (n + 50) / 100;
        return format!("0.{}K", tenths.clamp(1, 9));
    }
    if n >= 1_000_000 {
        let tenths = (n + 50_000) / 100_000;
        return if tenths.is_multiple_of(10) {
            format!("{}M", tenths / 10)
        } else {
            format!("{}.{}M", tenths / 10, tenths % 10)
        };
    }
    format::tokens(n)
}

fn plural(n: u32, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{} {many}", format::count(n))
    }
}

/// `a–b` with thousands marked; one number when `a == b`.
fn span([a, b]: [u32; 2]) -> String {
    if a == b {
        format::count(a)
    } else {
        format!("{}–{}", format::count(a), format::count(b))
    }
}

/// Shown words as a screen reader says them: an en dash between numbers becomes "to"
/// ("Send pages 1 to 58"), the middle dot a comma, `≈` "about".
pub fn spoken(words: &str) -> String {
    words
        .replace('–', " to ")
        .replace(SEP, ", ")
        .replace("≈ ", "about ")
}

// ---------------------------------------------------------------------------------------
// Names

/// A file's name as LOW keeps and shows it (plan 9): no path separators, control
/// characters or direction overrides; at most [`NAME_MAX`] characters with the extension
/// kept; never empty.
pub fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .filter(|c| {
            !c.is_control()
                && !('\u{202a}'..='\u{202e}').contains(c)
                && !('\u{2066}'..='\u{2069}').contains(c)
        })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        return "file".into();
    }
    if cleaned.chars().count() <= NAME_MAX {
        return cleaned.to_string();
    }
    let ext = extension(cleaned).filter(|e| e.chars().count() < 16);
    let keep = NAME_MAX - ext.map_or(0, |e| e.chars().count() + 1);
    let stem: String = cleaned.chars().take(keep).collect();
    match ext {
        Some(e) => format!("{stem}.{e}"),
        None => stem,
    }
}

fn extension(name: &str) -> Option<&str> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(ext)
}

/// `name` within `max` characters with an ellipsis in the middle that keeps the
/// extension: `quarterly-rep…t.pdf`.
pub fn middle(name: &str, max: usize) -> String {
    let n = name.chars().count();
    if n <= max || max < 5 {
        return name.to_string();
    }
    let tail_len = extension(name).map_or(0, |e| e.chars().count() + 1) + 1;
    let tail_len = tail_len.min(max / 2);
    let head_len = max - 1 - tail_len;
    let head: String = name.chars().take(head_len).collect();
    let tail: String = name.chars().skip(n - tail_len).collect();
    format!("{head}…{tail}")
}

// ---------------------------------------------------------------------------------------
// Kinds

/// The word for a file's kind on its tile: `PDF`, `Spreadsheet`, `Word document`,
/// `Slides`, and for text by its media type `Markdown`, `CSV`, `TSV`, `JSON`, `HTML`,
/// `SVG source`, `Code` or `Text`. An image has none: its size in pixels stands there.
pub fn kind_word(kind: FileKind, media_type: &str) -> &'static str {
    match kind {
        K::Image => "Image",
        K::Pdf => "PDF",
        K::Sheet => "Spreadsheet",
        K::Doc => "Word document",
        K::Slides => "Slides",
        K::Text => match media_type {
            "text/markdown" => "Markdown",
            "text/csv" => "CSV",
            "text/tab-separated-values" => "TSV",
            "application/json" => "JSON",
            "text/html" => "HTML",
            "image/svg+xml" => "SVG source",
            "text/x-code" => "Code",
            _ => "Text",
        },
    }
}

/// The word for a kind inside a sentence or a label: `image`, `PDF`, `spreadsheet`.
fn kind_noun(kind: FileKind) -> &'static str {
    match kind {
        K::Image => "image",
        K::Pdf => "PDF",
        K::Text => "text",
        K::Sheet => "spreadsheet",
        K::Doc => "Word document",
        K::Slides => "slides",
    }
}

/// The size of a file in its own units: `12 pages`, `212 lines`, `3 sheets`, `24 slides`;
/// `None` for an image or a Word document.
fn extent(kind: FileKind, f: &FileFacts) -> Option<String> {
    match kind {
        K::Pdf => f.pages.map(|n| plural(n, "page", "pages")),
        K::Slides => f.pages.map(|n| plural(n, "slide", "slides")),
        K::Text => f.lines.map(|n| plural(n, "line", "lines")),
        K::Sheet => f.sheets.map(|n| plural(n, "sheet", "sheets")),
        K::Image | K::Doc => None,
    }
}

/// The part of a file sent, in words: `pages 1–58 of 212`, `lines 9,001–13,000 of
/// 13,000`.
fn part_words(kind: FileKind, f: &FileFacts, part: &FilePart) -> Option<String> {
    if let Some(p) = part.pages {
        let unit = if kind == K::Slides { "slides" } else { "pages" };
        let one = if kind == K::Slides { "slide" } else { "page" };
        let what = if p[0] == p[1] { one } else { unit };
        let of = f.pages.map(|n| format!(" of {}", format::count(n)));
        return Some(format!("{what} {}{}", span(p), of.unwrap_or_default()));
    }
    let l = part.lines?;
    let what = if kind == K::Sheet { "rows" } else { "lines" };
    let of = f.lines.map(|n| format!(" of {}", format::count(n)));
    Some(format!("{what} {}{}", span(l), of.unwrap_or_default()))
}

// ---------------------------------------------------------------------------------------
// Tiles and cards

/// A tile's facts line (plan 7.3): the parts joined by " · ", the token part last.
/// `up_to`: the tokens are a ceiling, not an estimate (a PDF on Chat Completions, where
/// LOW cannot set its detail).
///
/// `1456 × 819 · 412 KB · ≈ 1.6K tok`, `PDF · 12 pages · as text · ≈ 9.1K tok`,
/// `PDF · pages 3–5 as images · ≈ 4.7K tok`, `Spreadsheet · 3 sheets · first 1,000 rows
/// each · ≈ 18K tok`.
pub fn facts(file: &FileBlock, plan: &FilePlan, up_to: bool) -> String {
    let f = &file.facts;
    let mut parts: Vec<String> = Vec::new();
    if file.kind == K::Image {
        let (w, h) = (plan.width.or(f.width), plan.height.or(f.height));
        if let (Some(w), Some(h)) = (w, h) {
            parts.push(format!("{w} × {h}"));
        }
        if f.animated {
            parts.push("first frame only".into());
        } else {
            let bytes = if plan.bytes > 0 {
                plan.bytes
            } else {
                file.bytes
            };
            parts.push(size(bytes));
        }
    } else {
        parts.push(kind_word(file.kind, &file.media_type).into());
        match (plan.sent, &plan.part) {
            (SentAs::Pages, Some(FilePart { pages: Some(p), .. })) => {
                parts.push(format!("pages {} as images", span(*p)));
            }
            (_, Some(part)) => {
                if let Some(w) = part_words(file.kind, f, part) {
                    parts.push(w);
                }
            }
            (_, None) => {
                if let Some(e) = extent(file.kind, f) {
                    parts.push(e);
                }
            }
        }
        if file.kind == K::Sheet && f.rows.is_some_and(|r| r > 1000) && plan.part.is_none() {
            parts.push("first 1,000 rows each".into());
        }
        if plan.sent == SentAs::Text && matches!(file.kind, K::Pdf) {
            parts.push("as text".into());
        }
    }
    if plan.sent != SentAs::None {
        let t = tok(plan.tokens);
        parts.push(if up_to {
            format!("up to {t} tok")
        } else {
            format!("≈ {t} tok")
        });
    }
    parts.join(SEP)
}

/// A card's facts line in the transcript (plan 7.8): the kind, its size, and the form it
/// was sent in; no tokens. `PDF · 12 pages · as text`, `1456 × 819`.
pub fn card_facts(file: &FileBlock, sent: Option<&Sent>) -> String {
    let f = &file.facts;
    let mut parts: Vec<String> = Vec::new();
    if file.kind == K::Image {
        let (w, h) = match sent {
            Some(Sent::Native {
                width: Some(w),
                height: Some(h),
            }) => (Some(*w), Some(*h)),
            _ => (f.width, f.height),
        };
        if let (Some(w), Some(h)) = (w, h) {
            parts.push(format!("{w} × {h}"));
        } else {
            parts.push("Image".into());
        }
        if f.animated {
            parts.push("first frame only".into());
        }
    } else {
        parts.push(kind_word(file.kind, &file.media_type).into());
        let part = match sent {
            Some(Sent::Text { part: Some(p) }) => Some(*p),
            _ => file.part,
        };
        match sent {
            Some(Sent::Pages { pages }) => parts.push(format!("pages {} as images", span(*pages))),
            _ => match part.as_ref().and_then(|p| part_words(file.kind, f, p)) {
                Some(w) => parts.push(w),
                None => parts.extend(extent(file.kind, f)),
            },
        }
        if file.kind == K::Pdf && matches!(sent, Some(Sent::Text { .. })) {
            parts.push("as text".into());
        }
    }
    if let Some(Sent::LeftOut(LeftOut::Unread { .. })) = sent {
        parts.push("left out".into());
    }
    parts.join(SEP)
}

/// The words of a card whose file is no longer there.
pub fn gone(state: FileState) -> &'static str {
    match state {
        FileState::Removed => "Removed",
        FileState::Missing => "No longer on this computer",
    }
}

/// A sent file as a transcript shows it: turn `turn`'s file `file.n`. The host fills
/// `thumb`; `state` is set when the store no longer has it.
pub fn card(turn: u32, file: &FileBlock, sent: Option<&Sent>) -> FileCard {
    let image = file.kind == K::Image;
    FileCard {
        n: file.n,
        handle: Handle::file(turn, file.n),
        blob: file.blob.clone(),
        name: file.name.clone(),
        kind: file.kind,
        facts: card_facts(file, sent),
        thumb: None,
        width: if image { file.facts.width } else { None },
        height: if image { file.facts.height } else { None },
        state: None,
    }
}

// ---------------------------------------------------------------------------------------
// The tray's total and the status line

/// What the tray costs, as the status line says it (plan 7.7). `cost_usd` on a metered
/// model, `secs` on a local one, `room` (bytes used of the route's room) on the ChatGPT
/// plan route; the first that is given is said.
///
/// `3 files · ≈ 45K tokens · about $0.18 to read once`.
pub fn total_line(
    files: u32,
    tokens: u32,
    cost_usd: Option<f64>,
    secs: Option<f32>,
    room: Option<(u64, u64)>,
) -> String {
    let mut parts = vec![
        plural(files, "file", "files"),
        format!("≈ {} tokens", tok(tokens)),
    ];
    if let Some((used, of)) = room {
        parts.push(format!("{} of {} MB", mb(used), room_mb(of)));
    } else if let Some(c) = cost_usd {
        parts.push(format!("about {} to read once", cost(c)));
    } else if let Some(s) = secs {
        parts.push(format!("about {} to read", format::estimate(f64::from(s))));
    }
    parts.join(SEP)
}

/// The status line while a file waits for a choice.
pub fn choose_line(name: &str) -> String {
    format!("Choose how to send {name}")
}

/// The status line while a file is read.
pub fn reading_line(name: &str) -> String {
    format!("Reading {name}…")
}

/// A tile's facts line while its file is read: `Reading…`, `Reading page 37 of 120`.
pub fn reading_facts(done: Option<u32>, total: Option<u32>) -> String {
    match (done, total) {
        (Some(d), Some(t)) => format!(
            "Reading page {} of {}",
            format::count(d.max(1)),
            format::count(t)
        ),
        _ => "Reading…".into(),
    }
}

/// Send's tooltip while a file holds it.
pub fn send_waits(name: &str, choice: bool) -> String {
    if choice {
        choose_line(name)
    } else {
        format!("Waiting for {name}")
    }
}

// ---------------------------------------------------------------------------------------
// Dropping and pasting

/// What a drag over the chat would do, by the names alone (plan 7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drop {
    /// Files it would attach.
    pub attach: u32,
    /// Text files inside the project it would mention.
    pub mention_files: u32,
    /// Folders it would mention.
    pub mention_folders: u32,
    /// The paths are not known until the drop (Wayland).
    pub unknown: bool,
}

/// The drop target's words: `Drop to attach 2 files`, `Drop to mention 1 folder`, `Drop
/// to attach 2 files and mention 1`, `Drop to add files`.
pub fn drop_words(d: Drop) -> String {
    let mention = d.mention_files + d.mention_folders;
    if d.unknown || (d.attach == 0 && mention == 0) {
        return "Drop to add files".into();
    }
    let attach = plural(d.attach, "file", "files");
    if mention == 0 {
        return format!("Drop to attach {attach}");
    }
    if d.attach > 0 {
        return format!(
            "Drop to attach {attach} and mention {}",
            format::count(mention)
        );
    }
    match (d.mention_files, d.mention_folders) {
        (f, 0) => format!("Drop to mention {}", plural(f, "file", "files")),
        (0, g) => format!("Drop to mention {}", plural(g, "folder", "folders")),
        (f, g) => format!(
            "Drop to mention {} and {}",
            plural(f, "file", "files"),
            plural(g, "folder", "folders")
        ),
    }
}

/// The toast when more files came than a message takes.
pub fn too_many(left_out: u32) -> String {
    format!(
        "A message takes at most {} files; {} {} left out.",
        low_types::FILES_PER_MESSAGE,
        format::count(left_out),
        if left_out == 1 { "was" } else { "were" }
    )
}

/// The toast that counts files LOW could not read: `3 files were left out`.
pub fn left_out(n: u32) -> String {
    if n == 1 {
        "1 file was left out".into()
    } else {
        format!("{} files were left out", format::count(n))
    }
}

/// The announcement when a file is added: `Attached Pasted image`.
pub fn attached(name: &str) -> String {
    format!("Attached {name}")
}

// ---------------------------------------------------------------------------------------
// Why a file is not added (plan 7.9)

fn claimed_word(kind: FileKind) -> &'static str {
    match kind {
        K::Image => "an image",
        K::Pdf => "a PDF",
        K::Text => "a text file",
        K::Sheet => "a spreadsheet",
        K::Doc => "a Word document",
        K::Slides => "a slide deck",
    }
}

fn looks_word(looks: Looks) -> &'static str {
    match looks {
        Looks::Zip => "a ZIP archive",
        Looks::Archive => "an archive",
        Looks::Pdf => "a PDF",
        Looks::Image => "an image",
        Looks::Text => "text",
        Looks::Office => "an Office file",
        Looks::Audio => "an audio file",
        Looks::Video => "a video",
        Looks::Program => "a program",
        Looks::Unknown => "something else",
    }
}

/// Why `name` is not added, as the status line says it.
pub fn refused(name: &str, why: &Unreadable) -> String {
    match why {
        Unreadable::AudioVideo { video: true } => {
            format!("{name} is a video. LOW does not read audio or video.")
        }
        Unreadable::AudioVideo { video: false } => {
            format!("{name} is an audio file. LOW does not read audio or video.")
        }
        Unreadable::Archive => {
            format!("{name} is an archive. Unpack it and attach the files you need.")
        }
        Unreadable::Unknown => format!("{name} is not a kind of file LOW can read."),
        Unreadable::OldOffice {
            format: OldOffice::Word,
        } => format!("{name} is an old Word format. Save it as .docx and attach it again."),
        Unreadable::OldOffice {
            format: OldOffice::PowerPoint,
        } => {
            format!("{name} is an old PowerPoint format. Save it as .pptx and attach it again.")
        }
        Unreadable::TooBig { bytes, limit } => {
            format!("{name} is {}; the limit is {}.", size(*bytes), size(*limit))
        }
        Unreadable::Encrypted => {
            format!("{name} is password-protected. Remove the password and attach it again.")
        }
        Unreadable::Damaged => format!("{name} could not be read: the file is damaged."),
        Unreadable::TimedOut => {
            format!("{name} took too long to read. Try a smaller part of it.")
        }
        Unreadable::Heic => {
            format!("{name} can't be read on this system. Export it as JPEG or PNG.")
        }
        Unreadable::Mismatch { claimed, looks } => format!(
            "{name} is not {} (it looks like {}).",
            claimed_word(*claimed),
            looks_word(*looks)
        ),
        Unreadable::TooManyPixels { width, height } => format!(
            "{name} is {width} × {height}; the limit is {} megapixels.",
            low_types::IMAGE_MAX_PIXELS / 1_000_000
        ),
        Unreadable::TooManyPages { pages } => format!(
            "{name} has {} pages; the limit is {}.",
            format::count(*pages),
            format::count(low_types::PDF_MAX_PAGES)
        ),
        Unreadable::NotAFile => "LOW attaches files. Mention a folder with @ instead.".into(),
    }
}

/// "Attach again" on a file the store no longer has: `name` when the host still knows it.
pub fn not_here(name: Option<&str>) -> String {
    format!(
        "{} is no longer on this computer.",
        name.unwrap_or("The file")
    )
}

/// A reader gave up on `name` as too large, without saying its pages or pixels.
pub fn too_large(name: &str) -> String {
    format!("{name} is too large for LOW to read.")
}

// ---------------------------------------------------------------------------------------
// Why a message with files was not sent (the engine's notice, plan 8.2)

/// `name` cannot go to the model as it is: `report.pdf: too long for this chat. The
/// message was not sent.` `why` is the plan's note or short reason.
pub fn not_sent(name: &str, why: &str) -> String {
    format!(
        "{name}: {}. The message was not sent.",
        why.trim_end_matches('.')
    )
}

/// More files came with the message than a message takes.
pub fn too_many_not_sent(left_out: u32) -> String {
    format!("{} The message was not sent.", too_many(left_out))
}

/// The store no longer has a file the message names; `name` when the client gave one.
pub fn not_in_store(name: Option<&str>) -> String {
    format!(
        "{} is no longer in LOW's store, so the message was not sent. Attach it again.",
        name.unwrap_or("A file")
    )
}

/// The model takes no images, and the message has some.
pub fn no_images_not_sent(model: &str) -> String {
    format!(
        "{model} does not take images, so the message was not sent. Choose a model that \
         does, or send it without them."
    )
}

// ---------------------------------------------------------------------------------------
// Choices (plan 6.2, 7.4)

/// Who reads at most so many pages, in a sentence.
fn reader(route: Route) -> &'static str {
    match route {
        Route::Anthropic => "Claude",
        Route::OpenAi => "OpenAI",
        Route::ChatgptPlan => "The ChatGPT plan route",
        Route::Compatible => "This server",
        Route::LlamaServer => "This local model",
        Route::Other => "This model",
    }
}

/// Why a file waits for a choice, or cannot go as it is: the choice row's sentence
/// ([`Choice::sentence`]) and the tile's short reason ([`Choice::short`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    /// An image, and the model does not read images.
    NoVision { model: String },
    /// A scan, and the model does not read images.
    ScanNoVision { name: String, model: String },
    /// A scan, a vision model that does not read PDFs: its pages can go as images.
    ScanAsPages { name: String },
    /// Longer than the room left.
    TooLong {
        name: String,
        tokens: u32,
        room: u32,
    },
    /// Over the route's page limit.
    TooManyPages {
        name: String,
        pages: u32,
        max: u32,
        route: Route,
    },
    /// Over the route's byte room per request (the ChatGPT plan route).
    TooBigForRoute { name: String, bytes: u64, room: u64 },
    /// The epoch's files already fill the route's byte room.
    RoomFull { carried: u64, room: u64 },
    /// A scan, and this build cannot draw PDF pages.
    NoRenderer { name: String },
}

impl Choice {
    /// The choice row's sentence.
    pub fn sentence(&self) -> String {
        match self {
            Choice::NoVision { model } => format!("{model} does not read images."),
            Choice::ScanNoVision { name, model } => format!(
                "{name} has no text, only pictures of pages, and {model} does not read images."
            ),
            Choice::ScanAsPages { name } => {
                format!("{name} has no text. LOW can send its pages as images.")
            }
            Choice::TooLong { name, tokens, room } => format!(
                "{name} is about {} tokens; this chat has room for {}.",
                tok(*tokens),
                tok(*room)
            ),
            Choice::TooManyPages {
                name,
                pages,
                max,
                route,
            } => format!(
                "{name} has {} pages; {} reads at most {} at once.",
                format::count(*pages),
                reader(*route),
                format::count(*max)
            ),
            Choice::TooBigForRoute { name, bytes, room } => format!(
                "{name} is {}; the ChatGPT plan route takes about {} MB of files per request.",
                size(*bytes),
                room_mb(*room)
            ),
            Choice::RoomFull { carried, room } => format!(
                "This chat already carries {} MB of files; the ChatGPT plan route takes about {} MB.",
                mb(*carried),
                room_mb(*room)
            ),
            Choice::NoRenderer { name } => {
                format!("{name} has no text, and this build of LOW cannot draw PDF pages.")
            }
        }
    }

    /// The tile's short reason, after its glyph.
    pub fn short(&self) -> &'static str {
        match self {
            Choice::NoVision { .. } => "this model does not read images",
            Choice::ScanNoVision { .. } => "no text; this model does not read images",
            Choice::ScanAsPages { .. } => "no text; send its pages as images",
            Choice::TooLong { .. } => "too long for this chat",
            Choice::TooManyPages { .. } => "too many pages for this model",
            Choice::TooBigForRoute { .. } | Choice::RoomFull { .. } => "too big for this route",
            Choice::NoRenderer { .. } => "no text; LOW cannot draw its pages",
        }
    }

    /// Nothing but removing it or another model helps: the row is `error_soft`.
    pub fn is_error(&self) -> bool {
        matches!(
            self,
            Choice::NoVision { .. } | Choice::ScanNoVision { .. } | Choice::NoRenderer { .. }
        )
    }
}

/// The choice row's group name: `manual.pdf needs a choice`.
pub fn choice_name(name: &str) -> String {
    format!("{name} needs a choice")
}

/// Button words (plan 7.4).
pub mod offer {
    use super::{span, tok};
    use crate::format;

    pub const MODEL: &str = "Choose another model";
    pub const REMOVE: &str = "Remove";
    pub const AS_TEXT: &str = "Send as text";
    pub const ORIGINAL: &str = "Send the original";

    /// `Send the original (284K tok)`.
    pub fn original(tokens: u32) -> String {
        format!("{ORIGINAL} ({} tok)", tok(tokens))
    }

    /// `Send as text (96K tok)`.
    pub fn as_text(tokens: u32) -> String {
        format!("{AS_TEXT} ({} tok)", tok(tokens))
    }

    /// `Send as text (0.2 MB)`, where bytes are what binds.
    pub fn as_text_bytes(bytes: u64) -> String {
        format!("{AS_TEXT} ({} MB)", super::mb(bytes))
    }

    /// `Send pages 1–58`.
    pub fn pages(p: [u32; 2]) -> String {
        format!(
            "Send {} {}",
            if p[0] == p[1] { "page" } else { "pages" },
            span(p)
        )
    }

    /// `Send pages 1–8 as images`.
    pub fn pages_as_images(p: [u32; 2]) -> String {
        format!("{} as images", pages(p))
    }

    /// `Send the first 4,000 lines`.
    pub fn head(lines: u32) -> String {
        format!("Send the first {} lines", format::count(lines))
    }

    /// `Send the last 4,000 lines`.
    pub fn tail(lines: u32) -> String {
        format!("Send the last {} lines", format::count(lines))
    }

    /// `Send it smaller (1024 px)`.
    pub fn smaller(edge: u32) -> String {
        format!("Send it smaller ({edge} px)")
    }
}

// ---------------------------------------------------------------------------------------
// Notes, notices and the model picker

/// The tooltip of a PDF LOW sends as text because the model does not read PDFs.
pub fn converted_note(model: &str) -> String {
    format!(
        "{model} does not read PDFs itself, so LOW sends this one as text. Pictures in it are left out."
    )
}

/// The tooltip of a PDF `[attachments] pdf = "auto"` sends as text because of its size.
pub const AUTO_TEXT_NOTE: &str =
    "A PDF over 8 MB or a quarter of the room left is sent as text. Pictures in it are left out.";

/// The notice after a model change (plan 6.3): `Switched to bonsai-2.5-27b. It does not
/// read images: 2 images in this chat are left out. report.pdf is now sent as text.`
pub fn model_change(model: &str, images_left_out: u32, as_text: &[&str]) -> String {
    let mut out = format!("Switched to {model}.");
    if images_left_out > 0 {
        let what = if images_left_out == 1 {
            "1 image in this chat is".to_string()
        } else {
            format!("{} images in this chat are", format::count(images_left_out))
        };
        out.push_str(&format!(" It does not read images: {what} left out."));
    }
    match as_text {
        [] => {}
        [one] => out.push_str(&format!(" {one} is now sent as text.")),
        many => out.push_str(&format!(
            " {} files are now sent as text.",
            format::count(u32::try_from(many.len()).unwrap_or(u32::MAX))
        )),
    }
    out
}

/// The compaction notice's added sentence: `3 files are no longer sent; LOW reads them
/// again when it needs to.`
pub fn compacted(files: u32) -> String {
    if files == 1 {
        "1 file is no longer sent; LOW reads it again when it needs to.".into()
    } else {
        format!(
            "{} files are no longer sent; LOW reads them again when it needs to.",
            format::count(files)
        )
    }
}

/// The notice for a file the store no longer has.
pub fn missing_notice(name: &str) -> String {
    format!("{name} is no longer on this computer; LOW told the model it is missing.")
}

/// What choosing a model does to the chat's files (plan 7.10), the first that applies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerLine {
    /// The model cannot read some of them: `Can't read 2 images in this chat`.
    CannotRead { kind: FileKind, n: u32 },
    /// Another provider: `Sends this chat's 3 files to OpenAI`.
    Sends { files: u32, provider: String },
    /// A change of form: `Reads report.pdf as text`.
    AsText { name: String },
}

impl PickerLine {
    pub fn words(&self) -> String {
        match self {
            PickerLine::CannotRead { kind, n } => {
                let noun = match (kind, *n == 1) {
                    (K::Image, true) => "image".to_string(),
                    (K::Image, false) => "images".to_string(),
                    (k, true) => kind_noun(*k).to_string(),
                    (_, false) => "files".to_string(),
                };
                format!("Can't read {} {noun} in this chat", format::count(*n))
            }
            PickerLine::Sends { files, provider } => format!(
                "Sends this chat's {} to {provider}",
                plural(*files, "file", "files")
            ),
            PickerLine::AsText { name } => format!("Reads {name} as text"),
        }
    }
}

// ---------------------------------------------------------------------------------------
// Names for assistive technology (plan 7.14)

/// A tile's or a card's name: `report.pdf, attachment`.
pub fn tile_name(name: &str) -> String {
    format!("{name}, attachment")
}

/// A gallery image's name: `screenshot.png, image`.
pub fn image_name(name: &str) -> String {
    format!("{name}, image")
}

/// A tile's close button: `Remove report.pdf`.
pub fn remove_name(name: &str) -> String {
    format!("Remove {name}")
}

/// The tray's and a message's files' group name.
pub const GROUP_NAME: &str = "Attachments";

/// The group's value: `3 files, about 45K tokens`; without tokens in a transcript.
pub fn group_value(files: u32, tokens: Option<u32>) -> String {
    let n = plural(files, "file", "files");
    match tokens {
        Some(t) => format!("{n}, about {} tokens", tok(t)),
        None => n,
    }
}

/// The "+2" tile's name: `Show 2 more images`.
pub fn more_images(n: u32) -> String {
    format!(
        "Show {} more {}",
        format::count(n),
        if n == 1 { "image" } else { "images" }
    )
}

/// The ghost button under a stack of cards: `Show 3 more files`.
pub fn more_files(n: u32) -> String {
    format!("Show {}", plural(n, "more file", "more files"))
}

/// The egui preview sheet's name: `Preview of report.pdf`.
pub fn preview_name(name: &str) -> String {
    format!("Preview of {name}")
}

/// A reference's tooltip and popover title: `report.pdf, page 3`, `report.pdf, pages 3 to
/// 5`, `notes.md, lines 120 to 140`.
pub fn reference_name(name: &str, h: &Handle) -> String {
    match (h.pages, h.lines) {
        (Some((a, b)), _) if a == b => format!("{name}, page {a}"),
        (Some((a, b)), _) => format!("{name}, pages {a} to {b}"),
        (None, Some((a, b))) if a == b => format!("{name}, line {a}"),
        (None, Some((a, b))) => format!("{name}, lines {a} to {b}"),
        (None, None) => name.to_string(),
    }
}

/// The label line the model reads before a file whose bytes are not sent: `(removed)`,
/// `(image; bonsai-2.5-27b does not read images, so it is left out)`.
pub fn left_out_words(kind: FileKind, why: &LeftOut) -> String {
    match why {
        LeftOut::Removed | LeftOut::Missing => "removed".into(),
        LeftOut::Unread { model } => format!(
            "{}; {model} does not read {}, so it is left out",
            kind_noun(kind),
            if kind == K::Image { "images" } else { "it" }
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use low_types::{BlobId, FileForm, Level};
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Vectors {
        size: Vec<(u64, String)>,
        tok: Vec<(u32, String)>,
        facts: Vec<FactsCase>,
        cards: Vec<CardCase>,
        totals: Vec<TotalCase>,
        drops: Vec<DropCase>,
        refused: Vec<RefusedCase>,
        choices: Vec<ChoiceCase>,
        names: Vec<(String, String)>,
        middle: Vec<(String, usize, String)>,
    }

    #[derive(Deserialize)]
    struct FactsCase {
        file: FileBlock,
        plan: FilePlanIn,
        #[serde(default)]
        up_to: bool,
        line: String,
    }

    #[derive(Deserialize)]
    struct FilePlanIn {
        sent: SentAs,
        tokens: u32,
        #[serde(default)]
        bytes: u64,
        #[serde(default)]
        width: Option<u32>,
        #[serde(default)]
        height: Option<u32>,
        #[serde(default)]
        part: Option<FilePart>,
    }

    #[derive(Deserialize)]
    struct CardCase {
        file: FileBlock,
        sent: Option<Sent>,
        line: String,
    }

    #[derive(Deserialize)]
    struct TotalCase {
        files: u32,
        tokens: u32,
        cost_usd: Option<f64>,
        secs: Option<f32>,
        room: Option<(u64, u64)>,
        line: String,
    }

    #[derive(Deserialize)]
    struct DropCase {
        attach: u32,
        mention_files: u32,
        mention_folders: u32,
        unknown: bool,
        words: String,
    }

    #[derive(Deserialize)]
    struct RefusedCase {
        name: String,
        why: Unreadable,
        words: String,
    }

    #[derive(Deserialize)]
    struct ChoiceCase {
        choice: serde_json::Value,
        sentence: String,
        short: String,
    }

    fn vectors() -> Vectors {
        let text = include_str!("../../../tests/fixtures/ui/attach-format.json");
        serde_json::from_str(text).expect("attach-format.json")
    }

    fn choice(v: &serde_json::Value) -> Choice {
        let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let n = |k: &str| v[k].as_u64().unwrap_or_default();
        let route = match v["route"].as_str() {
            Some("anthropic") => Route::Anthropic,
            Some("chatgpt_plan") => Route::ChatgptPlan,
            _ => Route::Other,
        };
        match v["kind"].as_str().unwrap() {
            "no_vision" => Choice::NoVision { model: s("model") },
            "scan_no_vision" => Choice::ScanNoVision {
                name: s("name"),
                model: s("model"),
            },
            "scan_as_pages" => Choice::ScanAsPages { name: s("name") },
            "too_long" => Choice::TooLong {
                name: s("name"),
                tokens: n("tokens") as u32,
                room: n("room") as u32,
            },
            "too_many_pages" => Choice::TooManyPages {
                name: s("name"),
                pages: n("pages") as u32,
                max: n("max") as u32,
                route,
            },
            "too_big_for_route" => Choice::TooBigForRoute {
                name: s("name"),
                bytes: n("bytes"),
                room: n("room"),
            },
            "room_full" => Choice::RoomFull {
                carried: n("carried"),
                room: n("room"),
            },
            "no_renderer" => Choice::NoRenderer { name: s("name") },
            other => panic!("unknown choice {other}"),
        }
    }

    #[test]
    fn the_words_are_the_fixtures() {
        let v = vectors();
        for (n, want) in v.size {
            assert_eq!(size(n), want, "size {n}");
        }
        for (n, want) in v.tok {
            assert_eq!(tok(n), want, "tok {n}");
        }
        for c in v.facts {
            let plan = FilePlan {
                sent: c.plan.sent,
                tokens: c.plan.tokens,
                bytes: c.plan.bytes,
                secs: None,
                width: c.plan.width,
                height: c.plan.height,
                part: c.plan.part,
                facts: String::new(),
                level: Level::Info,
                note: None,
                short: None,
                offers: Vec::new(),
            };
            assert_eq!(facts(&c.file, &plan, c.up_to), c.line, "{}", c.file.name);
        }
        for c in v.cards {
            assert_eq!(
                card_facts(&c.file, c.sent.as_ref()),
                c.line,
                "{}",
                c.file.name
            );
        }
        for c in v.totals {
            assert_eq!(
                total_line(c.files, c.tokens, c.cost_usd, c.secs, c.room),
                c.line
            );
        }
        for c in v.drops {
            let d = Drop {
                attach: c.attach,
                mention_files: c.mention_files,
                mention_folders: c.mention_folders,
                unknown: c.unknown,
            };
            assert_eq!(drop_words(d), c.words);
        }
        for c in v.refused {
            assert_eq!(refused(&c.name, &c.why), c.words);
        }
        for c in v.choices {
            let ch = choice(&c.choice);
            assert_eq!(ch.sentence(), c.sentence);
            assert_eq!(ch.short(), c.short);
        }
        for (raw, want) in v.names {
            assert_eq!(clean_name(&raw), want, "{raw:?}");
        }
        for (raw, max, want) in v.middle {
            assert_eq!(middle(&raw, max), want, "{raw:?}");
        }
    }

    #[test]
    fn buttons_notices_and_names() {
        assert_eq!(offer::pages([1, 58]), "Send pages 1–58");
        assert_eq!(spoken(&offer::pages([1, 58])), "Send pages 1 to 58");
        assert_eq!(offer::pages_as_images([1, 8]), "Send pages 1–8 as images");
        assert_eq!(offer::as_text(96_000), "Send as text (96K tok)");
        assert_eq!(offer::original(284_000), "Send the original (284K tok)");
        assert_eq!(offer::tail(4000), "Send the last 4,000 lines");
        assert_eq!(offer::smaller(1024), "Send it smaller (1024 px)");
        assert_eq!(offer::as_text_bytes(200 * 1024), "Send as text (0.2 MB)");
        assert_eq!(
            too_many(3),
            "A message takes at most 10 files; 3 were left out."
        );
        assert_eq!(left_out(3), "3 files were left out");
        assert_eq!(left_out(1), "1 file was left out");
        assert_eq!(
            model_change("bonsai-2.5-27b", 2, &["report.pdf"]),
            "Switched to bonsai-2.5-27b. It does not read images: 2 images in this chat are \
             left out. report.pdf is now sent as text."
        );
        assert_eq!(
            compacted(3),
            "3 files are no longer sent; LOW reads them again when it needs to."
        );
        assert_eq!(
            PickerLine::CannotRead {
                kind: FileKind::Image,
                n: 2
            }
            .words(),
            "Can't read 2 images in this chat"
        );
        assert_eq!(
            PickerLine::Sends {
                files: 3,
                provider: "OpenAI".into()
            }
            .words(),
            "Sends this chat's 3 files to OpenAI"
        );
        assert_eq!(group_value(3, Some(45_000)), "3 files, about 45K tokens");
        assert_eq!(more_images(2), "Show 2 more images");
        assert_eq!(more_files(3), "Show 3 more files");
        assert_eq!(
            spoken("PDF · 12 pages · as text · ≈ 9.1K tok"),
            "PDF, 12 pages, as text, about 9.1K tok"
        );
        let h: Handle = "#6.f1:p3".parse().unwrap();
        assert_eq!(reference_name("report.pdf", &h), "report.pdf, page 3");
        assert_eq!(
            left_out_words(
                FileKind::Image,
                &LeftOut::Unread {
                    model: "bonsai-2.5-27b".into()
                }
            ),
            "image; bonsai-2.5-27b does not read images, so it is left out"
        );
        assert_eq!(reading_facts(Some(37), Some(120)), "Reading page 37 of 120");
        assert_eq!(
            drop_words(Drop {
                attach: 0,
                mention_files: 1,
                mention_folders: 1,
                unknown: false
            }),
            "Drop to mention 1 file and 1 folder"
        );
    }

    #[test]
    fn a_card_is_its_turns_file() {
        let file = FileBlock {
            blob: BlobId("9f".repeat(32)),
            name: "report.pdf".into(),
            media_type: "application/pdf".into(),
            kind: FileKind::Pdf,
            bytes: 1_843_200,
            facts: FileFacts {
                pages: Some(12),
                ..FileFacts::default()
            },
            n: 2,
            form: FileForm::Auto,
            part: None,
            edge: None,
        };
        let c = card(6, &file, Some(&Sent::Text { part: None }));
        assert_eq!(c.handle.to_string(), "#6.f2");
        assert_eq!(c.facts, "PDF · 12 pages · as text");
        assert_eq!(c.width, None);
        assert_eq!(gone(FileState::Missing), "No longer on this computer");
    }
}
