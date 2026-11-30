//! Fake readers for the store and the engine (`low_core::attach::Readers`): a test binary
//! is not `low`, so the real reader child cannot run in it. They read the fixtures these
//! tests make themselves, and count the jobs they run, so a test can tell that a form was
//! made once.
//!
//! - An image is a PNG header with its size in `IHDR`; a file with `EXIFGPS` in it has
//!   that cut out of its stored copy, as the real reader drops metadata.
//! - A PDF is `%PDF-1.4` then one line a page, `PAGE <text>`.
//! - Anything else that is UTF-8 is text.

#![allow(dead_code)]

use low_attach::Sniffed;
use low_attach::worker::{Done, Failed, Job, Refused};
use low_core::attach::{FormKey, Readers, Reading};
use low_types::{
    FileBlock, FileFacts, FileForm, FileKind, FilePlan, InputLimits, Level, Room, SentAs,
    StageProgress, Unreadable,
};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const GPS: &[u8] = b"EXIFGPS";

#[derive(Default)]
pub struct Fake {
    pub jobs: AtomicUsize,
}

impl Fake {
    pub fn new() -> Arc<Fake> {
        Arc::new(Fake::default())
    }

    pub fn jobs(&self) -> usize {
        self.jobs.load(Ordering::SeqCst)
    }
}

/// A PNG of `w` × `h` that is `len` bytes long, its tail made of `fill`.
pub fn png(w: u32, h: u32, len: usize, fill: u8) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend_from_slice(&w.to_be_bytes());
    b.extend_from_slice(&h.to_be_bytes());
    b.resize(len.max(b.len()), fill);
    b
}

/// A PDF of these pages' texts.
pub fn pdf(pages: &[&str]) -> Vec<u8> {
    let mut s = String::from("%PDF-1.4\n");
    for p in pages {
        s.push_str(&format!("PAGE {p}\n"));
    }
    s.into_bytes()
}

fn size_of(b: &[u8]) -> (u32, u32) {
    let n = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    (n(16), n(20))
}

fn write(out: &Path, name: &str, bytes: &[u8]) -> String {
    std::fs::write(out.join(name), bytes).unwrap();
    name.to_string()
}

impl Readers for Fake {
    fn sniff(&self, head: &[u8], name: &str) -> Result<Sniffed, Unreadable> {
        let (kind, media_type) = if head.starts_with(b"\x89PNG") {
            (FileKind::Image, "image/png")
        } else if head.starts_with(b"%PDF-") {
            (FileKind::Pdf, "application/pdf")
        } else if std::str::from_utf8(head).is_ok() {
            let md = name.ends_with(".md");
            (
                FileKind::Text,
                if md { "text/markdown" } else { "text/plain" },
            )
        } else {
            return Err(Unreadable::Unknown);
        };
        Ok(Sniffed {
            kind,
            media_type: media_type.into(),
        })
    }

    fn decode(&self, bytes: &[u8]) -> Option<String> {
        String::from_utf8(bytes.to_vec())
            .ok()
            .map(|s| s.replace("\r\n", "\n"))
    }

    fn run<'a>(&'a self, job: Job, _on: &'a (dyn Fn(StageProgress) + Send + Sync)) -> Reading<'a> {
        self.jobs.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { perform(job).map_err(Refused::from) })
    }

    fn plan(&self, file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
        let text = (file.facts.text_bytes.unwrap_or(file.bytes) / 4) as u32 + 1;
        let (sent, tokens) = match file.kind {
            FileKind::Image if limits.vision => (SentAs::Native, 1_500),
            FileKind::Image => (SentAs::None, 0),
            FileKind::Pdf => {
                let native = file.facts.pages.unwrap_or(1) * 1_500 + text;
                if file.form == FileForm::Text || !limits.pdf || native > room.free_tokens / 4 {
                    (SentAs::Text, text)
                } else {
                    (SentAs::Native, native)
                }
            }
            _ => (SentAs::Text, text),
        };
        let none = sent == SentAs::None;
        FilePlan {
            sent,
            tokens,
            bytes: file.bytes,
            secs: None,
            width: None,
            height: None,
            part: None,
            facts: file.name.clone(),
            level: if none { Level::Warn } else { Level::Info },
            note: none.then(|| format!("{} does not read images.", room.model)),
            short: none.then(|| "not read by this model".into()),
            offers: Vec::new(),
        }
    }
}

