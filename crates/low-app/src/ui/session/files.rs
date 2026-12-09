//! Attached files in the composer (plan-attachments 7.2 to 7.7, ui-spec.md 5.26): the tray
//! of files that go with the next message, and how files come to it.
//!
//! - **The host.** The view reads no file itself. [`AttachHost`] is the host's store
//!   (`Host::files()`, [`crate::fx_files::HostFiles`]): it stages a file off the UI thread,
//!   says how a file would go to the session's model (`low_attach::plan`) and what the tray
//!   costs, and answers the transcript's and the preview's questions. Tests give a fake.
//! - **The tray** ([`Tray`]): each file is read ([`Staging`] reports, through an inbox that
//!   asks for one frame when something arrives), then planned for the session's model and
//!   room ([`room`]), and planned again when the model, the room or a choice changes. A
//!   file that waits for its reader or for a choice holds Send ([`Tray::hold`]).
//! - **How files come**: the add menu's picker ([`pick`]), a drop on the chat area
//!   ([`route_drop`]: a file inside the project that is not an image, a PDF or an Office
//!   file is mentioned as before; a folder too), a paste of pixels (a PNG written to
//!   `<cache>/paste/`, staged as "Pasted image"), of file references (as a drop) or of
//!   long text (a "Pasted text" file).
//!
//! The words all come from `low_view::attach`, as the terminal's and the Mac's do.

use low_core::attach::{StageOpts, StoreUsage, Swept, TextPart};
use low_types::{
    BlobId, FileBlock, FileForm, FileKind, FilePart, FilePlan, FileSend, FileState, FileTotal,
    InputLimits, Level, Offer, OfferId, Room, StageProgress, StagedFile,
};
use low_view::AppState;
use low_view::attach as words;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use low_tui::Staging;

/// The name a pasted picture is staged under.
pub const PASTED_IMAGE: &str = "Pasted image";
/// The name long pasted text is staged under.
pub const PASTED_TEXT: &str = "Pasted text";
/// The picker's title and the filters it offers (plan 7.2), in order.
pub const PICK_TITLE: &str = "Attach files";
pub const PICK_FILTERS: [(&str, &[&str]); 4] = [
    (
        "Supported files",
        &[
            "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif", "pdf", "docx", "xlsx",
            "xls", "pptx", "txt", "md", "markdown", "csv", "tsv", "json", "log", "rs", "py", "js",
            "ts", "tsx", "jsx", "go", "java", "kt", "swift", "c", "h", "cpp", "hpp", "cs", "rb",
            "php", "sh", "toml", "yaml", "yml", "xml", "html", "css", "sql",
        ],
    ),
    (
        "Images",
        &["png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif"],
    ),
    ("PDF", &["pdf"]),
    ("Documents", &["docx", "xlsx", "xls", "pptx"]),
];

/// Extensions of files a drop attaches even inside the project: pictures, PDFs and
/// Office files (a text file there is mentioned, as before).
const ATTACH_ALWAYS: [&str; 13] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif", "pdf", "docx", "xlsx", "xls",
    "pptx",
];

/// What attaching files needs from the host: the terminal's [`low_tui::FileHost`] (stage,
/// plan, total, sniff), and what the apps also show (thumbnails, a file that is gone, the
/// preview's text and pages, removing a file, the store's usage). The defaults answer
/// "not known", so a test's fake gives only what it uses.
pub trait AttachHost: low_tui::FileHost {
    /// Stage `path` as [`low_tui::FileHost::stage`] does, with a name and a source.
    fn stage_as(&self, path: PathBuf, opts: StageOpts, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let _ = opts;
        self.stage(path, on);
    }

    /// The JPEG the store keeps of `blob` (an image's, or a PDF's first page).
    fn thumb(&self, blob: &BlobId) -> Option<PathBuf> {
        let _ = blob;
        None
    }

