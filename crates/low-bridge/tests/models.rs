//! `models.list`, `models.run` and `models.stop`, and a local session that opens without
//! starting its model's server and loads it on its first message, through the real host
//! with a mock model whose "server" takes `load_ms` to load (the hub's mock starter; no
//! llama-server runs). The `models.jsonl` fixture is replayed against it. `models.plan`
//! answers a fit plan for a context size from the model's header alone.

mod common;
mod fake_hub;

use common::{Client, Got, Home, PATIENCE};
use low_bridge::mock::{MockModel, MockReply, MockServer};
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_core::models::Machine;
use low_core::secrets::MemoryKeyStore;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const CONFIG: &str = r#"
[[local.models]]
id = "granite-4.2-3b"
path = "/models/granite-4.2-3b-Q4_K_M.gguf"
read_tps = 412.5

[[local.models]]
id = "bonsai-2.5-27b"
path = "/models/bonsai.gguf"

[providers.work-proxy]
type = "openai-compatible"
base_url = "http://127.0.0.1:9/v1"
models = [{ id = "qwen-coder" }]
"#;

fn script(load_ms: u64) -> MockScript {
    MockScript {
        models: vec![MockModel {
            model: "local/granite-4.2-3b".into(),
            window: Some(32768),
            read_tps: Some(412.5),
            server: Some(MockServer {
                port: 41231,
                ctx: Some(32768),
                model: None,
                ready: true,
            }),
            load_ms,
            ..Default::default()
        }],
        replies: vec![MockReply {
            repeat: true,
            ..MockReply::text("Hello.")
        }],
    }
}

/// A host whose `local/granite-4.2-3b` takes `load_ms` to load.
fn start(home: &Home, load_ms: u64) -> Client {
    let config = home.paths.config_file();
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, CONFIG).unwrap();
    let script = script(load_ms);
    let mut host = HostConfig::new(home.paths.clone());
    host.key_store = Some(Arc::new(MemoryKeyStore::new()));
    host.machine = Some(Machine {
        free_mib: 5461,
        about: "test".into(),
    });
    host.starter = Some(script.starter());
    Client::start_cfg(
        BridgeConfig {
            host,
            mock: Some(script),
        },
        1 << 20,
    )
}

