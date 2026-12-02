//! Attached files in the terminal (plan-attachments 7.13): the tray of files that go with
//! the next message, `/attach` and its flags, `/detach`, `/files`, path completion, and a
//! pasted path to an attachable file.
//!
//! The terminal reads no file itself. The embedder hands it a [`FileHost`]: the host's
//! store (`Host::files()`, or the CLI's own) stages a file off the interface's thread, and
//! the readers say how a file would go to the session's model. The words come from
//! `low_view::attach`, as the apps' do; the terminal writes `~` where they write `≈`.

use low_types::{
    FileBlock, FileForm, FileKind, FilePart, FilePlan, FileSend, FileTotal, InputLimits, Level,
    OfferId, Room, StageProgress, StagedFile,
};
use low_view::attach as words;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// What staging a file reports, in order: progress while the reader works, then the
/// staged file or the sentence that says why it was not added (`low_view::attach::refused`).
#[derive(Clone, Debug, PartialEq)]
pub enum Staging {
    Progress(StageProgress),
    Done(Result<StagedFile, String>),
}

/// What attaching files needs from the embedder: the host's store and LOW's readers.
pub trait FileHost: Send + Sync {
    /// Copy `path` into the store and read it, off the caller's thread; `on` hears the
    /// progress and, last, [`Staging::Done`].
    fn stage(&self, path: PathBuf, on: Box<dyn Fn(Staging) + Send + Sync>);
    /// How `file` would go to a route that takes `limits`, with `room` left
    /// (`low_attach::plan`).
    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan;
    /// What the planned files cost in all (`low_attach::total`).
    fn total(&self, plans: &[FilePlan], room: &Room) -> FileTotal;
    /// The kind `path` is, from its first bytes (`low_attach::sniff`); `None` when LOW
    /// would not attach it.
    fn sniff(&self, path: &Path) -> Option<FileKind>;
    /// Stage LOW's own temporary file `path` (a pasted image) under `name`: the store takes
    /// it in and removes it after. By default as [`stage`](Self::stage) does.
    fn stage_pasted(&self, path: PathBuf, name: &str, on: Box<dyn Fn(Staging) + Send + Sync>) {
        let _ = name;
        self.stage(path, on);
    }
}

/// The name a pasted image is staged and shown under, as in the apps.
pub const PASTED_IMAGE: &str = "Pasted image";

/// How the user asked for a file to go: `/attach`'s flags.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendOpts {
    pub form: FileForm,
    pub pages: Option<[u32; 2]>,
    pub lines: Option<[u32; 2]>,
    /// The last `n` lines; made a range once the file's line count is known.
    pub tail: Option<u32>,
    /// An image's long edge.
    pub edge: Option<u32>,
}

impl SendOpts {
    pub fn is_default(&self) -> bool {
        *self == SendOpts::default()
    }

    /// The part these options name of a file with `facts`.
    fn part(&self, file: &StagedFile) -> Option<FilePart> {
        let lines = match self.tail {
            Some(n) => file.facts.lines.map(|of| [of.saturating_sub(n) + 1, of]),
            None => self.lines,
        };
        (self.pages.is_some() || lines.is_some()).then_some(FilePart {
            pages: self.pages,
            lines,
        })
    }

    /// The form, where the flags leave it to LOW: `--pages` of a PDF without a text layer
    /// sends those pages as images.
    fn form(&self, file: &StagedFile) -> FileForm {
        if self.form == FileForm::Auto
            && self.pages.is_some()
            && file.kind == FileKind::Pdf
            && file.facts.text_layer == Some(false)
        {
            return FileForm::Pages;
        }
        self.form
    }
}

/// A file in the tray.
#[derive(Clone, Debug)]
pub struct TrayFile {
    /// The tray's own number for it, to match the reader's reports.
    pub token: u64,
    /// Its name as shown: the file's own until the store names it.
    pub name: String,
    pub path: PathBuf,
    pub opts: SendOpts,
    /// While it is read.
    pub progress: Option<StageProgress>,
    /// Once it is in the store.
    pub staged: Option<StagedFile>,
    /// How it would go to the session's model, once staged.
    pub plan: Option<FilePlan>,
}

