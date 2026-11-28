//! Jobs end to end (package R2): the real host on a `tokio::io::duplex`, its downloads,
//! key checks and model lists served by a fake Hugging Face and fake providers. Progress
//! that never goes back and goes out at most four times a second, a cancel that answers
//! after its event, a download resumed after a cancel and after a restart, and keys that
//! never come back.

mod common;
mod fake_hub;

use common::{Client, Got, Home, PATIENCE};
use fake_hub::{FakeHub, GOOD_KEY};
use low_bridge::BridgeConfig;
use low_core::host::HostConfig;
use low_core::models::Machine;
use low_core::secrets::MemoryKeyStore;
use low_core::setup::Endpoints;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const REPO: &str = "org/Tiny-GGUF";
const FILE: &str = "Tiny-Q4_K_M.gguf";

/// A host whose jobs reach only `hub`, with keys in `store` and a fixed GPU budget.
fn host(home: &Home, hub: &FakeHub, store: Arc<MemoryKeyStore>) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.hub = Some(low_local::hf::Hub::new(&hub.url, None));
    cfg.endpoints = Endpoints::all_at(&hub.url);
    cfg.key_store = Some(store);
    cfg.machine = Some(Machine {
        free_mib: 16_000,
        about: "a test machine".into(),
    });
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    )
}

/// A hub with one small model, sent in steps so that its download takes a few seconds.
fn tiny_hub(home: &Home) -> (FakeHub, Arc<Vec<u8>>) {
    let hub = FakeHub::start();
    let data = fake_hub::model("Tiny", 8192, 4_000_000);
    hub.repo(REPO, "c0ffee", &[(FILE, data)], &home.root.join("hub"));
    // 64 KB every 40 ms: about 1.6 MB a second.
    hub.pace(64 * 1024, Duration::from_millis(40));
    let data = hub.file(REPO, FILE);
    (hub, data)
}

