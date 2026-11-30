//! How a file goes to a route, and what it costs (plan 3.2, 5.1, 5.3, 6.2, 7.4): pure
//! functions of the file's facts, the route's [`InputLimits`] and the [`Room`] left.

use crate::{FileBlock, FileKind, FilePart, FilePlan, FileTotal, ImageTokens, InputLimits, Room};
use low_types::{FileForm, FileSend, LeftOut, Level, Offer, OfferId, Route, Sent, SentAs};
use low_view::attach::{self as words, Choice, offer};
use low_view::format;

/// `[attachments] pdf = "auto"` sends a PDF itself only up to this size (plan 5.3).
pub const PDF_NATIVE_MAX_BYTES: u64 = 8 * 1024 * 1024;
/// This build draws PDF pages (`pdf-render`): a scan can go as page images.
pub const RENDERER: bool = cfg!(feature = "pdf-render");
/// A PNG form above this becomes a JPEG (as the reader does).
const PNG_FORM_MAX: u64 = crate::img::PNG_FORM_MAX as u64;
/// A drawn page is taken to be portrait Letter: 17 wide to 22 high.
const PAGE_ASPECT: (u64, u64) = (17, 22);

/// The bytes a JPEG form of `px` pixels is taken to be.
fn jpeg_bytes(px: u64) -> u64 {
    px * 3 / 10
}

struct Ctx<'a> {
    file: &'a FileBlock,
    limits: &'a InputLimits,
    room: &'a Room,
    bpt: f64,
    label: u32,
}

impl Ctx<'_> {
    /// Tokens of `bytes` of text.
    fn tok(&self, bytes: u64) -> u32 {
        u32::try_from((bytes as f64 / self.bpt).ceil() as u64).unwrap_or(u32::MAX)
    }

    fn free(&self) -> u32 {
        self.room.free_tokens
    }

    /// The tray's bytes still fit the route's byte room.
    fn fits_room(&self, bytes: u64) -> bool {
        self.limits
            .files_room
            .is_none_or(|r| self.room.files_bytes.saturating_add(bytes) <= r)
    }

    fn send(&self, form: FileForm, part: Option<FilePart>, edge: Option<u32>) -> Option<FileSend> {
        Some(FileSend {
            blob: self.file.blob.clone(),
            name: None,
            form,
            part,
            edge,
        })
    }

    fn base(&self, sent: SentAs, tokens: u32, bytes: u64) -> FilePlan {
        FilePlan {
            sent,
            tokens,
            bytes,
            secs: None,
            width: None,
            height: None,
            part: None,
            facts: String::new(),
            level: Level::Info,
            note: None,
            short: None,
            offers: Vec::new(),
        }
    }

    fn name(&self) -> String {
        self.file.name.clone()
    }

    fn model(&self) -> String {
        if self.room.model.is_empty() {
            "This model".into()
        } else {
            self.room.model.clone()
        }
    }
}

fn pages_part(p: [u32; 2]) -> Option<FilePart> {
    Some(FilePart {
        pages: Some(p),
        lines: None,
    })
}

fn lines_part(l: [u32; 2]) -> Option<FilePart> {
    Some(FilePart {
        pages: None,
        lines: Some(l),
    })
}

fn remove() -> Offer {
    Offer {
        id: OfferId::Remove,
        label: offer::REMOVE.into(),
        send: None,
    }
}

fn other_model() -> Offer {
    Offer {
        id: OfferId::Model,
        label: offer::MODEL.into(),
        send: None,
    }
}

/// `p` waits for `choice`: the row's sentence, the tile's short reason, the buttons.
fn choose(mut p: FilePlan, choice: Choice, offers: Vec<Offer>) -> FilePlan {
    p.level = if choice.is_error() {
        Level::Error
    } else {
        Level::Warn
    };
    p.note = Some(choice.sentence());
    p.short = Some(choice.short().into());
    p.offers = offers;
    if p.level == Level::Error {
        p.sent = SentAs::None;
        p.tokens = 0;
        p.bytes = 0;
        p.width = None;
        p.height = None;
    }
    p
}

