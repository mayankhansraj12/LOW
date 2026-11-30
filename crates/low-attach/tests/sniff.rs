//! Sniffing: each fixture's kind, and the refusal sentences of plan 7.9 word for word.

mod common;

use common::*;
use low_attach::{FileKind, Sniffed, Unreadable, image_size, sniff, text};
use low_types::{Looks, OldOffice};
use low_view::attach::refused;

fn kind(bytes: &[u8], name: &str) -> Sniffed {
    sniff(&bytes[..bytes.len().min(low_attach::SNIFF_BYTES)], name)
        .unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn why(bytes: &[u8], name: &str) -> Unreadable {
    sniff(bytes, name).expect_err(name)
}

#[test]
fn each_fixture_is_the_kind_it_is() {
    let cases: Vec<(&str, Vec<u8>, FileKind, &str)> = vec![
        ("a.png", png(8, 8), FileKind::Image, "image/png"),
        (
            "a.jpg",
            jpeg_sideways_with_gps(),
            FileKind::Image,
            "image/jpeg",
        ),
        ("a.gif", gif_two_frames(), FileKind::Image, "image/gif"),
        ("a.webp", webp(8, 8), FileKind::Image, "image/webp"),
        ("a.bmp", bmp(8, 8), FileKind::Image, "image/bmp"),
        ("a.pdf", pdf_one_page(), FileKind::Pdf, "application/pdf"),
        ("scan.pdf", pdf_scan(), FileKind::Pdf, "application/pdf"),
        (
            "a.docx",
            docx(),
            FileKind::Doc,
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        (
            "a.xlsx",
            xlsx(),
            FileKind::Sheet,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
        (
            "a.pptx",
            pptx(),
            FileKind::Slides,
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        ("notes.md", utf8_text(), FileKind::Text, "text/markdown"),
        ("notes.txt", utf16le_text(), FileKind::Text, "text/plain"),
        ("notes.txt", utf16be_text(), FileKind::Text, "text/plain"),
        (
            "notes.txt",
            windows_1252_text(),
            FileKind::Text,
            "text/plain",
        ),
        (
            "data.csv",
            b"a,b\n1,2\n".to_vec(),
            FileKind::Text,
            "text/csv",
        ),
        (
            "data.tsv",
            b"a\tb\n".to_vec(),
            FileKind::Text,
            "text/tab-separated-values",
        ),
        (
            "data.json",
            b"{\"a\":1}".to_vec(),
            FileKind::Text,
            "application/json",
        ),
        (
            "page.html",
            b"<p>hi</p>".to_vec(),
            FileKind::Text,
            "text/html",
        ),
        (
            "main.rs",
            b"fn main() {}\n".to_vec(),
            FileKind::Text,
            "text/x-code",
        ),
        (
            "logo.svg",
            b"<svg xmlns='x'/>".to_vec(),
            FileKind::Text,
            "image/svg+xml",
        ),
        (
            "logo.txt",
            b"<?xml version='1.0'?><svg/>".to_vec(),
            FileKind::Text,
            "image/svg+xml",
        ),
        // The name only breaks ties: a PNG named `.txt` is an image.
        ("shot.txt", png(4, 4), FileKind::Image, "image/png"),
        // An image named as another image is still an image.
        (
            "photo.png",
            jpeg_sideways_with_gps(),
            FileKind::Image,
            "image/jpeg",
        ),
        // A workbook named `.docx` is still an Office file: content decides.
        (
            "book.docx",
            xlsx(),
            FileKind::Sheet,
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        ),
    ];
    for (name, bytes, want, media) in cases {
        let got = kind(&bytes, name);
        assert_eq!(got.kind, want, "{name}");
        assert_eq!(got.media_type, media, "{name}");
    }
}

#[test]
fn what_is_refused_and_why() {
    assert_eq!(why(&random_bytes(), "noise.bin"), Unreadable::Unknown);
    assert_eq!(why(&mach_o(), "tool"), Unreadable::Unknown);
    assert_eq!(
        why(&mp4(), "clip.mp4"),
        Unreadable::AudioVideo { video: true }
    );
    assert_eq!(
        why(b"ID3\x04\0\0\0\0\0\0", "song.mp3"),
        Unreadable::AudioVideo { video: false }
    );
    assert_eq!(why(&plain_zip(), "archive.zip"), Unreadable::Archive);
    assert_eq!(
        why(&[0x1f, 0x8b, 8, 0, 0, 0], "a.tar.gz"),
        Unreadable::Archive
    );
    assert_eq!(why(&plain_zip(), "notes.pages"), Unreadable::Unknown);
    assert_eq!(
        why(&old_doc(), "old.doc"),
        Unreadable::OldOffice {
            format: OldOffice::Word
        }
    );
    assert_eq!(
        why(&plain_zip(), "invoice.pdf"),
        Unreadable::Mismatch {
            claimed: FileKind::Pdf,
            looks: Looks::Zip
        }
    );
    assert_eq!(
        why(b"just some words\n", "report.pdf"),
        Unreadable::Mismatch {
            claimed: FileKind::Pdf,
            looks: Looks::Text
        }
    );
    assert_eq!(
        why(&png_header(12_000, 9_000), "poster.png"),
        Unreadable::TooManyPixels {
            width: 12_000,
            height: 9_000
        }
    );
    assert_eq!(
        why(&png_header(40_000, 40_000), "huge.png"),
        Unreadable::TooManyPixels {
            width: 40_000,
            height: 40_000
        }
    );
    assert_eq!(why(b"II*\0\x08\0\0\0", "scan.tif"), Unreadable::Unknown);
    let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
    if cfg!(target_os = "macos") {
        assert_eq!(kind(&heic, "photo.heic").media_type, "image/heic");
    } else {
        assert_eq!(why(&heic, "photo.heic"), Unreadable::Heic);
    }
}

#[test]
fn the_refusal_sentences_are_word_for_word() {
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        (
            "clip.mp4",
            mp4(),
            "clip.mp4 is a video. LOW does not read audio or video.",
        ),
        (
            "archive.zip",
            plain_zip(),
            "archive.zip is an archive. Unpack it and attach the files you need.",
        ),
        (
            "notes.pages",
            plain_zip(),
            "notes.pages is not a kind of file LOW can read.",
        ),
        (
            "old.doc",
            old_doc(),
            "old.doc is an old Word format. Save it as .docx and attach it again.",
        ),
        (
            "invoice.pdf",
            plain_zip(),
            "invoice.pdf is not a PDF (it looks like a ZIP archive).",
        ),
        (
            "poster.png",
            png_header(12_000, 9_000),
            "poster.png is 12000 × 9000; the limit is 50 megapixels.",
        ),
    ];
    for (name, bytes, words) in cases {
        assert_eq!(refused(name, &why(&bytes, name)), words, "{name}");
    }
    if !cfg!(target_os = "macos") {
        let heic = b"\0\0\0\x18ftypheic\0\0\0\0mif1heic".to_vec();
        assert_eq!(
            refused("photo.heic", &why(&heic, "photo.heic")),
            "photo.heic can't be read on this system. Export it as JPEG or PNG."
        );
    }
}

#[test]
fn sizes_come_from_headers() {
    assert_eq!(image_size(&png(320, 200)), Some((320, 200)));
    assert_eq!(image_size(&jpeg_sideways_with_gps()), Some((64, 32)));
    assert_eq!(image_size(&gif_two_frames()), Some((40, 30)));
    assert_eq!(image_size(&webp(48, 32)), Some((48, 32)));
    assert_eq!(image_size(&bmp(48, 32)), Some((48, 32)));
    assert_eq!(image_size(b"hello"), None);
}

#[test]
fn text_fixtures_decode_alike() {
    let want = "# Notes\n\nSecond line, café.\n";
    assert_eq!(text::decode(&utf8_text()).unwrap(), want);
    assert_eq!(text::decode(&utf16le_text()).unwrap(), want);
    assert_eq!(text::decode(&utf16be_text()).unwrap(), want);
    assert_eq!(
        text::decode(&windows_1252_text()).unwrap(),
        "# Notes\n\nSecond line, café “quoted”.\n"
    );
    assert_eq!(text::decode(&random_bytes()), None);
    assert_eq!(text::facts(want).lines, Some(3));
}
