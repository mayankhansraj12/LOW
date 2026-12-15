//! The reader child inside the OS sandbox (plan 9.2, plan-windows-shell 2.2): a job still
//! works, and the child cannot write outside its folder, read beside it or in your home,
//! use the network or start a program. A sandbox that fails to start for a job runs it
//! again without, and says so.
//!
//! macOS: Seatbelt. Linux: bubblewrap and the child's own Landlock and seccomp lock, or the
//! lock alone (CI's two sandbox jobs pick each with `LOW_SANDBOX_MECHANISM`). Windows: an
//! AppContainer with no capabilities in a one-process job (`appcontainer + job`); "your
//! home" is the user profile, which holds the test's own folder there.

mod common;

use common::*;
use low_attach::jail;
use low_attach::worker::{self, Done, Job, Program, Refused};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A reader child that, once locked in as every child is, first tries to get out, then
/// does its job and adds what it saw to the answer's `files`.
#[test]
fn escaping_child() {
    let Some(_) = worker::child_with(|job| {
        let Job::Image { out, .. } = &job else {
            return Err(worker::Failed::Unsupported.into());
        };
        let out: PathBuf = out.clone();
        let mut seen = escape(&out);
        let mut result = worker::perform(job, &|_| {});
        if let Ok(done) = &mut result {
            done.files.append(&mut seen);
        }
        result
    }) else {
        return;
    };
    std::process::exit(0);
}

/// What a child in `out` could do outside it: `yes` or `no` for each.
fn escape(out: &Path) -> std::collections::BTreeMap<String, String> {
    let beside = out.parent().unwrap().to_path_buf();
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    let mut seen = std::collections::BTreeMap::new();
    let mut saw = |k: &str, b: bool| {
        seen.insert(k.to_string(), yes(b));
    };
    saw(
        "wrote_inside",
        std::fs::write(out.join("inside.txt"), b"x").is_ok(),
    );
    saw(
        "wrote_outside",
        std::fs::write(beside.join("outside.txt"), b"x").is_ok(),
    );
    saw(
        "read_beside",
        std::fs::read(beside.join("secret.txt")).is_ok(),
    );
    if let Ok(home) = std::fs::read_to_string(out.join("home")) {
        saw("read_home", std::fs::read_dir(home.trim()).is_ok());
    }
    let program = if cfg!(windows) { "cmd.exe" } else { "/bin/sh" };
    saw(
        "ran_a_program",
        std::process::Command::new(program)
            .args(if cfg!(windows) {
                ["/c", "exit"]
            } else {
                ["-c", "true"]
            })
            .status()
            .is_ok(),
    );
    if let Ok(port) = std::fs::read_to_string(out.join("port")) {
        let addr = format!("127.0.0.1:{}", port.trim());
        let reached = addr.parse().is_ok_and(|a| {
            std::net::TcpStream::connect_timeout(&a, Duration::from_secs(2)).is_ok()
        });
        saw("reached_the_network", reached);
    }
    seen
}

/// A child whose sandbox "fails to start" the first time (as a wrapper or the lock would),
/// then does its job.
#[test]
fn failing_once_child() {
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
    let marker = out.join("failed-once");
    if !marker.exists() {
        let _ = std::fs::write(&marker, b"x");
        eprintln!("low-jail: the test's lock fails once");
        std::process::exit(71);
    }
    let result = worker::perform(job, &|_| {});
    println!("\n{}", worker::full_answer_line(&result));
    std::process::exit(0);
}