impl TrayFile {
    fn reading(&self) -> bool {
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
            form: self.opts.form(s),
            part: self.opts.part(s),
            edge: self.opts.edge,
        })
    }

    /// The file as `Op::UserMessage` sends it.
    pub fn send(&self) -> Option<FileSend> {
        let s = self.staged.as_ref()?;
        Some(FileSend {
            blob: s.blob.clone(),
            name: None,
            form: self.opts.form(s),
            part: self.opts.part(s),
            edge: self.opts.edge,
        })
    }

    /// It waits for a choice, or cannot go as it is.
    pub fn held(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|p| matches!(p.level, Level::Warn | Level::Error))
    }
}

/// Why Enter does not send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// The words for the line above the message box.
    pub words: String,
    /// The file waits for a choice (`!`), rather than for its reader.
    pub choice: bool,
}

/// The files that go with the next message.
pub struct Tray {
    pub files: Vec<TrayFile>,
    next: u64,
    tx: UnboundedSender<(u64, Staging)>,
    rx: Option<UnboundedReceiver<(u64, Staging)>>,
    /// What the tray costs in all, as last planned.
    pub total: Option<FileTotal>,
}

impl Default for Tray {
    fn default() -> Self {
        let (tx, rx) = unbounded_channel();
        Tray {
            files: Vec::new(),
            next: 1,
            tx,
            rx: Some(rx),
            total: None,
        }
    }
}

impl Tray {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The reader's reports, for a loop that waits on them itself.
    pub fn take_receiver(&mut self) -> Option<UnboundedReceiver<(u64, Staging)>> {
        self.rx.take()
    }

    /// Reports that came in, while the receiver is still the tray's.
    pub fn drain(&mut self) -> Vec<(u64, Staging)> {
        let mut out = Vec::new();
        if let Some(rx) = &mut self.rx {
            while let Ok(m) = rx.try_recv() {
                out.push(m);
            }
        }
        out
    }

    /// Start staging `path` as a new tray file.
    pub fn add(&mut self, host: &Arc<dyn FileHost>, path: PathBuf, opts: SendOpts) {
        let token = self.next;
        self.next += 1;
        let name = path
            .file_name()
            .map(|n| words::clean_name(&n.to_string_lossy()))
            .unwrap_or_else(|| words::clean_name(&path.to_string_lossy()));
        self.files.push(TrayFile {
            token,
            name,
            path: path.clone(),
            opts,
            progress: None,
            staged: None,
            plan: None,
        });
        let tx = self.tx.clone();
        host.stage(
            path,
            Box::new(move |s| {
                let _ = tx.send((token, s));
            }),
        );
    }

    /// A pasted image (PNG bytes): in the tray at once as "Pasted image", written into
    /// `dir` off the interface's thread and staged as LOW's temporary file.
    pub fn add_pasted(&mut self, host: &Arc<dyn FileHost>, dir: &Path, png: Vec<u8>) {
        let token = self.next;
        self.next += 1;
        let path = crate::clipboard::paste_path(dir);
        self.files.push(TrayFile {
            token,
            name: PASTED_IMAGE.into(),
            path: path.clone(),
            opts: SendOpts::default(),
            progress: None,
            staged: None,
            plan: None,
        });
        let tx = self.tx.clone();
        let host = host.clone();
        let spawned = std::thread::Builder::new().name("low-paste".into()).spawn({
            let tx = tx.clone();
            move || match crate::clipboard::write_png(&path, &png) {
                Ok(()) => host.stage_pasted(
                    path,
                    PASTED_IMAGE,
                    Box::new(move |s| {
                        let _ = tx.send((token, s));
                    }),
                ),
                Err(why) => {
                    let _ = tx.send((token, Staging::Done(Err(why))));
                }
            }
        });
        if let Err(e) = spawned {
            let why = format!("LOW could not keep the pasted image: {e}.");
            let _ = tx.send((token, Staging::Done(Err(why))));
        }
    }