    /// The store no longer has `blob`: removed from LOW, or missing.
    fn gone(&self, blob: &BlobId) -> Option<FileState> {
        let _ = blob;
        None
    }

    /// `blob` as staging answered it, again ("Attach again").
    fn staged(&self, blob: &BlobId) -> Option<StagedFile> {
        let _ = blob;
        None
    }

    /// A path to `blob` under `name`, for the system's own application.
    fn preview_path(&self, blob: &BlobId, name: &str) -> Result<PathBuf, String> {
        let _ = (blob, name);
        Err("This file cannot be opened here.".into())
    }

    /// `blob`'s text, or the lines or pages `part` names.
    fn text(&self, blob: &BlobId, part: Option<&FilePart>) -> Result<TextPart, String> {
        let _ = (blob, part);
        Err("This file has no text LOW can show.".into())
    }

    /// Draw page `page` of a PDF within `edge` px, off the caller's thread; `done` hears
    /// the JPEG's path.
    fn page(
        &self,
        blob: &BlobId,
        page: u32,
        edge: u32,
        done: Box<dyn FnOnce(Result<PathBuf, String>) + Send>,
    ) {
        let _ = (blob, page, edge);
        done(Err("This build of LOW cannot draw PDF pages.".into()));
    }

    /// Remove `blob` from LOW (its card says "Removed" from then on).
    fn remove(&self, blob: &BlobId) -> Result<(), String> {
        let _ = blob;
        Err("This file cannot be removed here.".into())
    }

    /// What the store holds.
    fn usage(&self) -> StoreUsage {
        StoreUsage::default()
    }

    /// Remove the stored files no chat uses.
    fn sweep(&self) -> Swept {
        Swept::default()
    }

    /// What another model (`provider/model`) takes of files, and its window, when the host
    /// can say without opening a session: the model picker's line (plan 7.10).
    fn model_inputs(&self, model: &str) -> Option<(InputLimits, Option<u32>)> {
        let _ = model;
        None
    }
}

// ---------------------------------------------------------------------------------------
// The tray

/// A file in the tray.
#[derive(Clone, Debug)]
pub struct TrayFile {
    /// The tray's own number for it, to match the reader's reports and to key its widgets.
    pub token: u64,
    /// Its name as shown: the file's own until the store names it.
    pub name: String,
    /// Where it came from ("Show in the file manager"); `None` for a paste.
    pub origin: Option<PathBuf>,
    /// The kind its name suggests, for the well while it is read.
    pub guess: FileKind,
    /// While it is read: the reader's progress.
    pub progress: Option<StageProgress>,
    /// When it was added (`egui` time): "Reading…" shows only past `stage_quiet_ms`.
    pub added: f64,
    /// It arrived by the user's hand this session: it rises in.
    pub rise: bool,
    /// Once in the store.
    pub staged: Option<StagedFile>,
    /// How it would go to the session's model, once staged.
    pub plan: Option<FilePlan>,
    /// The choices the user made of how it goes.
    pub form: FileForm,
    pub part: Option<FilePart>,
    pub edge: Option<u32>,
    /// Long pasted text: what "Insert as text instead" puts back in the draft.
    pub pasted: Option<String>,
}

impl TrayFile {
    /// Still being read.
    pub fn reading(&self) -> bool {
        self.staged.is_none()
    }

    /// The file as a message carries it, as file `n` of the message.
    pub fn block(&self, n: u32) -> Option<FileBlock> {
        let s = self.staged.as_ref()?;
        Some(FileBlock {
            blob: s.blob.clone(),
            name: s.name.clone(),
            media_type: s.media_type.clone(),
            kind: s.kind,
            bytes: s.bytes,
            facts: s.facts.clone(),
            n,
            form: self.form,
            part: self.part,
            edge: self.edge,
        })
    }

    /// The file as `Op::UserMessage` sends it.
    pub fn send(&self) -> Option<FileSend> {
        let s = self.staged.as_ref()?;
        Some(FileSend {
            blob: s.blob.clone(),
            name: None,
            form: self.form,
            part: self.part,
            edge: self.edge,
        })
    }