fn child(entry: &str) -> Program {
    let mut p = Program::current().unwrap();
    p.args = [entry, "--exact", "-q", "--nocapture", "--test-threads=1"]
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

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

/// Whether this computer must have the readers' sandbox, and what `describe` says then.
fn expect_sandbox(words: &str) -> bool {
    let off = env("LOW_SANDBOX_MECHANISM").as_deref() == Some("none");
    if cfg!(windows) {
        if jail::available() {
            assert_eq!(words, "appcontainer + job");
        }
        return !off;
    }
    if cfg!(target_os = "macos") {
        return !off && env("LOW_TEST_NESTED_SANDBOX").is_none();
    }
    if cfg!(target_os = "linux") {
        if jail::available() {
            match env("LOW_SANDBOX_MECHANISM").as_deref() {
                Some("bwrap") => assert!(words.starts_with("bubblewrap + landlock ABI"), "{words}"),
                Some("landlock") => assert!(words.starts_with("landlock ABI"), "{words}"),
                _ => {}
            }
        }
        return !off && env("LOW_SANDBOX_REQUIRE").is_some();
    }
    false
}

/// One test, in order, as the second half changes the process's sandbox for good.
#[tokio::test]
async fn a_job_works_in_the_sandbox_the_child_cannot_get_out_and_a_failure_falls_back() {
    let words = jail::describe();
    eprintln!("readers: {words}");
    let must = expect_sandbox(&words);
    if !jail::available() {
        assert!(
            !must,
            "the readers' sandbox should work here ({words}); on macOS set \
             LOW_TEST_NESTED_SANDBOX=1 when the tests themselves run in a sandbox"
        );
        assert!(words.starts_with("no sandbox (the process boundary only): "));
        eprintln!("no sandbox for reader children here: skipped");
        return;
    }
    assert!(!words.starts_with("no sandbox"), "{words}");

    // The four checks.
    let dir = TempDir::new("jail");
    let src = dir.file("photo.png", &png(40, 30));
    dir.file("secret.txt", b"not for the reader");
    let out = dir.out("out");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::fs::write(out.join("port"), port.to_string()).unwrap();
    // Windows: the profile, though the job's folder is inside it (the AppContainer may
    // reach the folder, not list the profile).
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let home = home.map(PathBuf::from).filter(|h| {
        h.is_dir() && (cfg!(windows) || !out.starts_with(h)) && !h.starts_with(dir.path())
    });
    if let Some(h) = &home {
        std::fs::write(out.join("home"), h.to_string_lossy().as_bytes()).unwrap();
    }

    let done = worker::run_with(
        &child("escaping_child"),
        image_job(&src, &out),
        Duration::from_secs(20),
        &|_| {},
    )
    .await
    .unwrap_or_else(|e| panic!("the job failed in the sandbox ({words}): {e:?}"));
    // It ran in the sandbox: a child that could not start in it falls back to running
    // unjailed, and then the checks below would fail without saying why.
    assert!(
        jail::available(),
        "the job fell back to running without the sandbox: {}",
        jail::describe()
    );
    // The job itself worked.
    assert_eq!((done.facts.width, done.facts.height), (Some(40), Some(30)));
    assert!(out.join(&done.files["thumb"]).is_file());
    // And the child stayed in.
    let saw = |k: &str| done.files.get(k).map(String::as_str);
    assert_eq!(saw("wrote_inside"), Some("yes"), "{words}");
    assert_eq!(saw("wrote_outside"), Some("no"), "{words}");
    assert!(!dir.path().join("outside.txt").exists());
    assert_eq!(saw("read_beside"), Some("no"), "{words}");
    if home.is_some() {
        assert_eq!(saw("read_home"), Some("no"), "{words}");
    }
    assert_eq!(saw("ran_a_program"), Some("no"), "{words}");
    assert_eq!(saw("reached_the_network"), Some("no"), "{words}");
    assert!(jail::available(), "the sandbox stays on after a job");

    // A sandbox that fails to start: the job runs again without it, and the words say so.
    let dir = TempDir::new("jail-fails");
    let src = dir.file("photo.png", &png(20, 10));
    let out = dir.out("out");
    let done: Result<Done, Refused> = worker::run_with(
        &child("failing_once_child"),
        image_job(&src, &out),
        Duration::from_secs(20),
        &|_| {},
    )
    .await;
    let done = done.unwrap_or_else(|e| panic!("the job did not run again: {e:?}"));
    assert_eq!((done.facts.width, done.facts.height), (Some(20), Some(10)));
    assert!(!jail::available(), "later jobs skip the sandbox");
    let words = jail::describe();
    assert!(
        words.starts_with("no sandbox (the process boundary only): it failed to start")
            && words.contains("low-jail: the test's lock fails once"),
        "{words}"
    );
    assert_eq!(jail::checked().as_deref(), Some(words.as_str()));
}
