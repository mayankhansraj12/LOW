//! The store itself (plan-attachments 4.3, 4.4): staging, forms, text, links, removal,
//! usage and the sweep.

use super::readers::{LowAttach, Readers};
use super::{Missing, StageOpts, StoreUsage, StoredMeta, Swept, TextPart};
use crate::config::{AttachConfig, Paths};
use low_attach::worker::{Done, Failed, ImageForm, Job, Refused};
use low_types::{
    BlobId, FileFacts, FileKind, FilePart, IMAGE_MAX_PIXELS, IMAGE_MAX_SIDE, PDF_MAX_PAGES,
    StageProgress, StagedFile, Unreadable,
};
use sha2::{Digest, Sha256};
use std::collections::{HashSet, VecDeque};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub use low_attach::FormKey;

/// The most bytes of forms kept in memory (plan-attachments 11.4, ENG step 1).
pub const FORM_CACHE_BYTES: usize = 64 * 1024 * 1024;
/// A sheet's rows and columns as text (plan-attachments 3.4).
const SHEET_ROWS: u32 = 1_000;
const SHEET_COLS: u32 = 64;
/// How long the host's own HEIC conversion may take (plan-attachments 3.4).
const HEIC_LIMIT: Duration = Duration::from_secs(10);
/// A worker's folder left behind (a crash) is removed by the sweep after this long.
const TMP_STALE: Duration = Duration::from_secs(60 * 60);

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// A cached form: its blob and key (`None`: the stored bytes themselves).
type FormId = (BlobId, Option<FormKey>);

/// Forms read lately, by blob and key, within [`FORM_CACHE_BYTES`]; the oldest go first.
#[derive(Default)]
struct FormCache {
    entries: VecDeque<(FormId, Arc<[u8]>)>,
    bytes: usize,
}

impl FormCache {
    fn get(&self, k: &FormId) -> Option<Arc<[u8]>> {
        self.entries
            .iter()
            .find(|(key, _)| key == k)
            .map(|(_, v)| v.clone())
    }

    fn put(&mut self, k: FormId, v: Arc<[u8]>) {
        if v.len() > FORM_CACHE_BYTES / 4 || self.get(&k).is_some() {
            return;
        }
        self.bytes += v.len();
        self.entries.push_back((k, v));
        while self.bytes > FORM_CACHE_BYTES {
            match self.entries.pop_front() {
                Some((_, old)) => self.bytes -= old.len(),
                None => break,
            }
        }
    }

    fn forget(&mut self, blob: &BlobId) {
        self.entries.retain(|((b, _), _)| b != blob);
        self.bytes = self.entries.iter().map(|(_, v)| v.len()).sum();
    }
}

/// The attached files' store, one per host.
pub struct Store {
    root: PathBuf,
    preview: PathBuf,
    cfg: AttachConfig,
    readers: Arc<dyn Readers>,
    cache: Mutex<FormCache>,
}

impl std::fmt::Debug for Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Store")
            .field("root", &self.root)
            .field("preview", &self.preview)
            .field("cfg", &self.cfg)
            .finish_non_exhaustive()
    }
}

/// Make `dir` (and its parents) private to the user.
fn private_dir(dir: &Path) -> io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Copy `src` to `dst` while hashing it: its SHA-256 and length.
fn copy_hashing(src: &Path, dst: &Path) -> io::Result<(BlobId, u64)> {
    let mut from = std::fs::File::open(src)?;
    let mut to = std::fs::File::create(dst)?;
    private_file(dst);
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        to.write_all(&buf[..n])?;
        len += n as u64;
    }
    to.flush()?;
    Ok((BlobId(hex(&h.finalize())), len))
}

fn hash_file(path: &Path) -> io::Result<(BlobId, u64)> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        len += n as u64;
    }
    Ok((BlobId(hex(&h.finalize())), len))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The size of everything under `path`.
fn tree_bytes(path: &Path) -> u64 {
    let Ok(md) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !md.is_dir() {
        return md.len();
    }
    std::fs::read_dir(path)
        .map(|rd| rd.flatten().map(|e| tree_bytes(&e.path())).sum())
        .unwrap_or(0)
}