    /// It waits for a choice, or cannot go as it is.
    pub fn held(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|p| matches!(p.level, Level::Warn | Level::Error))
    }

    /// Its kind: the store's, or what its name suggests.
    pub fn kind(&self) -> FileKind {
        self.staged.as_ref().map_or(self.guess, |s| s.kind)
    }

    /// The facts line its tile shows.
    pub fn facts(&self) -> String {
        match (&self.staged, &self.plan) {
            (_, Some(p)) if !p.facts.is_empty() => p.facts.clone(),
            (Some(s), Some(p)) => words::facts(&self.block_of(s), p, false),
            (Some(s), None) => words::size(s.bytes),
            _ => String::new(),
        }
    }

    fn block_of(&self, s: &StagedFile) -> FileBlock {
        FileBlock {
            blob: s.blob.clone(),
            name: s.name.clone(),
            media_type: s.media_type.clone(),
            kind: s.kind,
            bytes: s.bytes,
            facts: s.facts.clone(),
            n: 1,
            form: self.form,
            part: self.part,
            edge: self.edge,
        }
    }
}

/// Why Send waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Send's tooltip and the status line's words: "Waiting for report.pdf", "Choose how to
    /// send manual.pdf".
    pub words: String,
    /// A file waits for a choice, rather than for its reader.
    pub choice: bool,
    /// The file it is.
    pub name: String,
}

/// What a report from the reader did to the tray.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrived {
    /// A file is ready: the announcement ("Attached report.pdf").
    Ready(String),
    /// A file was not added: why, in the words of 7.9.
    Refused(String),
}

type Inbox = Arc<Mutex<Vec<(u64, Staging)>>>;

/// The files that go with the next message.
#[derive(Clone, Default)]
pub struct Tray {
    pub files: Vec<TrayFile>,
    next: u64,
    inbox: Inbox,
    /// What the tray costs in all, as last planned.
    pub total: Option<FileTotal>,
    /// What the last plan was made for: planned again when it changes.
    planned: Option<u64>,
}

impl std::fmt::Debug for Tray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Tray")
            .field("files", &self.files)
            .field("total", &self.total)
            .finish()
    }
}

