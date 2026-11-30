//! PDFs (plan 3.4): encryption, the page count, the text of every page with its index,
//! the text-layer test; with the renderer (`pdf-render`), pages as images and page 1 as
//! the thumbnail. Runs only in the reader child.

use crate::forms::{IndexPart, IndexUnit, TextIndex};
use crate::worker::{Done, Failed, Refused, Throttle};
use crate::{FormKey, text};
use low_types::{FileFacts, StagePhase, StageProgress};
use pdf_extract::{Document, PlainTextOutput, output_doc_page};
use std::path::Path;

/// "Has a text layer": at least this many characters a page, on average, over the pages
/// that have any content.
pub const TEXT_LAYER_CHARS: usize = 200;
/// What wrote `text.txt` and `text.json`.
pub const BY: &str = "pdf-text/1";

fn damaged<T>(_: T) -> Refused {
    Failed::Damaged.into()
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// The document, or why it is refused: not a PDF, damaged, encrypted, too many pages.
fn open(bytes: &[u8], max_pages: u32) -> Result<Document, Refused> {
    if !find(&bytes[..bytes.len().min(1024)], b"%PDF-") {
        return Err(Failed::Damaged.into());
    }
    let doc = match Document::load_mem(bytes) {
        Ok(doc) => doc,
        // A document lopdf cannot open because of its encryption, or a damaged one.
        Err(_) if find(bytes, b"/Encrypt") => return Err(Failed::Encrypted.into()),
        Err(_) => return Err(Failed::Damaged.into()),
    };
    if doc.was_encrypted() || doc.is_encrypted() || doc.trailer.get(b"Encrypt").is_ok() {
        return Err(Failed::Encrypted.into());
    }
    let pages = u32::try_from(doc.get_pages().len()).unwrap_or(u32::MAX);
    if pages == 0 {
        return Err(Failed::Damaged.into());
    }
    if pages > max_pages {
        return Err(Refused {
            why: Failed::TooLarge,
            facts: FileFacts {
                pages: Some(pages),
                ..FileFacts::default()
            },
        });
    }
    Ok(doc)
}

/// The `Pdf` job: `text.txt` (`--- page N ---` before each page's text), `text.json`
/// (its index) and, with the renderer and `thumb`, `thumb.jpg`.
pub(crate) fn read(
    src: &Path,
    out: &Path,
    max_pages: u32,
    thumb: bool,
    on: &dyn Fn(StageProgress),
) -> Result<Done, Refused> {
    let bytes = std::fs::read(src).map_err(damaged)?;
    std::fs::create_dir_all(out).map_err(damaged)?;
    let doc = open(&bytes, max_pages)?;
    let pages = doc.get_pages();
    let total = u32::try_from(pages.len()).unwrap_or(u32::MAX);
    let mut progress = Throttle::new(on);
    let mut body = String::new();
    let mut parts = Vec::with_capacity(pages.len());
    let (mut chars, mut with_content) = (0usize, 0usize);
    for (i, (&num, &id)) in pages.iter().enumerate() {
        let page_text = page_text(&doc, num);
        let content = doc
            .get_page_content(id)
            .map(|c| c.iter().any(|b| !b.is_ascii_whitespace()))
            .unwrap_or(false);
        let n = page_text.chars().filter(|c| !c.is_whitespace()).count();
        if content || n > 0 {
            with_content += 1;
            chars += n;
        }
        parts.push(IndexPart {
            start: body.len() as u64,
            line: text::count_lines(&body) + 1,
            name: None,
            rows: None,
        });
        body.push_str(&format!("--- page {} ---\n", i + 1));
        if !page_text.is_empty() {
            body.push_str(&page_text);
            body.push('\n');
        }
        progress.tell(StagePhase::Reading, i as u32 + 1, total);
    }
    let text_layer = with_content > 0 && chars / with_content >= TEXT_LAYER_CHARS;
    let lines = text::count_lines(&body);
    let index = TextIndex {
        by: BY.into(),
        unit: Some(IndexUnit::Page),
        parts,
        lines,
        bytes: body.len() as u64,
    };
    let mut done = Done {
        facts: FileFacts {
            pages: Some(total),
            lines: Some(lines),
            text_layer: Some(text_layer),
            text_bytes: Some(body.len() as u64),
            ..FileFacts::default()
        },
        ..Done::default()
    };
    write_text(out, &body, &index, &mut done)?;
    if thumb && let Some(data) = render::thumb(&bytes) {
        std::fs::write(out.join("thumb.jpg"), data).map_err(damaged)?;
        done.files.insert(FormKey::Thumb.stem(), "thumb.jpg".into());
    }
    Ok(done)
}

/// One page's text, tidied: trailing spaces off, no blank lines at either end, at most
/// one blank line in a row. A page the extractor fails on (or panics on, where panics
/// unwind) has none.
fn page_text(doc: &Document, num: u32) -> String {
    let raw = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut s = String::new();
        let ok = {
            let mut output = PlainTextOutput::new(&mut s);
            output_doc_page(doc, &mut output, num).is_ok()
        };
        if ok { s } else { String::new() }
    }))
    .unwrap_or_default();
    tidy(&raw)
}

