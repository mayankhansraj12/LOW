//! "Check for updates" (docs/updates.md) against a releases page on 127.0.0.1: one request
//! per check with `User-Agent: low` and nothing else of this computer, none from a host
//! that opens sessions and idles, versions compared as dotted numbers, no redirect
//! followed, the built-in address, and no address meaning no request. Then the update
//! job: the release got ready beside a `low` in a temporary folder, put in place at exit,
//! and the note of how it went read once; cancelling leaves nothing. No network.

use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::secrets::MemoryKeyStore;
use low_core::update::{self, AtExit, State};
use low_core::wiring::{ModelRequest, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{
    AppEvent, InstallKind, InstallUpdate, JobEvent, JobId, JobSpec, OpenSession, ProviderKind,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Checks and update jobs share the process's update state ([`State::global`]): one test
/// at a time.
static GLOBAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A releases page: answers every request with `answer`, and keeps each request's head.
struct Releases {
    base: String,
    seen: Arc<Mutex<Vec<String>>>,
}

async fn releases(answer: String) -> Releases {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!(
        "http://{}/repos/low/low/releases",
        listener.local_addr().unwrap()
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let s = s.clone();
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                s.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&head).into_owned());
                let _ = sock.write_all(answer.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    Releases { base, seen }
}

fn json_answer(body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn release(tag: &str) -> String {
    json_answer(&format!(
        "{{\"tag_name\":\"{tag}\",\"html_url\":\"https://example.invalid/releases/tag/{tag}\",\
         \"assets\":[],\"body\":\"Notes\"}}"
    ))
}

fn home(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "low-updates-{tag}-{}-{}",
        std::process::id(),
        fastrand::u32(..)
    ));
    std::fs::create_dir_all(home.join("config")).unwrap();
    std::fs::write(
        home.join("config/config.toml"),
        "default_model = \"mock/mock-model\"\n",
    )
    .unwrap();
    home
}

/// A host whose sessions answer from a `MockProvider`, asking `api` for releases.
fn start_host(home: &std::path::Path, api: Option<String>) -> Host {
    start_with_events(home, api).0
}

fn start_with_events(
    home: &std::path::Path,
    api: Option<String>,
) -> (Host, tokio::sync::mpsc::UnboundedReceiver<AppEvent>) {
    let h = home.to_path_buf();
    let paths = Paths::from_env(move |k| (k == "LOW_HOME").then(|| h.clone()), None);
    let mut cfg = HostConfig::new(paths);
    cfg.key_store = Some(Arc::new(MemoryKeyStore::new()));
    cfg.update_api = api;
    cfg.targets = Some(Arc::new(|_req: &ModelRequest| {
        Ok(Target {
            provider: Arc::new(MockProvider::new([MockReply::text("Hello.")])),
            model: "mock-model".into(),
            kind: ProviderKind::Mock,
            label: "mock/mock-model".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: Some(1000.0),
            server: None,
            owned_server: None,
            pricing: None,
        })
    }));
    Host::start(cfg)
}

#[tokio::test]
async fn one_request_per_check_with_a_generic_user_agent_and_none_while_idle() {
    let _one = GLOBAL.lock().await;
    let page = releases(release("v99.0.0")).await;
    let home = home("one");
    let host = start_host(&home, Some(page.base.clone()));
    assert!(host.has_releases());

    // Open a session and idle: nothing asks the releases page.
    let dir = home.join("proj");
    std::fs::create_dir_all(&dir).unwrap();
    let project = host.add_project(&dir).unwrap().id;
    let _session = host
        .open(OpenSession::New {
            profile: None,
            project,
            model: None,
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(
        page.seen.lock().unwrap().is_empty(),
        "no request on its own"
    );

    // One click, one request.
    let info = host.check_updates().await.unwrap();
    assert_eq!(info.current, env!("CARGO_PKG_VERSION"));
    assert_eq!(info.latest.as_deref(), Some("99.0.0"));
    assert_eq!(
        info.url.as_deref(),
        Some("https://example.invalid/releases/tag/v99.0.0")
    );
    let seen = page.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let head = seen[0].to_ascii_lowercase();
    assert!(
        head.starts_with("get /repos/low/low/releases/latest http/1.1\r\n"),
        "{head}"
    );
    let lines: Vec<&str> = head.lines().collect();
    assert!(lines.contains(&"user-agent: low"), "{head}");
    assert!(
        lines.contains(&"accept: application/vnd.github+json"),
        "{head}"
    );
    for never in ["cookie:", "authorization:", env!("CARGO_PKG_VERSION")] {
        assert!(!head.contains(never), "the request carries {never}: {head}");
    }
    let os = std::env::consts::OS;
    assert!(!head.contains(os), "the request names the OS: {head}");

    host.check_updates().await.unwrap();
    assert_eq!(
        page.seen.lock().unwrap().len(),
        2,
        "a second click, a second request"
    );
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn the_same_or_an_older_release_means_this_version_is_the_latest() {
    let _one = GLOBAL.lock().await;
    let current = env!("CARGO_PKG_VERSION");
    let home = home("same");
    for (tag, latest) in [
        (format!("v{current}"), current.to_string()),
        (current.to_string(), current.to_string()),
        ("v0.0.1".to_string(), current.to_string()),
    ] {
        let page = releases(release(&tag)).await;
        let host = start_host(&home, Some(page.base.clone()));
        let info = host.check_updates().await.unwrap();
        assert_eq!(info.latest.as_deref(), Some(latest.as_str()), "{tag}");
        host.shutdown().await;
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn failures_say_why_and_a_redirect_is_not_followed() {
    let _one = GLOBAL.lock().await;
    let home = home("fail");
    let page = releases(
        "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .into(),
    )
    .await;
    let host = start_host(&home, Some(page.base.clone()));
    let e = host.check_updates().await.unwrap_err().to_string();
    assert_eq!(e, "the releases page answered 500");
    host.shutdown().await;

    let elsewhere = releases(release("v99.0.0")).await;
    let page = releases(format!(
        "HTTP/1.1 302 Found\r\nLocation: {}/latest\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        elsewhere.base
    ))
    .await;
    let host = start_host(&home, Some(page.base.clone()));
    let e = host.check_updates().await.unwrap_err().to_string();
    assert_eq!(e, "the releases page sent LOW somewhere else");
    assert!(elsewhere.seen.lock().unwrap().is_empty());
    host.shutdown().await;

    let page = releases(json_answer("{\"message\":\"Not Found\"}")).await;
    let host = start_host(&home, Some(page.base.clone()));
    let e = host.check_updates().await.unwrap_err().to_string();
    assert_eq!(e, "the release has no tag_name");
    host.shutdown().await;

    // Nobody listens: the check fails and says so.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}/releases", l.local_addr().unwrap())
    };
    let host = start_host(&home, Some(closed));
    let e = host.check_updates().await.unwrap_err().to_string();
    assert_eq!(e, "LOW could not reach the releases page");
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn the_releases_address_is_built_in_and_none_asks_nobody() {
    let _one = GLOBAL.lock().await;
    // LOW's public releases API: a host without an override has an address to ask.
    assert_eq!(
        low_core::update::RELEASES_API,
        Some("https://api.github.com/repos/mayankhansraj12/LOW/releases")
    );
    let home = home("none");
    let host = start_host(&home, None);
    assert!(host.has_releases());
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
    // No address at all: no request, and the error says so.
    low_providers::http::install_crypto();
    let client = reqwest::Client::new();
    assert_eq!(
        low_core::update::check(&client, None).await.unwrap_err(),
        low_core::update::UpdateError::NoAddress
    );
}

/// A releases site: `files` by path (the API's `…/latest` among them), anything else a
/// 404. With `stall`, a file ending so sends its first 1000 bytes and then nothing.
async fn site(files: HashMap<String, Vec<u8>>, stall: Option<&'static str>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let files = Arc::new(files);
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let files = files.clone();
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match sock.read(&mut buf).await {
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
                let _ = sock.write_all(reply.as_bytes()).await;
                if stall.is_some_and(|s| path.ends_with(s)) {
                    let _ = sock.write_all(&body[..1000.min(body.len())]).await;
                    let _ = sock.flush().await;
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return;
                }
                let _ = sock.write_all(&body).await;
                let _ = sock.shutdown().await;
            });
        }
    });
    base
}

const NEW: &[u8] = b"#!/bin/sh\necho 'low 99.0.0'\n";

/// Release v99.0.0 for this computer: the API's answer, `SHA256SUMS` and the archive
/// holding `program`, as `low` in `low-lite-v99.0.0-<target>`.
fn release_v99(program: &[u8]) -> (HashMap<String, Vec<u8>>, String) {
    use low_core::update::archive::testing::{gz, tar};
    use sha2::{Digest, Sha256};
    let target = update::target().unwrap();
    let name = update::asset::archive_name("v99.0.0", target, false);
    let stem = name.trim_end_matches(".tar.gz").trim_end_matches(".zip");
    let entry = format!("{stem}/low{}", std::env::consts::EXE_SUFFIX);
    // Pad it, so a download takes more than one read.
    let mut padded = program.to_vec();
    padded.extend(std::iter::repeat_n(b'\n', 200_000));
    let archive = if name.ends_with(".zip") {
        update::archive::testing::zip(&[(entry.as_str(), padded.as_slice())])
    } else {
        gz(&tar(&[(entry.as_str(), padded.as_slice())]))
    };
    let sum = update::asset::hex(&Sha256::digest(&archive));
    let mut files = HashMap::new();
    files.insert(
        "/api/latest".to_string(),
        br#"{"tag_name":"v99.0.0","html_url":"https://example.invalid/releases/tag/v99.0.0"}"#
            .to_vec(),
    );
    files.insert(
        "/r/download/v99.0.0/SHA256SUMS".to_string(),
        format!("{sum}  {name}\n").into_bytes(),
    );
    files.insert(format!("/r/download/v99.0.0/{name}"), archive);
    (files, name)
}

/// The events of job `id`, through `Finished`.
async fn job_events(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<AppEvent>,
    id: JobId,
    mut each: impl FnMut(&JobEvent),
) -> Vec<JobEvent> {
    let mut out = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(e) = rx.recv().await {
            if let AppEvent::Job { id: got, event } = e
                && got == id
            {
                each(&event);
                let done = matches!(event, JobEvent::Finished { .. });
                out.push(event);
                if done {
                    break;
                }
            }
        }
    })
    .await
    .expect("the job finished in time");
    out
}

