//! Fixtures, made in code: images, PDFs, Office files, text in three encodings, and the
//! hostile ones (plan-attachments 10). `examples/make_fixtures.rs` writes them to a folder
//! for a look; the tests make them in a temporary folder of their own.

#![allow(dead_code)]

use image::codecs::gif::GifEncoder;
use image::{Delay, Frame, ImageEncoder, Rgb, RgbImage, Rgba, RgbaImage};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

// ---------------------------------------------------------------------------------------
// A temporary folder

pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> TempDir {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir()
            .join("low-attach-tests")
            .join(format!("{}-{n}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Writes `bytes` as `name` and returns its path.
    pub fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// An empty folder for a job's output.
    pub fn out(&self, name: &str) -> PathBuf {
        let p = self.0.join(name);
        std::fs::create_dir_all(&p).unwrap();
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---------------------------------------------------------------------------------------
// Images

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut c = kind.to_vec();
    c.extend_from_slice(data);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
    out
}

/// A `w` × `h` picture: red on the left half, blue on the right.
pub fn halves(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, _| {
        if x < w / 2 {
            Rgb([220, 20, 20])
        } else {
            Rgb([20, 20, 220])
        }
    })
}

pub fn png(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x % 256) as u8, (y % 256) as u8, 128]));
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

/// A PNG with a `tEXt` chunk naming a place, and a capture time: metadata to drop.
pub fn png_with_text(w: u32, h: u32) -> Vec<u8> {
    let plain = png(w, h);
    // After the signature (8) and IHDR (25).
    let mut out = plain[..33].to_vec();
    out.extend(png_chunk(b"tEXt", b"Location\0Lisbon, 38.7223 N"));
    out.extend(png_chunk(b"tIME", &[0x07, 0xea, 11, 30, 9, 15, 0]));
    out.extend_from_slice(&plain[33..]);
    out
}

/// Only a PNG header: `w` × `h`, no pixels.
pub fn png_header(w: u32, h: u32) -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    out.extend(png_chunk(b"IHDR", &ihdr));
    out.extend(png_chunk(
        b"IDAT",
        &[0x78, 0x9c, 0x03, 0x00, 0x00, 0x00, 0x00, 0x01],
    ));
    out.extend(png_chunk(b"IEND", &[]));
    out
}

/// The Exif segment of a photo turned sideways (orientation 6) with a GPS position.
fn exif_app1() -> Vec<u8> {
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    // IFD0: orientation, and the GPS IFD's place.
    tiff.extend_from_slice(&2u16.to_be_bytes());
    tiff.extend_from_slice(&[0x01, 0x12, 0x00, 0x03, 0, 0, 0, 1, 0x00, 0x06, 0, 0]);
    let gps_at = 8 + 2 + 2 * 12 + 4;
    tiff.extend_from_slice(&[0x88, 0x25, 0x00, 0x04, 0, 0, 0, 1]);
    tiff.extend_from_slice(&(gps_at as u32).to_be_bytes());
    tiff.extend_from_slice(&0u32.to_be_bytes());
    // The GPS IFD: latitude reference N, latitude 38/1 42/1 0/1.
    tiff.extend_from_slice(&2u16.to_be_bytes());
    tiff.extend_from_slice(&[0x00, 0x01, 0x00, 0x02, 0, 0, 0, 2, b'N', 0, 0, 0]);
    let rationals_at = gps_at + 2 + 2 * 12 + 4;
    tiff.extend_from_slice(&[0x00, 0x02, 0x00, 0x05, 0, 0, 0, 3]);
    tiff.extend_from_slice(&(rationals_at as u32).to_be_bytes());
    tiff.extend_from_slice(&0u32.to_be_bytes());
    for (n, d) in [(38u32, 1u32), (42, 1), (0, 1)] {
        tiff.extend_from_slice(&n.to_be_bytes());
        tiff.extend_from_slice(&d.to_be_bytes());
    }
    let mut body = b"Exif\0\0".to_vec();
    body.extend(tiff);
    let mut seg = vec![0xff, 0xe1];
    seg.extend_from_slice(&((body.len() + 2) as u16).to_be_bytes());
    seg.extend(body);
    seg
}