    /// A report from the reader. `Err` carries the sentence of a file that was not added
    /// (and is gone from the tray).
    pub fn on_staging(&mut self, token: u64, s: Staging) -> Option<Result<String, String>> {
        let i = self.files.iter().position(|f| f.token == token)?;
        match s {
            Staging::Progress(p) => {
                self.files[i].progress = Some(p);
                None
            }
            Staging::Done(Ok(file)) => {
                let f = &mut self.files[i];
                f.name = file.name.clone();
                f.progress = None;
                // The same bytes twice are one file.
                let dup =
                    self.files.iter().enumerate().any(|(j, o)| {
                        j != i && o.staged.as_ref().is_some_and(|s| s.blob == file.blob)
                    });
                if dup {
                    let f = self.files.remove(i);
                    return Some(Err(format!("{} is attached already.", f.name)));
                }
                self.files[i].staged = Some(file);
                Some(Ok(words::attached(&self.files[i].name)))
            }
            Staging::Done(Err(why)) => {
                self.files.remove(i);
                Some(Err(why))
            }
        }
    }

    /// Plan every staged file again for the session's model, and the total.
    pub fn plan(&mut self, host: &dyn FileHost, limits: &InputLimits, room: &Room) {
        let mut plans = Vec::new();
        for (i, f) in self.files.iter_mut().enumerate() {
            f.plan = f.block(i as u32 + 1).map(|b| host.plan(&b, limits, room));
            plans.extend(f.plan.clone());
        }
        self.total = (!plans.is_empty()).then(|| host.total(&plans, room));
    }

    /// The tray file `/attach NAME` names: by its path, or by its name.
    pub fn find(&self, path: &Path, word: &str) -> Option<usize> {
        self.files
            .iter()
            .position(|f| f.path == path)
            .or_else(|| self.files.iter().position(|f| f.name == word))
    }

    /// Why Enter does not send now: the first file still read, or waiting for a choice.
    pub fn hold(&self) -> Option<Hold> {
        if let Some(f) = self.files.iter().find(|f| f.reading()) {
            return Some(Hold {
                words: words::reading_line(&f.name),
                choice: false,
            });
        }
        let (i, f) = self.files.iter().enumerate().find(|(_, f)| f.held())?;
        Some(Hold {
            words: choice_words(f, i as u32 + 1),
            choice: true,
        })
    }

    /// What goes with the message.
    pub fn sends(&self) -> Vec<FileSend> {
        self.files.iter().filter_map(TrayFile::send).collect()
    }

    /// The status line's words for the tray: `3 files · ~45K tokens · about $0.18 to read
    /// once`.
    pub fn total_line(&self, room: &Room) -> String {
        let n = self.files.len() as u32;
        let tokens: u32 = self
            .files
            .iter()
            .filter_map(|f| f.plan.as_ref())
            .map(|p| p.tokens)
            .sum();
        let line = match &self.total {
            Some(t) if !t.line.is_empty() => t.line.clone(),
            Some(t) => words::total_line(
                t.files.max(n),
                t.tokens,
                t.cost_usd,
                t.secs,
                room.files_room.map(|of| (t.bytes + room.files_bytes, of)),
            ),
            None => words::total_line(n, tokens, None, None, None),
        };
        tilde(&line)
    }
}

/// The terminal's `~` for the apps' `≈`.
pub fn tilde(words: &str) -> String {
    words.replace("≈ ", "~").replace('≈', "~")
}