/// Why a reader job failed, as the user reads it (plan 7.9): a file that was too large
/// names its pages or pixels, from what the reader learnt before it gave up.
fn failed_words(name: &str, why: &Refused) -> String {
    match why.unreadable() {
        // Too large, and the reader could not say by how much.
        low_types::Unreadable::Damaged if why.why == Failed::TooLarge => {
            low_view::attach::too_large(name)
        }
        u => low_view::attach::refused(name, &u),
    }
}

/// The sections of a text form, by their marker lines (plan-attachments 3.3):
/// `--- page 3 ---`, `--- slide 3 ---`, `--- sheet "Q3" (…) ---`. Each is (number, byte
/// range of the section, marker line included). A text without markers is one section.
pub fn sections(text: &str) -> Vec<(u32, std::ops::Range<usize>)> {
    let mut starts: Vec<(u32, usize)> = Vec::new();
    let mut at = 0usize;
    for line in text.split_inclusive('\n') {
        let l = line.trim_end();
        if let Some(inner) = l.strip_prefix("--- ").and_then(|r| r.strip_suffix(" ---")) {
            let number = inner
                .strip_prefix("page ")
                .or_else(|| inner.strip_prefix("slide "))
                .and_then(|n| n.trim().parse::<u32>().ok());
            if let Some(n) = number {
                starts.push((n, at));
            } else if inner.starts_with("sheet ") {
                starts.push((starts.len() as u32 + 1, at));
            }
        }
        at += line.len();
    }
    if starts.is_empty() {
        return vec![(1, 0..text.len())];
    }
    let mut out = Vec::with_capacity(starts.len());
    for (i, (n, s)) in starts.iter().enumerate() {
        let end = starts.get(i + 1).map_or(text.len(), |(_, e)| *e);
        // What comes before the first marker belongs to the first section.
        let s = if i == 0 { 0 } else { *s };
        out.push((*n, s..end));
    }
    out
}

impl Store {
    /// The store under `paths`. Nothing is created until a file is staged.
    pub fn open(paths: &Paths, cfg: &AttachConfig) -> Arc<Store> {
        Self::open_with(paths, cfg, Arc::new(LowAttach))
    }

