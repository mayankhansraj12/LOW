//! What a file is, from its first 64 KiB and its name (plan 3.1).
//!
//! Content decides. The name breaks ties among text kinds, names an Office file whose
//! marker lies past the head, and names a mismatch that matters (`invoice.pdf` that is a
//! ZIP). Only fixed headers are read here: no decoder runs in the host.

use crate::{FileKind, Sniffed, Unreadable, text};
use low_types::{IMAGE_MAX_PIXELS, IMAGE_MAX_SIDE, Looks, OldOffice};

pub(crate) const PNG: &str = "image/png";
pub(crate) const JPEG: &str = "image/jpeg";
pub(crate) const GIF: &str = "image/gif";
pub(crate) const WEBP: &str = "image/webp";
pub(crate) const BMP: &str = "image/bmp";
pub(crate) const HEIC: &str = "image/heic";
pub(crate) const PDF: &str = "application/pdf";
pub(crate) const DOCX: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document";
pub(crate) const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
pub(crate) const XLSM: &str = "application/vnd.ms-excel.sheet.macroEnabled.12";
pub(crate) const XLS: &str = "application/vnd.ms-excel";
pub(crate) const ODS: &str = "application/vnd.oasis.opendocument.spreadsheet";
pub(crate) const PPTX: &str =
    "application/vnd.openxmlformats-officedocument.presentationml.presentation";