/// `[a, b]` within `1..=n`.
fn clamp([a, b]: [u32; 2], n: u32) -> [u32; 2] {
    let a = a.clamp(1, n.max(1));
    [a, b.clamp(a, n.max(1))]
}

/// `n` rounded down to a number a button can say: thousands, then hundreds.
fn round_down(n: u32) -> u32 {
    match n {
        1000.. => n / 1000 * 1000,
        100.. => n / 100 * 100,
        _ => n,
    }
}

/// See [`crate::plan`].
pub fn plan(file: &FileBlock, limits: &InputLimits, room: &Room) -> FilePlan {
    let bpt = f64::from(room.bytes_per_token);
    let bpt = if bpt.is_finite() && bpt >= 0.5 {
        bpt
    } else {
        4.0
    };
    let mut c = Ctx {
        file,
        limits,
        room,
        bpt,
        label: 0,
    };
    // The label line: `[#6.f1] name (kind, size, form)`.
    c.label = c.tok(file.name.len() as u64 + 48);
    let mut p = match file.kind {
        FileKind::Image => image(&c),
        FileKind::Pdf => pdf(&c),
        FileKind::Text | FileKind::Sheet | FileKind::Doc | FileKind::Slides => text(&c),
    };
    if p.sent != SentAs::None
        && let Some(tps) = room.read_tps.filter(|t| *t > 0.0)
    {
        p.secs = Some(p.tokens as f32 / tps);
    }
    let up_to = limits.route == Route::OpenAi
        && file.kind == FileKind::Pdf
        && p.sent == SentAs::Native
        && !limits.pdf_detail;
    p.facts = words::facts(file, &p, up_to);
    p
}

// ---------------------------------------------------------------------------------------
// Images

fn image(c: &Ctx<'_>) -> FilePlan {
    let (file, limits) = (c.file, c.limits);
    if !limits.vision {
        let p = c.base(SentAs::None, 0, 0);
        return choose(
            p,
            Choice::NoVision { model: c.model() },
            vec![other_model(), remove()],
        );
    }
    let (w, h) = (
        file.facts.width.unwrap_or(0),
        file.facts.height.unwrap_or(0),
    );
    let edge = file
        .edge
        .map_or(limits.image_edge, |e| e.min(limits.image_edge))
        .max(1);
    let (sw, sh) = fit(w, h, edge, &limits.image_tokens);
    let tokens = image_tokens(sw, sh, &limits.image_tokens).saturating_add(c.label);
    let bytes = image_bytes(c, (w, h), (sw, sh));
    let mut p = c.base(SentAs::Native, tokens, bytes);
    p.width = Some(sw);
    p.height = Some(sh);

    if let Some(room) = limits.files_room
        && !c.fits_room(bytes)
    {
        let mut offers = Vec::new();
        let small = 1024;
        if edge > small {
            let (tw, th) = fit(w, h, small, &limits.image_tokens);
            if c.fits_room(image_bytes(c, (w, h), (tw, th))) {
                offers.push(Offer {
                    id: OfferId::Smaller,
                    label: offer::smaller(small),
                    send: c.send(file.form, file.part, Some(small)),
                });
            }
        }
        offers.push(remove());
        let choice = if c.room.files_bytes > 0 {
            Choice::RoomFull {
                carried: c.room.files_bytes,
                room,
            }
        } else {
            Choice::TooBigForRoute {
                name: c.name(),
                bytes,
                room,
            }
        };
        return choose(p, choice, offers);
    }
    if tokens > c.free() {
        let choice = Choice::TooLong {
            name: c.name(),
            tokens,
            room: c.free(),
        };
        return choose(p, choice, vec![remove()]);
    }
    p
}

