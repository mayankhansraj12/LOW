//! Updating LOW through the host protocol (docs/bridge-protocol.md, sections 7.1, 7.6 and
//! 11). The shapes `updates.jsonl` records round-trip through the wire types as written:
//! `UpdateInfo.install`, `app.update_restart`, the `update` job and its result, and
//! `Hello.update`. Against the real host: `app.update_restart` with nothing ready, and an
//! `update` job against a releases page on 127.0.0.1 that ends without touching this
//! installation. No network; a temporary `LOW_HOME`.

mod common;

use common::{Client, Got, Home, PATIENCE};
use low_bridge::wire::{self, Envelope, Hello, Job, JobResult, JobSpec, Request};
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use serde_json::{Value, json};
use std::io::{Read, Write};

/// `value` decoded as `T` and encoded again is `value`.
fn round_trips<T: serde::de::DeserializeOwned + serde::Serialize>(value: Value) -> T {
    let typed: T = serde_json::from_value(value.clone())
        .unwrap_or_else(|e| panic!("{value} does not decode: {e}"));
    assert_eq!(wire::to_exact_value(&typed), value);
    typed
}

#[test]
fn update_restart_is_an_empty_request_with_an_empty_answer() {
    let req = Request::parse("app.update_restart", Some(json!({}))).unwrap();
    assert!(matches!(req, Request::AppUpdateRestart(_)), "{req:?}");
    assert_eq!(req.method(), "app.update_restart");
    let line = wire::to_exact_value(&Envelope::request(8, req.method(), req.params()));
    assert_eq!(
        line,
        json!({"id": 8, "method": "app.update_restart", "params": {}})
    );
    // A missing `params` counts as `{}`.
    assert!(Request::parse("app.update_restart", None).is_ok());
    assert_eq!(
        wire::retype_result("app.update_restart", json!({})).unwrap(),
        json!({})
    );
    assert!(wire::METHODS.contains(&"app.update_restart"));
}

#[test]
fn a_check_says_how_this_installation_updates() {
    let page = "https://github.com/mayankhansraj12/LOW/releases/tag/v0.3.0";
    for install in [
        json!({"how": "own", "kind": "mac_app"}),
        json!({"how": "own", "kind": "archive"}),
        json!({"how": "own", "kind": "windows_installer"}),
        json!({"how": "own", "kind": "app_image"}),
        json!({"how": "own", "kind": "deb", "asks_password": true}),
        json!({"how": "other", "kind": "homebrew", "why": "Homebrew installed LOW, so Homebrew updates it.", "command": "brew upgrade low"}),
        json!({"how": "other", "kind": "cargo", "why": "cargo installed LOW.", "command": "cargo install low --force"}),
        json!({"how": "other", "kind": "source", "why": "This LOW was built from source."}),
        json!({"how": "other", "kind": "system", "why": "The system's package manager installed LOW."}),
    ] {
        let info = json!({"current": "0.2.0", "latest": "0.3.0", "url": page, "install": install});
        assert_eq!(
            wire::retype_result("app.check_updates", info.clone()).unwrap(),
            info
        );
    }
    // `asks_password` is left out when false, and read as false when missing.
    let own: low_types::InstallUpdate = round_trips(json!({"how": "own", "kind": "mac_app"}));
    assert_eq!(
        own,
        low_types::InstallUpdate::Own {
            kind: low_types::InstallKind::MacApp,
            asks_password: false
        }
    );
    // Nothing newer, or an older host: no `install`.
    let info: low_types::UpdateInfo =
        round_trips(json!({"current": "0.2.0", "latest": "0.2.0", "url": page}));
    assert_eq!(info.install, None);
}

#[test]
fn an_update_job_and_its_result_read_as_the_fixture_writes_them() {
    let req = Request::parse("jobs.start", Some(json!({"spec": {"kind": "update"}}))).unwrap();
    let Request::JobsStart(start) = &req else {
        panic!("{req:?}")
    };
    assert_eq!(start.spec, JobSpec::Update);
    assert_eq!(
        wire::to_exact_value(&req.params()),
        json!({"spec": {"kind": "update"}})
    );

    let job = |state: &str, extra: Value| {
        let mut j = json!({
            "id": 2, "spec": {"kind": "update"}, "title": "Update LOW to 0.3.0",
            "state": state, "done": 31457280, "total": 31457280,
            "started": 1795773310, "updated": 1795773318
        });
        j.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        j
    };
    round_trips::<Job>(job("running", json!({"note": "Downloading LOW-0.3.0.dmg"})));
    round_trips::<Job>(job("running", json!({"note": "Checking the download"})));
    round_trips::<Job>(job("running", json!({"note": "Getting LOW 0.3.0 ready"})));
    round_trips::<Job>(job("cancelled", json!({"message": "Cancelled."})));
    let done: Job = round_trips(job(
        "done",
        json!({"message": "LOW 0.3.0 is ready. Restart LOW to finish.",
               "result": {"kind": "update", "version": "0.3.0"}}),
    ));
    assert_eq!(
        done.result,
        Some(JobResult::Update(low_types::UpdateDone {
            version: "0.3.0".into(),
            command: None
        }))
    );
    // A .deb that LOW cannot put in place itself: the command to run.
    let deb: Job = round_trips(job(
        "done",
        json!({"message": "LOW 0.3.0 is ready. Restart LOW to finish.",
               "result": {"kind": "update", "version": "0.3.0",
                          "command": "sudo apt install ./low_0.3.0_amd64.deb"}}),
    ));
    let Some(JobResult::Update(r)) = deb.result else {
        panic!("{deb:?}")
    };
    assert_eq!(
        r.command.as_deref(),
        Some("sudo apt install ./low_0.3.0_amd64.deb")
    );
    let event = json!({"method": "job.event", "params": job("running", json!({"note": "Checking the download"}))});
    round_trips::<wire::Notification>(event);
}

