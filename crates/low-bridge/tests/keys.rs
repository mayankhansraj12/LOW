//! API keys through the host (package R2): `keys.status` says where each key comes from,
//! and a key given to `keys.set` (or to a key check) is found nowhere afterwards: not in
//! anything the host wrote to the client, not in any log line, not in any file under the
//! home. A test keychain in memory stands in for the system's.
//!
//! Its own test binary: it installs a process-wide log subscriber that keeps every line.

mod common;
mod fake_hub;

use common::{Client, Home};
use fake_hub::FakeHub;
use low_bridge::BridgeConfig;
use low_core::host::HostConfig;
use low_core::secrets::MemoryKeyStore;
use low_core::setup::Endpoints;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// Every log line of the process, at every level, from every crate.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<String>>);

struct Fields<'a>(&'a mut String);

impl Visit for Fields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.push_str(&format!(" {}={value:?}", field.name()));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.push_str(&format!(" {}={value}", field.name()));
    }
}

impl Subscriber for Capture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, span: &Attributes<'_>) -> Id {
        let mut text = self.0.lock().unwrap();
        text.push_str(span.metadata().name());
        span.record(&mut Fields(&mut text));
        text.push('\n');
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, values: &Record<'_>) {
        values.record(&mut Fields(&mut self.0.lock().unwrap()));
    }

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut text = self.0.lock().unwrap();
        text.push_str(event.metadata().target());
        event.record(&mut Fields(&mut text));
        text.push('\n');
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

fn logs() -> &'static Capture {
    static LOGS: OnceLock<Capture> = OnceLock::new();
    LOGS.get_or_init(|| {
        let c = Capture::default();
        tracing::subscriber::set_global_default(c.clone()).expect("the only subscriber");
        c
    })
}

fn host(home: &Home, hub: &FakeHub, store: Arc<MemoryKeyStore>) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.endpoints = Endpoints::all_at(&hub.url);
    cfg.key_store = Some(store);
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    )
}

/// Every file under `dir` that contains `needle`.
fn files_with(dir: &Path, needle: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_with(&p, needle, out);
        } else if std::fs::read(&p)
            .is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle.as_bytes()))
        {
            out.push(p.display().to_string());
        }
    }
}