/// The bytes an image adds to each request, as sent: the stored copy when it goes
/// unchanged, else an estimate of the form the reader makes.
fn image_bytes(c: &Ctx<'_>, (w, h): (u32, u32), (sw, sh): (u32, u32)) -> u64 {
    let (file, limits) = (c.file, c.limits);
    let png = file.media_type == crate::sniff::PNG;
    let jpeg = file.media_type == crate::sniff::JPEG;
    let unchanged = (sw, sh) == (w, h)
        && (png || jpeg)
        && !file.facts.animated
        && limits.image_types.contains(&file.media_type)
        && file.bytes <= limits.image_max_bytes;
    if unchanged {
        return file.bytes;
    }
    let px = u64::from(sw) * u64::from(sh);
    let whole = (u64::from(w) * u64::from(h)).max(1);
    let scaled = file.bytes.saturating_mul(px) / whole;
    let est = if png && scaled <= PNG_FORM_MAX {
        scaled
    } else if jpeg {
        scaled.min(jpeg_bytes(px))
    } else {
        jpeg_bytes(px)
    };
    est.min(limits.image_max_bytes).max(1)
}

/// See [`crate::image_tokens`].
pub fn image_tokens(w: u32, h: u32, rule: &ImageTokens) -> u32 {
    if w == 0 || h == 0 {
        return 0;
    }
    match *rule {
        ImageTokens::Patch {
            px,
            max_tokens,
            times_1000,
        } => {
            let px = px.max(1);
            let n =
                (u64::from(w.div_ceil(px)) * u64::from(h.div_ceil(px))).min(u64::from(max_tokens));
            u32::try_from((n * u64::from(times_1000)).div_ceil(1000)).unwrap_or(u32::MAX)
        }
        ImageTokens::Tiles { base, tile } => {
            // As OpenAI scales at `high`: within 2,048 square, then the short side to 768.
            let (mut fw, mut fh) = (f64::from(w), f64::from(h));
            let s = (2048.0 / fw.max(fh)).min(1.0);
            (fw, fh) = (fw * s, fh * s);
            let s = (768.0 / fw.min(fh)).min(1.0);
            (fw, fh) = (fw * s, fh * s);
            let tiles = (fw / 512.0).ceil() * (fh / 512.0).ceil();
            base.saturating_add(tile.saturating_mul(tiles as u32))
        }
        ImageTokens::Flat { tokens } => tokens,
    }
}

/// `w` × `h` scaled so its long side is `long`.
fn to_long(w: u32, h: u32, long: u32) -> (u32, u32) {
    let scale = |a: u32, b: u32| {
        ((f64::from(a) * f64::from(long) / f64::from(b)).round() as u32).clamp(1, long)
    };
    if w >= h {
        (long, scale(h, w))
    } else {
        (scale(w, h), long)
    }
}

/// See [`crate::fit`].
pub fn fit(w: u32, h: u32, edge: u32, rule: &ImageTokens) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (w, h);
    }
    let long = w.max(h);
    let (fw, fh) = if long > edge.max(1) {
        to_long(w, h, edge.max(1))
    } else {
        (w, h)
    };
    let ImageTokens::Patch { px, max_tokens, .. } = *rule else {
        return (fw, fh);
    };
    let px = px.max(1);
    let patches = |a: u32, b: u32| u64::from(a.div_ceil(px)) * u64::from(b.div_ceil(px));
    if patches(fw, fh) <= u64::from(max_tokens) {
        return (fw, fh);
    }
    // The provider shrinks it until its patches are within the cap: the largest long side
    // that fits. Patches are at least the area over px², which bounds where to start.
    let area = f64::from(w) * f64::from(h);
    let bound =
        (f64::from(max_tokens) * f64::from(px) * f64::from(px) / area).sqrt() * f64::from(long);
    let start = fw.max(fh).min(bound.ceil() as u32 + 1);
    for l in (1..=start).rev() {
        let (a, b) = to_long(w, h, l);
        if patches(a, b) <= u64::from(max_tokens) {
            return (a, b);
        }
    }
    (1, 1)
}