/// The kind a file's name suggests, before the store has read it.
pub fn guess_kind(name: &str) -> FileKind {
    let ext = extension(Path::new(name));
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "heic" | "heif" => FileKind::Image,
        "pdf" => FileKind::Pdf,
        "xlsx" | "xls" | "csv" | "tsv" => FileKind::Sheet,
        "docx" => FileKind::Doc,
        "pptx" => FileKind::Slides,
        _ => FileKind::Text,
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

impl Tray {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Room for this many more files in the message.
    pub fn room_left(&self) -> usize {
        low_types::FILES_PER_MESSAGE.saturating_sub(self.files.len())
    }

    /// Start staging `path` as a new tray file. `time` is the frame's clock; `ctx` is asked
    /// for a frame when the reader reports.
    pub fn add(
        &mut self,
        host: &Arc<dyn AttachHost>,
        ctx: &egui::Context,
        path: PathBuf,
        opts: StageOpts,
        time: f64,
    ) -> u64 {
        let name = opts.name.clone().unwrap_or_else(|| {
            path.file_name()
                .map(|n| words::clean_name(&n.to_string_lossy()))
                .unwrap_or_else(|| words::clean_name(&path.to_string_lossy()))
        });
        let token = self.push(name, (!opts.temp).then(|| path.clone()), time);
        let inbox = self.inbox.clone();
        let ctx = ctx.clone();
        host.stage_as(
            path,
            opts,
            Box::new(move |s| {
                inbox.lock().unwrap().push((token, s));
                ctx.request_repaint();
            }),
        );
        token
    }

    /// A tray file that waits for its reader, without starting one (a paste is written
    /// first, then [`Tray::stage_pushed`]).
    pub fn push(&mut self, name: String, origin: Option<PathBuf>, time: f64) -> u64 {
        self.next += 1;
        let token = self.next;
        self.files.push(TrayFile {
            token,
            guess: guess_kind(&name),
            name,
            origin,
            progress: None,
            added: time,
            rise: true,
            staged: None,
            plan: None,
            form: FileForm::Auto,
            part: None,
            edge: None,
            pasted: None,
        });
        self.planned = None;
        token
    }

    /// Hand a report for `token` to the tray as if the reader sent it (a paste that could
    /// not be written; tests).
    pub fn report(&self, token: u64, s: Staging) {
        self.inbox.lock().unwrap().push((token, s));
    }

    /// The inbox the reader of `token` reports to, for work that stages it later.
    pub fn reporter(&self, ctx: &egui::Context, token: u64) -> Box<dyn Fn(Staging) + Send + Sync> {
        let inbox = self.inbox.clone();
        let ctx = ctx.clone();
        Box::new(move |s| {
            inbox.lock().unwrap().push((token, s));
            ctx.request_repaint();
        })
    }

    /// A file staged elsewhere (the fixtures, "Attach again"), ready at once.
    pub fn insert(&mut self, file: StagedFile, plan: Option<FilePlan>) -> u64 {
        self.next += 1;
        let token = self.next;
        self.files.push(TrayFile {
            token,
            guess: file.kind,
            name: file.name.clone(),
            origin: None,
            progress: None,
            added: f64::NEG_INFINITY,
            rise: false,
            staged: Some(file),
            plan,
            form: FileForm::Auto,
            part: None,
            edge: None,
            pasted: None,
        });
        self.planned = None;
        token
    }

    /// Take the reader's reports that came in, in order.
    pub fn poll(&mut self) -> Vec<Arrived> {
        let reports: Vec<(u64, Staging)> = std::mem::take(&mut *self.inbox.lock().unwrap());
        reports
            .into_iter()
            .filter_map(|(token, s)| self.on_staging(token, s))
            .collect()
    }

    /// A report from the reader.
    pub fn on_staging(&mut self, token: u64, s: Staging) -> Option<Arrived> {
        let i = self.files.iter().position(|f| f.token == token)?;
        match s {
            Staging::Progress(p) => {
                self.files[i].progress = Some(p);
                None
            }
            Staging::Done(Ok(file)) => {
                // The same bytes twice are one file.
                if self
                    .files
                    .iter()
                    .enumerate()
                    .any(|(j, o)| j != i && o.staged.as_ref().is_some_and(|s| s.blob == file.blob))
                {
                    let f = self.files.remove(i);
                    self.planned = None;
                    return Some(Arrived::Refused(format!("{} is attached already.", f.name)));
                }
                let f = &mut self.files[i];
                f.name = file.name.clone();
                f.guess = file.kind;
                f.progress = None;
                f.staged = Some(file);
                self.planned = None;
                Some(Arrived::Ready(words::attached(&self.files[i].name)))
            }
            Staging::Done(Err(why)) => {
                self.files.remove(i);
                self.planned = None;
                Some(Arrived::Refused(why))
            }
        }
    }

    /// Plan every staged file for the session's model, and the total, when what they are
    /// planned for has changed since the last time.
    pub fn plan(&mut self, host: &dyn AttachHost, limits: &InputLimits, room: &Room) {
        let key = self.key(limits, room);
        if self.planned == Some(key) {
            return;
        }
        self.planned = Some(key);
        let mut plans = Vec::new();
        for (i, f) in self.files.iter_mut().enumerate() {
            f.plan = f.block(i as u32 + 1).map(|b| host.plan(&b, limits, room));
            plans.extend(f.plan.clone());
        }
        self.total = (!plans.is_empty()).then(|| host.total(&plans, room));
    }

    /// What a plan depends on, hashed.
    fn key(&self, limits: &InputLimits, room: &Room) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        serde_json::to_string(limits)
            .unwrap_or_default()
            .hash(&mut h);
        room.model.hash(&mut h);
        room.free_tokens.hash(&mut h);
        room.files_bytes.hash(&mut h);
        room.files_room.hash(&mut h);
        room.read_tps.map(f32::to_bits).hash(&mut h);
        room.input_usd_per_mtok.map(f64::to_bits).hash(&mut h);
        for f in &self.files {
            f.staged.as_ref().map(|s| s.blob.0.as_str()).hash(&mut h);
            format!("{:?}{:?}{:?}", f.form, f.part, f.edge).hash(&mut h);
        }
        h.finish()
    }

    /// Plan again on the next call to [`Tray::plan`].
    pub fn replan(&mut self) {
        self.planned = None;
    }

    /// Why Send does not send now: the first file still read, or the first that waits for a
    /// choice.
    pub fn hold(&self) -> Option<Hold> {
        if let Some(f) = self.files.iter().find(|f| f.reading()) {
            return Some(Hold {
                words: words::send_waits(&f.name, false),
                choice: false,
                name: f.name.clone(),
            });
        }
        let f = self.files.iter().find(|f| f.held())?;
        Some(Hold {
            words: words::send_waits(&f.name, true),
            choice: true,
            name: f.name.clone(),
        })
    }

    /// What goes with the message.
    pub fn sends(&self) -> Vec<FileSend> {
        self.files.iter().filter_map(TrayFile::send).collect()
    }

    /// Empty the tray (the message was sent).
    pub fn clear(&mut self) {
        self.files.clear();
        self.total = None;
        self.planned = None;
    }

    /// Take file `token` out.
    pub fn remove(&mut self, token: u64) -> Option<TrayFile> {
        let i = self.files.iter().position(|f| f.token == token)?;
        self.planned = None;
        Some(self.files.remove(i))
    }

    pub fn get(&self, token: u64) -> Option<&TrayFile> {
        self.files.iter().find(|f| f.token == token)
    }

    pub fn get_mut(&mut self, token: u64) -> Option<&mut TrayFile> {
        self.planned = None;
        self.files.iter_mut().find(|f| f.token == token)
    }

    /// Carry out a choice row's button for file `token`. Returns what the session does
    /// beyond the tray: open the model picker, or nothing.
    pub fn choose(&mut self, token: u64, offer: &Offer) -> Choose {
        match offer.id {
            OfferId::Model => Choose::Model,
            OfferId::Remove => {
                self.remove(token);
                Choose::Done
            }
            _ => {
                if let (Some(send), Some(f)) = (&offer.send, self.get_mut(token)) {
                    f.form = send.form;
                    f.part = send.part;
                    f.edge = send.edge;
                }
                Choose::Done
            }
        }
    }

    /// The files' total for the status line: `3 files · ≈ 45K tokens · about $0.18 to read
    /// once`.
    pub fn total_line(&self, room: &Room) -> String {
        let n = self.files.len() as u32;
        match &self.total {
            Some(t) if !t.line.is_empty() => t.line.clone(),
            Some(t) => words::total_line(
                t.files.max(n),
                t.tokens,
                t.cost_usd,
                t.secs,
                room.files_room.map(|of| (t.bytes + room.files_bytes, of)),
            ),
            None => {
                let tokens = self
                    .files
                    .iter()
                    .filter_map(|f| f.plan.as_ref())
                    .map(|p| p.tokens)
                    .sum();
                words::total_line(n, tokens, None, None, None)
            }
        }
    }

    /// The tokens the tray adds to the next request (the meter's pending share).
    pub fn pending_tokens(&self) -> u32 {
        match &self.total {
            Some(t) => t.tokens,
            None => self
                .files
                .iter()
                .filter_map(|f| f.plan.as_ref())
                .map(|p| p.tokens)
                .sum(),
        }
    }

    /// The group's value: "3 files, about 45K tokens".
    pub fn group_value(&self) -> String {
        let tokens = self.total.as_ref().map(|t| t.tokens);
        words::group_value(self.files.len() as u32, tokens)
    }
}