/// A JPEG of 64 × 32, red left and blue right, stored sideways: its Exif says to turn it
/// a quarter clockwise, and it carries a GPS position.
pub fn jpeg_sideways_with_gps() -> Vec<u8> {
    let img = halves(64, 32);
    let mut plain = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut plain, 92)
        .write_image(img.as_raw(), 64, 32, image::ExtendedColorType::Rgb8)
        .unwrap();
    let mut out = plain[..2].to_vec();
    out.extend(exif_app1());
    out.extend_from_slice(&plain[2..]);
    out
}

/// A GIF of two frames, 40 × 30.
pub fn gif_two_frames() -> Vec<u8> {
    let a = RgbaImage::from_pixel(40, 30, Rgba([255, 0, 0, 255]));
    let b = RgbaImage::from_pixel(40, 30, Rgba([0, 0, 255, 255]));
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new(&mut out);
        enc.encode_frames(vec![
            Frame::from_parts(a, 0, 0, Delay::from_numer_denom_ms(100, 1)),
            Frame::from_parts(b, 0, 0, Delay::from_numer_denom_ms(100, 1)),
        ])
        .unwrap();
    }
    out
}

pub fn webp(w: u32, h: u32) -> Vec<u8> {
    let img = halves(w, h);
    let mut out = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut out)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

pub fn bmp(w: u32, h: u32) -> Vec<u8> {
    let img = halves(w, h);
    let mut out = Vec::new();
    image::codecs::bmp::BmpEncoder::new(&mut out)
        .write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgb8)
        .unwrap();
    out
}

// ---------------------------------------------------------------------------------------
// PDFs

/// What a page of a fixture PDF holds.
#[derive(Clone)]
pub enum Page {
    Text(Vec<String>),
    /// A picture of a page, and no text: a scan.
    Picture,
    /// Text and a picture.
    Both(Vec<String>),
    Blank,
}

fn pdf_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

fn content(page: &Page) -> String {
    let text = |lines: &[String]| {
        let mut s = String::from("BT /F1 11 Tf 14 TL 50 740 Td\n");
        for l in lines {
            s.push_str(&format!("({}) Tj T*\n", pdf_escape(l)));
        }
        s.push_str("ET\n");
        s
    };
    let picture = "q 400 0 0 500 100 150 cm /Im1 Do Q\n";
    match page {
        Page::Text(lines) => text(lines),
        Page::Picture => picture.into(),
        Page::Both(lines) => format!("{picture}{}", text(lines)),
        Page::Blank => String::new(),
    }
}

/// A PDF of `pages`, in Helvetica. `encrypt`: with a standard security handler whose
/// password is not empty.
pub fn pdf(pages: &[Page], encrypt: bool) -> Vec<u8> {
    let mut objects: Vec<Vec<u8>> = Vec::new();
    let n = pages.len();
    // 1 catalog, 2 pages, 3 font, 4 picture, then a page and its content for each page.
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    objects.push(b"<< /Type /Catalog /Pages 2 0 R >>".to_vec());
    objects.push(format!("<< /Type /Pages /Kids [{}] /Count {n} >>", kids.join(" ")).into_bytes());
    objects.push(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    let pixels: Vec<u8> = (0..64u32).map(|i| (i * 4) as u8).collect();
    let mut picture = b"<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 64 >>\nstream\n".to_vec();
    picture.extend(pixels);
    picture.extend_from_slice(b"\nendstream");
    objects.push(picture);
    for (i, page) in pages.iter().enumerate() {
        objects.push(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> /XObject << /Im1 4 0 R >> >> /Contents {} 0 R >>",
                6 + 2 * i
            )
            .into_bytes(),
        );
        let c = content(page);
        objects.push(format!("<< /Length {} >>\nstream\n{c}\nendstream", c.len() + 1).into_bytes());
    }
    if encrypt {
        let o = "28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A";
        let u = "C3C1E0E8D2A6B5F4A7B9C1D2E3F405162738495A6B7C8D9EAFB0C1D2E3F40516";
        objects.push(
            format!("<< /Filter /Standard /V 1 /R 2 /O <{o}> /U <{u}> /P -44 >>").into_bytes(),
        );
    }
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    let encrypt_entry = if encrypt {
        format!(
            " /Encrypt {} 0 R /ID [<0123456789ABCDEF0123456789ABCDEF> <0123456789ABCDEF0123456789ABCDEF>]",
            objects.len()
        )
    } else {
        String::new()
    };
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R{encrypt_entry} >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// A page of prose: about 320 visible characters, enough for a text layer.
pub fn prose(page: u32) -> Vec<String> {
    (1..=6)
        .map(|l| {
            format!(
                "Page {page} line {l}: the quarterly figures rose by a margin worth noting here."
            )
        })
        .collect()
}

/// One page of text.
pub fn pdf_one_page() -> Vec<u8> {
    pdf(&[Page::Text(prose(1))], false)
}

/// Three pages of text, the second with a picture.
pub fn pdf_three_pages() -> Vec<u8> {
    pdf(
        &[
            Page::Text(prose(1)),
            Page::Both(prose(2)),
            Page::Text(prose(3)),
        ],
        false,
    )
}

/// Two pages that are only pictures.
pub fn pdf_scan() -> Vec<u8> {
    pdf(&[Page::Picture, Page::Picture], false)
}

pub fn pdf_encrypted() -> Vec<u8> {
    pdf(&[Page::Text(prose(1))], true)
}

/// The first half of a good PDF.
pub fn pdf_truncated() -> Vec<u8> {
    let whole = pdf_three_pages();
    whole[..whole.len() / 2].to_vec()
}

/// `n` blank pages.
pub fn pdf_blank_pages(n: usize) -> Vec<u8> {
    pdf(&vec![Page::Blank; n], false)
}

/// A PDF whose catalog holds an array nested `depth` deep.
pub fn pdf_deep(depth: usize) -> Vec<u8> {
    let good = pdf_one_page();
    let text = String::from_utf8_lossy(&good).into_owned();
    let deep = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let text = text.replace(
        "<< /Type /Catalog /Pages 2 0 R >>",
        &format!("<< /Type /Catalog /Pages 2 0 R /Deep {deep} >>"),
    );
    // The offsets after the catalog moved: the reader has to cope (or refuse).
    text.into_bytes()
}

// ---------------------------------------------------------------------------------------
// Office

pub fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in entries {
        w.start_file(*name, opts).unwrap();
        w.write_all(data).unwrap();
    }
    w.finish().unwrap().into_inner()
}