// ---------------------------------------------------------------------------------------
// PDFs

struct Pdf {
    pages: u32,
    scan: bool,
    text_all: u64,
}

fn pdf(c: &Ctx<'_>) -> FilePlan {
    let f = &c.file.facts;
    let d = Pdf {
        pages: f.pages.unwrap_or(1).max(1),
        scan: f.text_layer == Some(false),
        text_all: f.text_bytes.unwrap_or(0),
    };
    let part = c.file.part.and_then(|p| p.pages).map(|p| clamp(p, d.pages));
    let limits = c.limits;
    match c.file.form {
        FileForm::Pages => pdf_images(c, &d, part, None),
        FileForm::Text => pdf_text(c, &d, part, None, None),
        FileForm::Native if limits.pdf && part.is_none() => pdf_native(c, &d),
        FileForm::Native | FileForm::Auto if d.scan => pdf_scan(c, &d, part),
        FileForm::Native | FileForm::Auto => {
            let native = native_tokens(c, &d);
            let possible = limits.pdf
                && d.pages <= limits.pdf_max_pages
                && c.file.bytes <= limits.pdf_max_bytes
                && c.fits_room(c.file.bytes)
                && native <= c.free();
            let small = c.file.bytes <= PDF_NATIVE_MAX_BYTES && native <= c.free() / 4;
            if part.is_none() && possible && small {
                return pdf_native(c, &d);
            }
            let note = match (part, limits.pdf) {
                (Some(_), _) => None,
                (None, false) => Some(words::converted_note(&c.model())),
                (None, true) => Some(words::AUTO_TEXT_NOTE.to_string()),
            };
            let original = (possible && part.is_none()).then_some(native);
            pdf_text(c, &d, part, note, original)
        }
    }
}

/// The text of a native PDF and its pages' image share (plan 5.1).
fn native_tokens(c: &Ctx<'_>, d: &Pdf) -> u32 {
    c.tok(d.text_all)
        .saturating_add(d.pages.saturating_mul(c.limits.pdf_page_tokens))
        .saturating_add(c.label)
}

/// The largest `k` from page 1 whose text fits the room left.
fn text_pages_that_fit(c: &Ctx<'_>, d: &Pdf) -> u32 {
    let per = c.tok(d.text_all) as f64 / f64::from(d.pages);
    let avail = f64::from(c.free().saturating_sub(c.label));
    if per <= 0.0 {
        return d.pages;
    }
    ((avail / per).floor() as u32).min(d.pages)
}

fn pdf_text(
    c: &Ctx<'_>,
    d: &Pdf,
    part: Option<[u32; 2]>,
    note: Option<String>,
    original: Option<u32>,
) -> FilePlan {
    let [a, b] = part.unwrap_or([1, d.pages]);
    let n = u64::from(b - a + 1);
    let bytes = d.text_all * n / u64::from(d.pages);
    let tokens = c.tok(bytes).saturating_add(c.label);
    let mut p = c.base(SentAs::Text, tokens, bytes);
    p.part = part.and_then(pages_part);
    p.note = note;
    let head = || {
        let k = text_pages_that_fit(c, d);
        (k >= 1 && k < d.pages).then(|| Offer {
            id: OfferId::Pages,
            label: offer::pages([1, k]),
            send: c.send(FileForm::Text, pages_part([1, k]), None),
        })
    };
    if tokens > c.free() {
        let offers = head().into_iter().chain([remove()]).collect();
        let choice = Choice::TooLong {
            name: c.name(),
            tokens,
            room: c.free(),
        };
        return choose(p, choice, offers);
    }
    if let Some(room) = c.limits.files_room
        && !c.fits_room(bytes)
    {
        let choice = Choice::TooBigForRoute {
            name: c.name(),
            bytes,
            room,
        };
        return choose(p, choice, vec![remove()]);
    }
    if let Some(t) = original {
        p.offers.push(Offer {
            id: OfferId::Original,
            label: offer::original(t),
            send: c.send(FileForm::Native, None, None),
        });
    }
    p
}