async fn finished(c: &mut Client, id: &Value) -> Value {
    loop {
        let g = c
            .wait_for(common::PATIENCE, |g| {
                g.method() == Some("job.event") && g.msg["params"]["id"] == *id
            })
            .await
            .expect("the job reports");
        let job = g.msg["params"].clone();
        if matches!(job["state"].as_str(), Some("done" | "failed" | "cancelled")) {
            return job;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_key_given_to_the_host_is_never_logged_or_echoed() {
    const SECRET: &str = "sk-low-test-7f3a9c1e5b2d4e68";
    let logs = logs();
    tracing::info!("the capture is on");
    let home = Home::new("keys-secret");
    let hub = FakeHub::start();
    home.write(
        "home/config/config.toml",
        &format!(
            "[providers.lab]\ntype = \"openai-compatible\"\nbase_url = \"{}/v1\"\napi_key_env = \"LOW_TEST_LAB_KEY_UNSET\"\n",
            hub.url
        ),
    );
    let store = Arc::new(MemoryKeyStore::new());
    let mut c = host(&home, &hub, store.clone());
    c.hello().await;

    c.ok("keys.set", json!({"provider": "lab", "key": SECRET}))
        .await;
    assert_eq!(store.saved("lab").as_deref(), Some(SECRET));
    let status = c.ok("keys.status", json!({})).await;
    let lab = status["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["provider"] == "lab")
        .cloned();
    assert_eq!(lab, Some(json!({"provider": "lab", "source": "keychain"})));

    // Checked as given and as saved, and used to list models: the server refuses it.
    for spec in [
        json!({"kind": "validate_key", "provider": "lab", "key": SECRET}),
        json!({"kind": "validate_key", "provider": "lab"}),
        json!({"kind": "list_models", "provider": "lab"}),
    ] {
        let started = c.ok("jobs.start", json!({"spec": spec})).await;
        let job = finished(&mut c, &started["job"]["id"]).await;
        assert!(job["state"] == "done" || job["state"] == "failed", "{job}");
    }
    // Requests that fail, with the key in them.
    let (kind, message) = c
        .fails("keys.set", json!({"provider": "../lab", "key": SECRET}))
        .await;
    assert_eq!(kind, "bad_params");
    assert!(!message.contains(SECRET));
    // A line that is not a message at all is logged (without its content) and dropped.
    c.send_line(&format!(
        r#"{{"id":90,"method":"keys.set","params":{{"provider":"lab","key":"{SECRET}"#
    ))
    .await;
    c.ok("keys.remove", json!({"provider": "lab"})).await;
    assert_eq!(store.saved("lab"), None);
    c.drain(Duration::from_millis(300)).await;
    let said: String = c.log.iter().map(|g| format!("{}\n", g.msg)).collect();
    c.shutdown().await;

    // The key really went to the provider, in a header.
    let bearer = format!("Bearer {SECRET}");
    assert!(
        hub.seen()
            .iter()
            .any(|r| r.header("authorization") == Some(bearer.as_str()))
    );
    let logged = logs.0.lock().unwrap().clone();
    assert!(logged.contains("the capture is on"), "{logged}");
    assert!(
        logged.contains("not a message"),
        "the bad line was logged: {logged}"
    );
    assert!(!said.contains(SECRET), "echoed:\n{said}");
    assert!(!logged.contains(SECRET), "logged:\n{logged}");
    let mut found = Vec::new();
    files_with(&home.root, SECRET, &mut found);
    assert!(found.is_empty(), "written to {found:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keys_status_says_where_each_key_comes_from() {
    let _ = logs();
    // A variable no other test reads.
    // SAFETY: set once, before the host that reads it starts; nothing else uses it.
    unsafe { std::env::set_var("LOW_TEST_KEYS_LAB", "env-key-not-real") };
    let home = Home::new("keys-status");
    let hub = FakeHub::start();
    home.write(
        "home/config/config.toml",
        "[providers.lab]\ntype = \"openai-compatible\"\napi_key_env = \"LOW_TEST_KEYS_LAB\"\n\n\
         [providers.files]\ntype = \"openai-compatible\"\napi_key_env = \"LOW_TEST_KEYS_UNSET\"\n\n\
         [providers.chain]\ntype = \"openai-compatible\"\napi_key_env = \"LOW_TEST_KEYS_UNSET\"\n\n\
         [providers.gpu-box]\ntype = \"ollama\"\n",
    );
    // Keys saved before there was a keychain, for a configured provider and a stray one.
    home.write(
        "home/config/credentials.toml",
        "[files]\napi_key = \"file-key-not-real\"\n\n[stray]\napi_key = \"stray-key-not-real\"\n",
    );
    let store = Arc::new(MemoryKeyStore::new());
    let mut c = host(&home, &hub, store.clone());
    c.ok(
        "keys.set",
        json!({"provider": "chain", "key": "chain-key-not-real"}),
    )
    .await;

    let status = c.ok("keys.status", json!({})).await;
    let keys = status["keys"].as_array().unwrap();
    let names: Vec<&str> = keys
        .iter()
        .map(|k| k["provider"].as_str().unwrap())
        .collect();
    // Built-in providers first, then [providers] (Ollama needs no key), then the rest.
    assert_eq!(
        names,
        [
            "anthropic",
            "openai",
            "openrouter",
            "venice",
            "chain",
            "files",
            "lab",
            "stray"
        ]
    );
    let of = |p: &str| keys.iter().find(|k| k["provider"] == p).cloned().unwrap();
    assert_eq!(
        of("chain"),
        json!({"provider": "chain", "source": "keychain"})
    );
    assert_eq!(of("files"), json!({"provider": "files", "source": "file"}));
    assert_eq!(
        of("lab"),
        json!({"provider": "lab", "source": "env", "env": "LOW_TEST_KEYS_LAB"})
    );
    assert_eq!(of("stray"), json!({"provider": "stray", "source": "file"}));
    let shown = status.to_string();
    assert!(!shown.contains("not-real"), "{shown}");

    // Removed from the file; a new key goes to the keychain.
    c.ok("keys.remove", json!({"provider": "stray"})).await;
    c.ok("keys.remove", json!({"provider": "never-saved"}))
        .await;
    c.ok(
        "keys.set",
        json!({"provider": "files", "key": "new-key-not-real"}),
    )
    .await;
    let status = c.ok("keys.status", json!({})).await;
    let keys = status["keys"].as_array().unwrap();
    assert!(!keys.iter().any(|k| k["provider"] == "stray"), "{status}");
    let files = keys.iter().find(|k| k["provider"] == "files").unwrap();
    assert_eq!(files["source"], "keychain");
    let creds = std::fs::read_to_string(home.paths.config.join("credentials.toml")).unwrap();
    assert!(
        !creds.contains("not-real"),
        "the file copy is gone: {creds}"
    );

    for (params, says) in [
        (json!({"provider": "a b", "key": "k"}), "not a provider id"),
        (json!({"provider": "lab", "key": "  "}), "empty"),
    ] {
        let (kind, message) = c.fails("keys.set", params).await;
        assert_eq!(kind, "bad_params");
        assert!(message.contains(says), "{message}");
    }
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn keys_status_says_when_each_key_was_last_checked() {
    let _ = logs();
    let home = Home::new("keys-checked");
    let hub = FakeHub::start();
    home.write(
        "home/config/config.toml",
        &format!(
            "[providers.lab]\ntype = \"openai-compatible\"\nbase_url = \"{}/v1\"\napi_key_env = \"LOW_TEST_CHECKED_KEY_UNSET\"\n",
            hub.url
        ),
    );
    // A check from an earlier run, recorded at a known time.
    low_core::provider_state::record_check_at(&home.paths, "anthropic", true, Some(420), 1_795_000)
        .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    let mut c = host(&home, &hub, store);
    c.hello().await;
    let of = |status: &Value, p: &str| {
        status["keys"]
            .as_array()
            .unwrap()
            .iter()
            .find(|k| k["provider"] == p)
            .cloned()
            .unwrap()
    };
    let status = c.ok("keys.status", json!({})).await;
    assert_eq!(
        of(&status, "anthropic")["checked"],
        json!({"at_ms": 1_795_000, "ok": true, "latency_ms": 420})
    );
    assert!(of(&status, "lab").get("checked").is_none(), "{status}");

    // A check run now is listed with how it went: the fake server refuses the key.
    c.ok(
        "keys.set",
        json!({"provider": "lab", "key": "lab-key-not-real"}),
    )
    .await;
    let started = c
        .ok(
            "jobs.start",
            json!({"spec": {"kind": "validate_key", "provider": "lab"}}),
        )
        .await;
    let job = finished(&mut c, &started["job"]["id"]).await;
    let status = c.ok("keys.status", json!({})).await;
    let checked = &of(&status, "lab")["checked"];
    assert_eq!(job["result"]["check"], "rejected", "{job}");
    assert_eq!(checked["ok"], false, "{status}");
    assert!(checked["latency_ms"].is_u64(), "{checked}");
    assert!(checked["at_ms"].as_i64().unwrap() > 1_795_000, "{checked}");
    c.shutdown().await;
}