fn server_event(g: &Got) -> Option<(String, String)> {
    let p = &g.msg["params"];
    (g.method() == Some("app.event") && p["type"] == "server").then(|| {
        (
            p["data"]["model"].as_str().unwrap_or("").to_string(),
            p["data"]["state"]["type"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        )
    })
}

async fn server_state(c: &mut Client, state: &str) -> Value {
    let got = c
        .wait_for(PATIENCE, |g| {
            server_event(g).is_some_and(|(m, s)| m == "granite-4.2-3b" && s == state)
        })
        .await
        .unwrap_or_else(|| panic!("no `{state}` server event"));
    got.msg["params"]["data"]["state"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_and_stop_round_trip_and_the_list_follows() {
    let home = Home::new("models-run");
    let mut c = start(&home, 300);
    c.hello().await;
    let list = c.ok("models.list", json!({})).await;
    let rows = list["models"].as_array().unwrap();
    let ids: Vec<(&str, &str, &str)> = rows
        .iter()
        .map(|r| {
            (
                r["id"].as_str().unwrap(),
                r["group"].as_str().unwrap(),
                r["source"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        ids,
        [
            ("local/granite-4.2-3b", "Local models", "local"),
            ("local/bonsai-2.5-27b", "Local models", "local"),
            ("work-proxy/qwen-coder", "work-proxy", "server"),
        ]
    );
    assert_eq!(rows[0]["state"], json!({"type": "stopped"}));
    assert_eq!(rows[0]["read_tps"], json!(412.5));
    assert!(rows[2].get("state").is_none(), "a cloud row has none");

    assert_eq!(
        c.ok("models.run", json!({"model": "granite-4.2-3b"})).await,
        json!({})
    );
    server_state(&mut c, "loading").await;
    let list = c.ok("models.list", json!({})).await;
    assert_eq!(list["models"][0]["state"]["type"], "loading", "{list}");
    let ready = server_state(&mut c, "ready").await;
    assert_eq!(
        ready["data"],
        json!({"port": 41231, "ctx": 32768, "owned": true})
    );
    // Running already: not an error.
    assert_eq!(
        c.ok("models.run", json!({"model": "granite-4.2-3b"})).await,
        json!({})
    );

    assert_eq!(
        c.ok("models.stop", json!({"model": "granite-4.2-3b"}))
            .await,
        json!({})
    );
    server_state(&mut c, "stopped").await;
    let list = c.ok("models.list", json!({})).await;
    assert_eq!(list["models"][0]["state"], json!({"type": "stopped"}));
    // Not running: not an error either.
    assert_eq!(
        c.ok("models.stop", json!({"model": "granite-4.2-3b"}))
            .await,
        json!({})
    );

    let (kind, message) = c.fails("models.run", json!({"model": "nonesuch"})).await;
    assert_eq!(kind, "bad_params");
    assert!(message.contains("nonesuch"), "{message}");
    let (kind, _) = c.fails("models.run", json!({})).await;
    assert_eq!(kind, "bad_params");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_session_opens_at_once_and_loads_on_its_first_message() {
    let home = Home::new("models-lazy");
    let mut c = start(&home, 600);
    c.hello().await;
    let folder = home.folder("proj");
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let project = p["id"].as_str().unwrap().to_string();
    let opened = c
        .ok(
            "session.open",
            json!({"new": {"project": project, "model": "local/granite-4.2-3b"}}),
        )
        .await;
    let id = opened["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&id, 200).await;
    assert!(
        m.state.status.server.is_none(),
        "stopped until it is needed"
    );
    assert!(m.state.status.loading.is_none());
    let early = c.drain(Duration::from_millis(100)).await;
    assert!(
        early
            .iter()
            .all(|g| server_event(g).is_none() && g.msg["params"]["data"]["status"] != "starting"),
        "opening starts nothing: {early:?}"
    );

    c.ok("session.send", json!({"id": id, "text": "Hello"}))
        .await;
    c.follow(&mut m, |m| m.state.status.loading.is_some()).await;
    let loading = m.state.status.loading.clone().unwrap();
    assert_eq!(loading.model, "granite-4.2-3b");
    assert!(m.state.status.server.is_none());
    c.follow(&mut m, |m| {
        m.state.status.server.as_ref().is_some_and(|s| s.ready)
    })
    .await;
    assert!(m.state.status.loading.is_none(), "ready: loading goes");
    let s = m.state.status.server.clone().unwrap();
    assert_eq!(
        (s.model.as_str(), s.port, s.ctx),
        ("granite-4.2-3b", 41231, 32768)
    );
    c.follow(&mut m, |m| !m.state.status.busy).await;

    // Stopped while the session is open: its status loses the server.
    c.ok("models.stop", json!({"model": "granite-4.2-3b"}))
        .await;
    c.follow(&mut m, |m| m.state.status.server.is_none()).await;
    c.shutdown().await;
}

struct Line {
    dir: String,
    msg: Value,
}

fn fixture(name: &str) -> Vec<Line> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge")
        .join(format!("{name}.jsonl"));
    std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            Line {
                dir: v["dir"].as_str().unwrap().to_string(),
                msg: v["msg"].clone(),
            }
        })
        .collect()
}

/// Replace every string `from` with `to` in `v`.
fn swap(v: &mut Value, map: &HashMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(t) = map.get(s.as_str()) {
                *s = t.clone();
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| swap(x, map)),
        Value::Object(o) => o.values_mut().for_each(|x| swap(x, map)),
        _ => {}
    }
}

/// `models.jsonl` request by request: every request is answered as recorded (a result or
/// an error), the models to choose list the same local, cloud and server models (the
/// ChatGPT plan's need a sign-in, left out here), the server states come in the recorded
/// order, opening starts nothing and the first message loads the model (`loading`, then
/// `server`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_models_fixture_replays() {
    let home = Home::new("models-fixture");
    let mut c = start(&home, 300);
    c.hello().await;
    let folder = home.folder("parsekit");
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let mut to_host: HashMap<String, String> = HashMap::new();
    to_host.insert("5c1e0a9f3b7d".into(), p["id"].as_str().unwrap().into());
    let lines = fixture("models");
    let mut sent_states: Vec<String> = Vec::new();
    let mut recorded_states: Vec<String> = Vec::new();
    let mut session: Option<String> = None;
    for (i, line) in lines.iter().enumerate() {
        if line.dir == "h2c" {
            if line.msg["method"] == "app.event" && line.msg["params"]["type"] == "server" {
                recorded_states.push(
                    line.msg["params"]["data"]["state"]["type"]
                        .as_str()
                        .unwrap()
                        .into(),
                );
            }
            continue;
        }
        let method = line.msg["method"].as_str().unwrap();
        let mut params = line.msg["params"].clone();
        swap(&mut params, &to_host);
        let id = c.send(method, params).await;
        let got = c.reply(id).await;
        // The recorded answer to this request.
        let want = lines[i + 1..]
            .iter()
            .find(|l| l.dir == "h2c" && l.msg["id"] == line.msg["id"])
            .unwrap_or_else(|| panic!("the fixture answers {method}"));
        let got = match (got, want.msg.get("result")) {
            (Ok(v), Some(w)) => (v, w.clone()),
            (got, _) => panic!("{method}: {got:?}, recorded {}", want.msg),
        };
        match method {
            "models.list" => {
                let rows = |v: &Value| -> Vec<(String, String, String)> {
                    v["models"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .filter(|r| r["source"] != "chatgpt_plan" && r["source"] != "api_key")
                        .map(|r| {
                            let s = |k: &str| r[k].as_str().unwrap_or("").to_string();
                            (s("id"), s("group"), s("source"))
                        })
                        .collect()
                };
                assert_eq!(rows(&got.0), rows(&got.1), "models.list");
                assert_eq!(
                    got.0["models"][0]["read_tps"],
                    got.1["models"][0]["read_tps"]
                );
            }
            "session.open" => {
                let ours = got.0["id"].as_str().unwrap().to_string();
                to_host.insert(got.1["id"].as_str().unwrap().into(), ours.clone());
                session = Some(ours);
                let early = c.drain(Duration::from_millis(100)).await;
                assert!(
                    early.iter().all(|g| server_event(g).is_none()),
                    "opening starts nothing: {early:?}"
                );
                c.queue.extend(early);
            }
            "session.attach" => {
                assert!(got.0["status"].get("server").is_none(), "{}", got.0);
                assert_eq!(got.0["status"]["model"], got.1["status"]["model"]);
            }
            "session.send" => {
                assert_eq!(got.0, got.1);
                let id = session.clone().unwrap();
                let status = |g: &Got| {
                    g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
                };
                let loading = c
                    .wait_for(PATIENCE, |g| {
                        status(g) && g.msg["params"]["status"].get("loading").is_some()
                    })
                    .await
                    .expect("loading while the model loads");
                assert_eq!(
                    loading.msg["params"]["status"]["loading"]["model"],
                    "granite-4.2-3b"
                );
                let ready = c
                    .wait_for(PATIENCE, |g| {
                        status(g) && g.msg["params"]["status"]["server"]["ready"] == true
                    })
                    .await
                    .expect("the server once it is ready");
                assert!(ready.msg["params"]["status"].get("loading").is_none());
            }
            "models.overview" => {
                assert!(got.0["installed"].is_array());
            }
            _ => assert_eq!(got.0, got.1, "{method}"),
        }
        // What the host said meanwhile is queued; the server states are counted below.
        let more = c.drain(Duration::from_millis(50)).await;
        c.queue.extend(more);
        let queued: Vec<Got> = c.queue.iter().cloned().collect();
        for g in &queued {
            if let Some((_, state)) = server_event(g) {
                sent_states.push(state);
            }
        }
        c.queue.retain(|g| server_event(g).is_none());
        // Wait for the load `models.run` started, as the fixture does before the overview.
        if method == "models.run" && sent_states.last().map(String::as_str) != Some("ready") {
            server_state(&mut c, "ready").await;
            sent_states.push("ready".into());
        }
    }
    // Loading progress is throttled, so repeats of `loading` may merge.
    let squash = |v: &[String]| {
        let mut out: Vec<String> = Vec::new();
        for s in v {
            if out.last() != Some(s) {
                out.push(s.clone());
            }
        }
        out
    };
    assert_eq!(squash(&sent_states), squash(&recorded_states));
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn models_plan_answers_the_memory_for_a_context_from_the_header() {
    let home = Home::new("models-plan");
    let file = home.folder("models").join("tiny.gguf");
    std::fs::write(&file, fake_hub::model("Tiny", 8192, 400_000)).unwrap();
    let config = home.paths.config_file();
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(
        &config,
        format!(
            "[[local.models]]\nid = \"tiny\"\npath = {}\n",
            common::toml_str(&file)
        ),
    )
    .unwrap();
    let mut host = HostConfig::new(home.paths.clone());
    host.key_store = Some(Arc::new(MemoryKeyStore::new()));
    host.machine = Some(Machine {
        free_mib: 5461,
        about: "test".into(),
    });
    let mut c = Client::start_cfg(BridgeConfig { host, mock: None }, 1 << 20);
    c.hello().await;
    let small = c
        .ok("models.plan", json!({"model": "local/tiny", "ctx": 2048}))
        .await;
    let large = c
        .ok(
            "models.plan",
            json!({"model": "tiny", "ctx": 8192, "kv": "q8_0"}),
        )
        .await;
    assert_eq!(small["ctx"], 2048, "{small}");
    assert_eq!(large["ctx"], 8192, "{large}");
    assert_eq!(large["kv"], "q8_0");
    assert_eq!(small["weights_mib"], large["weights_mib"]);
    assert_eq!(small["budget_mib"], 5461 - 1024, "{small}");
    for k in ["weights_mib", "kv_mib", "compute_mib"] {
        assert!(small[k].is_u64(), "{k}: {small}");
    }
    let (kind, message) = c.fails("models.plan", json!({"model": "nonesuch"})).await;
    assert_eq!(kind, "bad_params");
    assert!(message.contains("nonesuch"), "{message}");
    let (kind, _) = c
        .fails("models.plan", json!({"model": "tiny", "kv": "q3"}))
        .await;
    assert_eq!(kind, "bad_params");
    c.shutdown().await;
}