/// What the content looks like before the name is weighed.
enum Found {
    Kind(FileKind, &'static str),
    Refused(Unreadable, Looks),
}

/// See [`crate::sniff`].
pub fn sniff(head: &[u8], name: &str) -> Result<Sniffed, Unreadable> {
    let head = &head[..head.len().min(crate::SNIFF_BYTES)];
    let ext = extension(name);
    let found = by_content(head, &ext);
    let claimed = claimed_kind(&ext);
    match found {
        Found::Kind(kind, media_type) => {
            if let Some(claimed) = claimed
                && !same_family(claimed, kind)
            {
                return Err(Unreadable::Mismatch {
                    claimed,
                    looks: looks_of(kind),
                });
            }
            if kind == FileKind::Image
                && let Some((width, height)) = image_size(head)
                && too_many_pixels(width, height)
            {
                return Err(Unreadable::TooManyPixels { width, height });
            }
            let media_type = if kind == FileKind::Text {
                text_media_type(head, &ext)
            } else {
                media_type
            };
            Ok(Sniffed {
                kind,
                media_type: media_type.to_string(),
            })
        }
        Found::Refused(why, looks) => match claimed {
            // `invoice.pdf` that is a ZIP: say what it is not. A refusal that is about the
            // file itself (encrypted, an old format of the same family) keeps its words.
            Some(claimed)
                if !matches!(
                    why,
                    Unreadable::Encrypted | Unreadable::OldOffice { .. } | Unreadable::Heic
                ) =>
            {
                Err(Unreadable::Mismatch { claimed, looks })
            }
            _ => Err(why),
        },
    }
}

fn too_many_pixels(w: u32, h: u32) -> bool {
    w > IMAGE_MAX_SIDE || h > IMAGE_MAX_SIDE || u64::from(w) * u64::from(h) > IMAGE_MAX_PIXELS
}

/// The extension, lowercased, without the dot.
pub(crate) fn extension(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// The kind a name claims, where a different content would matter.
fn claimed_kind(ext: &str) -> Option<FileKind> {
    Some(match ext {
        "pdf" => FileKind::Pdf,
        "png" | "jpg" | "jpeg" | "jpe" | "gif" | "webp" | "bmp" | "heic" | "heif" => {
            FileKind::Image
        }
        "docx" => FileKind::Doc,
        "xlsx" | "xlsm" | "xls" | "ods" => FileKind::Sheet,
        "pptx" => FileKind::Slides,
        _ => return None,
    })
}

fn office(kind: FileKind) -> bool {
    matches!(kind, FileKind::Doc | FileKind::Sheet | FileKind::Slides)
}

/// A `.docx` that is really a workbook is still an Office file: content decides.
fn same_family(claimed: FileKind, found: FileKind) -> bool {
    claimed == found || (office(claimed) && office(found))
}

fn looks_of(kind: FileKind) -> Looks {
    match kind {
        FileKind::Image => Looks::Image,
        FileKind::Pdf => Looks::Pdf,
        FileKind::Text => Looks::Text,
        FileKind::Sheet | FileKind::Doc | FileKind::Slides => Looks::Office,
    }
}

fn find(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

/// `s` as UTF-16LE, as names are in an OLE directory.
fn utf16le(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn by_content(h: &[u8], ext: &str) -> Found {
    use FileKind as K;
    let starts = |sig: &[u8]| h.starts_with(sig);
    let at = |off: usize, sig: &[u8]| h.get(off..off + sig.len()) == Some(sig);

    // Images.
    if starts(b"\x89PNG\r\n\x1a\n") {
        return Found::Kind(K::Image, PNG);
    }
    if starts(&[0xff, 0xd8, 0xff]) {
        return Found::Kind(K::Image, JPEG);
    }
    if starts(b"GIF87a") || starts(b"GIF89a") {
        return Found::Kind(K::Image, GIF);
    }
    if starts(b"RIFF") && at(8, b"WEBP") {
        return Found::Kind(K::Image, WEBP);
    }
    if is_bmp(h) {
        return Found::Kind(K::Image, BMP);
    }
    if at(4, b"ftyp") {
        return ftyp(h);
    }
    // PDF: `%PDF-` in the first 1,024 bytes.
    if find(&h[..h.len().min(1024)], b"%PDF-") {
        return Found::Kind(K::Pdf, PDF);
    }
    // Containers.
    if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") {
        return zip(h, ext);
    }
    if starts(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
        return ole(h, ext);
    }
    // Text: no NUL in the head and a text encoding (UTF-16 with a mark has NULs). Before
    // the signatures below, some of which are ASCII ("MZ", "BZh"): a real file of those
    // kinds has control bytes and is never text.
    if text::looks_like_text(h) {
        return Found::Kind(K::Text, "text/plain");
    }
    // What is refused by its signature.
    if let Some(found) = refused_signature(h) {
        return found;
    }
    Found::Refused(Unreadable::Unknown, Looks::Unknown)
}

fn is_bmp(h: &[u8]) -> bool {
    if !h.starts_with(b"BM") || h.len() < 26 {
        return false;
    }
    let u32le = |o: usize| u32::from_le_bytes([h[o], h[o + 1], h[o + 2], h[o + 3]]);
    // Reserved bytes are zero; the info header has one of the known sizes.
    u32le(6) == 0 && matches!(u32le(14), 12 | 16 | 40 | 52 | 56 | 64 | 108 | 124)
}

/// An ISO base media file: HEIC is an image; MP4, MOV, M4A and 3GP are audio or video.
fn ftyp(h: &[u8]) -> Found {
    let brand = h.get(8..12).unwrap_or_default();
    // The compatible brands follow the major brand and the version.
    let compat_end = h
        .len()
        .min(u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as usize);
    let compat = h.get(16..compat_end.max(16)).unwrap_or_default();
    let heic = [
        b"heic", b"heix", b"mif1", b"msf1", b"heim", b"heis", b"hevc", b"hevx",
    ];
    if heic.iter().any(|b| brand == *b) {
        return if cfg!(target_os = "macos") {
            Found::Kind(FileKind::Image, HEIC)
        } else {
            Found::Refused(Unreadable::Heic, Looks::Image)
        };
    }
    if brand == b"avif" || brand == b"avis" || compat.chunks(4).any(|c| c == b"avif") {
        return Found::Refused(Unreadable::Unknown, Looks::Image);
    }
    let audio = [b"M4A ", b"M4B ", b"M4P ", b"F4A ", b"F4B "];
    if audio.iter().any(|b| brand == *b) {
        return Found::Refused(Unreadable::AudioVideo { video: false }, Looks::Audio);
    }
    Found::Refused(Unreadable::AudioVideo { video: true }, Looks::Video)
}

fn zip(h: &[u8], ext: &str) -> Found {
    use FileKind as K;
    if find(h, b"word/document.xml") {
        return Found::Kind(K::Doc, DOCX);
    }
    if find(h, b"xl/workbook.xml") || find(h, b"xl/workbook.bin") {
        return Found::Kind(K::Sheet, if ext == "xlsm" { XLSM } else { XLSX });
    }
    if find(h, b"ppt/presentation.xml") {
        return Found::Kind(K::Slides, PPTX);
    }
    // OpenDocument: an uncompressed `mimetype` entry first.
    if h.get(30..38) == Some(b"mimetype") {
        let rest = h.get(38..h.len().min(38 + 80)).unwrap_or_default();
        if rest.starts_with(ODS.as_bytes()) {
            return Found::Kind(K::Sheet, ODS);
        }
        // Text documents, presentations, EPUB: not kinds LOW reads.
        return Found::Refused(Unreadable::Unknown, Looks::Unknown);
    }
    // The marker can lie past the head when earlier entries are large: the name decides,
    // and the reader checks.
    match ext {
        "docx" if find(h, b"word/") => return Found::Kind(K::Doc, DOCX),
        "xlsx" | "xlsm" if find(h, b"xl/") => {
            return Found::Kind(K::Sheet, if ext == "xlsm" { XLSM } else { XLSX });
        }
        "pptx" if find(h, b"ppt/") => return Found::Kind(K::Slides, PPTX),
        "docx" | "xlsx" | "xlsm" | "pptx" if find(h, b"[Content_Types].xml") => {
            return match ext {
                "docx" => Found::Kind(K::Doc, DOCX),
                "pptx" => Found::Kind(K::Slides, PPTX),
                "xlsm" => Found::Kind(K::Sheet, XLSM),
                _ => Found::Kind(K::Sheet, XLSX),
            };
        }
        // Pages, Numbers, Keynote.
        "pages" | "numbers" | "key" => return Found::Refused(Unreadable::Unknown, Looks::Zip),
        _ => {}
    }
    Found::Refused(Unreadable::Archive, Looks::Zip)
}

/// An OLE compound file: an old Office format, or an encrypted new one.
fn ole(h: &[u8], ext: &str) -> Found {
    if find(h, &utf16le("EncryptedPackage")) {
        return Found::Refused(Unreadable::Encrypted, Looks::Office);
    }
    let word = Found::Refused(
        Unreadable::OldOffice {
            format: OldOffice::Word,
        },
        Looks::Office,
    );
    let powerpoint = Found::Refused(
        Unreadable::OldOffice {
            format: OldOffice::PowerPoint,
        },
        Looks::Office,
    );
    let xls = Found::Kind(FileKind::Sheet, XLS);
    if find(h, &utf16le("Workbook")) || find(h, &utf16le("Book\0")) {
        return xls;
    }
    if find(h, &utf16le("WordDocument")) {
        return word;
    }
    if find(h, &utf16le("PowerPoint Document")) {
        return powerpoint;
    }
    match ext {
        "xls" | "xlt" => xls,
        "doc" | "dot" => word,
        "ppt" | "pps" | "pot" => powerpoint,
        _ => Found::Refused(Unreadable::Unknown, Looks::Office),
    }
}

/// Audio, video, archives, programs and images LOW does not read, by their signatures.
fn refused_signature(h: &[u8]) -> Option<Found> {
    let starts = |sig: &[u8]| h.starts_with(sig);
    let at = |off: usize, sig: &[u8]| h.get(off..off + sig.len()) == Some(sig);
    let av = |video: bool| {
        Some(Found::Refused(
            Unreadable::AudioVideo { video },
            if video { Looks::Video } else { Looks::Audio },
        ))
    };
    let archive = Some(Found::Refused(Unreadable::Archive, Looks::Archive));
    let program = Some(Found::Refused(Unreadable::Unknown, Looks::Program));
    let unknown = Some(Found::Refused(Unreadable::Unknown, Looks::Unknown));

    // Audio.
    if starts(b"ID3")
        || starts(b"fLaC")
        || starts(b"MThd")
        || (starts(b"RIFF") && at(8, b"WAVE"))
        || (starts(b"FORM") && (at(8, b"AIFF") || at(8, b"AIFC")))
        || starts(b"#!AMR")
        || (h.len() >= 2 && h[0] == 0xff && (h[1] & 0xf6) == 0xf0)
        || (h.len() >= 2 && h[0] == 0xff && (h[1] & 0xe0) == 0xe0 && (h[1] & 0x06) != 0)
    {
        return av(false);
    }
    if starts(b"OggS") {
        let video = find(&h[..h.len().min(256)], b"theora") || find(h, b"\x80theora");
        return av(video);
    }
    // Video.
    if starts(&[0x1a, 0x45, 0xdf, 0xa3])
        || (starts(b"RIFF") && at(8, b"AVI "))
        || starts(b"FLV\x01")
        || starts(&[0x00, 0x00, 0x01, 0xba])
        || starts(&[0x00, 0x00, 0x01, 0xb3])
        || starts(&[0x30, 0x26, 0xb2, 0x75, 0x8e, 0x66, 0xcf, 0x11])
        || (h.len() > 188 && h[0] == 0x47 && h[188] == 0x47)
    {
        return av(true);
    }
    // Archives.
    if starts(&[0x1f, 0x8b])
        || starts(b"7z\xbc\xaf\x27\x1c")
        || starts(b"Rar!\x1a\x07")
        || starts(b"BZh")
        || starts(&[0xfd, b'7', b'z', b'X', b'Z', 0x00])
        || starts(&[0x28, 0xb5, 0x2f, 0xfd])
        || at(257, b"ustar")
        || starts(b"xar!")
        || starts(b"!<arch>\n")
    {
        return archive;
    }
    // Programs: Mach-O (thin and fat), PE, ELF, WebAssembly.
    if starts(&[0xfe, 0xed, 0xfa, 0xce])
        || starts(&[0xfe, 0xed, 0xfa, 0xcf])
        || starts(&[0xce, 0xfa, 0xed, 0xfe])
        || starts(&[0xcf, 0xfa, 0xed, 0xfe])
        || starts(&[0xca, 0xfe, 0xba, 0xbe])
        || starts(b"MZ")
        || starts(b"\x7fELF")
        || starts(b"\0asm")
    {
        return program;
    }
    // Images LOW does not read: TIFF (and the RAW formats built on it), PSD, ICO, JPEG XL.
    if starts(b"II*\0")
        || starts(b"MM\0*")
        || starts(b"8BPS")
        || starts(&[0x00, 0x00, 0x01, 0x00])
        || starts(&[0xff, 0x0a])
        || starts(b"\0\0\0\x0cJXL ")
    {
        return Some(Found::Refused(Unreadable::Unknown, Looks::Image));
    }
    if starts(b"SQLite format 3\0") {
        return unknown;
    }
    None
}

/// The media type of a text file: by its extension, and SVG by its content too.
fn text_media_type(h: &[u8], ext: &str) -> &'static str {
    let start: Vec<u8> = h
        .iter()
        .copied()
        .skip_while(|b| b.is_ascii_whitespace() || *b == 0xef || *b == 0xbb || *b == 0xbf)
        .take(512)
        .collect();
    if ext == "svg"
        || start.starts_with(b"<svg")
        || (start.starts_with(b"<?xml") && find(&start, b"<svg"))
    {
        return "image/svg+xml";
    }
    match ext {
        "md" | "markdown" | "mdown" | "mkd" | "mdx" => "text/markdown",
        "csv" => "text/csv",
        "tsv" | "tab" => "text/tab-separated-values",
        "json" | "jsonl" | "ndjson" | "geojson" => "application/json",
        "html" | "htm" | "xhtml" => "text/html",
        e if CODE.contains(&e) => "text/x-code",
        _ => "text/plain",
    }
}

/// Extensions of source code and configuration: the tile says "Code".
const CODE: &[&str] = &[
    "rs", "py", "pyi", "js", "mjs", "cjs", "ts", "mts", "cts", "tsx", "jsx", "go", "c", "h", "cc",
    "cpp", "cxx", "hpp", "hh", "hxx", "m", "mm", "java", "kt", "kts", "swift", "rb", "php", "cs",
    "fs", "vb", "sh", "bash", "zsh", "fish", "ps1", "bat", "cmd", "sql", "lua", "pl", "pm", "r",
    "scala", "dart", "ex", "exs", "erl", "hrl", "hs", "ml", "mli", "clj", "cljs", "elm", "vue",
    "svelte", "css", "scss", "sass", "less", "toml", "yaml", "yml", "xml", "ini", "cfg", "conf",
    "gradle", "cmake", "mk", "zig", "nim", "jl", "groovy", "tf", "proto", "graphql", "gql", "asm",
    "s", "v", "sv", "vhd", "glsl", "wgsl", "hlsl", "metal", "nix", "lock",
];

// ---------------------------------------------------------------------------------------
// Image sizes from fixed headers

/// An image's width and height from its header, when the head holds it: PNG, GIF, BMP,
/// WebP and JPEG (its first frame header). Nothing is decoded.
pub fn image_size(h: &[u8]) -> Option<(u32, u32)> {
    let be32 = |o: usize| Some(u32::from_be_bytes(h.get(o..o + 4)?.try_into().ok()?));
    let le16 = |o: usize| {
        Some(u32::from(u16::from_le_bytes(
            h.get(o..o + 2)?.try_into().ok()?,
        )))
    };
    let le32 = |o: usize| Some(u32::from_le_bytes(h.get(o..o + 4)?.try_into().ok()?));
    let le24 = |o: usize| {
        let b = h.get(o..o + 3)?;
        Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
    };
    if h.starts_with(b"\x89PNG\r\n\x1a\n") && h.get(12..16) == Some(b"IHDR") {
        return Some((be32(16)?, be32(20)?));
    }
    if h.starts_with(b"GIF8") {
        return Some((le16(6)?, le16(8)?));
    }
    if is_bmp(h) {
        if le32(14)? == 12 {
            return Some((le16(18)?, le16(20)?));
        }
        let w = le32(18)? as i32;
        let hgt = le32(22)? as i32;
        return Some((w.unsigned_abs(), hgt.unsigned_abs()));
    }
    if h.starts_with(b"RIFF") && h.get(8..12) == Some(b"WEBP") {
        return match h.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            b"VP8L" => {
                let b = le32(21)?;
                Some(((b & 0x3fff) + 1, ((b >> 14) & 0x3fff) + 1))
            }
            b"VP8 " => Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff)),
            _ => None,
        };
    }
    if h.starts_with(&[0xff, 0xd8]) {
        return jpeg_size(h);
    }
    None
}

/// The size in a JPEG's first frame header (SOF0 to SOF15, not DHT, JPG or DAC).
fn jpeg_size(h: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 4 <= h.len() {
        if h[i] != 0xff {
            return None;
        }
        let marker = h[i + 1];
        if marker == 0xff {
            i += 1;
            continue;
        }
        if marker == 0xd8 || marker == 0x01 || (0xd0..=0xd7).contains(&marker) {
            i += 2;
            continue;
        }
        let len = usize::from(u16::from_be_bytes([h[i + 2], h[i + 3]]));
        if len < 2 {
            return None;
        }
        if (0xc0..=0xcf).contains(&marker) && !matches!(marker, 0xc4 | 0xc8 | 0xcc) {
            let s = h.get(i + 5..i + 9)?;
            let height = u32::from(u16::from_be_bytes([s[0], s[1]]));
            let width = u32::from(u16::from_be_bytes([s[2], s[3]]));
            return Some((width, height));
        }
        if marker == 0xda {
            return None;
        }
        i += 2 + len;
    }
    None
}