/// What a choice did, beyond the tray.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    Done,
    /// "Choose another model": the model picker opens.
    Model,
}

// ---------------------------------------------------------------------------------------
// What a plan is made against

/// What the session's model takes of files: the engine's limits, or text only when it has
/// not said (an image still goes to a model it knows reads them).
pub fn limits(state: &AppState) -> InputLimits {
    let mut l = state.inputs.clone().unwrap_or_else(InputLimits::text_only);
    if state.inputs.is_none() && state.vision == Some(true) {
        l.vision = true;
    }
    l
}

/// The room the session has for files, from what its view knows.
pub fn room(state: &AppState) -> Room {
    let m = &state.meter;
    let free = if m.free > 0 {
        m.free
    } else {
        m.window.saturating_sub(m.used + m.reserved_output)
    };
    let local = state.billing == Some(low_types::Billing::Local);
    Room {
        model: state
            .model
            .split_once('/')
            .map_or(state.model.as_str(), |(_, m)| m)
            .to_string(),
        free_tokens: free,
        bytes_per_token: 4.0,
        read_tps: (local && m.read_tps > 0.0).then_some(m.read_tps),
        input_usd_per_mtok: state.price.as_ref().map(|r| r.input),
        files_bytes: m.files_bytes,
        files_room: state.inputs.as_ref().and_then(|l| l.files_room),
    }
}