fn perform(job: Job) -> Result<Done, Failed> {
    let mut done = Done::default();
    match job {
        Job::Image {
            src,
            out,
            strip_metadata,
            thumb,
            forms,
            ..
        } => {
            let bytes = std::fs::read(&src).map_err(|_| Failed::Damaged)?;
            let (w, h) = size_of(&bytes);
            done.facts = FileFacts {
                width: Some(w),
                height: Some(h),
                ..FileFacts::default()
            };
            if strip_metadata && let Some(at) = bytes.windows(GPS.len()).position(|x| x == GPS) {
                let mut clean = bytes.clone();
                clean.drain(at..at + GPS.len());
                let f = write(&out, "stored.png", &clean);
                done.files.insert("stored".into(), f);
            }
            if thumb {
                let f = write(&out, "thumb.jpg", b"\xff\xd8\xffthumb");
                done.files.insert("thumb".into(), f);
            }
            for form in forms {
                let key = FormKey::Image {
                    edge: form.edge,
                    max_bytes: form.max_bytes,
                };
                let (fw, fh) = if w.max(h) > form.edge {
                    let s = f64::from(form.edge) / f64::from(w.max(h));
                    ((f64::from(w) * s) as u32, (f64::from(h) * s) as u32)
                } else {
                    (w, h)
                };
                let small = png(fw, fh, 64, b's');
                let f = write(&out, &format!("{}.png", key.stem()), &small);
                done.files.insert(key.stem(), f);
            }
        }
        Job::Pdf { src, out, .. } => {
            let text = std::fs::read_to_string(&src).map_err(|_| Failed::Damaged)?;
            let pages: Vec<&str> = text
                .lines()
                .filter_map(|l| l.strip_prefix("PAGE "))
                .collect();
            let mut body = String::new();
            let mut parts = Vec::new();
            for (i, p) in pages.iter().enumerate() {
                parts.push(low_attach::IndexPart {
                    start: body.len() as u64,
                    line: 1 + 2 * i as u32,
                    name: None,
                    rows: None,
                });
                body.push_str(&format!("--- page {} ---\n{p}\n", i + 1));
            }
            let index = low_attach::TextIndex {
                by: "fake-pdf/1".into(),
                unit: Some(low_attach::IndexUnit::Page),
                parts,
                lines: body.lines().count() as u32,
                bytes: body.len() as u64,
            };
            done.facts = FileFacts {
                pages: Some(pages.len() as u32),
                text_layer: Some(true),
                lines: Some(body.lines().count() as u32),
                text_bytes: Some(body.len() as u64),
                ..FileFacts::default()
            };
            let f = write(&out, "text.txt", body.as_bytes());
            done.files.insert("text".into(), f);
            let json = serde_json::to_vec(&index).unwrap();
            let f = write(&out, "text.json", &json);
            done.files.insert("text_index".into(), f);
        }
        Job::PdfPages {
            out, pages, edge, ..
        } => {
            for p in pages[0]..=pages[1] {
                let key = FormKey::Page { page: p, edge };
                let mut jpeg = b"\xff\xd8\xffpage".to_vec();
                jpeg.extend_from_slice(p.to_string().as_bytes());
                let f = write(&out, &format!("{}.jpg", key.stem()), &jpeg);
                done.files.insert(key.stem(), f);
            }
        }
        Job::Office { .. } => return Err(Failed::Unsupported),
    }
    Ok(done)
}