/// The room the session has for files, from what its view knows.
pub fn room(state: &low_view::AppState) -> Room {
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

/// `name` as a word `/attach` reads back: spaces and quotes escaped (and backslashes,
/// except on Windows, where a backslash is the path's own separator).
fn shell_word(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_whitespace() || matches!(c, '"' | '\'') || (c == '\\' && !cfg!(windows)) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn range(r: [u32; 2]) -> String {
    format!("{}-{}", r[0], r[1])
}

/// `/attach`'s flags for a file sent as `send`.
pub fn flags(send: &FileSend, file: Option<&StagedFile>) -> String {
    let mut out: Vec<String> = Vec::new();
    match send.form {
        FileForm::Native => out.push("--original".into()),
        FileForm::Text => out.push("--text".into()),
        FileForm::Auto | FileForm::Pages => {}
    }
    if let Some(p) = send.part {
        if let Some(pages) = p.pages {
            out.push(format!("--pages {}", range(pages)));
        }
        if let Some(l) = p.lines {
            let of = file.and_then(|f| f.facts.lines);
            if l[0] > 1 && of == Some(l[1]) {
                out.push(format!("--tail {}", l[1] - l[0] + 1));
            } else {
                out.push(format!("--lines {}", range(l)));
            }
        }
    }
    if let Some(e) = send.edge {
        out.push(format!("--edge {e}"));
    }
    out.join(" ")
}

/// The status line while file `n` waits for a choice: `Choose how to send scan.pdf:
/// /attach scan.pdf --pages 1-8, or /detach 3`.
pub fn choice_words(f: &TrayFile, n: u32) -> String {
    let detach = format!("/detach {n}");
    let Some(plan) = &f.plan else {
        return format!("{}: {detach}", words::choose_line(&f.name));
    };
    let mut ways: Vec<String> = Vec::new();
    for o in &plan.offers {
        match (o.id, &o.send) {
            (OfferId::Remove, _) => {}
            (OfferId::Model, _) => ways.push("/model".into()),
            (_, Some(send)) => {
                let flags = flags(send, f.staged.as_ref());
                let cmd = format!("/attach {} {flags}", shell_word(&f.name));
                ways.push(cmd.trim_end().to_string());
            }
            (_, None) => {}
        }
    }
    ways.push(detach);
    let last = ways.pop().unwrap_or_default();
    let ways = if ways.is_empty() {
        last
    } else {
        format!("{}, or {last}", ways.join(", "))
    };
    format!("{}: {ways}", words::choose_line(&f.name))
}

// ---------------------------------------------------------------------------------------
// `/attach`'s words

/// The words of a command line, as a shell splits them: quotes hold spaces, a backslash
/// keeps the next character. On Windows a backslash is a path's separator: within quotes
/// it is itself (a terminal quotes a dropped path with a space, `"C:\My files\a.pdf"`),
/// and outside them it escapes only a space or a quote ([`shell_word`] writes no other).
pub fn shell_words(s: &str) -> Vec<String> {
    words_of(s, cfg!(windows))
}

/// [`shell_words`], on Windows or not as `windows` says.
fn words_of(s: &str, windows: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') if !windows => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                }
            }
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') if windows => {
                let escapes = chars
                    .clone()
                    .next()
                    .is_some_and(|n| n.is_whitespace() || matches!(n, '"' | '\''));
                if escapes && let Some(n) = chars.next() {
                    cur.push(n);
                } else {
                    cur.push('\\');
                }
                started = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    cur.push(n);
                    started = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (None, c) => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

/// `a-b` (or `a` alone), from 1.
fn parse_range(s: &str) -> Option<[u32; 2]> {
    let (a, b) = s.split_once(['-', '–']).unwrap_or((s, s));
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a >= 1 && b >= a).then_some([a, b])
}

/// `/attach`'s arguments: the paths, and the flags for all of them.
pub fn parse_attach(args: &str) -> Result<(Vec<String>, SendOpts), String> {
    let mut paths = Vec::new();
    let mut opts = SendOpts::default();
    let mut it = shell_words(args).into_iter();
    let usage = "usage: /attach <path>… [--text|--original|--pages a-b|--lines a-b|--tail n]";
    while let Some(w) = it.next() {
        match w.as_str() {
            "--text" => opts.form = FileForm::Text,
            "--original" => opts.form = FileForm::Native,
            "--pages" => {
                let r = it.next().and_then(|r| parse_range(&r));
                opts.pages = Some(r.ok_or("--pages takes a range: --pages 3-5")?);
            }
            "--lines" => {
                let r = it.next().and_then(|r| parse_range(&r));
                opts.lines = Some(r.ok_or("--lines takes a range: --lines 1-4000")?);
                opts.tail = None;
            }
            "--tail" => {
                let n = it
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .filter(|n| *n > 0);
                opts.tail = Some(n.ok_or("--tail takes a number of lines: --tail 4000")?);
                opts.lines = None;
            }
            "--edge" => {
                let n = it
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .filter(|n| *n > 0);
                opts.edge = Some(n.ok_or("--edge takes a size in pixels: --edge 1024")?);
            }
            f if f.starts_with("--") => return Err(format!("unknown flag {f}; {usage}")),
            _ => paths.push(w),
        }
    }
    Ok((paths, opts))
}

/// A typed path as a path: `~` is the home folder, a relative path is under `cwd`.
pub fn resolve(word: &str, cwd: &Path) -> PathBuf {
    let word = word.strip_prefix("file://").unwrap_or(word);
    let p = if word == "~" {
        std::env::home_dir().unwrap_or_default()
    } else if let Some(rest) = word.strip_prefix("~/") {
        std::env::home_dir().unwrap_or_default().join(rest)
    } else {
        PathBuf::from(word)
    };
    if p.is_absolute() { p } else { cwd.join(p) }
}

/// Why `path` cannot be staged at all, before the reader looks at it.
pub fn not_a_file(path: &Path, word: &str) -> Option<String> {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => None,
        Ok(_) => Some(words::refused(word, &low_types::Unreadable::NotAFile)),
        Err(_) => Some(format!("{word} was not found.")),
    }
}