/// The PDF itself, or why it cannot go so: too many pages, too big for the route, too
/// long for the room.
fn pdf_native(c: &Ctx<'_>, d: &Pdf) -> FilePlan {
    let limits = c.limits;
    let tokens = native_tokens(c, d);
    let bytes = c.file.bytes;
    let p = c.base(SentAs::Native, tokens, bytes);
    let text_tokens = c.tok(d.text_all).saturating_add(c.label);
    let as_text = |label: String| Offer {
        id: OfferId::Text,
        label,
        send: c.send(FileForm::Text, None, None),
    };
    let head = || {
        let k = text_pages_that_fit(c, d);
        (k >= 1 && k < d.pages).then(|| Offer {
            id: OfferId::Pages,
            label: offer::pages([1, k]),
            send: c.send(FileForm::Text, pages_part([1, k]), None),
        })
    };
    let images = || pages_as_images_offer(c, d);
    if d.pages > limits.pdf_max_pages {
        let mut offers: Vec<Offer> = Vec::new();
        if d.scan {
            offers.extend(images());
        } else if text_tokens <= c.free() {
            offers.push(as_text(offer::as_text(text_tokens)));
        } else {
            offers.extend(head());
        }
        offers.push(remove());
        let choice = Choice::TooManyPages {
            name: c.name(),
            pages: d.pages,
            max: limits.pdf_max_pages,
            route: limits.route,
        };
        return choose(p, choice, offers);
    }
    if let Some(room) = limits.files_room
        && !c.fits_room(bytes)
    {
        let mut offers: Vec<Offer> = Vec::new();
        if d.scan {
            offers.extend(images());
        } else {
            let text_bytes = d.text_all;
            if c.fits_room(text_bytes) && text_tokens <= c.free() {
                offers.push(as_text(offer::as_text_bytes(text_bytes)));
            }
        }
        offers.push(remove());
        let choice = Choice::TooBigForRoute {
            name: c.name(),
            bytes,
            room,
        };
        return choose(p, choice, offers);
    }
    if bytes > limits.pdf_max_bytes && !d.scan {
        // Over what the provider reads at once: its text goes instead.
        return pdf_text(c, d, None, Some(words::AUTO_TEXT_NOTE.into()), None);
    }
    if tokens > c.free() {
        let mut offers: Vec<Offer> = Vec::new();
        if d.scan {
            offers.extend(images());
        } else {
            offers.extend(head());
            if text_tokens <= c.free() {
                offers.push(as_text(offer::as_text(text_tokens)));
            }
        }
        offers.push(remove());
        let choice = Choice::TooLong {
            name: c.name(),
            tokens,
            room: c.free(),
        };
        return choose(p, choice, offers);
    }
    p
}

/// A scan (no text layer): itself where the route reads PDFs and it fits; else its pages
/// as images, by choice, where the model sees and LOW can draw them; else nothing.
fn pdf_scan(c: &Ctx<'_>, d: &Pdf, part: Option<[u32; 2]>) -> FilePlan {
    let limits = c.limits;
    if limits.pdf && part.is_none() {
        // Too big or too long as it is, its choice offers the pages as images.
        return pdf_native(c, d);
    }
    if !limits.vision {
        let p = c.base(SentAs::None, 0, 0);
        let choice = Choice::ScanNoVision {
            name: c.name(),
            model: c.model(),
        };
        return choose(p, choice, vec![other_model(), remove()]);
    }
    if !RENDERER {
        let p = c.base(SentAs::None, 0, 0);
        return choose(
            p,
            Choice::NoRenderer { name: c.name() },
            vec![other_model(), remove()],
        );
    }
    let p = pdf_images(c, d, part, None);
    if p.level != Level::Info {
        return p;
    }
    let offers = pages_as_images_offer(c, d)
        .into_iter()
        .chain([remove()])
        .collect();
    choose(p, Choice::ScanAsPages { name: c.name() }, offers)
}

