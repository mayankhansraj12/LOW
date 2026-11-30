//! Hostile input, made at test time (plan 9, 10): a ZIP bomb, too many entries, a 40,000
//! × 40,000 PNG header, a 3,000-page PDF, a truncated and an encrypted one, deep nesting
//! and a DTD are refused within their limits, each in a real reader child. A child past
//! its time limit is killed and the parent says "took too long"; a child that aborts
//! leaves the parent running, and the next job goes through.

mod common;

use common::*;
use low_attach::worker::{self, Done, Failed, Job, Program, Refused};
use low_attach::{FileKind, Unreadable};
use low_view::attach::refused;
use std::path::Path;
use std::time::{Duration, Instant};

/// When this test binary is started as a reader child, it is one.
#[test]
fn worker_child() {
    if worker::child().is_some() {
        std::process::exit(0);
    }
}

/// A child that reads its job and then never answers.
#[test]
fn hanging_child() {
    if std::env::var_os(worker::ENV).is_some() {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        std::thread::sleep(Duration::from_secs(600));
    }
}

/// A child that reads its job and aborts, as a panic does in a release build.
#[test]
fn aborting_child() {
    if std::env::var_os(worker::ENV).is_some() {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        std::process::abort();
    }
}

/// A child that takes a moment, then answers.
#[test]
fn slow_child() {
    if std::env::var_os(worker::ENV).is_some() {
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        std::thread::sleep(Duration::from_millis(400));
        println!("\n{}", worker::answer_line(&Ok(Done::default())));
        std::process::exit(0);
    }
}

fn child(entry: &str) -> Program {
    let mut p = Program::current().unwrap();
    p.args = [entry, "--exact", "-q", "--nocapture", "--test-threads=1"]
        .map(String::from)
        .to_vec();
    p
}

async fn run(job: Job) -> Result<Done, Refused> {
    let limit = job.limit();
    let started = Instant::now();
    let result = worker::run_with(&child("worker_child"), job, limit, &|_| {}).await;
    assert!(started.elapsed() < limit, "within its limit");
    result
}

fn office(src: &Path, out: &Path, kind: FileKind) -> Job {
    Job::Office {
        src: src.into(),
        out: out.into(),
        kind,
        max_rows: 1000,
        max_cols: 64,
    }
}

fn pdf(src: &Path, out: &Path) -> Job {
    Job::Pdf {
        src: src.into(),
        out: out.into(),
        max_pages: low_types::PDF_MAX_PAGES,
        thumb: true,
    }
}

#[tokio::test]
async fn a_zip_bomb_is_refused_before_it_is_inflated() {
    let dir = TempDir::new("bomb");
    let bytes = zip_bomb(60);
    assert!(bytes.len() < 200 * 1024, "{} bytes", bytes.len());
    let src = dir.file("bomb.xlsx", &bytes);
    let started = Instant::now();
    let r = run(office(&src, &dir.out("out"), FileKind::Sheet)).await;
    assert_eq!(r.unwrap_err().why, Failed::TooLarge);
    assert!(started.elapsed() < Duration::from_secs(10));

    let src = dir.file("many.xlsx", &zip_many(10_001));
    let r = run(office(&src, &dir.out("many"), FileKind::Sheet)).await;
    assert_eq!(r.unwrap_err().why, Failed::TooLarge);
}

#[tokio::test]
async fn a_huge_png_header_is_refused_unread() {
    let header = png_header(40_000, 40_000);
    assert_eq!(
        low_attach::sniff(&header, "huge.png"),
        Err(Unreadable::TooManyPixels {
            width: 40_000,
            height: 40_000
        })
    );
    // The reader refuses it too, before decoding, if the host ever passed it on.
    let dir = TempDir::new("huge");
    let src = dir.file("huge.png", &header);
    let job = Job::Image {
        src,
        out: dir.out("out"),
        strip_metadata: true,
        thumb: true,
        forms: Vec::new(),
        max_pixels: low_types::IMAGE_MAX_PIXELS,
        max_side: low_types::IMAGE_MAX_SIDE,
    };
    let r = run(job).await.unwrap_err();
    assert_eq!(r.why, Failed::TooLarge);
    assert_eq!(
        refused("huge.png", &r.unreadable()),
        "huge.png is 40000 × 40000; the limit is 50 megapixels."
    );
}

