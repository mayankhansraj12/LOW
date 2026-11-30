//! The readers (plan 3.4): dimensions, metadata gone and the picture upright, the first
//! frame, page counts, the text layer, the page index, the 1,000-row cut, slides in
//! order. Most run in this process ([`worker::perform`]); a few go through a real child.

mod common;

use common::*;
use low_attach::worker::{self, Done, Failed, ImageForm, Job, Program};
use low_attach::{FileKind, IndexUnit, TextIndex};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// When this test binary is started as a reader child, it is one.
#[test]
fn worker_child() {
    if worker::child().is_some() {
        std::process::exit(0);
    }
}

fn this_as_child() -> Program {
    let mut p = Program::current().unwrap();
    p.args = [
        "worker_child",
        "--exact",
        "-q",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(String::from)
    .to_vec();
    p
}

fn image_job(src: &Path, out: &Path, forms: Vec<ImageForm>) -> Job {
    Job::Image {
        src: src.into(),
        out: out.into(),
        strip_metadata: true,
        thumb: true,
        forms,
        max_pixels: low_types::IMAGE_MAX_PIXELS,
        max_side: low_types::IMAGE_MAX_SIDE,
    }
}

fn perform(job: Job) -> Done {
    worker::perform(job, &|_| {}).unwrap_or_else(|e| panic!("{e:?}"))
}

fn file(out: &Path, done: &Done, stem: &str) -> PathBuf {
    out.join(
        done.files
            .get(stem)
            .unwrap_or_else(|| panic!("no {stem}: {:?}", done.files)),
    )
}

fn read_text(out: &Path, done: &Done) -> (String, TextIndex) {
    let text = std::fs::read_to_string(file(out, done, "text")).unwrap();
    let index: TextIndex =
        serde_json::from_slice(&std::fs::read(file(out, done, "text_index")).unwrap()).unwrap();
    assert_eq!(index.bytes, text.len() as u64);
    (text, index)
}

#[test]
fn a_png_keeps_its_size_and_loses_its_text_chunks() {
    let dir = TempDir::new("png");
    let src = dir.file("located.png", &png_with_text(64, 48));
    let out = dir.out("out");
    let done = perform(image_job(
        &src,
        &out,
        vec![ImageForm {
            edge: 1568,
            max_bytes: None,
        }],
    ));
    assert_eq!((done.facts.width, done.facts.height), (Some(64), Some(48)));
    assert!(!done.facts.animated);
    let stored = std::fs::read(file(&out, &done, "stored")).unwrap();
    assert!(!stored.windows(4).any(|w| w == b"tEXt" || w == b"tIME"));
    assert_eq!(
        stored,
        png(64, 48),
        "the rest of the bytes are kept as they were"
    );
    // Within the edge, a PNG form is the stored copy.
    assert_eq!(
        std::fs::read(file(&out, &done, "img-1568")).unwrap(),
        stored
    );
    let thumb =
        image::load_from_memory(&std::fs::read(file(&out, &done, "thumb")).unwrap()).unwrap();
    assert_eq!((thumb.width(), thumb.height()), (64, 48));
}

#[test]
fn a_sideways_photo_is_turned_upright_and_loses_its_place() {
    let dir = TempDir::new("jpeg");
    let src = dir.file("photo.jpg", &jpeg_sideways_with_gps());
    let out = dir.out("out");
    let done = perform(image_job(&src, &out, Vec::new()));
    // 64 × 32 turned a quarter: 32 × 64.
    assert_eq!((done.facts.width, done.facts.height), (Some(32), Some(64)));
    let stored = std::fs::read(file(&out, &done, "stored")).unwrap();
    assert!(!stored.windows(4).any(|w| w == b"Exif"), "no Exif left");
    assert!(
        !stored.windows(2).any(|w| w == [0xff, 0xe1]),
        "no APP1 left"
    );
    let img = image::load_from_memory(&stored).unwrap().to_rgb8();
    assert_eq!(img.dimensions(), (32, 64));
    // Red was on the left; turned clockwise it is on top.
    let top = img.get_pixel(16, 8).0;
    let bottom = img.get_pixel(16, 56).0;
    assert!(top[0] > 150 && top[2] < 100, "top {top:?}");
    assert!(bottom[2] > 150 && bottom[0] < 100, "bottom {bottom:?}");
    assert_eq!(done.media_type, None, "still a JPEG");
}

#[test]
fn a_gif_sends_its_first_frame() {
    let dir = TempDir::new("gif");
    let src = dir.file("cat.gif", &gif_two_frames());
    let out = dir.out("out");
    let done = perform(image_job(
        &src,
        &out,
        vec![ImageForm {
            edge: 1024,
            max_bytes: None,
        }],
    ));
    assert!(done.facts.animated);
    assert_eq!((done.facts.width, done.facts.height), (Some(40), Some(30)));
    let form = file(&out, &done, "img-1024");
    assert_eq!(
        form.extension().unwrap(),
        "jpg",
        "a GIF's form is a JPEG of its first frame"
    );
    let img = image::load_from_memory(&std::fs::read(form).unwrap())
        .unwrap()
        .to_rgb8();
    let p = img.get_pixel(20, 15).0;
    assert!(p[0] > 200 && p[2] < 60, "the first frame is red: {p:?}");
}

#[test]
fn webp_and_bmp_are_read() {
    let dir = TempDir::new("webp");
    for (name, bytes) in [("p.webp", webp(48, 32)), ("p.bmp", bmp(48, 32))] {
        let src = dir.file(name, &bytes);
        let out = dir.out(&format!("out-{name}"));
        let done = perform(image_job(
            &src,
            &out,
            vec![ImageForm {
                edge: 24,
                max_bytes: None,
            }],
        ));
        assert_eq!(
            (done.facts.width, done.facts.height),
            (Some(48), Some(32)),
            "{name}"
        );
        let form =
            image::load_from_memory(&std::fs::read(file(&out, &done, "img-24")).unwrap()).unwrap();
        assert_eq!((form.width(), form.height()), (24, 16), "{name}");
    }
}

#[test]
fn a_big_png_steps_down_to_the_plan_routes_bytes() {
    let dir = TempDir::new("big");
    let src = dir.file("big.png", &png(2400, 1600));
    let out = dir.out("out");
    let form = ImageForm {
        edge: 1568,
        max_bytes: Some(250_000),
    };
    let done = perform(image_job(&src, &out, vec![form]));
    let data = std::fs::read(file(&out, &done, "img-1568-250k")).unwrap();
    assert!(data.len() <= 250_000, "{}", data.len());
    let img = image::load_from_memory(&data).unwrap();
    assert!(img.width().max(img.height()) <= 1568);
}

fn pdf_job(src: &Path, out: &Path) -> Job {
    Job::Pdf {
        src: src.into(),
        out: out.into(),
        max_pages: low_types::PDF_MAX_PAGES,
        thumb: true,
    }
}

#[test]
fn a_pdf_has_pages_a_text_layer_and_an_index() {
    let dir = TempDir::new("pdf");
    let src = dir.file("three.pdf", &pdf_three_pages());
    let out = dir.out("out");
    let done = perform(pdf_job(&src, &out));
    assert_eq!(done.facts.pages, Some(3));
    assert_eq!(done.facts.text_layer, Some(true));
    let (text, index) = read_text(&out, &done);
    assert_eq!(done.facts.text_bytes, Some(text.len() as u64));
    assert_eq!(index.unit, Some(IndexUnit::Page));
    assert_eq!(index.parts.len(), 3);
    let two = index.slice(&text, [2, 2]).unwrap();
    assert!(two.starts_with("--- page 2 ---\n"), "{two}");
    assert!(two.contains("Page 2 line 1"), "{two}");
    assert!(!two.contains("Page 3"), "{two}");
    let line = index.parts[2].line as usize;
    assert_eq!(text.lines().nth(line - 1), Some("--- page 3 ---"));
    assert_eq!(
        done.files.contains_key("thumb"),
        low_attach::RENDERER,
        "a thumbnail only with the renderer"
    );
    let one = dir.file("one.pdf", &pdf_one_page());
    let done = perform(pdf_job(&one, &dir.out("one")));
    assert_eq!(
        (done.facts.pages, done.facts.text_layer),
        (Some(1), Some(true))
    );
}

#[test]
fn a_scan_has_no_text_layer() {
    let dir = TempDir::new("scan");
    let src = dir.file("scan.pdf", &pdf_scan());
    let out = dir.out("out");
    let done = perform(pdf_job(&src, &out));
    assert_eq!(done.facts.pages, Some(2));
    assert_eq!(done.facts.text_layer, Some(false));
}

#[test]
fn pages_as_images_need_the_renderer() {
    let dir = TempDir::new("pages");
    let src = dir.file("three.pdf", &pdf_three_pages());
    let out = dir.out("out");
    let job = Job::PdfPages {
        src: src.clone(),
        out: out.clone(),
        pages: [2, 3],
        edge: 800,
    };
    let result = worker::perform(job, &|_| {});
    if !low_attach::RENDERER {
        assert_eq!(result.unwrap_err().why, Failed::Unsupported);
        return;
    }
    let done = result.unwrap();
    for p in [2, 3] {
        let img = image::load_from_memory(
            &std::fs::read(file(&out, &done, &format!("page-{p}-800"))).unwrap(),
        )
        .unwrap()
        .to_rgb8();
        // A Letter page within 800 px: 618 × 800.
        assert_eq!(img.height(), 800);
        assert!((615..=620).contains(&img.width()), "{}", img.width());
        // Text is drawn: some pixels are dark.
        assert!(img.pixels().any(|p| p.0[0] < 100), "page {p} is blank");
    }
    let t = dir.out("t");
    let done = perform(pdf_job(&src, &t));
    let thumb = image::load_from_memory(&std::fs::read(file(&t, &done, "thumb")).unwrap()).unwrap();
    assert_eq!(thumb.height(), 512, "page 1 within 512 px");
}

fn office_job(src: &Path, out: &Path, kind: FileKind) -> Job {
    Job::Office {
        src: src.into(),
        out: out.into(),
        kind,
        max_rows: 1000,
        max_cols: 64,
    }
}

#[test]
fn a_workbook_is_csv_with_its_true_counts() {
    let dir = TempDir::new("xlsx");
    let src = dir.file("budget.xlsx", &xlsx());
    let out = dir.out("out");
    let done = perform(office_job(&src, &out, FileKind::Sheet));
    assert_eq!(done.facts.sheets, Some(3));
    assert_eq!(
        done.facts.rows,
        Some(1200),
        "the true count, before the cut"
    );
    let (text, index) = read_text(&out, &done);
    assert_eq!(index.unit, Some(IndexUnit::Sheet));
    let names: Vec<_> = index
        .parts
        .iter()
        .map(|p| p.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["Data", "Dates", "Calc"]);
    assert_eq!(index.parts[0].rows, Some(1200));
    let data = index.slice(&text, [1, 1]).unwrap();
    assert!(
        data.starts_with("--- sheet \"Data\" (1,200 rows, 3 columns) ---\n1,item 1,2.5\n"),
        "{}",
        &data[..80]
    );
    assert_eq!(data.lines().count(), 1 + 1000, "1,000 rows are kept");
    assert!(data.contains("\n1000,item 1000,2000.5\n"));
    assert!(!data.contains("item 1001"));
    let dates = index.slice(&text, [2, 2]).unwrap();
    assert!(dates.contains("When,2026-11-30\n"), "{dates}");
    assert!(dates.contains("At,2026-11-30T09:15:00\n"), "{dates}");
    let calc = index.slice(&text, [3, 3]).unwrap();
    assert!(calc.contains("2,\"a,b \"\"c\"\"\"\n"), "{calc}");
}

#[test]
fn a_word_document_is_text() {
    let dir = TempDir::new("docx");
    let src = dir.file("brief.docx", &docx());
    let out = dir.out("out");
    let done = perform(office_job(&src, &out, FileKind::Doc));
    let (text, index) = read_text(&out, &done);
    assert_eq!(text, DOCX_TEXT);
    assert_eq!(index.unit, None);
    assert_eq!(
        done.facts.lines,
        Some(low_attach::text::count_lines(DOCX_TEXT))
    );
}

#[test]
fn slides_come_in_presentation_order_with_their_notes() {
    let dir = TempDir::new("pptx");
    let src = dir.file("deck.pptx", &pptx());
    let out = dir.out("out");
    let done = perform(office_job(&src, &out, FileKind::Slides));
    assert_eq!(done.facts.pages, Some(2));
    let (text, index) = read_text(&out, &done);
    assert_eq!(text, PPTX_TEXT);
    assert_eq!(index.unit, Some(IndexUnit::Slide));
    assert_eq!(
        index.slice(&text, [2, 2]),
        Some("--- slide 2 ---\nThanks\nQuestions?\n")
    );
}

#[tokio::test]
async fn a_real_child_reads_a_pdf_and_tells_its_progress() {
    let dir = TempDir::new("child");
    let src = dir.file("three.pdf", &pdf_three_pages());
    let out = dir.out("out");
    let heard = std::sync::Mutex::new(Vec::new());
    let on = |p: low_types::StageProgress| heard.lock().unwrap().push(p);
    let job = pdf_job(&src, &out);
    let limit = job.limit();
    let done = worker::run_with(&this_as_child(), job, limit, &on)
        .await
        .unwrap();
    assert_eq!(done.facts.pages, Some(3));
    let (text, _) = read_text(&out, &done);
    assert!(text.contains("Page 3 line 6"));
    let heard = heard.into_inner().unwrap();
    let last = heard.last().expect("progress");
    assert_eq!((last.done, last.total), (Some(3), Some(3)));
}

#[tokio::test]
async fn a_real_child_reads_an_image_and_an_office_file() {
    let dir = TempDir::new("child2");
    let src = dir.file("photo.jpg", &jpeg_sideways_with_gps());
    let out = dir.out("img");
    let job = image_job(
        &src,
        &out,
        vec![ImageForm {
            edge: 16,
            max_bytes: None,
        }],
    );
    let done = worker::run_with(&this_as_child(), job, Duration::from_secs(20), &|_| {})
        .await
        .unwrap();
    assert_eq!((done.facts.width, done.facts.height), (Some(32), Some(64)));
    let small =
        image::load_from_memory(&std::fs::read(file(&out, &done, "img-16")).unwrap()).unwrap();
    assert_eq!((small.width(), small.height()), (8, 16));

    let src = dir.file("deck.pptx", &pptx());
    let out = dir.out("office");
    let job = office_job(&src, &out, FileKind::Slides);
    let done = worker::run_with(&this_as_child(), job, Duration::from_secs(20), &|_| {})
        .await
        .unwrap();
    assert_eq!(read_text(&out, &done).0, PPTX_TEXT);
}