    /// [`Self::open`], with other readers: a test's fakes.
    pub fn open_with(paths: &Paths, cfg: &AttachConfig, readers: Arc<dyn Readers>) -> Arc<Store> {
        Arc::new(Store {
            root: paths.files_dir(),
            preview: paths.preview_dir(),
            cfg: cfg.clone(),
            readers,
            cache: Mutex::new(FormCache::default()),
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

    /// The readers it runs, and the plan the engine follows.
    pub fn readers(&self) -> &dyn Readers {
        &*self.readers
    }

    /// Where the stored bytes of `blob` are (`blobs/<shard>/<blob>`), whether or not the
    /// store has them. Read it; never write it.
    pub fn blob_path(&self, blob: &BlobId) -> PathBuf {
        self.root
            .join("blobs")
            .join(blob.shard())
            .join(blob.as_str())
    }

    fn meta_path(&self, blob: &BlobId) -> PathBuf {
        self.root
            .join("blobs")
            .join(blob.shard())
            .join(format!("{blob}.json"))
    }

    /// The mark "Remove from LOW…" leaves, so a log that names the file reads `removed`
    /// rather than `missing`.
    fn removed_path(&self, blob: &BlobId) -> PathBuf {
        self.root
            .join("blobs")
            .join(blob.shard())
            .join(format!("{blob}.removed"))
    }

    fn forms_dir(&self, blob: &BlobId) -> PathBuf {
        self.root
            .join("forms")
            .join(blob.shard())
            .join(blob.as_str())
    }

    /// A new, empty folder under `tmp/` for one staging or one form.
    fn tmp_dir(&self) -> io::Result<PathBuf> {
        private_dir(&self.root)?;
        let dir = self.root.join("tmp").join(format!(
            "{}-{}-{}",
            std::process::id(),
            TMP_SEQ.fetch_add(1, Ordering::Relaxed),
            now_ms()
        ));
        private_dir(&dir)?;
        Ok(dir)
    }

    /// Whether the store has `blob`'s bytes.
    pub fn has(&self, blob: &BlobId) -> bool {
        self.blob_path(blob).is_file()
    }

    /// Whether `blob` was removed from LOW by the user (not just gone).
    pub fn is_removed(&self, blob: &BlobId) -> bool {
        !self.has(blob) && self.removed_path(blob).exists()
    }

    /// The stored bytes of `blob`.
    pub fn bytes(&self, blob: &BlobId) -> Result<Arc<[u8]>, Missing> {
        let key = (blob.clone(), None);
        if let Some(b) = self.cache.lock().unwrap().get(&key) {
            return Ok(b);
        }
        let bytes: Arc<[u8]> = std::fs::read(self.blob_path(blob))
            .map_err(|_| Missing(blob.clone()))?
            .into();
        self.cache.lock().unwrap().put(key, bytes.clone());
        Ok(bytes)
    }

    /// The path of a form of `blob` that exists: `text.txt` for [`FormKey::Text`], else the
    /// file named by the key's stem.
    pub fn form_path(&self, blob: &BlobId, key: &FormKey) -> Option<PathBuf> {
        let dir = self.forms_dir(blob);
        if *key == FormKey::Text {
            let p = dir.join("text.txt");
            return p.is_file().then_some(p);
        }
        let stem = key.stem();
        std::fs::read_dir(&dir).ok()?.flatten().find_map(|e| {
            let p = e.path();
            (p.file_stem().and_then(|s| s.to_str()) == Some(stem.as_str()) && p.is_file())
                .then_some(p)
        })
    }

    /// The thumbnail of `blob`, when one was made.
    pub fn thumb_path(&self, blob: &BlobId) -> Option<PathBuf> {
        self.form_path(blob, &FormKey::Thumb)
    }

    /// Run `job` in a reader child: the worker itself runs at most `MAX_CHILDREN` at once.
    async fn run(
        &self,
        job: Job,
        on: &(dyn Fn(StageProgress) + Send + Sync),
    ) -> Result<Done, Refused> {
        self.readers.run(job, on).await
    }

    /// Move what a job wrote in `out` (but its `stored` copy) into `blob`'s forms; a form
    /// that is there already stays as it was.
    fn keep_forms(&self, blob: &BlobId, out: &Path, done: &Done) -> io::Result<()> {
        let dir = self.forms_dir(blob);
        private_dir(&dir)?;
        for (stem, file) in &done.files {
            if stem == "stored" {
                continue;
            }
            let name = Path::new(file)
                .file_name()
                .map(|n| n.to_os_string())
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let (from, to) = (out.join(&name), dir.join(&name));
            if !to.exists() && from.is_file() {
                std::fs::rename(&from, &to)?;
                private_file(&to);
            }
        }
        Ok(())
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
        let own = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = low_view::attach::clean_name(opts.name.as_deref().unwrap_or(&own));
        let refuse = |why: Unreadable| low_view::attach::refused(&name, &why);
        // A link the user picked is followed: its target's bytes, under the link's name.
        let md = std::fs::metadata(src).map_err(|e| match e.kind() {
            io::ErrorKind::NotFound => format!("{name} was not found."),
            _ => format!("{name} could not be read: {e}."),
        })?;
        if !md.is_file() {
            return Err(refuse(Unreadable::NotAFile));
        }
        let limit = self.cfg.max_file_bytes();
        if md.len() > limit {
            return Err(refuse(Unreadable::TooBig {
                bytes: md.len(),
                limit,
            }));
        }
        let mut head = vec![0u8; low_attach::SNIFF_BYTES];
        let n = std::fs::File::open(src)
            .and_then(|mut f| {
                let mut got = 0;
                while got < head.len() {
                    let k = f.read(&mut head[got..])?;
                    if k == 0 {
                        break;
                    }
                    got += k;
                }
                Ok(got)
            })
            .map_err(|e| format!("{name} could not be read: {e}."))?;
        head.truncate(n);
        let sniffed = self.readers.sniff(&head, &name).map_err(refuse)?;

        let tmp = self
            .tmp_dir()
            .map_err(|e| format!("LOW could not prepare its store: {e}."))?;
        let result = self
            .stage_in(src, &tmp, &name, sniffed, opts.source.clone(), on)
            .await;
        let _ = std::fs::remove_dir_all(&tmp);
        if opts.temp && result.is_ok() {
            let _ = std::fs::remove_file(src);
        }
        result
    }

    async fn stage_in(
        &self,
        src: &Path,
        tmp: &Path,
        name: &str,
        sniffed: low_attach::Sniffed,
        source: Option<String>,
        on: &(dyn Fn(StageProgress) + Send + Sync),
    ) -> Result<StagedFile, String> {
        let io_err = |e: io::Error| format!("{name} could not be copied into LOW's store: {e}.");
        let copy = tmp.join("src");
        let (mut blob, mut bytes) = copy_hashing(src, &copy).map_err(io_err)?;
        let out = tmp.join("out");
        private_dir(&out).map_err(io_err)?;
        let kind = sniffed.kind;
        let mut media_type = sniffed.media_type;
        let mut stored = copy.clone();
        let mut facts = FileFacts::default();
        let mut done = Done::default();
        let mut reader_src = copy.clone();
        if kind == FileKind::Image && matches!(media_type.as_str(), "image/heic" | "image/heif") {
            reader_src = heic_to_jpeg(&copy, tmp)
                .await
                .ok_or_else(|| low_view::attach::refused(name, &Unreadable::Heic))?;
        }
        match kind {
            FileKind::Text => {
                let raw = std::fs::read(&copy).map_err(io_err)?;
                let text = self
                    .readers
                    .decode(&raw)
                    .ok_or_else(|| low_view::attach::refused(name, &Unreadable::Unknown))?;
                facts.lines = Some(text.lines().count() as u32);
                facts.text_bytes = Some(text.len() as u64);
                std::fs::write(out.join("text.txt"), text.as_bytes()).map_err(io_err)?;
                done.files.insert("text".into(), "text.txt".into());
            }
            _ => {
                let job = match kind {
                    FileKind::Image => Job::Image {
                        src: reader_src.clone(),
                        out: out.clone(),
                        strip_metadata: self.cfg.strip_metadata,
                        thumb: true,
                        forms: Vec::new(),
                        max_pixels: IMAGE_MAX_PIXELS,
                        max_side: IMAGE_MAX_SIDE,
                    },
                    FileKind::Pdf => Job::Pdf {
                        src: reader_src.clone(),
                        out: out.clone(),
                        max_pages: PDF_MAX_PAGES,
                        thumb: true,
                    },
                    _ => Job::Office {
                        src: reader_src.clone(),
                        out: out.clone(),
                        kind,
                        max_rows: SHEET_ROWS,
                        max_cols: SHEET_COLS,
                    },
                };
                done = self
                    .run(job, on)
                    .await
                    .map_err(|w| failed_words(name, &w))?;
                facts = done.facts.clone();
                if let Some(mt) = &done.media_type {
                    media_type = mt.clone();
                }
                // The reader's cleaned copy (metadata off, upright) is what is kept.
                let cleaned = done.files.get("stored").map(|f| out.join(f));
                if let Some(c) = cleaned.filter(|c| c.is_file()) {
                    stored = c;
                } else if reader_src != copy {
                    stored = reader_src.clone();
                }
                if stored != copy {
                    (blob, bytes) = hash_file(&stored).map_err(io_err)?;
                }
            }
        }

        let target = self.blob_path(&blob);
        private_dir(target.parent().unwrap_or(&self.root)).map_err(io_err)?;
        if target.is_file() {
            // The same bytes are one blob: its age starts again, so a sweep keeps it.
            if let Ok(f) = std::fs::File::options().append(true).open(&target) {
                let _ = f.set_modified(SystemTime::now());
            }
        } else {
            std::fs::rename(&stored, &target).map_err(io_err)?;
            private_file(&target);
        }
        let _ = std::fs::remove_file(self.removed_path(&blob));
        let meta_path = self.meta_path(&blob);
        if !meta_path.is_file() {
            let meta = StoredMeta {
                v: 1,
                name: name.to_string(),
                media_type: media_type.clone(),
                kind,
                bytes,
                facts: facts.clone(),
                added_ms: now_ms(),
                source,
            };
            let json = serde_json::to_vec(&meta).unwrap_or_default();
            std::fs::write(&meta_path, json).map_err(io_err)?;
            private_file(&meta_path);
        }
        self.keep_forms(&blob, &out, &done).map_err(io_err)?;
        let meta = self.meta(&blob);
        let thumb = self.thumb_path(&blob).map(|p| p.display().to_string());
        Ok(StagedFile {
            blob,
            name: name.to_string(),
            media_type: meta.as_ref().map_or(media_type, |m| m.media_type.clone()),
            kind,
            bytes,
            facts: meta.map_or(facts, |m| m.facts),
            thumb,
        })
    }

    /// `blob` is in a composer again ("Attach again"): its age starts again, so a sweep
    /// keeps it while it waits there. False when the store does not have it.
    pub fn touch(&self, blob: &BlobId) -> bool {
        std::fs::File::options()
            .append(true)
            .open(self.blob_path(blob))
            .and_then(|f| f.set_modified(SystemTime::now()))
            .is_ok()
    }

    /// The sidecar of `blob`; `None` when the store does not have it.
    pub fn meta(&self, blob: &BlobId) -> Option<StoredMeta> {
        if !self.has(blob) {
            return None;
        }
        let raw = std::fs::read(self.meta_path(blob)).ok()?;
        serde_json::from_slice(&raw).ok()
    }

    /// The bytes of a form of `blob`, made once and kept (plan 4.3).
    pub async fn form(&self, blob: &BlobId, key: &FormKey) -> Result<Arc<[u8]>, Missing> {
        let ck = (blob.clone(), Some(*key));
        if let Some(b) = self.cache.lock().unwrap().get(&ck) {
            return Ok(b);
        }
        let missing = || Missing(blob.clone());
        let meta = self.meta(blob).ok_or_else(missing)?;
        let path = match self.form_path(blob, key) {
            Some(p) => p,
            None => {
                self.make_form(blob, &meta, key).await.ok_or_else(missing)?;
                self.form_path(blob, key).ok_or_else(missing)?
            }
        };
        let bytes: Arc<[u8]> = std::fs::read(path).map_err(|_| missing())?.into();
        self.cache.lock().unwrap().put(ck, bytes.clone());
        Ok(bytes)
    }

    /// Make a form that is not there yet. `None` when it cannot be made.
    async fn make_form(&self, blob: &BlobId, meta: &StoredMeta, key: &FormKey) -> Option<()> {
        let src = self.blob_path(blob);
        if *key == FormKey::Text && meta.kind == FileKind::Text {
            let raw = std::fs::read(&src).ok()?;
            let text = self.readers.decode(&raw)?;
            let dir = self.forms_dir(blob);
            private_dir(&dir).ok()?;
            let p = dir.join("text.txt");
            std::fs::write(&p, text).ok()?;
            private_file(&p);
            return Some(());
        }
        let tmp = self.tmp_dir().ok()?;
        let out = tmp.join("out");
        private_dir(&out).ok()?;
        let image = |forms: Vec<ImageForm>, thumb: bool| Job::Image {
            src: src.clone(),
            out: out.clone(),
            strip_metadata: false,
            thumb,
            forms,
            max_pixels: IMAGE_MAX_PIXELS,
            max_side: IMAGE_MAX_SIDE,
        };
        let job = match (*key, meta.kind) {
            (FormKey::Image { edge, max_bytes }, FileKind::Image) => {
                image(vec![ImageForm { edge, max_bytes }], false)
            }
            (FormKey::Thumb, FileKind::Image) => image(Vec::new(), true),
            (FormKey::Thumb | FormKey::Text, FileKind::Pdf) => Job::Pdf {
                src: src.clone(),
                out: out.clone(),
                max_pages: PDF_MAX_PAGES,
                thumb: *key == FormKey::Thumb,
            },
            (FormKey::Page { page, edge }, FileKind::Pdf) => Job::PdfPages {
                src: src.clone(),
                out: out.clone(),
                pages: [page, page],
                edge,
            },
            (FormKey::Text, FileKind::Sheet | FileKind::Doc | FileKind::Slides) => Job::Office {
                src: src.clone(),
                out: out.clone(),
                kind: meta.kind,
                max_rows: SHEET_ROWS,
                max_cols: SHEET_COLS,
            },
            _ => {
                let _ = std::fs::remove_dir_all(&tmp);
                return None;
            }
        };
        let done = self.run(job, &|_| {}).await;
        let kept = match done {
            Ok(done) => self.keep_forms(blob, &out, &done).ok(),
            Err(_) => None,
        };
        let _ = std::fs::remove_dir_all(&tmp);
        kept
    }

    /// `blob`'s text, or the lines or pages `part` names. Pages are a PDF's pages, a deck's
    /// slides or a workbook's sheets, by the text's marker lines.
    pub fn text(&self, blob: &BlobId, part: Option<&FilePart>) -> Result<TextPart, Missing> {
        let missing = || Missing(blob.clone());
        let meta = self.meta(blob).ok_or_else(missing)?;
        let text = match self.form_path(blob, &FormKey::Text) {
            Some(p) => std::fs::read_to_string(p).map_err(|_| missing())?,
            None if meta.kind == FileKind::Text => {
                let raw = std::fs::read(self.blob_path(blob)).map_err(|_| missing())?;
                self.readers.decode(&raw).ok_or_else(missing)?
            }
            None => return Err(missing()),
        };
        // The reader's index of its parts (`text.json`), when it fits the text.
        let index = self
            .form_path(blob, &FormKey::Text)
            .and_then(|p| std::fs::read(p.with_file_name("text.json")).ok())
            .and_then(|b| serde_json::from_slice::<low_attach::TextIndex>(&b).ok())
            .filter(|i| !i.parts.is_empty() && i.bytes == text.len() as u64);
        if let (Some([a, b]), Some(index)) = (part.and_then(|p| p.pages), &index) {
            let of = index.parts.len() as u32;
            let body = index.slice(&text, [a, b]).unwrap_or_default();
            return Ok(TextPart {
                text: body.replace("\r\n", "\n").trim_end().to_string(),
                from: a,
                to: b.min(of),
                of,
            });
        }
        let text = text.replace("\r\n", "\n");
        if let Some([a, b]) = part.and_then(|p| p.pages) {
            // No index: the marker lines tell the parts.
            let secs = sections(&text);
            let of = secs.last().map_or(0, |(n, _)| *n).max(secs.len() as u32);
            let picked: Vec<&(u32, std::ops::Range<usize>)> =
                secs.iter().filter(|(n, _)| (a..=b).contains(n)).collect();
            let body: String = picked.iter().map(|(_, r)| &text[r.clone()]).collect();
            return Ok(TextPart {
                text: body.trim_end().to_string(),
                from: a,
                to: b.min(of),
                of,
            });
        }
        let lines: Vec<&str> = text.lines().collect();
        let of = lines.len() as u32;
        match part.and_then(|p| p.lines) {
            Some([a, b]) => {
                let (s, e) = (
                    (a.max(1) - 1) as usize,
                    (b.min(of) as usize).max((a.max(1) - 1) as usize),
                );
                Ok(TextPart {
                    text: lines.get(s..e).map(|l| l.join("\n")).unwrap_or_default(),
                    from: a,
                    to: b.min(of),
                    of,
                })
            }
            None => Ok(TextPart {
                text: text.trim_end_matches('\n').to_string(),
                from: 1,
                to: of,
                of,
            }),
        }
    }

    /// A link to `blob` under `name` in `<cache>/preview/`, for Quick Look and "Open".
    pub fn preview_link(&self, blob: &BlobId, name: &str) -> io::Result<PathBuf> {
        let src = self.blob_path(blob);
        if !src.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("{blob} is not in the store"),
            ));
        }
        let dir = self.preview.join(blob.as_str());
        private_dir(&dir)?;
        let link = dir.join(low_view::attach::clean_name(name));
        if !link.exists() && std::fs::hard_link(&src, &link).is_err() {
            std::fs::copy(&src, &link)?;
            private_file(&link);
        }
        Ok(link)
    }