// ---------------------------------------------------------------------------------------
// Completing paths

/// What Tab does with a path being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PathCompletion {
    /// The word as completed: a folder ends in `/`, a file in a space.
    One(String),
    /// Several fit: the word extended as far as they agree, and their names.
    Many(String, Vec<String>),
    /// Nothing fits.
    Nothing,
}

/// The most names a completion lists.
const LISTED: usize = 12;

/// A folder's entry: its name, whether it is a folder, its size.
type Entry = (String, bool, u64);

/// The entries of the folder `word` names (as typed: `~`, escapes) whose names start with
/// its last part, sorted: name, folder or not, and size. Hidden ones only when that part
/// starts with a dot. `None` when the folder cannot be read. Also the typed folder part.
fn entries(word: &str, cwd: &Path) -> Option<(String, Vec<Entry>)> {
    let raw: String = shell_words(word).into_iter().next().unwrap_or_default();
    let (dir_part, file_part) = match raw.rfind('/') {
        Some(i) => (&raw[..=i], &raw[i + 1..]),
        None => ("", raw.as_str()),
    };
    let dir = if dir_part.is_empty() {
        cwd.to_path_buf()
    } else {
        resolve(dir_part, cwd)
    };
    let rd = std::fs::read_dir(&dir).ok()?;
    let mut found: Vec<Entry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let dot_ok = file_part.starts_with('.') || !name.starts_with('.');
            (name.starts_with(file_part) && dot_ok).then(|| {
                let meta = std::fs::metadata(e.path()).ok();
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                let bytes = meta.map_or(0, |m| m.len());
                (name, is_dir, bytes)
            })
        })
        .collect();
    found.sort();
    Some((dir_part.to_string(), found))
}

/// The most entries the command menu lists for `/attach`.
pub const MENU_PATHS: usize = 200;

/// `/attach`'s choices in the command menu for the word typed: the files and folders it
/// may become, each as it would be typed (a folder ends in `/` and takes more typing).
pub fn path_choices(word: &str, cwd: &Path) -> Vec<low_view::slash::Choice> {
    let Some((dir_part, found)) = entries(word, cwd) else {
        return Vec::new();
    };
    found
        .into_iter()
        .take(MENU_PATHS)
        .map(|(name, is_dir, bytes)| {
            let typed = format!("{}{}", shell_word(&dir_part), shell_word(&name));
            low_view::slash::Choice {
                value: if is_dir { format!("{typed}/") } else { typed },
                label: if is_dir { format!("{name}/") } else { name },
                detail: if is_dir {
                    "folder".into()
                } else {
                    words::size(bytes)
                },
                current: false,
                more: is_dir,
            }
        })
        .collect()
}

