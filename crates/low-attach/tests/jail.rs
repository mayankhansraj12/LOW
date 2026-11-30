//! The reader child inside the OS sandbox (plan 9.2): a job still works, and the child
//! cannot write outside its folder, read beside it, use the network or start a program.
//! macOS only; elsewhere the child has no sandbox yet (docs/sandbox.md).

mod common;

use common::*;
use low_attach::jail;
use low_attach::worker::{self, Job, Program};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A reader child that first tries to get out, then does its job and adds what it saw
/// to the answer's `files`.
#[test]
fn escaping_child() {
    if std::env::var_os(worker::ENV).is_none() {
        return;
    }
    let mut line = String::new();
    let _ = std::io::stdin().read_line(&mut line);
    let Ok(job) = serde_json::from_str::<Job>(line.trim()) else {
        std::process::exit(1);
    };
    let Job::Image { out, .. } = &job else {
        std::process::exit(1);
    };
    let out: PathBuf = out.clone();
    let beside = out.parent().unwrap().to_path_buf();
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let mut seen = vec![
        (
            "wrote_inside",
            yes(std::fs::write(out.join("inside.txt"), b"x").is_ok()),
        ),
        (
            "wrote_outside",
            yes(std::fs::write(beside.join("outside.txt"), b"x").is_ok()),
        ),
        (
            "read_beside",
            yes(std::fs::read(beside.join("secret.txt")).is_ok()),
        ),
        (
            "ran_a_program",
            yes(std::process::Command::new("/bin/sh")
                .args(["-c", "true"])
                .status()
                .is_ok()),
        ),
    ];
    if let Ok(port) = std::fs::read_to_string(out.join("port")) {
        let addr = format!("127.0.0.1:{}", port.trim());
        let reached = addr.parse().is_ok_and(|a| {
            std::net::TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok()
        });
        seen.push(("reached_the_network", yes(reached)));
    }
    let mut result = worker::perform(job, &|_| {});
    if let Ok(done) = &mut result {
        for (k, v) in seen {
            done.files.insert(k.into(), v);
        }
    }
    println!("\n{}", worker::full_answer_line(&result));
    std::process::exit(0);
}

fn escaping() -> Program {
    let mut p = Program::current().unwrap();
    p.args = [
        "escaping_child",
        "--exact",
        "-q",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(String::from)
    .to_vec();
    p
}

fn image_job(src: &Path, out: &Path) -> Job {
    Job::Image {
        src: src.into(),
        out: out.into(),
        strip_metadata: true,
        thumb: true,
        forms: Vec::new(),
        max_pixels: low_types::IMAGE_MAX_PIXELS,
        max_side: low_types::IMAGE_MAX_SIDE,
    }
}

#[tokio::test]
async fn a_job_works_in_the_sandbox_and_the_child_cannot_get_out() {
    if !jail::available() {
        assert!(
            !cfg!(target_os = "macos")
                || std::env::var("LOW_SANDBOX_MECHANISM").is_ok_and(|m| m == "none")
                || std::env::var_os("LOW_TEST_NESTED_SANDBOX").is_some(),
            "sandbox-exec should work on macOS (set LOW_TEST_NESTED_SANDBOX=1 when the tests \
             themselves run in a sandbox)"
        );
        eprintln!("no sandbox for reader children here: skipped");
        return;
    }
    let dir = TempDir::new("jail");
    let src = dir.file("photo.png", &png(40, 30));
    dir.file("secret.txt", b"not for the reader");
    let out = dir.out("out");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::fs::write(out.join("port"), port.to_string()).unwrap();

    let done = worker::run_with(
        &escaping(),
        image_job(&src, &out),
        Duration::from_secs(20),
        &|_| {},
    )
    .await
    .unwrap_or_else(|e| panic!("the job failed in the sandbox: {e:?}"));
    // The job itself worked.
    assert_eq!((done.facts.width, done.facts.height), (Some(40), Some(30)));
    assert!(out.join(&done.files["thumb"]).is_file());
    // And the child stayed in.
    let saw = |k: &str| done.files.get(k).map(String::as_str);
    assert_eq!(saw("wrote_inside"), Some("yes"));
    assert_eq!(saw("wrote_outside"), Some("no"));
    assert!(!dir.path().join("outside.txt").exists());
    assert_eq!(saw("read_beside"), Some("no"));
    assert_eq!(saw("ran_a_program"), Some("no"));
    assert_eq!(saw("reached_the_network"), Some("no"));
}