// ---------------------------------------------------------------------------------------
// The model picker's line (plan 7.10)

/// A provider's name in "Sends this chat's 3 files to OpenAI".
pub fn provider_name(model: &str) -> Option<String> {
    let (p, _) = model.split_once('/')?;
    Some(
        match p {
            "local" => return None,
            "anthropic" => "Anthropic",
            "openai" | "chatgpt" => "OpenAI",
            "openrouter" => "OpenRouter",
            "venice" => "Venice",
            "ollama" => "Ollama",
            "mock" => "the mock provider",
            other => other,
        }
        .to_string(),
    )
}

/// What choosing `model` does with the chat's `files` (as blocks), the first that applies:
/// it cannot read some, it sends them to another provider, it reads one as text. `limits`
/// are that model's, when known; `now` the plans for the session's own model.
pub fn picker_line(
    model: &str,
    current: &str,
    files: &[FileBlock],
    limits: Option<(&InputLimits, &Room)>,
    now: &[Option<FilePlan>],
    host: &dyn AttachHost,
) -> Option<String> {
    if files.is_empty() || model == current {
        return None;
    }
    let plans: Option<Vec<FilePlan>> =
        limits.map(|(l, room)| files.iter().map(|f| host.plan(f, l, room)).collect());
    if let Some(plans) = &plans {
        let unread: Vec<&FileBlock> = files
            .iter()
            .zip(plans)
            .filter(|(_, p)| p.level == Level::Error || p.sent == low_types::SentAs::None)
            .map(|(f, _)| f)
            .collect();
        if !unread.is_empty() {
            let images = unread.iter().all(|f| f.kind == FileKind::Image);
            let kind = if images {
                FileKind::Image
            } else if unread.len() == 1 {
                unread[0].kind
            } else {
                FileKind::Text
            };
            let line = words::PickerLine::CannotRead {
                kind,
                n: unread.len() as u32,
            };
            return Some(line.words());
        }
    }
    if let Some(to) = provider_name(model)
        && provider_name(current).as_deref() != Some(to.as_str())
    {
        let line = words::PickerLine::Sends {
            files: files.len() as u32,
            provider: to,
        };
        return Some(line.words());
    }
    let plans = plans?;
    for ((f, p), was) in files.iter().zip(&plans).zip(now) {
        let was_text = was
            .as_ref()
            .is_some_and(|w| w.sent == low_types::SentAs::Text);
        if p.sent == low_types::SentAs::Text && !was_text {
            return Some(
                words::PickerLine::AsText {
                    name: f.name.clone(),
                }
                .words(),
            );
        }
    }
    None
}