/// A page drawn within the route's edge, as sent, and its tokens and bytes.
fn page_image(c: &Ctx<'_>) -> (u32, u32, u32, u64) {
    let edge = c.limits.image_edge.max(1);
    let pw = u32::try_from(u64::from(edge) * PAGE_ASPECT.0 / PAGE_ASPECT.1).unwrap_or(edge);
    let (sw, sh) = fit(pw.max(1), edge, edge, &c.limits.image_tokens);
    let tokens = image_tokens(sw, sh, &c.limits.image_tokens);
    let bytes = jpeg_bytes(u64::from(sw) * u64::from(sh) / 2).min(c.limits.image_max_bytes);
    (sw, sh, tokens, bytes)
}

/// The most pages from page 1 that can go as images: the route's image count, the room
/// left and its byte room.
fn image_pages_that_fit(c: &Ctx<'_>, d: &Pdf) -> u32 {
    let (_, _, per, bytes) = page_image(c);
    let max = d.pages.min(c.limits.max_images.max(1));
    (1..=max)
        .rev()
        .find(|&k| {
            per.saturating_mul(k).saturating_add(c.label) <= c.free()
                && c.fits_room(bytes * u64::from(k))
        })
        .unwrap_or(0)
}

fn pages_as_images_offer(c: &Ctx<'_>, d: &Pdf) -> Option<Offer> {
    if !c.limits.vision || !RENDERER {
        return None;
    }
    let k = image_pages_that_fit(c, d);
    (k >= 1).then(|| Offer {
        id: OfferId::Pages,
        label: offer::pages_as_images([1, k]),
        send: c.send(FileForm::Pages, pages_part([1, k]), None),
    })
}

fn pdf_images(c: &Ctx<'_>, d: &Pdf, part: Option<[u32; 2]>, note: Option<String>) -> FilePlan {
    let limits = c.limits;
    if !limits.vision {
        let p = c.base(SentAs::None, 0, 0);
        return choose(
            p,
            Choice::NoVision { model: c.model() },
            vec![other_model(), remove()],
        );
    }
    if !RENDERER {
        let p = c.base(SentAs::None, 0, 0);
        return choose(
            p,
            Choice::NoRenderer { name: c.name() },
            vec![other_model(), remove()],
        );
    }
    let max = limits.max_images.max(1);
    let [a, b] = part.unwrap_or([1, d.pages.min(max)]);
    // At most the route's image count.
    let b = b.min(a.saturating_add(max - 1));
    let n = b - a + 1;
    let (sw, sh, per, page_bytes) = page_image(c);
    // Each page is `Page 3:` and its image.
    let tokens = per
        .saturating_mul(n)
        .saturating_add(c.label)
        .saturating_add(4 * n);
    let bytes = page_bytes * u64::from(n);
    let mut p = c.base(SentAs::Pages, tokens, bytes);
    p.part = pages_part([a, b]);
    p.width = Some(sw);
    p.height = Some(sh);
    p.note = note;
    let fewer = || {
        let k = image_pages_that_fit(c, d);
        (k >= 1 && k < n).then(|| Offer {
            id: OfferId::Pages,
            label: offer::pages_as_images([1, k]),
            send: c.send(FileForm::Pages, pages_part([1, k]), None),
        })
    };
    if tokens > c.free() {
        let choice = Choice::TooLong {
            name: c.name(),
            tokens,
            room: c.free(),
        };
        let offers = fewer().into_iter().chain([remove()]).collect();
        return choose(p, choice, offers);
    }
    if let Some(room) = limits.files_room
        && !c.fits_room(bytes)
    {
        let choice = Choice::TooBigForRoute {
            name: c.name(),
            bytes,
            room,
        };
        let offers = fewer().into_iter().chain([remove()]).collect();
        return choose(p, choice, offers);
    }
    p
}