#[tokio::test]
async fn too_many_pages_are_refused_with_their_count() {
    let dir = TempDir::new("pages");
    let src = dir.file("long.pdf", &pdf_blank_pages(3_000));
    let r = run(pdf(&src, &dir.out("out"))).await.unwrap_err();
    assert_eq!(r.why, Failed::TooLarge);
    assert_eq!(r.facts.pages, Some(3_000));
    assert_eq!(
        refused("long.pdf", &r.unreadable()),
        "long.pdf has 3,000 pages; the limit is 2,000."
    );
}

#[tokio::test]
async fn damaged_and_locked_pdfs_are_refused() {
    let dir = TempDir::new("pdfs");
    let src = dir.file("broken.pdf", &pdf_truncated());
    let r = run(pdf(&src, &dir.out("broken"))).await.unwrap_err();
    assert_eq!(r.why, Failed::Damaged);
    assert_eq!(
        refused("scan.pdf", &r.unreadable()),
        "scan.pdf could not be read: the file is damaged."
    );

    let src = dir.file("locked.pdf", &pdf_encrypted());
    let r = run(pdf(&src, &dir.out("locked"))).await.unwrap_err();
    assert_eq!(r.why, Failed::Encrypted);
    assert_eq!(
        refused("locked.pdf", &r.unreadable()),
        "locked.pdf is password-protected. Remove the password and attach it again."
    );

    // Random bytes named as a PDF never reach a reader (sniffing refuses them), but a
    // reader given them refuses too.
    let src = dir.file("noise.pdf", &random_bytes());
    let r = run(pdf(&src, &dir.out("noise"))).await.unwrap_err();
    assert_eq!(r.why, Failed::Damaged);
}

#[tokio::test]
async fn deep_nesting_and_dtds_are_refused() {
    let dir = TempDir::new("deep");
    let src = dir.file("deep.docx", &docx_deep(20_000));
    let r = run(office(&src, &dir.out("deep"), FileKind::Doc)).await;
    assert_eq!(r.unwrap_err().why, Failed::Damaged);

    let src = dir.file("dtd.docx", &docx_dtd());
    let r = run(office(&src, &dir.out("dtd"), FileKind::Doc)).await;
    assert_eq!(r.unwrap_err().why, Failed::Damaged);

    // A PDF with an array nested 100,000 deep: read or refused, never a hung or dead
    // parent.
    let src = dir.file("deep.pdf", &pdf_deep(100_000));
    match run(pdf(&src, &dir.out("deep-pdf"))).await {
        Ok(done) => assert_eq!(done.facts.pages, Some(1)),
        Err(r) => assert!(matches!(r.why, Failed::Damaged | Failed::Crashed), "{r:?}"),
    }
}

#[tokio::test]
async fn a_child_past_its_limit_is_killed() {
    let dir = TempDir::new("hang");
    let src = dir.file("one.pdf", &pdf_one_page());
    let started = Instant::now();
    let r = worker::run_with(
        &child("hanging_child"),
        pdf(&src, &dir.out("out")),
        Duration::from_millis(800),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(r.why, Failed::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        refused("huge.pdf", &r.unreadable()),
        "huge.pdf took too long to read. Try a smaller part of it."
    );
}

#[tokio::test]
async fn a_child_that_aborts_leaves_the_parent_running() {
    let dir = TempDir::new("abort");
    let src = dir.file("one.pdf", &pdf_one_page());
    let r = worker::run_with(
        &child("aborting_child"),
        pdf(&src, &dir.out("a")),
        Duration::from_secs(20),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(r.why, Failed::Crashed);
    assert_eq!(r.unreadable(), Unreadable::Damaged);
    // The parent is alive, and the next job goes through.
    let done = run(pdf(&src, &dir.out("b"))).await.unwrap();
    assert_eq!(done.facts.pages, Some(1));
}

#[tokio::test]
async fn at_most_two_children_run_at_once() {
    let dir = TempDir::new("slots");
    let src = dir.file("one.pdf", &pdf_one_page());
    let program = child("slow_child");
    let started = Instant::now();
    let jobs = (0..3).map(|i| {
        let job = pdf(&src, &dir.out(&format!("o{i}")));
        let program = program.clone();
        async move {
            worker::run_with(&program, job, Duration::from_secs(20), &|_| {})
                .await
                .unwrap()
        }
    });
    let mut handles = Vec::new();
    for j in jobs {
        handles.push(tokio::spawn(j));
    }
    for h in handles {
        h.await.unwrap();
    }
    // Three children of 400 ms, two at a time: the third waits for a slot.
    assert!(
        started.elapsed() >= Duration::from_millis(800),
        "{:?}",
        started.elapsed()
    );
}