const CT: &str = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
const W: &str = r#"xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main""#;

pub fn docx_with(document: &str) -> Vec<u8> {
    zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", b"<Relationships/>"),
        ("word/document.xml", document.as_bytes()),
    ])
}

/// A brief: a heading, a paragraph with a tracked deletion and a footnote, a list item,
/// a table.
pub fn docx() -> Vec<u8> {
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document {W}><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Quarterly brief</w:t></w:r></w:p>
<w:p><w:r><w:t xml:space="preserve">Revenue rose &amp; costs fell</w:t></w:r><w:del w:id="9" w:author="x"><w:r><w:t>, as nobody expected</w:t></w:r></w:del><w:r><w:t>.</w:t></w:r><w:r><w:footnoteReference w:id="1"/></w:r></w:p>
<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr><w:r><w:t>First point</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>Region</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Sales</w:t></w:r></w:p></w:tc></w:tr><w:tr><w:tc><w:p><w:r><w:t>North</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>12</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Next</w:t></w:r></w:p>
<w:p><w:r><w:t>Hire two people.</w:t></w:r></w:p>
</w:body></w:document>"#
    );
    let footnotes = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><w:footnotes {W}><w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote><w:footnote w:id="1"><w:p><w:r><w:t>Unaudited.</w:t></w:r></w:p></w:footnote></w:footnotes>"#
    );
    zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", b"<Relationships/>"),
        ("word/document.xml", document.as_bytes()),
        ("word/footnotes.xml", footnotes.as_bytes()),
    ])
}

/// What [`docx`] reads as.
pub const DOCX_TEXT: &str = "# Quarterly brief\nRevenue rose & costs fell.\n- First point\nRegion | Sales\nNorth | 12\n\n## Next\nHire two people.\n\nFootnotes:\n[1] Unaudited.\n";

const S: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

fn sheet_xml(rows: &[String]) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><worksheet {S}><sheetData>{}</sheetData></worksheet>"#,
        rows.concat()
    )
}