// ---------------------------------------------------------------------------------------
// Text, sheets, Word documents and slides: always text

fn text(c: &Ctx<'_>) -> FilePlan {
    let (file, f) = (c.file, &c.file.facts);
    let text_all = f.text_bytes.unwrap_or(file.bytes);
    let mut part = None;
    let mut bytes = text_all;
    let lines = f.lines.unwrap_or(0);
    let part_of = |p: [u32; 2], of: u32| {
        let [a, b] = clamp(p, of);
        (
            [a, b],
            text_all * u64::from(b - a + 1) / u64::from(of.max(1)),
        )
    };
    if let Some(FilePart { lines: Some(l), .. }) = file.part
        && lines > 0
    {
        let (l, b) = part_of(l, lines);
        part = lines_part(l);
        bytes = b;
    } else if let Some(FilePart {
        pages: Some(pg), ..
    }) = file.part
        && file.kind == FileKind::Slides
        && let Some(n) = f.pages.filter(|n| *n > 0)
    {
        let (pg, b) = part_of(pg, n);
        part = pages_part(pg);
        bytes = b;
    }
    let tokens = c.tok(bytes).saturating_add(c.label);
    let mut p = c.base(SentAs::Text, tokens, bytes);
    p.part = part;

    // The most lines that fit, by tokens and by the route's bytes.
    let lines_that_fit = || {
        if lines == 0 || text_all == 0 {
            return 0;
        }
        let by_tokens = u64::from(c.free().saturating_sub(c.label)) * u64::from(lines)
            / u64::from(c.tok(text_all).max(1));
        let by_bytes = c.limits.files_room.map_or(u64::MAX, |r| {
            r.saturating_sub(c.room.files_bytes) * u64::from(lines) / text_all
        });
        round_down(
            u32::try_from(by_tokens.min(by_bytes))
                .unwrap_or(u32::MAX)
                .min(lines),
        )
    };
    let head_tail = || {
        let n = lines_that_fit();
        if file.kind != FileKind::Text || n == 0 || n >= lines {
            return Vec::new();
        }
        vec![
            Offer {
                id: OfferId::Tail,
                label: offer::tail(n),
                send: c.send(FileForm::Text, lines_part([lines - n + 1, lines]), None),
            },
            Offer {
                id: OfferId::Head,
                label: offer::head(n),
                send: c.send(FileForm::Text, lines_part([1, n]), None),
            },
        ]
    };
    if tokens > c.free() {
        let choice = Choice::TooLong {
            name: c.name(),
            tokens,
            room: c.free(),
        };
        let offers = head_tail().into_iter().chain([remove()]).collect();
        return choose(p, choice, offers);
    }
    if let Some(room) = c.limits.files_room
        && !c.fits_room(bytes)
    {
        let choice = Choice::TooBigForRoute {
            name: c.name(),
            bytes,
            room,
        };
        let offers = head_tail().into_iter().chain([remove()]).collect();
        return choose(p, choice, offers);
    }
    p
}

// ---------------------------------------------------------------------------------------
// The total, and the label