/// Check against `base`'s API, and download from it too.
async fn check_at(host: &Host, base: &str) -> low_types::UpdateInfo {
    let info = host.check_updates().await.unwrap();
    let state = State::global();
    let mut found = state.found().expect("a newer release is remembered");
    assert_eq!(
        (found.version.as_str(), found.tag.as_str()),
        ("99.0.0", "v99.0.0")
    );
    found.source.releases = format!("{base}/r");
    state.set_found(Some(found));
    info
}

fn bin_with_low(home: &std::path::Path) -> (PathBuf, PathBuf) {
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = bin.join(format!("low{}", std::env::consts::EXE_SUFFIX));
    std::fs::write(&exe, "old").unwrap();
    let bin = std::fs::canonicalize(&bin).unwrap();
    let exe = bin.join(exe.file_name().unwrap());
    (bin, exe)
}

fn names(dir: &std::path::Path) -> Vec<String> {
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

#[cfg(unix)]
#[tokio::test]
async fn an_update_job_gets_the_release_ready_and_it_is_put_in_place_at_exit() {
    let _one = GLOBAL.lock().await;
    let home = home("job");
    let (bin, exe) = bin_with_low(&home);
    let (files, name) = release_v99(NEW);
    let base = site(files, None).await;
    let state = State::global();
    state.set_exe(Some(exe.clone()));
    state.set_frontend(update::Frontend::Terminal);
    let (host, mut rx) = start_with_events(&home, Some(format!("{base}/api")));

    let info = check_at(&host, &base).await;
    assert_eq!(info.latest.as_deref(), Some("99.0.0"));
    assert_eq!(
        info.install,
        Some(InstallUpdate::Own {
            kind: InstallKind::Archive,
            asks_password: false
        })
    );
    assert!(host.restart_after_update().is_err(), "nothing is ready yet");
    assert_eq!(host.update_ready(), None);

    let id = host.start_job(JobSpec::Update);
    let mut notes = Vec::new();
    let mut last_done = 0;
    let events = job_events(&mut rx, id, |e| {
        if let JobEvent::Progress { done, note, .. } = e {
            assert!(*done >= last_done, "progress never goes down");
            last_done = *done;
            if notes.last() != Some(note) {
                notes.push(note.clone());
            }
        }
    })
    .await;
    let Some(JobEvent::Finished { ok, message, data }) = events.last() else {
        panic!("{events:?}");
    };
    assert!(*ok, "{message}");
    assert_eq!(message, "LOW 99.0.0 is ready. Restart LOW to finish.");
    let done: low_types::UpdateDone = serde_json::from_value(data.clone().unwrap()).unwrap();
    assert_eq!(
        done,
        low_types::UpdateDone {
            version: "99.0.0".into(),
            command: None
        }
    );
    assert_eq!(
        notes,
        [
            format!("Downloading {name}"),
            "Checking the download".into(),
            "Getting LOW 99.0.0 ready".into()
        ]
    );
    // Nothing changed while LOW runs.
    assert_eq!(std::fs::read(&exe).unwrap(), b"old");
    assert_eq!(host.update_ready().as_deref(), Some("99.0.0"));
    // Starting it again says it is ready.
    let again = host.start_job(JobSpec::Update);
    let events = job_events(&mut rx, again, |_| {}).await;
    assert!(
        matches!(events.last(), Some(JobEvent::Finished { ok: true, .. })),
        "{events:?}"
    );
    host.restart_after_update().unwrap();
    host.shutdown().await;

    // LOW quits: the update goes in place, and the terminal starts the new `low`.
    let finished = update::at_exit(AtExit::default()).unwrap();
    assert!(finished.relaunch);
    assert_eq!(finished.exe, exe);
    assert_eq!(finished.result.to, "99.0.0");
    assert!(std::fs::read(&exe).unwrap().starts_with(NEW));
    assert_eq!(names(&bin), ["low"]);
    assert!(update::at_exit(AtExit::default()).is_none());

    // The next LOW is told once.
    let host = start_host(&home, None);
    let r = host.take_update_result().unwrap();
    assert_eq!(
        (r.from.as_str(), r.to.as_str(), r.error),
        (env!("CARGO_PKG_VERSION"), "99.0.0", None)
    );
    assert_eq!(host.take_update_result(), None);
    host.shutdown().await;
    state.set_exe(None);
    state.set_found(None);
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn a_cancelled_update_leaves_nothing_and_another_install_says_why_not() {
    let _one = GLOBAL.lock().await;
    let home = home("cancel");
    let (bin, exe) = bin_with_low(&home);
    let (files, _) = release_v99(NEW);
    let base = site(files, Some(if cfg!(windows) { ".zip" } else { ".tar.gz" })).await;
    let state = State::global();
    state.set_exe(Some(exe.clone()));
    let (host, mut rx) = start_with_events(&home, Some(format!("{base}/api")));
    check_at(&host, &base).await;
    let id = host.start_job(JobSpec::Update);
    let h = host.clone();
    let events = job_events(&mut rx, id, move |e| {
        if matches!(e, JobEvent::Progress { note, .. } if note.starts_with("Downloading")) {
            h.cancel_job(id);
        }
    })
    .await;
    assert!(
        matches!(events.last(), Some(JobEvent::Finished { ok: false, message, .. }) if message == "Cancelled."),
        "{events:?}"
    );
    assert_eq!(host.update_ready(), None);
    assert_eq!(names(&bin), [exe.file_name().unwrap().to_string_lossy()]);
    assert!(
        names(&home.join("cache/update")).is_empty(),
        "no partial file"
    );
    assert!(update::at_exit(AtExit::default()).is_none());

    // A Homebrew `low`: the job says what to run instead.
    state.set_exe(Some(PathBuf::from("/opt/homebrew/bin/low")));
    let info = host.check_updates().await.unwrap();
    assert!(
        matches!(&info.install, Some(InstallUpdate::Other { kind: InstallKind::Homebrew, command: Some(c), .. }) if c == "brew upgrade low"),
        "{info:?}"
    );
    let id = host.start_job(JobSpec::Update);
    let events = job_events(&mut rx, id, |_| {}).await;
    assert!(
        matches!(events.last(), Some(JobEvent::Finished { ok: false, message, .. }) if message.contains("brew upgrade low")),
        "{events:?}"
    );
    host.shutdown().await;
    state.set_exe(None);
    state.set_found(None);
    let _ = std::fs::remove_dir_all(&home);
}

#[tokio::test]
async fn update_as_compares_with_another_version_and_plain_http_elsewhere_is_refused() {
    let _one = GLOBAL.lock().await;
    let home = home("as");
    let current = env!("CARGO_PKG_VERSION");
    let page = releases(release(&format!("v{current}"))).await;
    let host = start_host(&home, Some(page.base.clone()));
    let info = host.check_updates().await.unwrap();
    assert_eq!(info.latest.as_deref(), Some(current));
    assert_eq!(info.install, None);
    assert!(State::global().found().is_none());
    // As if this were 0.0.1: the same release is newer, and the check says so, so the
    // apps offer Update.
    // SAFETY: the other tests here wait for GLOBAL, and nothing else reads it meanwhile.
    unsafe { std::env::set_var("LOW_UPDATE_AS", "0.0.1") };
    let info = host.check_updates().await;
    unsafe { std::env::remove_var("LOW_UPDATE_AS") };
    let info = info.unwrap();
    assert_eq!(info.current, "0.0.1");
    assert_eq!(info.latest.as_deref(), Some(current));
    assert!(info.install.is_some());
    assert_eq!(
        State::global().found().map(|r| r.version),
        Some(current.to_string())
    );
    State::global().set_found(None);
    host.shutdown().await;

    let host = start_host(&home, Some("http://example.invalid/releases".into()));
    let e = host.check_updates().await.unwrap_err().to_string();
    assert_eq!(e, "LOW asks for releases only over https");
    host.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}