// ---------------------------------------------------------------------------------------
// Drops

/// What a drop of paths does (plan 7.5).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Routed {
    /// Files to attach, the first ten the message has room for.
    pub attach: Vec<PathBuf>,
    /// Paths to mention with `@` (a text file inside the project, a folder).
    pub mention: Vec<PathBuf>,
    /// Files left out: the message had no room for them.
    pub left_out: usize,
}

/// Whether a drop of `path` mentions it rather than attaching it: a folder, or a file
/// inside the project that is not a picture, a PDF or an Office file. Decided from the
/// name and the folder alone: nothing is read.
pub fn mentions(path: &Path, cwd: &Path) -> bool {
    if path.is_dir() {
        return true;
    }
    let inside = !cwd.as_os_str().is_empty() && path.starts_with(cwd);
    inside && !ATTACH_ALWAYS.contains(&extension(path).as_str())
}

/// Route dropped paths: mentions, and files to attach within the `room` the message has.
pub fn route_drop(paths: &[PathBuf], cwd: &Path, room: usize) -> Routed {
    let mut out = Routed::default();
    for p in paths {
        if mentions(p, cwd) {
            out.mention.push(p.clone());
        } else if out.attach.len() < room {
            out.attach.push(p.clone());
        } else {
            out.left_out += 1;
        }
    }
    out
}

/// What a drag over the chat would do, by the names alone (`None` paths: not known until
/// the drop, as on Wayland).
pub fn drop_preview(paths: &[Option<PathBuf>], cwd: &Path) -> words::Drop {
    let mut d = words::Drop::default();
    for p in paths {
        match p {
            None => d.unknown = true,
            Some(p) if p.is_dir() => d.mention_folders += 1,
            Some(p) if mentions(p, cwd) => d.mention_files += 1,
            Some(_) => d.attach += 1,
        }
    }
    d
}

// ---------------------------------------------------------------------------------------
// Pastes

/// What pasted text does (plan 7.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PastedText {
    /// Short text: the text field inserts it.
    Insert,
    /// File references (copied in the file manager): as a drop.
    Files(Vec<PathBuf>),
    /// Long text: a "Pasted text" file.
    File,
}

/// How pasted `text` is taken: file references when every line names a file or folder
/// that exists, a file when it is longer than `paste_file_lines` or `paste_file_chars`,
/// else inserted.
pub fn pasted_text(text: &str) -> PastedText {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if !lines.is_empty() && lines.len() <= 64 {
        let paths: Vec<PathBuf> = lines.iter().filter_map(|l| reference(l)).collect();
        if paths.len() == lines.len() {
            return PastedText::Files(paths);
        }
    }
    let l = &low_view::Tokens::get().limits;
    if text.lines().count() > l.paste_file_lines || text.chars().count() > l.paste_file_chars {
        PastedText::File
    } else {
        PastedText::Insert
    }
}

/// A line that names a file: an absolute path or a `file://` address to something that
/// exists.
fn reference(line: &str) -> Option<PathBuf> {
    let p = match line.strip_prefix("file://") {
        Some(rest) => PathBuf::from(percent_decode(rest)),
        None => PathBuf::from(line),
    };
    (p.is_absolute() && p.exists()).then_some(p)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Where pasted pictures and text are written: `<cache>/paste/`.
pub fn paste_dir() -> PathBuf {
    low_core::config::Paths::resolve().cache.join("paste")
}

fn stamp() -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    format!("{ms}-{}", std::process::id())
}