    /// Delete `blob` and its forms ("Remove from LOW…"). Logs that name it read `removed`
    /// from then on.
    pub fn remove(&self, blob: &BlobId) -> io::Result<()> {
        self.drop_blob(blob);
        let mark = self.removed_path(blob);
        if let Some(dir) = mark.parent() {
            private_dir(dir)?;
        }
        std::fs::write(&mark, b"")?;
        private_file(&mark);
        Ok(())
    }

    /// Delete `blob`, its sidecar, its forms and its preview links. The bytes it freed.
    fn drop_blob(&self, blob: &BlobId) -> u64 {
        let freed = tree_bytes(&self.blob_path(blob)) + tree_bytes(&self.forms_dir(blob));
        let _ = std::fs::remove_file(self.blob_path(blob));
        let _ = std::fs::remove_file(self.meta_path(blob));
        let _ = std::fs::remove_dir_all(self.forms_dir(blob));
        let _ = std::fs::remove_dir_all(self.preview.join(blob.as_str()));
        self.cache.lock().unwrap().forget(blob);
        freed
    }

    /// Every blob the store holds, with the bytes it and its forms take.
    fn blobs(&self) -> Vec<(BlobId, u64, Option<SystemTime>)> {
        let mut out = Vec::new();
        let Ok(shards) = std::fs::read_dir(self.root.join("blobs")) else {
            return out;
        };
        for shard in shards.flatten() {
            let Ok(files) = std::fs::read_dir(shard.path()) else {
                continue;
            };
            for f in files.flatten() {
                let name = f.file_name();
                let Some(blob) = name.to_str().and_then(BlobId::parse) else {
                    continue;
                };
                let md = f.metadata().ok();
                let bytes = md.as_ref().map_or(0, |m| m.len()) + tree_bytes(&self.forms_dir(&blob));
                out.push((blob, bytes, md.and_then(|m| m.modified().ok())));
            }
        }
        out
    }