pub(crate) fn tidy(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut blank = 0;
    for line in raw.replace("\r\n", "\n").replace('\r', "\n").lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        out.push_str(line);
    }
    out
}

/// Writes `text.txt` and `text.json` and names them in `done`.
pub(crate) fn write_text(
    out: &Path,
    body: &str,
    index: &TextIndex,
    done: &mut Done,
) -> Result<(), Refused> {
    std::fs::write(out.join("text.txt"), body).map_err(damaged)?;
    let json = serde_json::to_vec(index).map_err(damaged)?;
    std::fs::write(out.join("text.json"), json).map_err(damaged)?;
    done.files.insert(FormKey::Text.stem(), "text.txt".into());
    done.files.insert("text_index".into(), "text.json".into());
    Ok(())
}

/// The `PdfPages` job: pages `[a, b]` drawn within `edge` px, `page-<n>-<edge>.jpg`.
/// Without the renderer: unsupported.
pub(crate) fn pages(
    src: &Path,
    out: &Path,
    range: [u32; 2],
    edge: u32,
    on: &dyn Fn(StageProgress),
) -> Result<Done, Refused> {
    let bytes = std::fs::read(src).map_err(damaged)?;
    std::fs::create_dir_all(out).map_err(damaged)?;
    render::pages(&bytes, out, range, edge, on)
}

#[cfg(feature = "pdf-render")]
mod render {
    use super::*;
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::{LoadPdfError, Pdf};
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings};
    use image::{DynamicImage, RgbImage};

    /// The JPEG quality of a drawn page.
    const QUALITY: u8 = 85;

    fn load(bytes: &[u8]) -> Result<Pdf, Refused> {
        match Pdf::new(bytes.to_vec()) {
            Ok(pdf) => Ok(pdf),
            Err(LoadPdfError::Decryption(_)) => Err(Failed::Encrypted.into()),
            Err(_) => Err(Failed::Damaged.into()),
        }
    }

    /// Page `n` (from 1) within `edge` px, on white.
    fn draw(pdf: &Pdf, n: u32, edge: u32) -> Option<DynamicImage> {
        let page = pdf.pages().get(n.checked_sub(1)? as usize)?;
        let (w, h) = page.render_dimensions();
        if !(w > 0.0 && h > 0.0) {
            return None;
        }
        // The pixmap's size is truncated: half a pixel more lands the long side on `edge`.
        let scale = (edge as f32 + 0.5) / w.max(h);
        let settings = PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        };
        let cache = RenderCache::new();
        let pixmap = hayro::render(
            page,
            &cache,
            &InterpreterSettings::default(),
            &RenderSettings::default(),
            &settings,
        );
        let (pw, ph) = (u32::from(pixmap.width()), u32::from(pixmap.height()));
        if pw == 0 || ph == 0 {
            return None;
        }
        // Premultiplied RGBA on an opaque white ground: the colour bytes are as they are.
        let rgba = pixmap.data_as_u8_slice();
        let rgb: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, _]| [r, g, b])
            .collect();
        RgbImage::from_raw(pw, ph, rgb).map(DynamicImage::ImageRgb8)
    }

    pub(super) fn thumb(bytes: &[u8]) -> Option<Vec<u8>> {
        let pdf = load(bytes).ok()?;
        let img = draw(&pdf, 1, crate::img::THUMB_EDGE)?;
        crate::img::jpeg(&img, 80).ok()
    }

    pub(super) fn pages(
        bytes: &[u8],
        out: &Path,
        [a, b]: [u32; 2],
        edge: u32,
        on: &dyn Fn(StageProgress),
    ) -> Result<Done, Refused> {
        let pdf = load(bytes)?;
        let n = u32::try_from(pdf.pages().len()).unwrap_or(u32::MAX);
        if a == 0 || a > b || a > n || edge == 0 {
            return Err(Failed::Damaged.into());
        }
        let b = b.min(n);
        let mut done = Done {
            facts: FileFacts {
                pages: Some(n),
                ..FileFacts::default()
            },
            ..Done::default()
        };
        let mut progress = Throttle::new(on);
        for p in a..=b {
            let img = draw(&pdf, p, edge).ok_or(Refused::from(Failed::Damaged))?;
            let data = crate::img::jpeg(&img, QUALITY)?;
            let stem = FormKey::Page { page: p, edge }.stem();
            let name = format!("{stem}.jpg");
            std::fs::write(out.join(&name), data).map_err(damaged)?;
            done.files.insert(stem, name);
            progress.tell(StagePhase::Converting, p - a + 1, b - a + 1);
        }
        Ok(done)
    }
}

#[cfg(not(feature = "pdf-render"))]
mod render {
    use super::*;

    pub(super) fn thumb(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub(super) fn pages(
        _: &[u8],
        _: &Path,
        _: [u32; 2],
        _: u32,
        _: &dyn Fn(StageProgress),
    ) -> Result<Done, Refused> {
        Err(Failed::Unsupported.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_text_is_tidied() {
        assert_eq!(tidy("\n\n  a  \n\n\n\nb\r\nc \n\n"), "  a\n\nb\nc");
        assert_eq!(tidy(" \n \n"), "");
    }
}
