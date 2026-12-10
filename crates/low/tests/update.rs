//! `low update` as a user runs it, against a releases API on 127.0.0.1 (`LOW_API_BASE`):
//! `--check` says whether a newer release exists, and a `low` built from source (this
//! test's) is never replaced. Then for real: this build of `low`, copied into a
//! temporary folder, updates itself from a release v99.0.0 whose archive holds that same
//! program. No network; a temporary `LOW_HOME` and no keychain.

use low_core::update::archive::testing::{gz, tar, zip};
use low_core::update::asset::{archive_name, hex};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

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

/// A releases site on 127.0.0.1 serving `files` by path; anything else is a 404.
fn site(files: HashMap<String, Vec<u8>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    std::thread::spawn(move || {
        for sock in listener.incoming() {
            let Ok(mut sock) = sock else { continue };
            let files = files.clone();
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let head = String::from_utf8_lossy(&head);
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, body) = match files.get(&path) {
                    Some(b) => ("200 OK", b.clone()),
                    None => ("404 Not Found", b"Not Found".to_vec()),
                };
                let reply = format!(
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(reply.as_bytes());
                let _ = sock.write_all(&body);
                let _ = sock.flush();
            });
        }
    });
    base
}

/// Release v99.0.0 of `program` for this computer.
fn release(program: &[u8]) -> HashMap<String, Vec<u8>> {
    let target = low_core::update::target().expect("LOW has a release for this computer");
    let name = archive_name("v99.0.0", target, false);
    let stem = name.trim_end_matches(".tar.gz").trim_end_matches(".zip");
    let entry = format!("{stem}/low{}", std::env::consts::EXE_SUFFIX);
    let archive = if name.ends_with(".zip") {
        zip(&[(entry.as_str(), program)])
    } else {
        gz(&tar(&[(entry.as_str(), program)]))
    };
    let mut files = HashMap::new();
    files.insert(
        "/api/latest".to_string(),
        br#"{"tag_name":"v99.0.0","html_url":"https://example.invalid/releases/tag/v99.0.0"}"#
            .to_vec(),
    );
    files.insert(
        "/r/download/v99.0.0/SHA256SUMS".to_string(),
        format!("{}  {name}\n", hex(&Sha256::digest(&archive))).into_bytes(),
    );
    files.insert(format!("/r/download/v99.0.0/{name}"), archive);
    files
}

fn scratch() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "low-update-e2e-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(&dir).unwrap()
}

fn low_at(exe: &Path, home: &Path, base: &str, args: &[&str]) -> Output {
    Command::new(exe)
        .args(args)
        .env("LOW_HOME", home)
        .env("LOW_KEYCHAIN", "off")
        .env("LOW_API_BASE", format!("{base}/api"))
        .env("LOW_RELEASES_BASE", format!("{base}/r"))
        .env_remove("APPIMAGE")
        .env_remove("HOMEBREW_PREFIX")
        .env_remove("LOW_UPDATE_AS")
        .output()
        .unwrap()
}

#[cfg(unix)]
fn file_id(p: &Path) -> u64 {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(p).unwrap().ino()
}

#[test]
fn low_update_replaces_itself_with_the_release() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_low")).unwrap();
    let dir = scratch();
    let (bin, home) = (dir.join("bin"), dir.join("home"));
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join(format!("low{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&exe, &program).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let base = site(release(&program));
    let version = env!("CARGO_PKG_VERSION");

    let out = low_at(&exe, &home, &base, &["update", "--check"]);
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{said}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        said.contains(&format!("LOW 99.0.0 is available (this is {version})."))
            && said.contains("Run `low update` to install it."),
        "{said}"
    );

    #[cfg(unix)]
    let before = file_id(&exe);
    let out = low_at(&exe, &home, &base, &["update"]);
    let said = String::from_utf8_lossy(&out.stdout);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{said}{err}");
    // The path as `low` resolved it: Windows' temporary folder may be named the short way
    // (`RUNNER~1`) in `exe` and the long way in what `low` prints.
    let installed = said
        .lines()
        .find_map(|l| l.strip_prefix("LOW 99.0.0 is installed: "))
        .unwrap_or_else(|| panic!("{said}"));
    assert!(
        Path::new(installed.trim()).ends_with(Path::new("bin").join(exe.file_name().unwrap())),
        "{said}"
    );
    assert!(
        err.contains(&format!("Updating LOW {version} to 99.0.0")),
        "{err}"
    );
    assert!(err.contains("Downloading low-"), "{err}");
    #[cfg(unix)]
    assert_ne!(file_id(&exe), before, "a new file took its place");
    assert_eq!(std::fs::read(&exe).unwrap(), program);
    // Nothing beside it but what Windows cannot delete while it runs.
    let left: Vec<String> = std::fs::read_dir(&bin)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.ends_with(".exe.old"))
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    let empty = std::fs::read_dir(home.join("cache/update"))
        .map(|r| r.count())
        .unwrap_or(0);
    assert_eq!(empty, 0, "no download is left in the cache");

    // The new one runs, and tidies what Windows left.
    let out = low_at(&exe, &home, &base, &["--version"]);
    assert!(out.status.success());
    let out = low_at(&exe, &home, &base, &["update"]);
    assert!(out.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}