    /// What the store holds; `live` are the blobs some session log names.
    pub fn usage(&self, live: &HashSet<BlobId>) -> StoreUsage {
        let mut u = StoreUsage::default();
        for (blob, bytes, _) in self.blobs() {
            u.files += 1;
            u.bytes += bytes;
            if !live.contains(&blob) {
                u.unused_files += 1;
                u.unused_bytes += bytes;
            }
        }
        u
    }

    /// Remove the blobs no log names and older than `keep_days` (plan 4.4), and what a
    /// worker left behind.
    pub fn sweep(&self, live: &HashSet<BlobId>) -> Swept {
        let keep = Duration::from_secs(u64::from(self.cfg.keep_days) * 24 * 60 * 60);
        let now = SystemTime::now();
        let old = |t: Option<SystemTime>, keep: Duration| {
            t.and_then(|t| now.duration_since(t).ok())
                .is_some_and(|age| age >= keep)
        };
        let mut swept = Swept::default();
        for (blob, _, modified) in self.blobs() {
            if live.contains(&blob) || !old(modified, keep) {
                continue;
            }
            swept.bytes += self.drop_blob(&blob);
            swept.removed += 1;
        }
        // Removal marks no log names any more, and forms without their blob.
        if let Ok(shards) = std::fs::read_dir(self.root.join("blobs")) {
            for f in shards
                .flatten()
                .filter_map(|s| std::fs::read_dir(s.path()).ok())
            {
                for e in f.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if let Some(b) = name.strip_suffix(".removed").and_then(BlobId::parse)
                        && !live.contains(&b)
                    {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            }
        }
        if let Ok(shards) = std::fs::read_dir(self.root.join("forms")) {
            for f in shards
                .flatten()
                .filter_map(|s| std::fs::read_dir(s.path()).ok())
            {
                for e in f.flatten() {
                    let blob = e.file_name().to_str().and_then(BlobId::parse);
                    if blob.is_some_and(|b| !self.has(&b)) {
                        swept.bytes += tree_bytes(&e.path());
                        let _ = std::fs::remove_dir_all(e.path());
                    }
                }
            }
        }
        if let Ok(tmp) = std::fs::read_dir(self.root.join("tmp")) {
            for e in tmp.flatten() {
                let modified = e.metadata().ok().and_then(|m| m.modified().ok());
                if old(modified, TMP_STALE) {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
        swept
    }
}

/// A HEIC picture as a JPEG, by the system's own converter (macOS only): its path, or
/// `None` where that cannot be done.
async fn heic_to_jpeg(src: &Path, tmp: &Path) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let out = tmp.join("heic.jpg");
    let run = tokio::process::Command::new("/usr/bin/sips")
        .args(["-s", "format", "jpeg"])
        .arg(src)
        .arg("--out")
        .arg(&out)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .status();
    match tokio::time::timeout(HEIC_LIMIT, run).await {
        Ok(Ok(s)) if s.success() && out.is_file() => Some(out),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_follow_the_marker_lines() {
        let text = "--- page 1 ---\none\n--- page 2 ---\ntwo\nmore\n--- page 3 ---\nthree\n";
        let s = sections(text);
        assert_eq!(s.iter().map(|(n, _)| *n).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(&text[s[1].1.clone()], "--- page 2 ---\ntwo\nmore\n");
        let sheets = "--- sheet \"Q3\" (2 rows, 2 columns) ---\na,b\n--- sheet \"Q4\" (1 rows, 1 columns) ---\nc\n";
        assert_eq!(
            sections(sheets).iter().map(|(n, _)| *n).collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(sections("plain\ntext\n"), vec![(1, 0..11)]);
    }
}
