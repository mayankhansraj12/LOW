//! Staging and putting updates in place, against releases pages on 127.0.0.1 and in
//! temporary folders: each kind of installation, the download's limits, what is refused,
//! cancelling, and LOW's last step at exit.

// Most of what puts programs in place is tried where a shell script runs as one.
#![cfg_attr(not(unix), allow(unused_imports, dead_code))]

use super::archive::testing::{gz, tar};
use super::asset::{self, hex};
use super::exit::{AtExit, Frontend, State, tidy_folder};
use super::stage::{Progress, Release, StageError, Staged, stage};
use super::tools::{self, Runner};
use super::{Install, Source};
use crate::testserver::{self, Response};
use low_providers::CancellationToken;
use low_types::InstallKind;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const TAG: &str = "v9.9.9";
const TARGET: &str = "x86_64-unknown-linux-gnu";

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "low-stage-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    // Canonical, as `this_exe` gives paths (macOS's /var is /private/var).
    std::fs::canonicalize(&dir).unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// A release whose files are `files` (name → bytes), with `SHA256SUMS` listing each.
fn release_files(files: &[(&str, Vec<u8>)]) -> HashMap<String, Vec<u8>> {
    let mut out = HashMap::new();
    let mut sums = String::new();
    for (name, bytes) in files {
        sums.push_str(&format!("{}  {name}\n", hex(&Sha256::digest(bytes))));
        out.insert(format!("/r/download/{TAG}/{name}"), bytes.clone());
    }
    out.insert(format!("/r/download/{TAG}/SHA256SUMS"), sums.into_bytes());
    out
}

async fn serve(files: HashMap<String, Vec<u8>>) -> testserver::TestServer {
    testserver::serve(move |r| match files.get(&r.path) {
        Some(b) => Response::new(200, b.clone()),
        None => Response::new(404, "Not Found"),
    })
    .await
}

fn release(base: &str) -> Release {
    Release {
        version: TAG.trim_start_matches('v').into(),
        tag: TAG.into(),
        source: Source {
            api: String::new(),
            releases: format!("{base}/r"),
        },
    }
}

fn install(kind: InstallKind, exe: &Path, place: &Path) -> Install {
    Install {
        kind,
        exe: exe.to_path_buf(),
        place: place.to_path_buf(),
        target: TARGET,
    }
}

async fn stage_quiet(
    install: &Install,
    release: &Release,
    cache: &Path,
) -> Result<Staged, StageError> {
    let cancel = CancellationToken::new();
    stage(
        install,
        release,
        cache,
        tools::system(),
        &mut |_| {},
        &cancel,
    )
    .await
}

#[cfg(unix)]
const NEW: &[u8] = b"#!/bin/sh\necho 'low 9.9.9'\n";

fn deb_release() -> HashMap<String, Vec<u8>> {
    release_files(&[(&asset::deb_name(TAG, TARGET), b"a debian package".to_vec())])
}