#[tokio::test]
async fn hello_tells_how_an_update_went_and_leaves_it_out_otherwise() {
    let home = Home::new("update-hello");
    let mut c = Client::start(&home, MockScript::default());
    let h = c.hello().await;
    // No update was put in place before this host started.
    assert_eq!(h.get("update"), None, "{h}");
    c.shutdown().await;

    for update in [
        json!({"from": "0.2.0", "to": "0.3.0"}),
        json!({"from": "0.2.0", "to": "0.2.0", "error": "LOW could not replace /Applications/LOW.app: permission denied"}),
    ] {
        let mut with = h.clone();
        with["update"] = update.clone();
        let parsed: Hello = round_trips(with);
        let u = parsed.update.unwrap();
        assert_eq!(
            (u.from.as_str(), u.to.as_str()),
            ("0.2.0", update["to"].as_str().unwrap())
        );
        assert_eq!(u.error.is_some(), update.get("error").is_some());
    }
    let old: Hello = serde_json::from_value(h).unwrap();
    assert_eq!(old.update, None);
}

#[tokio::test]
async fn update_restart_without_an_update_ready_changes_nothing() {
    let home = Home::new("update-restart-none");
    let mut c = Client::start(&home, MockScript::default());
    c.hello().await;
    let (kind, message) = c.fails("app.update_restart", json!({})).await;
    assert_eq!(
        (kind.as_str(), message.as_str()),
        ("bad_params", "no update is ready")
    );
    // The host goes on answering.
    c.ok("ui.visible", json!({"visible": true})).await;
    c.shutdown().await;
}

/// A releases page on 127.0.0.1 whose latest release is `tag`, with nothing to download
/// (every other address answers 404); its API address.
fn releases(tag: &str) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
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
            let first = String::from_utf8_lossy(&head);
            let path = first.split_whitespace().nth(1).unwrap_or("");
            let (status, body) = if path.ends_with("/api/releases/latest") {
                ("200 OK", body.as_str())
            } else {
                ("404 Not Found", "")
            };
            let _ = write!(
                sock,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    format!("{base}/api/releases")
}

fn is_job(g: &Got, id: u64) -> bool {
    g.method() == Some("job.event") && g.msg["params"]["id"] == id
}

/// An `update` job of a LOW that is cargo's build: it ends (failed, with the reason, or
/// done, with the version) and this installation is the same afterwards.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_job_ends_and_leaves_this_installation_as_it_was() {
    let home = Home::new("update-job");
    let api = releases("v99.0.0");
    // SAFETY: set before the host that reads them starts; no other test in this file reads
    // them, and every address is on 127.0.0.1.
    unsafe {
        std::env::set_var("LOW_API_BASE", &api);
        std::env::set_var(
            "LOW_RELEASES_BASE",
            api.replace("/api/releases", "/releases"),
        );
        std::env::remove_var("HOMEBREW_PREFIX");
        std::env::remove_var("APPIMAGE");
    }
    let exe = std::env::current_exe().unwrap();
    let before = std::fs::metadata(&exe).unwrap().modified().unwrap();

    let mut host = HostConfig::new(home.paths.clone());
    host.update_api = Some(api);
    let mut c = Client::start_cfg(
        BridgeConfig {
            host,
            mock: Some(MockScript::default()),
        },
        1 << 20,
    );
    c.hello().await;
    let info = c.ok("app.check_updates", json!({})).await;
    assert_eq!(info["latest"], json!("99.0.0"), "{info}");
    // Older hosts (and the stub until the updater lands) leave `install` out; when it is
    // there it is one of the two ways.
    if let Some(install) = info.get("install") {
        let _: low_types::InstallUpdate = serde_json::from_value(install.clone()).unwrap();
    }

    let started = c
        .ok("jobs.start", json!({"spec": {"kind": "update"}}))
        .await;
    let job = &started["job"];
    assert_eq!(job["spec"], json!({"kind": "update"}), "{started}");
    assert!(
        job["title"].as_str().unwrap().starts_with("Update LOW"),
        "{started}"
    );
    let id = job["id"].as_u64().unwrap();

    let mut events = Vec::new();
    let last = loop {
        let g = c
            .wait_for(PATIENCE * 3, |g| is_job(g, id))
            .await
            .unwrap_or_else(|| panic!("job {id} stopped reporting; got {events:#?}"));
        let params = g.msg["params"].clone();
        let _: Job = round_trips(params.clone());
        events.push(params.clone());
        if !matches!(params["state"].as_str(), Some("queued" | "running")) {
            break params;
        }
    };
    let dones: Vec<u64> = events.iter().filter_map(|e| e["done"].as_u64()).collect();
    assert!(dones.windows(2).all(|p| p[0] <= p[1]), "{dones:?}");
    match last["state"].as_str() {
        Some("done") => {
            assert_eq!(last["result"]["kind"], json!("update"), "{last}");
            assert_eq!(last["result"]["version"], json!("99.0.0"), "{last}");
        }
        Some("failed") => {
            assert!(!last["message"].as_str().unwrap_or("").is_empty(), "{last}");
            assert_eq!(last.get("result"), None, "{last}");
            // Nothing is ready, so a restart has nothing to put in place.
            let (kind, _) = c.fails("app.update_restart", json!({})).await;
            assert_eq!(kind, "bad_params");
        }
        _ => panic!("the job ended {last}"),
    }
    // Whatever happened, the installation is untouched while LOW runs.
    assert_eq!(std::fs::metadata(&exe).unwrap().modified().unwrap(), before);
    c.shutdown().await;
}