/// A workbook of three sheets: "Data" with 1,200 rows, "Dates" with a date and a time,
/// "Calc" with a formula's cached value and a cell that needs quoting.
pub fn xlsx() -> Vec<u8> {
    let data: Vec<String> = (1..=1200)
        .map(|r| {
            format!(
                r#"<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}" t="inlineStr"><is><t>item {r}</t></is></c><c r="C{r}"><v>{}.5</v></c></row>"#,
                r * 2
            )
        })
        .collect();
    let dates = vec![
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>When</t></is></c><c r="B1" s="1"><v>46356</v></c></row>"#.to_string(),
        r#"<row r="2"><c r="A2" t="inlineStr"><is><t>At</t></is></c><c r="B2" s="2"><v>46356.3854166667</v></c></row>"#.to_string(),
    ];
    let calc = vec![
        r#"<row r="1"><c r="A1"><f>1+1</f><v>2</v></c><c r="B1" t="inlineStr"><is><t>a,b "c"</t></is></c></row>"#.to_string(),
    ];
    let workbook = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><workbook {S}><sheets><sheet name="Data" sheetId="1" r:id="rId1"/><sheet name="Dates" sheetId="2" r:id="rId2"/><sheet name="Calc" sheetId="3" r:id="rId3"/></sheets></workbook>"#
    );
    let rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet2.xml"/><Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet3.xml"/><Relationship Id="rId9" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let styles = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><styleSheet {S}><numFmts count="1"><numFmt numFmtId="164" formatCode="yyyy-mm-dd hh:mm"/></numFmts><cellXfs count="3"><xf numFmtId="0"/><xf numFmtId="14" applyNumberFormat="1"/><xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>"#
    );
    let ct = r#"<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet2.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/worksheets/sheet3.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#;
    zip_of(&[
        ("[Content_Types].xml", ct.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("xl/workbook.xml", workbook.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
        ("xl/worksheets/sheet1.xml", sheet_xml(&data).as_bytes()),
        ("xl/worksheets/sheet2.xml", sheet_xml(&dates).as_bytes()),
        ("xl/worksheets/sheet3.xml", sheet_xml(&calc).as_bytes()),
    ])
}

const P: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

fn slide_xml(paras: &[&str]) -> String {
    let ps: String = paras
        .iter()
        .map(|t| format!("<a:p><a:r><a:t>{t}</a:t></a:r></a:p>"))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:sld {P}><p:cSld><p:spTree><p:sp><p:txBody>{ps}</p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#
    )
}

/// A deck of two slides whose presentation order is not their file order; the first
/// shown has notes.
pub fn pptx() -> Vec<u8> {
    let presentation = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:presentation {P}><p:sldIdLst><p:sldId id="256" r:id="rId3"/><p:sldId id="257" r:id="rId2"/></p:sldIdLst></p:presentation>"#
    );
    let rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId2" Type="{REL}/slide" Target="slides/slide1.xml"/><Relationship Id="rId3" Type="{REL}/slide" Target="slides/slide2.xml"/></Relationships>"#
    );
    let slide2_rels = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="{REL}/notesSlide" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#
    );
    let notes = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><p:notes {P}><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Say the number slowly.</a:t></a:r></a:p></p:txBody></p:sp><p:sp><p:txBody><a:p><a:fld id="x" type="slidenum"><a:t>1</a:t></a:fld></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:notes>"#
    );
    zip_of(&[
        ("[Content_Types].xml", CT.as_bytes()),
        ("_rels/.rels", b"<Relationships/>"),
        ("ppt/presentation.xml", presentation.as_bytes()),
        ("ppt/_rels/presentation.xml.rels", rels.as_bytes()),
        (
            "ppt/slides/slide1.xml",
            slide_xml(&["Thanks", "Questions?"]).as_bytes(),
        ),
        (
            "ppt/slides/slide2.xml",
            slide_xml(&["Results &amp; plans", "Up 12%"]).as_bytes(),
        ),
        ("ppt/slides/_rels/slide2.xml.rels", slide2_rels.as_bytes()),
        ("ppt/notesSlides/notesSlide1.xml", notes.as_bytes()),
    ])
}

/// What [`pptx`] reads as.
pub const PPTX_TEXT: &str = "--- slide 1 ---\nResults & plans\nUp 12%\nNotes: Say the number slowly.\n--- slide 2 ---\nThanks\nQuestions?\n";

// ---------------------------------------------------------------------------------------
// Hostile Office files

