//! `low update` as a user runs it, against a releases API on 127.0.0.1 (`LOW_API_BASE`):
//! `--check` says whether a newer release exists, and a `low` built from source (this
//! test's) is never replaced. No network; a temporary `LOW_HOME` and no keychain.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::Output;

/// A releases API whose latest release is `tag`; its address. Serves until the test ends.
fn releases(tag: &str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/releases", listener.local_addr().unwrap());
    let body = format!(
        r#"{{"tag_name":"{tag}","html_url":"https://example.invalid/releases/tag/{tag}"}}"#
    );
    std::thread::spawn(move || {
        for mut sock in listener.incoming().flatten() {
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let _ = write!(
                sock,
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn home(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("low-update-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn low(home: &PathBuf, api: &str, args: &[&str]) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_low"))
        .args(args)
        .env("LOW_HOME", home)
        .env("LOW_KEYCHAIN", "off")
        .env("NO_COLOR", "1")
        .env("LOW_API_BASE", api)
        // Never GitHub: a download would go here, and nothing answers.
        .env("LOW_RELEASES_BASE", "http://127.0.0.1:9/releases")
        .env_remove("HOMEBREW_PREFIX")
        .env_remove("APPIMAGE")
        .output()
        .unwrap()
}

fn text(o: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

#[test]
fn check_says_whether_a_newer_release_exists() {
    let home = home("check");
    let o = low(&home, &releases("v99.0.0"), &["update", "--check"]);
    let (out, err) = text(&o);
    assert!(o.status.success(), "{out}{err}");
    assert!(
        out.contains(&format!(
            "LOW 99.0.0 is available (this is {}).",
            env!("CARGO_PKG_VERSION")
        )),
        "{out}"
    );
    assert!(
        out.contains("https://example.invalid/releases/tag/v99.0.0"),
        "{out}"
    );
    // This `low` is cargo's build: it says how to update that instead.
    assert!(out.contains("build from source"), "{out}");

    let o = low(&home, &releases("v0.0.1"), &["update", "--check"]);
    let (out, err) = text(&o);
    assert!(o.status.success(), "{out}{err}");
    assert_eq!(
        out.trim(),
        format!("LOW {} is the latest version.", env!("CARGO_PKG_VERSION"))
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_build_from_source_is_never_replaced() {
    let home = home("source");
    let exe = PathBuf::from(env!("CARGO_BIN_EXE_low"));
    let before = std::fs::metadata(&exe).unwrap().modified().unwrap();
    let o = low(&home, &releases("v99.0.0"), &["update"]);
    let (out, err) = text(&o);
    assert_eq!(o.status.code(), Some(1), "{out}{err}");
    assert!(err.contains("`low update` leaves"), "{err}");
    assert!(err.contains("build from source"), "{err}");
    assert_eq!(std::fs::metadata(&exe).unwrap().modified().unwrap(), before);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_unreachable_releases_page_is_an_error() {
    let home = home("down");
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/releases", l.local_addr().unwrap())
    };
    let o = low(&home, &closed, &["update", "--check"]);
    let (out, err) = text(&o);
    assert_eq!(o.status.code(), Some(1), "{out}{err}");
    assert!(
        err.contains("could not check for updates: LOW could not reach the releases page"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