/// Complete `word` (as typed: `~`, escapes) to the entries under `cwd`.
pub fn complete_path(word: &str, cwd: &Path) -> PathCompletion {
    let Some((dir_part, found)) = entries(word, cwd) else {
        return PathCompletion::Nothing;
    };
    let found: Vec<(String, bool)> = found.into_iter().map(|(n, d, _)| (n, d)).collect();
    let dir_part = dir_part.as_str();
    let typed = |name: &str| format!("{}{}", shell_word(dir_part), shell_word(name));
    match found.len() {
        0 => PathCompletion::Nothing,
        1 => {
            let (name, is_dir) = &found[0];
            let end = if *is_dir { "/" } else { " " };
            PathCompletion::One(format!("{}{end}", typed(name)))
        }
        _ => {
            let mut common = found[0].0.clone();
            for (n, _) in &found[1..] {
                while !n.starts_with(&common) {
                    common.pop();
                }
            }
            let mut names: Vec<String> = found
                .iter()
                .take(LISTED)
                .map(|(n, d)| if *d { format!("{n}/") } else { n.clone() })
                .collect();
            if found.len() > LISTED {
                names.push(format!("and {} more", found.len() - LISTED));
            }
            PathCompletion::Many(typed(&common), names)
        }
    }
}

// ---------------------------------------------------------------------------------------
// Pasting

/// What a paste does: the text to insert, and the files to put in the tray.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pasted {
    pub text: String,
    pub attach: Vec<PathBuf>,
}