async fn until_stalled(hub: &FakeHub) {
    let deadline = Instant::now() + PATIENCE;
    while !hub.has_stalled() {
        assert!(Instant::now() < deadline, "the download never started");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Let the host write what it got.
    tokio::time::sleep(Duration::from_millis(400)).await;
}

fn is_job(g: &Got, id: u64) -> bool {
    g.method() == Some("job.event") && g.msg["params"]["id"] == id
}

/// The `job.event`s of job `id`, in order, until one satisfies `last`.
async fn events_until(c: &mut Client, id: u64, last: impl Fn(&Value) -> bool) -> Vec<Got> {
    let mut out = Vec::new();
    loop {
        let g = c
            .wait_for(PATIENCE, |g| is_job(g, id))
            .await
            .unwrap_or_else(|| panic!("job {id} stopped reporting; got {out:#?}"));
        let done = last(&g.msg["params"]);
        out.push(g);
        if done {
            return out;
        }
    }
}

fn finished(job: &Value) -> bool {
    matches!(job["state"].as_str(), Some("done" | "failed" | "cancelled"))
}

/// The most events that arrived within any one second, less 50 ms for the way through the
/// pipe: events sent 250 ms apart can arrive a little closer.
fn per_second(events: &[Got]) -> usize {
    let mut best = 0;
    for (i, e) in events.iter().enumerate() {
        let n = events[i..]
            .iter()
            .take_while(|f| f.at.duration_since(e.at) < Duration::from_millis(950))
            .count();
        best = best.max(n);
    }
    best
}

/// Every event's `done`, which must never go down, and its `total`, which never changes
/// once known.
fn check_progress(events: &[Got]) -> Vec<u64> {
    let dones: Vec<u64> = events
        .iter()
        .map(|e| e.msg["params"]["done"].as_u64().unwrap())
        .collect();
    assert!(dones.windows(2).all(|w| w[0] <= w[1]), "{dones:?}");
    let totals: Vec<u64> = events
        .iter()
        .map(|e| e.msg["params"]["total"].as_u64().unwrap())
        .filter(|t| *t > 0)
        .collect();
    assert!(totals.windows(2).all(|w| w[0] == w[1]), "{totals:?}");
    for e in events {
        let job = &e.msg["params"];
        if job["total"].as_u64() > Some(0) {
            assert!(job["done"].as_u64() <= job["total"].as_u64(), "{job}");
        }
    }
    dones
}

fn position(c: &Client, f: impl Fn(&Value) -> bool) -> usize {
    c.log.iter().position(|g| f(&g.msg)).expect("in the log")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pull_reports_steady_progress_and_resumes_after_a_cancel() {
    let home = Home::new("jobs-pull");
    let (hub, data) = tiny_hub(&home);
    hub.stall_after(Some(data.len() / 3));
    let mut c = host(&home, &hub, Arc::new(MemoryKeyStore::new()));
    c.hello().await;

    let spec = json!({"kind": "pull", "spec": REPO});
    let started = c.ok("jobs.start", json!({"spec": spec})).await;
    let job = &started["job"];
    assert_eq!(job["state"], "queued");
    assert_eq!(job["spec"], spec);
    assert_eq!(job["title"], format!("Download {REPO}"));
    assert_eq!(
        (job["done"].as_u64(), job["total"].as_u64()),
        (Some(0), Some(0))
    );
    let id = job["id"].as_u64().unwrap();
    // Starting a download that runs already finds it.
    let again = c.ok("jobs.start", json!({"spec": spec})).await;
    assert_eq!(again["job"]["id"], id);

    until_stalled(&hub).await;
    let cancel = c.send("jobs.cancel", json!({"job": id})).await;
    let first = events_until(&mut c, id, finished).await;
    assert_eq!(c.reply(cancel).await, Ok(json!({})));
    // The first event says what it starts with; the cancelled one comes before the reply.
    assert_eq!(first[0].msg["params"]["state"], "running");
    assert_eq!(
        first[0].msg["params"]["note"],
        "finding the file that fits this machine"
    );
    let end = &first.last().unwrap().msg["params"];
    assert_eq!(end["state"], "cancelled");
    assert_eq!(
        end["message"],
        "Cancelled. Starting it again resumes the download."
    );
    let cancelled_at = position(&c, |m| {
        m["method"] == "job.event" && m["params"]["state"] == "cancelled"
    });
    let replied_at = position(&c, |m| m["id"] == cancel);
    assert!(cancelled_at < replied_at, "the event goes first");
    let got = *check_progress(&first).last().unwrap();
    assert!(got > 0, "{first:#?}");
    assert!(
        first.iter().any(|e| e.msg["params"]["note"]
            .as_str()
            .is_some_and(|n| n.starts_with(FILE))),
        "progress names the file: {first:#?}"
    );
    // Cancelling it again, or a job that never was, is not an error.
    assert_eq!(
        c.call("jobs.cancel", json!({"job": id})).await,
        Ok(json!({}))
    );
    assert_eq!(
        c.call("jobs.cancel", json!({"job": 999})).await,
        Ok(json!({}))
    );

    // Listed to be started again, with the bytes it has.
    let listed = c.ok("jobs.list", json!({})).await;
    let jobs = listed["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1, "{listed}");
    assert_eq!(jobs[0]["id"], id);
    assert_eq!(jobs[0]["state"], "cancelled");
    let have = jobs[0]["done"].as_u64().unwrap();
    assert!(
        have >= got && have < data.len() as u64,
        "{have} of {}",
        data.len()
    );
    assert_eq!(jobs[0]["total"].as_u64(), Some(data.len() as u64));

    // Started again, it resumes where it stopped.
    hub.stall_after(None);
    let started = c.ok("jobs.start", json!({"spec": spec})).await;
    let id2 = started["job"]["id"].as_u64().unwrap();
    assert!(id2 > id);
    let second = events_until(&mut c, id2, finished).await;
    let dones = check_progress(&second);
    let end = &second.last().unwrap().msg["params"];
    assert_eq!(end["state"], "done", "{end}");
    let len = data.len() as u64;
    assert_eq!(
        (end["done"].as_u64(), end["total"].as_u64()),
        (Some(len), Some(len))
    );
    assert!(end.get("note").is_none());
    let result = &end["result"];
    assert_eq!(result["kind"], "pull");
    assert_eq!(result["model"], "local/tiny-q4_k_m");
    assert_eq!(result["bytes"].as_u64(), Some(len));
    assert_eq!(result["fetched"].as_u64(), Some(len - have));
    assert!(
        result["source"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/{REPO}/blob/c0ffee/{FILE}")),
        "{result}"
    );
    assert_eq!(
        end["message"],
        format!(
            "Downloaded {FILE} ({}) and added it as local/tiny-q4_k_m",
            low_local::human_bytes(len)
        )
    );
    let path = result["path"].as_str().unwrap();
    assert_eq!(std::fs::read(path).unwrap(), *data);
    // Resumed with a range request, from what was on disk.
    let range = format!("bytes={have}-");
    assert!(
        hub.seen()
            .iter()
            .any(|r| r.header("range") == Some(range.as_str())),
        "{:?}",
        hub.seen()
    );
    assert!(
        dones.iter().filter(|d| **d > 0).all(|d| *d >= have),
        "{dones:?}"
    );
    // At most four events a second while it runs; the last one always comes.
    let running = &second[..second.len() - 1];
    assert!(per_second(running) <= 4, "{running:#?}");
    assert!(second.len() >= 3, "a few progress events: {second:#?}");
    assert!(
        second.iter().any(|e| e.msg["params"]["note"]
            .as_str()
            .is_some_and(|n| n.contains("/s"))),
        "the speed shows: {second:#?}"
    );

    // In config.toml now, and nothing is left to resume.
    let settings = c.ok("settings.get", json!({})).await;
    assert_eq!(
        settings["config"]["local"]["models"][0]["id"],
        "tiny-q4_k_m"
    );
    assert_eq!(c.ok("jobs.list", json!({})).await, json!({"jobs": []}));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_cut_off_when_the_host_quit_is_listed_and_resumes() {
    let home = Home::new("jobs-restart");
    let (hub, data) = tiny_hub(&home);
    hub.stall_after(Some(data.len() / 2));
    let store = Arc::new(MemoryKeyStore::new());
    let mut c = host(&home, &hub, store.clone());
    c.hello().await;
    let spec = json!({"kind": "pull", "spec": REPO, "file": "Q4_K_M"});
    let started = c.ok("jobs.start", json!({"spec": spec})).await;
    let id = started["job"]["id"].as_u64().unwrap();
    assert_eq!(started["job"]["title"], format!("Download {REPO} (Q4_K_M)"));
    until_stalled(&hub).await;
    // The app quits in the middle of the download.
    c.shutdown().await;

    let mut c = host(&home, &hub, store);
    c.hello().await;
    let listed = c.ok("jobs.list", json!({})).await;
    let jobs = listed["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 1, "{listed}");
    let job = &jobs[0];
    assert_eq!((job["id"].as_u64(), &job["spec"]), (Some(id), &spec));
    assert_eq!(job["state"], "cancelled");
    assert_eq!(job["title"], format!("Download {REPO} (Q4_K_M)"));
    assert_eq!(
        job["message"],
        "Stopped. Starting it again resumes the download."
    );
    let have = job["done"].as_u64().unwrap();
    assert!(have > 0 && have < data.len() as u64, "{job}");

    hub.stall_after(None);
    let started = c.ok("jobs.start", json!({"spec": spec})).await;
    let id2 = started["job"]["id"].as_u64().unwrap();
    assert!(id2 > id, "ids go on from the earlier run");
    let events = events_until(&mut c, id2, finished).await;
    check_progress(&events);
    let end = &events.last().unwrap().msg["params"];
    assert_eq!(end["state"], "done", "{end}");
    assert_eq!(
        end["result"]["fetched"].as_u64(),
        Some(data.len() as u64 - have)
    );
    assert_eq!(c.ok("jobs.list", json!({})).await, json!({"jobs": []}));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn key_checks_and_model_lists_finish_and_never_send_a_key_back() {
    let home = Home::new("jobs-keys");
    let hub = FakeHub::start();
    hub.claude_models(&["claude-opus-5-5", "claude-sonnet-5"]);
    hub.ollama_models(&["qwen3.5:4b", "granite4.2:3b"]);
    // A provider whose key comes from a variable nobody sets, so the saved key is used.
    std::fs::create_dir_all(&home.paths.config).unwrap();
    std::fs::write(
        home.paths.config_file(),
        "[providers.lab]\ntype = \"anthropic\"\napi_key_env = \"LOW_TEST_LAB_KEY_UNSET\"\n",
    )
    .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    let mut c = host(&home, &hub, store.clone());
    c.hello().await;

    let wrong = "test-key-wrong-0000";
    for (key, check, message) in [
        (GOOD_KEY, "works", "the key works"),
        (wrong, "rejected", "lab rejected this key"),
    ] {
        let spec = json!({"kind": "validate_key", "provider": "lab", "key": key});
        let started = c.ok("jobs.start", json!({"spec": spec})).await;
        let job = &started["job"];
        assert_eq!(
            job["spec"],
            json!({"kind": "validate_key", "provider": "lab"})
        );
        assert_eq!(job["state"], "running");
        assert_eq!(job["title"], "Check the lab API key");
        let id = job["id"].as_u64().unwrap();
        let events = events_until(&mut c, id, finished).await;
        assert_eq!(events.len(), 1, "no steps: {events:#?}");
        let end = &events[0].msg["params"];
        assert_eq!(end["state"], "done", "{end}");
        assert_eq!(end["message"], message);
        assert_eq!(end["result"]["kind"], "validate_key");
        assert_eq!(end["result"]["check"], check);
        assert_eq!(
            end["spec"],
            json!({"kind": "validate_key", "provider": "lab"})
        );
    }

    // Without a key, the saved one is checked.
    c.ok("keys.set", json!({"provider": "lab", "key": GOOD_KEY}))
        .await;
    let spec = json!({"kind": "validate_key", "provider": "lab"});
    let id = c.ok("jobs.start", json!({"spec": spec})).await["job"]["id"]
        .as_u64()
        .unwrap();
    let end = events_until(&mut c, id, finished).await.pop().unwrap();
    assert_eq!(end.msg["params"]["result"]["check"], "works");
    assert_eq!(
        end.msg["params"]["result"]["models"],
        json!(["claude-opus-5-5", "claude-sonnet-5"])
    );
    // Nothing saved for this one: the check fails and says why.
    let spec = json!({"kind": "validate_key", "provider": "nobody"});
    let id = c.ok("jobs.start", json!({"spec": spec})).await["job"]["id"]
        .as_u64()
        .unwrap();
    let end = events_until(&mut c, id, finished).await.pop().unwrap();
    assert_eq!(end.msg["params"]["state"], "failed");

    let spec = json!({"kind": "list_models", "provider": "ollama"});
    let started = c.ok("jobs.start", json!({"spec": spec})).await;
    assert_eq!(started["job"]["title"], "List ollama models");
    let id = started["job"]["id"].as_u64().unwrap();
    let end = events_until(&mut c, id, finished).await.pop().unwrap();
    let job = &end.msg["params"];
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["message"], "2 models");
    assert_eq!(
        job["result"],
        json!({"kind": "list_models", "provider": "ollama", "models": [{"id": "qwen3.5:4b"}, {"id": "granite4.2:3b"}]})
    );

    // Bad specs are refused before anything starts.
    let (kind, _) = c
        .fails(
            "jobs.start",
            json!({"spec": {"kind": "pull", "spec": "  "}}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    let (kind, _) = c
        .fails("jobs.start", json!({"spec": {"kind": "bake", "spec": "x"}}))
        .await;
    assert_eq!(kind, "bad_params");
    // Checks and lists are not downloads: there is nothing to start again.
    assert_eq!(c.ok("jobs.list", json!({})).await, json!({"jobs": []}));

    c.drain(Duration::from_millis(200)).await;
    let everything: String = c.log.iter().map(|g| g.msg.to_string()).collect();
    for key in [GOOD_KEY, wrong] {
        assert!(!everything.contains(key), "{key} came back");
    }
    assert_eq!(store.saved("lab").as_deref(), Some(GOOD_KEY));
    c.shutdown().await;
}

/// "Add from Hugging Face…" asks for a repository's files (`models.files`), and "Add a
/// .gguf file…" adds a file on this computer (`models.add_file`), keeping config.toml's
/// comments, as `models_add.jsonl` shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_repositorys_files_are_listed_and_a_local_file_is_added() {
    let home = Home::new("jobs-add-file");
    let hub = FakeHub::start();
    let data = fake_hub::model("Tiny", 8192, 400_000);
    hub.repo(
        REPO,
        "c0ffee",
        &[(FILE, data.clone())],
        &home.root.join("hub"),
    );
    let config = home.paths.config_file();
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, "# my settings\ndefault_mode = \"ask\"\n").unwrap();
    let mut c = host(&home, &hub, Arc::new(MemoryKeyStore::default()));
    c.hello().await;

    let files = c.ok("models.files", json!({"spec": REPO})).await;
    assert_eq!(files["repo"], REPO, "{files}");
    assert_eq!(files["files"][0]["label"], FILE, "{files}");
    assert_eq!(files["files"][0]["fit"], "fits", "{files}");
    assert_eq!(files["recommended"], 0, "{files}");
    let (kind, _) = c
        .fails("models.files", json!({"spec": "org/Missing-GGUF"}))
        .await;
    assert_eq!(kind, "io");

    let file = home.root.join("Tiny-Q4_K_M.gguf");
    std::fs::write(&file, &data).unwrap();
    let added = c
        .ok("models.add_file", json!({"path": file.to_str().unwrap()}))
        .await;
    assert_eq!(added, json!({"id": "tiny-q4_k_m"}));
    assert!(
        c.log
            .iter()
            .any(|g| g.method() == Some("app.event") && g.msg["params"]["type"] == "models_changed")
    );
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(text.starts_with("# my settings\n"), "{text}");
    assert!(text.contains("id = \"tiny-q4_k_m\""), "{text}");
    // The same file again keeps its id; a second file of that name gets its own.
    let again = c
        .ok("models.add_file", json!({"path": file.to_str().unwrap()}))
        .await;
    assert_eq!(again["id"], "tiny-q4_k_m");
    let other = home.root.join("other").join("Tiny-Q4_K_M.gguf");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, &data).unwrap();
    let second = c
        .ok("models.add_file", json!({"path": other.to_str().unwrap()}))
        .await;
    assert_eq!(second["id"], "tiny-q4_k_m-2");
    let rows = c.ok("models.list", json!({})).await;
    assert!(
        rows["models"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "local/tiny-q4_k_m"),
        "{rows}"
    );

    let not_gguf = home.write("notes.txt", "hello");
    let (kind, words) = c
        .fails(
            "models.add_file",
            json!({"path": not_gguf.to_str().unwrap()}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    assert!(words.contains("is not a readable GGUF file"), "{words}");
    let (kind, _) = c
        .fails(
            "models.add_file",
            json!({"path": "models/Tiny-Q4_K_M.gguf"}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    c.shutdown().await;
}
