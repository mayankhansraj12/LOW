//! `models.delete`, `server.log` and `jobs.discard`, a broken config.toml in `hello` and
//! `app.event`, and a missing project folder, through the real host with a mock model (the
//! hub's mock starter; no llama-server runs).

mod common;

use common::{Client, Home};
use low_bridge::mock::{MockModel, MockReply, MockServer};
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_core::secrets::MemoryKeyStore;
use serde_json::json;
use std::sync::Arc;

/// A host whose `local/granite-4.2-3b` is the mock's, with `config` as config.toml.
fn start(home: &Home, config: &str) -> Client {
    let file = home.paths.config_file();
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, config).unwrap();
    let script = MockScript {
        models: vec![MockModel {
            model: "local/granite-4.2-3b".into(),
            window: Some(32768),
            // Served by the hub, as a local model is.
            load_ms: 10,
            server: Some(MockServer {
                port: 41231,
                ctx: Some(32768),
                model: None,
                ready: true,
            }),
            ..Default::default()
        }],
        replies: vec![MockReply {
            repeat: true,
            ..MockReply::text("Hello.")
        }],
    };
    let mut host = HostConfig::new(home.paths.clone());
    host.key_store = Some(Arc::new(MemoryKeyStore::new()));
    host.starter = Some(script.starter());
    Client::start_cfg(
        BridgeConfig {
            host,
            mock: Some(script),
        },
        1 << 20,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_model_is_removed_unless_a_session_uses_it() {
    let home = Home::new("models-delete");
    let bonsai = home.write("models/bonsai.gguf", "gguf");
    let config = format!(
        "[[local.models]]\nid = \"granite-4.2-3b\"\npath = \"/models/granite.gguf\"\n\n[[local.models]]\nid = \"bonsai-2.5-27b\"\npath = \"{}\"\n",
        bonsai.display()
    );
    let mut c = start(&home, &config);
    c.hello().await;
    let folder = home.folder("code/parsekit");
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    c.ok(
        "session.open",
        json!({"new": {"project": p["id"], "model": "local/granite-4.2-3b"}}),
    )
    .await;

    let (kind, words) = c
        .fails("models.delete", json!({"id": "granite-4.2-3b"}))
        .await;
    assert_eq!(kind, "bad_params");
    assert_eq!(
        words,
        "granite-4.2-3b is in use by 1 session; close it or switch its model first"
    );
    let (kind, _) = c.fails("models.delete", json!({"id": "ghost"})).await;
    assert_eq!(kind, "bad_params");

    c.ok(
        "models.delete",
        json!({"id": "bonsai-2.5-27b", "delete_file": true}),
    )
    .await;
    assert!(!bonsai.exists());
    let listed = c.ok("models.list", json!({})).await;
    let ids: Vec<&str> = listed["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    assert_eq!(ids, ["local/granite-4.2-3b"]);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_servers_log_is_its_last_lines_and_an_unknown_model_is_bad_params() {
    let home = Home::new("server-log");
    let mut c = start(
        &home,
        "[[local.models]]\nid = \"bonsai-2.5-27b\"\npath = \"/models/bonsai.gguf\"\n",
    );
    c.hello().await;
    let none = c
        .ok("server.log", json!({"model": "bonsai-2.5-27b", "lines": 3}))
        .await;
    assert_eq!(none, json!({"lines": []}));
    let logs = home.paths.logs_dir();
    std::fs::create_dir_all(&logs).unwrap();
    let text: String = (1..=700).map(|i| format!("line {i}\n")).collect();
    std::fs::write(logs.join("server-bonsai-2.5-27b-1795771200.log"), text).unwrap();
    let three = c
        .ok("server.log", json!({"model": "bonsai-2.5-27b", "lines": 3}))
        .await;
    assert_eq!(
        three,
        json!({"lines": ["line 698", "line 699", "line 700"]})
    );
    let most = c
        .ok(
            "server.log",
            json!({"model": "bonsai-2.5-27b", "lines": 9000}),
        )
        .await;
    assert_eq!(most["lines"].as_array().unwrap().len(), 500);
    let (kind, _) = c
        .fails("server.log", json!({"model": "ghost", "lines": 3}))
        .await;
    assert_eq!(kind, "bad_params");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_download_is_forgotten_with_its_partial_files() {
    let home = Home::new("jobs-discard");
    let part = home.write("home/data/models/m/Model-Q4_K.gguf.part", "half");
    let file = part.with_extension("");
    let spec = serde_json::to_value(low_types::JobSpec::Pull {
        spec: "org/Model-GGUF".into(),
        file: None,
    })
    .unwrap();
    let jobs = json!({"v": 1, "jobs": [{
        "id": 4, "spec": spec, "title": "Download org/Model-GGUF",
        "files": [file], "total": 8, "done": 4, "updated": 1795771200,
    }]});
    std::fs::create_dir_all(&home.paths.state).unwrap();
    std::fs::write(home.paths.state.join("jobs.json"), jobs.to_string()).unwrap();
    let mut c = start(&home, "");
    c.hello().await;
    let listed = c.ok("jobs.list", json!({})).await;
    assert_eq!(listed["jobs"][0]["id"], 4);
    assert_eq!(listed["jobs"][0]["state"], "cancelled");

    // Unknown: not an error, and nothing changes.
    c.ok("jobs.discard", json!({"job": 99})).await;
    assert_eq!(
        c.ok("jobs.list", json!({})).await["jobs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    c.ok("jobs.discard", json!({"job": 4})).await;
    assert_eq!(c.ok("jobs.list", json!({})).await, json!({"jobs": []}));
    assert!(!part.exists(), "what it fetched is deleted");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_broken_config_is_in_hello_until_a_reload_reads_it_and_a_gone_folder_is_missing() {
    let home = Home::new("config-problem");
    let mut c = start(&home, "[ui]\ntheme = low-dark\n");
    let hello = c.hello().await;
    let problem = &hello["config_problem"];
    assert_eq!(problem["line"], 2, "{hello}");
    assert!(problem["file"].as_str().unwrap().ends_with("config.toml"));
    assert!(!problem["message"].as_str().unwrap().is_empty());

    let folder = home.folder("code/gone");
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    assert!(p.get("missing").is_none(), "{p}");
    std::fs::remove_dir_all(&folder).unwrap();
    let list = c.ok("projects.list", json!({})).await;
    assert_eq!(list["projects"][0]["missing"], true, "{list}");
    c.shutdown().await;
}
