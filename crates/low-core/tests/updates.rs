//! "Check for updates" (docs/updates.md) against a releases page on 127.0.0.1: one request
//! per check with `User-Agent: low` and nothing else of this computer, none from a host
//! that opens sessions and idles, versions compared as dotted numbers, no redirect
//! followed, the built-in address, and no address meaning no request. No network.

use low_core::config::Paths;
use low_core::host::{Host, HostConfig};
use low_core::secrets::MemoryKeyStore;
use low_core::wiring::{ModelRequest, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_types::{OpenSession, ProviderKind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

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
    Host::start(cfg).0
}

#[tokio::test]
async fn one_request_per_check_with_a_generic_user_agent_and_none_while_idle() {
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