/// A pasted picture as a PNG file in `dir`.
pub fn write_pasted_image(image: &egui::ColorImage, dir: &Path) -> Result<PathBuf, String> {
    let [w, h] = image.size;
    let mut rgba = Vec::with_capacity(4 * w * h);
    for p in &image.pixels {
        rgba.extend_from_slice(&p.to_srgba_unmultiplied());
    }
    let png = super::png::encode(w as u32, h as u32, &rgba);
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("LOW could not keep the pasted image: {e}."))?;
    let path = dir.join(format!("paste-{}.png", stamp()));
    std::fs::write(&path, &png)
        .map_err(|e| format!("LOW could not keep the pasted image: {e}."))?;
    Ok(path)
}

/// Long pasted text as a file in `dir`.
pub fn write_pasted_text(text: &str, dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("LOW could not keep the pasted text: {e}."))?;
    let path = dir.join(format!("paste-{}.txt", stamp()));
    std::fs::write(&path, text).map_err(|e| format!("LOW could not keep the pasted text: {e}."))?;
    Ok(path)
}

// ---------------------------------------------------------------------------------------
// The picker

/// Where the picker's choice arrives: the paths, taken on a later frame.
#[derive(Clone, Default)]
pub struct Picked(Arc<Mutex<Vec<PathBuf>>>);

impl Picked {
    pub fn take(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }

    /// Paths as if picked (tests, the palette's own picker).
    pub fn put(&self, paths: Vec<PathBuf>) {
        self.0.lock().unwrap().extend(paths);
    }
}

/// "Attach files…": the system's file picker (title "Attach files", button "Attach",
/// several files, no folders, the filters of 7.2), off the UI thread.
pub fn pick(ctx: &egui::Context, into: &Picked) {
    #[cfg(feature = "native")]
    {
        let into = into.clone();
        let ctx = ctx.clone();
        let _ = std::thread::Builder::new()
            .name("low-pick-files".into())
            .spawn(move || {
                let mut d = rfd::FileDialog::new().set_title(PICK_TITLE);
                for (name, exts) in PICK_FILTERS {
                    d = d.add_filter(name, exts);
                }
                let files = d.add_filter("All files", &["*"]).pick_files();
                if let Some(files) = files {
                    into.put(files);
                    ctx.request_repaint();
                }
            });
    }
    #[cfg(not(feature = "native"))]
    let _ = (ctx, into);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_mentions_text_inside_the_project_and_attaches_the_rest() {
        let cwd = Path::new("/work/api");
        let r = route_drop(
            &[
                PathBuf::from("/work/api/src/lib.rs"),
                PathBuf::from("/work/api/shot.png"),
                PathBuf::from("/tmp/notes.md"),
                PathBuf::from("/tmp/report.pdf"),
            ],
            cwd,
            10,
        );
        assert_eq!(r.mention, [PathBuf::from("/work/api/src/lib.rs")]);
        assert_eq!(r.attach.len(), 3);
        let r = route_drop(
            &[PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.png")],
            cwd,
            1,
        );
        assert_eq!((r.attach.len(), r.left_out), (1, 1));
        let d = drop_preview(
            &[
                Some(PathBuf::from("/tmp/a.png")),
                Some(PathBuf::from("/work/api/src/lib.rs")),
            ],
            cwd,
        );
        assert_eq!(words::drop_words(d), "Drop to attach 1 file and mention 1");
        assert_eq!(
            words::drop_words(drop_preview(&[None], cwd)),
            "Drop to add files"
        );
    }

    #[test]
    fn long_text_becomes_a_file_and_short_text_is_inserted() {
        assert_eq!(pasted_text("hello"), PastedText::Insert);
        let long: String = (0..80).map(|i| format!("line {i}\n")).collect();
        assert_eq!(pasted_text(&long), PastedText::File);
        let here = std::env::temp_dir();
        let line = here.display().to_string();
        assert_eq!(pasted_text(&line), PastedText::Files(vec![here.clone()]));
        assert_eq!(guess_kind("Report.PDF"), FileKind::Pdf);
        assert_eq!(guess_kind("a.rs"), FileKind::Text);
    }
}