/// A workbook whose one sheet is `mb` MiB of spaces: a ratio of about 1,000 to 1.
pub fn zip_bomb(mb: usize) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(false);
    w.start_file("[Content_Types].xml", opts).unwrap();
    w.write_all(CT.as_bytes()).unwrap();
    w.start_file("xl/workbook.xml", opts).unwrap();
    w.write_all(b"<workbook/>").unwrap();
    w.start_file("xl/worksheets/sheet1.xml", opts).unwrap();
    let block = vec![b' '; 1024 * 1024];
    for _ in 0..mb {
        w.write_all(&block).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// A ZIP of `n` empty entries, the first a workbook's.
pub fn zip_many(n: usize) -> Vec<u8> {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    w.start_file("xl/workbook.xml", opts).unwrap();
    for i in 1..n {
        w.start_file(format!("e/{i}"), opts).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// A Word document whose XML nests `depth` deep.
pub fn docx_deep(depth: usize) -> Vec<u8> {
    let doc = format!(
        r#"<w:document {W}><w:body>{}{}</w:body></w:document>"#,
        "<w:p>".repeat(depth),
        "</w:p>".repeat(depth)
    );
    docx_with(&doc)
}

/// A Word document with a DTD that defines an entity (a "billion laughs" start).
pub fn docx_dtd() -> Vec<u8> {
    let doc = format!(
        r#"<?xml version="1.0"?><!DOCTYPE d [<!ENTITY a "aaaaaaaaaa"><!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><w:document {W}><w:body><w:p><w:r><w:t>&b;</w:t></w:r></w:p></w:body></w:document>"#
    );
    docx_with(&doc)
}

// ---------------------------------------------------------------------------------------
// Text and the rest

pub const TEXT: &str = "# Notes\r\n\r\nSecond line, café.\r\n";

pub fn utf8_text() -> Vec<u8> {
    TEXT.as_bytes().to_vec()
}

pub fn utf16le_text() -> Vec<u8> {
    let mut out = vec![0xff, 0xfe];
    out.extend(TEXT.encode_utf16().flat_map(u16::to_le_bytes));
    out
}

pub fn utf16be_text() -> Vec<u8> {
    let mut out = vec![0xfe, 0xff];
    out.extend(TEXT.encode_utf16().flat_map(u16::to_be_bytes));
    out
}

pub fn windows_1252_text() -> Vec<u8> {
    b"# Notes\r\n\r\nSecond line, caf\xe9 \x93quoted\x94.\r\n".to_vec()
}

/// 4 KiB from a fixed seed.
pub fn random_bytes() -> Vec<u8> {
    let mut x = 0x9e37_79b9_7f4a_7c15u64;
    (0..4096)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// The start of a 64-bit Mach-O executable.
pub fn mach_o() -> Vec<u8> {
    let mut out = vec![
        0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0x00, 0x00, 0x01, 0, 0, 0, 0, 2, 0, 0, 0,
    ];
    out.resize(512, 0);
    out
}

/// The start of an MP4 video.
pub fn mp4() -> Vec<u8> {
    let mut out = b"\0\0\0\x18ftypisom\0\0\x02\0isomiso2".to_vec();
    out.extend_from_slice(b"\0\0\0\x08free");
    out.resize(256, 0);
    out
}

/// The start of an old Word document: an OLE container with a `WordDocument` stream.
pub fn old_doc() -> Vec<u8> {
    let mut out = vec![0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1];
    out.resize(1024, 0);
    out.extend("WordDocument".encode_utf16().flat_map(u16::to_le_bytes));
    out.resize(2048, 0);
    out
}

/// A plain ZIP archive.
pub fn plain_zip() -> Vec<u8> {
    zip_of(&[("readme.txt", b"hello"), ("data/a.csv", b"a,b\n1,2\n")])
}

/// Every fixture, by the name a user would give it.
pub fn all() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("screenshot.png", png(320, 200)),
        ("located.png", png_with_text(64, 48)),
        ("photo.jpg", jpeg_sideways_with_gps()),
        ("cat.gif", gif_two_frames()),
        ("picture.webp", webp(48, 32)),
        ("picture.bmp", bmp(48, 32)),
        ("one.pdf", pdf_one_page()),
        ("three.pdf", pdf_three_pages()),
        ("scan.pdf", pdf_scan()),
        ("locked.pdf", pdf_encrypted()),
        ("broken.pdf", pdf_truncated()),
        ("brief.docx", docx()),
        ("budget.xlsx", xlsx()),
        ("deck.pptx", pptx()),
        ("notes.md", utf8_text()),
        ("notes-utf16.txt", utf16le_text()),
        ("notes-utf16be.txt", utf16be_text()),
        ("notes-1252.txt", windows_1252_text()),
        ("noise.bin", random_bytes()),
        ("tool", mach_o()),
        ("clip.mp4", mp4()),
        ("old.doc", old_doc()),
        ("archive.zip", plain_zip()),
        ("invoice.pdf", plain_zip()),
        ("poster.png", png_header(12_000, 9_000)),
    ]
}