#[tokio::test]
async fn a_deb_is_downloaded_checked_and_left_with_the_command_that_installs_it() {
    let server = serve(deb_release()).await;
    let home = scratch("deb");
    let cache = home.join("cache");
    let i = install(
        InstallKind::Deb,
        Path::new("/usr/bin/low"),
        Path::new("/usr/bin"),
    );
    let mut seen = Vec::new();
    let cancel = CancellationToken::new();
    let staged = stage(
        &i,
        &release(&server.url),
        &cache,
        tools::system(),
        &mut |p| seen.push(p),
        &cancel,
    )
    .await
    .unwrap();
    let file = cache.join("update").join(asset::deb_name(TAG, TARGET));
    assert_eq!(std::fs::read(&file).unwrap(), b"a debian package");
    assert!(!staged.needs_apply());
    let command = staged.command.clone().unwrap();
    assert!(command.starts_with("sudo apt install "), "{command}");
    assert!(command.contains(&asset::deb_name(TAG, TARGET)), "{command}");
    if cfg!(unix) {
        assert_eq!(command, format!("sudo apt install {}", file.display()));
    }
    assert_eq!(names(&cache.join("update")), [asset::deb_name(TAG, TARGET)]);
    assert!(matches!(&seen[0], Progress::Download { done: 0, .. }));
    assert!(seen.contains(&Progress::Download {
        file: asset::deb_name(TAG, TARGET),
        done: 16,
        total: 16
    }));
    assert_eq!(seen.last(), Some(&Progress::Checking));
    // Only the file names were asked for, with a generic User-Agent.
    for r in server.seen() {
        assert_eq!(r.header("user-agent"), Some("low"), "{r:?}");
        assert!(r.header("cookie").is_none() && r.header("authorization").is_none());
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn a_wrong_checksum_or_a_missing_listing_changes_nothing() {
    let mut files = deb_release();
    files.insert(
        format!("/r/download/{TAG}/SHA256SUMS"),
        format!("{}  {}\n", "0".repeat(64), asset::deb_name(TAG, TARGET)).into_bytes(),
    );
    let server = serve(files).await;
    let home = scratch("sum");
    let cache = home.join("cache");
    let i = install(
        InstallKind::Deb,
        Path::new("/usr/bin/low"),
        Path::new("/usr/bin"),
    );
    let e = stage_quiet(&i, &release(&server.url), &cache)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("does not match SHA256SUMS"), "{e}");
    assert!(e.contains("nothing was changed"), "{e}");
    assert!(names(&cache.join("update")).is_empty(), "no partial file");

    let server = serve(release_files(&[("other.deb", b"x".to_vec())])).await;
    let e = stage_quiet(&i, &release(&server.url), &cache)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("lists no LOW-v9.9.9-linux-x86_64.deb"), "{e}");
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn http_is_refused_except_to_this_computer_and_redirects_too() {
    let home = scratch("http");
    let cache = home.join("cache");
    let i = install(
        InstallKind::Deb,
        Path::new("/usr/bin/low"),
        Path::new("/usr/bin"),
    );
    let e = stage_quiet(&i, &release("http://example.invalid"), &cache)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("only over https"), "{e}");

    // A redirect to plain http elsewhere is not followed.
    let server = testserver::serve(|_| {
        Response::new(302, "").header("location", "http://example.invalid/SHA256SUMS")
    })
    .await;
    let e = stage_quiet(&i, &release(&server.url), &cache)
        .await
        .unwrap_err()
        .to_string();
    assert!(e.contains("somewhere it does not go"), "{e}");
    // A redirect to this computer is.
    let real = serve(deb_release()).await;
    let to = real.url.clone();
    let hop = testserver::serve(move |r| {
        Response::new(302, "").header("location", format!("{to}{}", r.path))
    })
    .await;
    stage_quiet(&i, &release(&hop.url), &cache).await.unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

/// A server that says its file is larger than LOW takes, then sends a little of it.
async fn liar() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    super::fetch::MAX_DOWNLOAD + 1
                );
                let _ = sock.write_all(head.as_bytes()).await;
                let _ = sock.write_all(&[0u8; 1024]).await;
                tokio::time::sleep(Duration::from_secs(5)).await;
            });
        }
    });
    base
}