/// See [`crate::total`].
pub fn total(plans: &[FilePlan], room: &Room) -> FileTotal {
    let files = u32::try_from(plans.len()).unwrap_or(u32::MAX);
    let tokens = plans
        .iter()
        .fold(0u32, |sum, p| sum.saturating_add(p.tokens));
    let bytes = plans.iter().map(|p| p.bytes).sum::<u64>();
    let secs = room
        .read_tps
        .filter(|t| *t > 0.0)
        .map(|t| tokens as f32 / t);
    let cost_usd = room
        .input_usd_per_mtok
        .map(|usd| f64::from(tokens) * usd / 1_000_000.0);
    let carried = room.files_bytes.saturating_add(bytes);
    let line = words::total_line(
        files,
        tokens,
        cost_usd,
        secs,
        room.files_room.map(|r| (carried, r)),
    );
    let fits = tokens <= room.free_tokens && room.files_room.is_none_or(|r| carried <= r);
    FileTotal {
        files,
        tokens,
        bytes,
        secs,
        cost_usd,
        line,
        fits,
    }
}

/// `a to b`, or one number.
fn spoken_span([a, b]: [u32; 2]) -> String {
    if a == b {
        format::count(a)
    } else {
        format!("{} to {}", format::count(a), format::count(b))
    }
}

fn plural(n: u32, one: &str, many: &str) -> String {
    format!("{} {}", format::count(n), if n == 1 { one } else { many })
}

/// See [`crate::label`].
pub fn label(turn: u32, file: &FileBlock, sent: &Sent) -> String {
    let f = &file.facts;
    let pages = f.pages.unwrap_or(0);
    let of = |n: u32| {
        if n > 0 {
            format!(" of {}", format::count(n))
        } else {
            String::new()
        }
    };
    let desc = match (file.kind, sent) {
        (kind, Sent::LeftOut(why)) => match why {
            LeftOut::Removed | LeftOut::Missing => "removed".into(),
            LeftOut::Unread { .. } => words::left_out_words(kind, why),
        },
        (FileKind::Image, Sent::Native { width, height }) => {
            match (width.or(f.width), height.or(f.height)) {
                (Some(w), Some(h)) => format!("image, {w} × {h}"),
                _ => "image".into(),
            }
        }
        (FileKind::Image, _) => "image".into(),
        (FileKind::Pdf, Sent::Native { .. }) => format!("PDF, {}", plural(pages, "page", "pages")),
        (FileKind::Pdf, Sent::Pages { pages: p }) => {
            let what = if p[0] == p[1] { "page" } else { "pages" };
            format!("PDF, {what} {}{}, as images", spoken_span(*p), of(pages))
        }
        (FileKind::Pdf, Sent::Text { part }) => {
            let extent = match part.and_then(|p| p.pages) {
                Some(p) => {
                    let what = if p[0] == p[1] { "page" } else { "pages" };
                    format!("{what} {}{}", spoken_span(p), of(pages))
                }
                None => plural(pages, "page", "pages"),
            };
            format!("PDF, {extent}, as text: pictures are left out")
        }
        (FileKind::Text, s) => {
            let word = words::kind_word(file.kind, &file.media_type);
            let lines = f.lines.unwrap_or(0);
            match s {
                Sent::Text {
                    part: Some(FilePart { lines: Some(l), .. }),
                } => format!("{word}, lines {}{}", spoken_span(*l), of(lines)),
                _ => format!("{word}, {}", plural(lines, "line", "lines")),
            }
        }
        (FileKind::Sheet, _) => {
            let sheets = plural(f.sheets.unwrap_or(1), "sheet", "sheets");
            if f.rows.is_some_and(|r| r > 1000) {
                format!("spreadsheet, {sheets}, as text: the first 1,000 rows of each")
            } else {
                format!("spreadsheet, {sheets}, as text")
            }
        }
        (FileKind::Doc, _) => "Word document, as text: pictures are left out".into(),
        (FileKind::Slides, s) => match s {
            Sent::Text {
                part: Some(FilePart { pages: Some(p), .. }),
            } => {
                let what = if p[0] == p[1] { "slide" } else { "slides" };
                format!("{what} {}{}, as text", spoken_span(*p), of(pages))
            }
            _ => format!("{}, as text", plural(pages, "slide", "slides")),
        },
    };
    format!("[#{turn}.f{}] {} ({desc})", file.n, file.name)
}