/// Paths as a paste of them reads: shell words, spaces escaped.
pub fn paths_text(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| shell_word(&p.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A paste that is nothing but paths to files, some of them images, PDFs or Office files
/// (a file dragged onto the terminal): each such file in the project becomes `@path`; one
/// outside it, or with a space in its path (which a mention cannot hold), goes to the
/// tray, as a drop of it does in the apps. Other files stay as typed.
/// `None`: the paste is text.
pub fn pasted(text: &str, cwd: &Path, host: &dyn FileHost) -> Option<Pasted> {
    let t = text.trim();
    if t.is_empty() || t.lines().count() > low_types::FILES_PER_MESSAGE {
        return None;
    }
    let ws = shell_words(t);
    if ws.is_empty() {
        return None;
    }
    let paths: Vec<PathBuf> = ws.iter().map(|w| resolve(w, cwd)).collect();
    let absolute = |w: &String| {
        w.starts_with('/')
            || w.starts_with("~/")
            || w.starts_with("file://")
            || Path::new(w).is_absolute()
    };
    if !ws.iter().all(absolute) || !paths.iter().all(|p| p.is_file()) {
        return None;
    }
    let mut out = Pasted::default();
    let mut any = false;
    let mut parts = Vec::new();
    for (w, p) in ws.iter().zip(&paths) {
        let attachable = matches!(
            host.sniff(p),
            Some(
                FileKind::Image
                    | FileKind::Pdf
                    | FileKind::Sheet
                    | FileKind::Doc
                    | FileKind::Slides
            )
        );
        any |= attachable;
        let inside = p
            .strip_prefix(cwd)
            .ok()
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .filter(|r| !r.chars().any(char::is_whitespace));
        match (attachable, inside) {
            (false, _) => parts.push(shell_word(w)),
            (true, Some(rel)) => parts.push(format!("@{rel}")),
            (true, None) => out.attach.push(p.clone()),
        }
    }
    if !any {
        return None;
    }
    out.text = parts.join(" ");
    if !out.text.is_empty() {
        out.text.push(' ');
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------
// `/files`

/// The files the transcript has, by turn and number: what the engine committed.
#[derive(Clone, Debug, Default)]
pub struct Known {
    by: HashMap<(u32, u32), (FileBlock, u32)>,
}

impl Known {
    /// Remember the files of a committed user message.
    pub fn note(&mut self, item: &low_types::TranscriptItem) {
        for b in &item.message.content {
            if let low_types::ContentBlock::File(f) = b {
                self.by.insert((item.turn, f.n), (f.clone(), item.epoch));
            }
        }
    }

    pub fn get(&self, turn: u32, n: u32) -> Option<&(FileBlock, u32)> {
        self.by.get(&(turn, n))
    }
}

/// `/files`: the files in context with their tokens, as the Context tab lists them, then
/// the files of earlier epochs, which are not sent now.
pub fn files_report(
    cells: &[low_view::state::Cell],
    known: &Known,
    epoch: u32,
    plan: &dyn Fn(&FileBlock) -> Option<FilePlan>,
) -> String {
    let mut now: Vec<(String, String, String, u32)> = Vec::new();
    let mut earlier: Vec<String> = Vec::new();
    for c in cells {
        for card in &c.files {
            let (turn, n) = (card.handle.turn, card.n);
            let handle = card.handle.to_string();
            let found = known.get(turn, n);
            if found.is_some_and(|(_, e)| *e < epoch) {
                earlier.push(format!("  {handle}  {}", card.name));
                continue;
            }
            let (facts, tokens) = match found.and_then(|(b, _)| plan(b)) {
                Some(p) => (tilde(&p.facts), p.tokens),
                None => (card.facts.clone(), 0),
            };
            let facts = match card.state {
                Some(s) => words::gone(s).to_string(),
                None => facts,
            };
            now.push((handle, card.name.clone(), facts, tokens));
        }
    }
    if now.is_empty() && earlier.is_empty() {
        return "No files in this chat. /attach <path> adds one to the next message.".into();
    }
    let total: u32 = now.iter().map(|r| r.3).sum();
    let mut out = format!("Files in context · ~{} tok", words::tok(total));
    let hw = now.iter().map(|r| r.0.chars().count()).max().unwrap_or(0);
    let nw = now
        .iter()
        .map(|r| words::middle(&r.1, 28).chars().count())
        .max()
        .unwrap_or(0);
    for (h, name, facts, _) in &now {
        let name = words::middle(name, 28);
        out.push_str(&format!("\n  {h:<hw$}  {name:<nw$}  {facts}"));
    }
    if !earlier.is_empty() {
        out.push_str(&format!(
            "\nEarlier files · {} · not sent now",
            earlier.len()
        ));
        for e in earlier {
            out.push('\n');
            out.push_str(&e);
        }
    }
    out
}

/// The tray as `/attach` alone lists it.
pub fn tray_report(tray: &Tray, room: &Room) -> String {
    if tray.is_empty() {
        return "No files attached. /attach <path> adds one to the next message.".into();
    }
    let mut out = tray.total_line(room);
    for (i, f) in tray.files.iter().enumerate() {
        out.push_str(&format!("\n  {}  {}  {}", i + 1, f.name, row_facts(f)));
    }
    out
}

/// A tray row's words after the name: the facts, the reader's progress, or the reason it
/// waits.
pub fn row_facts(f: &TrayFile) -> String {
    match (&f.staged, &f.plan) {
        (None, _) => words::reading_facts(
            f.progress.and_then(|p| p.done),
            f.progress.and_then(|p| p.total),
        ),
        (Some(_), Some(p)) if f.held() => p
            .short
            .clone()
            .or_else(|| p.note.clone())
            .unwrap_or_else(|| tilde(&p.facts)),
        (Some(_), Some(p)) => tilde(&p.facts),
        (Some(s), None) => s.name.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windows_path_keeps_its_backslashes_and_a_unix_one_its_escapes() {
        // As Windows Terminal pastes a dropped file: quoted when it has a space.
        assert_eq!(
            words_of(r#""C:\Users\ada\My Report.pdf""#, true),
            [r"C:\Users\ada\My Report.pdf"]
        );
        assert_eq!(
            words_of(r"C:\Users\ada\My\ Report.pdf C:\b.png", true),
            [r"C:\Users\ada\My Report.pdf", r"C:\b.png"]
        );
        assert_eq!(words_of(r#""C:\dir\" 'it''s'"#, true), [r"C:\dir\", "its"]);
        // Elsewhere a shell's: a backslash keeps the next character, in double quotes too.
        assert_eq!(
            words_of(r#""a \"b\" c" d\ e"#, false),
            [r#"a "b" c"#, "d e"]
        );
        assert_eq!(
            words_of(r"/tmp/My\ Report.pdf", false),
            ["/tmp/My Report.pdf"]
        );
    }
}