#[tokio::test]
async fn downloads_have_limits() {
    let client = super::fetch::download_client().unwrap();
    let cancel = CancellationToken::new();
    let base = liar().await;
    let home = scratch("big");
    let dest = home.join("big.bin");
    let e = super::fetch::to_file(
        &client,
        &format!("{base}/big.bin"),
        &dest,
        &"0".repeat(64),
        &mut |_, _| {},
        &cancel,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(e.contains("larger than LOW expects"), "{e}");
    assert!(names(&home).is_empty());
    // SHA256SUMS at most 1 MB.
    let server = testserver::serve(|_| Response::new(200, vec![b'a'; (1 << 20) + 1])).await;
    let e = super::fetch::small(
        &client,
        &format!("{}/SHA256SUMS", server.url),
        super::fetch::MAX_SUMS,
        &cancel,
    )
    .await
    .unwrap_err()
    .to_string();
    assert!(e.contains("SHA256SUMS is larger than LOW expects"), "{e}");
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn a_cancelled_download_leaves_nothing() {
    let name = asset::deb_name(TAG, TARGET);
    let body = vec![7u8; 64 * 1024];
    let files = release_files(&[(&name, body.clone())]);
    let cancel = CancellationToken::new();
    let stop = cancel.clone();
    let server = testserver::serve(move |r| {
        let mut resp = match files.get(&r.path) {
            Some(b) => Response::new(200, b.clone()),
            None => Response::new(404, "Not Found"),
        };
        if r.path.ends_with(".deb") {
            resp.stall_after = Some(1000);
            let stop = stop.clone();
            resp.on_stall = Some(Arc::new(move || stop.cancel()));
        }
        resp
    })
    .await;
    let home = scratch("cancel");
    let cache = home.join("cache");
    let i = install(
        InstallKind::Deb,
        Path::new("/usr/bin/low"),
        Path::new("/usr/bin"),
    );
    let e = stage(
        &i,
        &release(&server.url),
        &cache,
        tools::system(),
        &mut |_| {},
        &cancel,
    )
    .await
    .unwrap_err();
    assert_eq!(e, StageError::Cancelled);
    assert_eq!(e.to_string(), "Cancelled.");
    assert!(names(&cache.join("update")).is_empty(), "no partial file");
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
fn archive_release(program: &[u8], app: bool) -> HashMap<String, Vec<u8>> {
    let name = asset::archive_name(TAG, TARGET, app);
    let stem = name.trim_end_matches(".tar.gz");
    let low = format!("{stem}/low");
    let low_app = format!("{stem}/low-app");
    let mut entries: Vec<(&str, &[u8])> = vec![(low.as_str(), program)];
    if app {
        entries.push((low_app.as_str(), b"new app"));
    }
    release_files(&[(&name, gz(&tar(&entries)))])
}

#[cfg(unix)]
#[tokio::test]
async fn an_archive_is_staged_beside_and_put_in_place_at_exit_with_its_note() {
    let server = serve(archive_release(NEW, true)).await;
    let home = scratch("archive");
    let (bin, cache, state_dir) = (home.join("bin"), home.join("cache"), home.join("state"));
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("low");
    std::fs::write(&exe, "old").unwrap();
    std::fs::write(bin.join("low-app"), "old app").unwrap();
    let i = install(InstallKind::Archive, &exe, &bin);
    let staged = stage_quiet(&i, &release(&server.url), &cache)
        .await
        .unwrap();
    // Nothing changed yet: the new programs wait beside the old ones.
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    let pid = std::process::id();
    assert_eq!(
        names(&bin),
        [
            format!(".LOW-update-{pid}-low"),
            format!(".LOW-update-{pid}-low-app"),
            "low".into(),
            "low-app".into()
        ]
    );
    assert!(
        names(&cache.join("update")).is_empty(),
        "the archive is gone"
    );
    assert_eq!(staged.version, "9.9.9");

    let state = State::new();
    state.set_frontend(Frontend::Terminal);
    assert!(!state.ask_restart(), "nothing is ready yet");
    state.set_ready(staged, state_dir.join(super::RESULT_FILE));
    assert_eq!(state.ready().as_deref(), Some("9.9.9"));
    assert!(state.ask_restart());
    let done = state.at_exit(AtExit::default()).unwrap();
    assert_eq!(done.result.to, "9.9.9");
    assert_eq!(done.result.from, super::current());
    assert_eq!(done.result.error, None);
    assert!(done.relaunch);
    assert_eq!(done.exe, exe, "the terminal starts the new low");
    assert_eq!(std::fs::read(&exe).unwrap(), NEW);
    assert_eq!(std::fs::read(bin.join("low-app")).unwrap(), b"new app");
    assert_eq!(names(&bin), ["low", "low-app"], "nothing left beside");
    assert!(state.at_exit(AtExit::default()).is_none(), "once");

    // The note, once.
    let note = super::take_result(&state_dir).unwrap();
    assert_eq!(note, done.result);
    assert_eq!(super::take_result(&state_dir), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[tokio::test]
async fn a_failed_apply_keeps_the_old_version_and_says_why() {
    let server = serve(archive_release(NEW, false)).await;
    let home = scratch("fail");
    let (bin, cache, state_dir) = (home.join("bin"), home.join("cache"), home.join("state"));
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join("low");
    std::fs::write(&exe, "old").unwrap();
    let i = install(InstallKind::Archive, &exe, &bin);
    let staged = stage_quiet(&i, &release(&server.url), &cache)
        .await
        .unwrap();
    // Something removed the new program before LOW quit.
    for (new, _) in match &staged.plan {
        super::stage::Plan::Files(f) => f.clone(),
        _ => unreachable!(),
    } {
        std::fs::remove_file(new).unwrap();
    }
    let state = State::new();
    state.set_ready(staged, state_dir.join(super::RESULT_FILE));
    let done = state.at_exit(AtExit::default()).unwrap();
    assert!(!done.relaunch);
    assert_eq!(done.result.to, done.result.from);
    let e = done.result.error.clone().unwrap();
    assert!(e.contains("The old version stays"), "{e}");
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    assert_eq!(names(&bin), ["low"]);
    assert_eq!(super::take_result(&state_dir), Some(done.result));
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[tokio::test]
async fn an_appimage_is_downloaded_beside_itself_with_its_mode() {
    use std::os::unix::fs::PermissionsExt;
    let name = asset::appimage_name(TAG, TARGET);
    let server = serve(release_files(&[(&name, b"new image".to_vec())])).await;
    let home = scratch("appimage");
    let image = home.join("LOW.AppImage");
    std::fs::write(&image, "old image").unwrap();
    std::fs::set_permissions(&image, std::fs::Permissions::from_mode(0o750)).unwrap();
    let i = install(
        InstallKind::AppImage,
        Path::new("/tmp/.mount_x/usr/bin/low-app"),
        &image,
    );
    let staged = stage_quiet(&i, &release(&server.url), &home.join("cache"))
        .await
        .unwrap();
    let beside = home.join(format!(".LOW-update-{}.AppImage", std::process::id()));
    assert_eq!(std::fs::read(&beside).unwrap(), b"new image");
    assert_eq!(
        std::fs::metadata(&beside).unwrap().permissions().mode() & 0o777,
        0o750
    );
    assert_eq!(std::fs::read(&image).unwrap(), b"old image");
    let done = super::apply(&staged, &tools::System).unwrap();
    assert_eq!(done, std::slice::from_ref(&image));
    assert_eq!(std::fs::read(&image).unwrap(), b"new image");
    assert_eq!(names(&home), ["LOW.AppImage"], "nothing left beside");
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn at_exit_waits_for_the_app_to_exit() {
    let home = scratch("wait");
    let dir = home.join("bin");
    std::fs::create_dir_all(&dir).unwrap();
    let new = dir.join(".LOW-update-1-low");
    std::fs::write(&new, "new").unwrap();
    std::fs::write(dir.join("low"), "old").unwrap();
    let staged = Staged {
        from: "1.0.0".into(),
        version: "2.0.0".into(),
        kind: InstallKind::Archive,
        place: dir.clone(),
        exe: dir.join("low"),
        command: None,
        plan: super::stage::Plan::Files(vec![(new, dir.join("low"))]),
    };
    let state = State::new();
    state.set_ready(staged, home.join("state").join(super::RESULT_FILE));
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("1")
        .spawn()
        .unwrap();
    let pid = child.id();
    // Reap it when it exits, as its parent would.
    let reaper = std::thread::spawn(move || child.wait());
    let t = std::time::Instant::now();
    let done = state
        .at_exit(AtExit {
            after_pid: Some(pid),
        })
        .unwrap();
    assert!(
        t.elapsed() >= Duration::from_millis(800),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(done.result.to, "2.0.0");
    assert_eq!(std::fs::read(dir.join("low")).unwrap(), b"new");
    reaper.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn an_old_note_is_dropped_and_read_once() {
    let home = scratch("note");
    let file = home.join(super::RESULT_FILE);
    std::fs::write(&file, r#"{"from":"1.0.0","to":"2.0.0"}"#).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(super::take_result(&home), None);
    assert!(!file.exists(), "dropped");
    std::fs::write(&file, r#"{"from":"1.0.0","to":"1.0.0","error":"no"}"#).unwrap();
    let r = super::take_result(&home).unwrap();
    assert_eq!(r.error.as_deref(), Some("no"));
    assert_eq!(super::take_result(&home), None);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn leftovers_of_processes_that_are_gone_are_tidied() {
    let home = scratch("tidy");
    // A pid that cannot be running.
    let gone = u32::MAX - 7;
    let me = std::process::id();
    for f in [
        format!(".LOW-update-{gone}-low"),
        format!(".LOW-update-{gone}.AppImage"),
        format!(".LOW-update-probe-{gone}-1"),
        format!(".LOW-update-{me}-low"),
        "low".into(),
        ".LOW-update-x".into(),
    ] {
        std::fs::write(home.join(f), "x").unwrap();
    }
    std::fs::create_dir_all(home.join(format!(".LOW-update-{gone}-5/LOW.app"))).unwrap();
    tidy_folder(&home);
    assert_eq!(
        names(&home),
        [
            format!(".LOW-update-{me}-low"),
            ".LOW-update-x".into(),
            "low".into()
        ]
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A runner that answers from a script and keeps what it was asked.
struct Fake {
    answers: Mutex<Vec<(i32, &'static str)>>,
    asked: Mutex<Vec<Vec<String>>>,
}

impl Fake {
    fn new(answers: Vec<(i32, &'static str)>) -> Self {
        Self {
            answers: Mutex::new(answers),
            asked: Mutex::new(Vec::new()),
        }
    }
}

fn status(code: i32) -> std::process::ExitStatus {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(code << 8)
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::ExitStatusExt;
        std::process::ExitStatus::from_raw(code as u32)
    }
}

impl Runner for Fake {
    fn run(&self, program: &Path, args: &[OsString]) -> std::io::Result<Output> {
        let mut line = vec![program.display().to_string()];
        line.extend(args.iter().map(|a| a.to_string_lossy().into_owned()));
        self.asked.lock().unwrap().push(line);
        let mut a = self.answers.lock().unwrap();
        let (code, out) = if a.is_empty() { (0, "") } else { a.remove(0) };
        Ok(Output {
            status: status(code),
            stdout: out.as_bytes().to_vec(),
            stderr: Vec::new(),
        })
    }
}

#[test]
fn windows_list_of_apps_learns_the_version_only_for_its_own_folder() {
    let dir = Path::new(r"C:\Users\me\AppData\Local\Programs\LOW");
    let query = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\LOW\r\n    InstallLocation    REG_SZ    C:\\Users\\me\\AppData\\Local\\Programs\\LOW\r\n";
    let fake = Fake::new(vec![(0, query), (0, "")]);
    assert!(super::apply::note_version(&fake, dir, "9.9.9"));
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 2);
    assert!(asked[0][0].ends_with("reg.exe"));
    assert_eq!(
        &asked[0][1..3],
        [
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LOW"
        ]
    );
    assert_eq!(
        &asked[1][1..],
        [
            "add",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LOW",
            "/v",
            "DisplayVersion",
            "/d",
            "9.9.9",
            "/f"
        ]
    );
    // Another folder's entry is left alone.
    let fake = Fake::new(vec![(0, query)]);
    assert!(!super::apply::note_version(
        &fake,
        Path::new(r"D:\Tools\LOW"),
        "9.9.9"
    ));
    assert_eq!(fake.asked.lock().unwrap().len(), 1);
    // No entry at all.
    let fake = Fake::new(vec![(1, "")]);
    assert!(!super::apply::note_version(&fake, dir, "9.9.9"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_disk_image_that_will_not_open_or_holds_no_app_changes_nothing() {
    let home = scratch("dmgfake");
    let apps = home.join("Applications");
    let bundle = apps.join("LOW.app");
    std::fs::create_dir_all(bundle.join("Contents")).unwrap();
    let dmg = home.join("cache/LOW.dmg");
    std::fs::create_dir_all(dmg.parent().unwrap()).unwrap();
    std::fs::write(&dmg, "image").unwrap();
    // hdiutil refuses.
    let fake = Fake::new(vec![(1, "")]);
    let e = super::mac::stage_dmg(&fake, &dmg, &bundle, "9.9.9").unwrap_err();
    assert!(
        e.contains("could not open") && e.contains("nothing was changed"),
        "{e}"
    );
    assert_eq!(names(&apps), ["LOW.app"]);
    // Attached, but empty: it is still detached.
    let fake = Fake::new(vec![(0, "")]);
    let e = super::mac::stage_dmg(&fake, &dmg, &bundle, "9.9.9").unwrap_err();
    assert!(e.contains("holds no app"), "{e}");
    let asked = fake.asked.lock().unwrap().clone();
    assert_eq!(asked[0][0], tools::HDIUTIL);
    assert_eq!(
        &asked[0][1..6],
        [
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint"
        ]
    );
    assert_eq!(asked.last().unwrap()[1], "detach");
    assert_eq!(names(&apps), ["LOW.app"]);
    assert_eq!(
        names(&home.join("cache")),
        ["LOW.dmg"],
        "no mount folder left"
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// A real LOW.app in a real disk image: signed ad hoc, attached with hdiutil, copied
/// with ditto, checked with codesign, then swapped in place of the installed one.
#[cfg(target_os = "macos")]
mod mac_app {
    use super::*;
    use std::process::Command;

    fn run(cmd: &mut Command) {
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{cmd:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn plist(version: &str) -> String {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>CFBundleExecutable</key><string>LOW</string>\n<key>CFBundleIdentifier</key><string>io.github.test.low</string>\n<key>CFBundleName</key><string>LOW</string>\n<key>CFBundlePackageType</key><string>APPL</string>\n<key>CFBundleShortVersionString</key><string>{version}</string>\n<key>CFBundleVersion</key><string>{version}</string>\n<key>LSMinimumSystemVersion</key><string>11.0</string>\n</dict></plist>\n"
        )
    }

    /// A tiny program: prints `low <version>`.
    fn program(dir: &Path, version: &str, out: &Path) {
        let src = dir.join(format!("p-{}.c", fastrand::u32(..)));
        std::fs::write(
            &src,
            format!("#include <stdio.h>\nint main(void){{puts(\"low {version}\");return 0;}}\n"),
        )
        .unwrap();
        run(Command::new("cc").arg(&src).arg("-o").arg(out));
        let _ = std::fs::remove_file(src);
    }

    /// LOW.app at `version` in `at`, signed ad hoc.
    fn app(work: &Path, at: &Path, version: &str) {
        let c = at.join("Contents");
        std::fs::create_dir_all(c.join("MacOS")).unwrap();
        std::fs::create_dir_all(c.join("Helpers")).unwrap();
        std::fs::create_dir_all(c.join("Resources")).unwrap();
        std::fs::write(c.join("Info.plist"), plist(version)).unwrap();
        std::fs::write(c.join("Resources/notes.txt"), "notes").unwrap();
        program(work, version, &c.join("MacOS/LOW"));
        program(work, version, &c.join("Helpers/low"));
        run(Command::new(tools::CODESIGN)
            .args(["--force", "--deep", "--sign", "-"])
            .arg(at));
    }

    fn dmg(work: &Path, app_dir: &Path, out: &Path) {
        run(Command::new(tools::HDIUTIL)
            .args([
                "create",
                "-quiet",
                "-volname",
                "LOW",
                "-fs",
                "HFS+",
                "-srcfolder",
            ])
            .arg(app_dir)
            .args(["-ov", "-format", "UDZO"])
            .arg(out));
        let _ = work;
    }

    #[tokio::test]
    async fn a_new_app_from_its_disk_image_is_swapped_in_and_a_tampered_one_refused() {
        if !Path::new(tools::HDIUTIL).exists() {
            return;
        }
        let home = scratch("macapp");
        let work = home.join("work");
        let apps = home.join("Applications");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&apps).unwrap();
        let bundle = apps.join("LOW.app");
        app(&work, &bundle, "1.0.0");

        // The release's disk image, and a tampered one.
        let good_src = work.join("good");
        app(&work, &good_src.join("LOW.app"), "9.9.9");
        let bad_src = work.join("bad");
        app(&work, &bad_src.join("LOW.app"), "9.9.9");
        std::fs::write(
            bad_src.join("LOW.app/Contents/Resources/notes.txt"),
            "changed",
        )
        .unwrap();
        let good = work.join("good.dmg");
        let bad = work.join("bad.dmg");
        dmg(&work, &good_src, &good);
        dmg(&work, &bad_src, &bad);

        let name = asset::dmg_name(TAG);
        let i = Install {
            kind: InstallKind::MacApp,
            exe: bundle.join("Contents/Helpers/low"),
            place: bundle.clone(),
            target: "aarch64-apple-darwin",
        };
        let cache = home.join("cache");

        let server = serve(release_files(&[(&name, std::fs::read(&bad).unwrap())])).await;
        let e = stage_quiet(&i, &release(&server.url), &cache)
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("signature is not valid"), "{e}");
        assert_eq!(names(&apps), ["LOW.app"], "nothing beside");
        assert!(names(&cache.join("update")).is_empty());

        let server = serve(release_files(&[(&name, std::fs::read(&good).unwrap())])).await;
        let staged = stage_quiet(&i, &release(&server.url), &cache)
            .await
            .unwrap();
        let listed = names(&apps);
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert!(listed[0].starts_with(".LOW-update-"), "{listed:?}");
        assert!(
            std::fs::read_to_string(bundle.join("Contents/Info.plist"))
                .unwrap()
                .contains("1.0.0"),
            "the installed app is untouched until exit"
        );
        // The disk image is detached and gone.
        assert!(names(&cache.join("update")).is_empty());

        let state = State::new();
        state.set_frontend(Frontend::MacHost);
        let opened = Arc::new(Fake::new(vec![]));
        state.set_runner(Some(opened.clone()));
        state.set_ready(staged, home.join("state").join(super::super::RESULT_FILE));
        assert!(state.ask_restart());
        let done = state.at_exit(AtExit::default()).unwrap();
        assert_eq!(done.result.error, None);
        assert_eq!(done.result.to, "9.9.9");
        assert_eq!(done.exe, bundle);
        assert!(
            std::fs::read_to_string(bundle.join("Contents/Info.plist"))
                .unwrap()
                .contains("9.9.9")
        );
        assert_eq!(names(&apps), ["LOW.app"], "the old app is gone");
        let asked = opened.asked.lock().unwrap().clone();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0][0], tools::OPEN);
        assert_eq!(asked[0][1], "-n");
        assert_eq!(asked[0].last().unwrap(), &bundle.display().to_string());
        run(Command::new(tools::CODESIGN)
            .args(["--verify", "--deep", "--strict"])
            .arg(&bundle));
        let _ = std::fs::remove_dir_all(&home);
    }
}
