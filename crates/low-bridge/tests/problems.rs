//! `models.delete`, `server.log` and `jobs.discard`, a broken config.toml in `hello` and
//! `app.event`, and a missing project folder, through the real host with a mock model (the
//! hub's mock starter; no llama-server runs). Then what fixes them: `config.reload`, a
//! local model's `ctx` and `kv` (the memory remedies), and `projects.update` with a `path`.

mod common;

use common::{Client, Home, toml_str};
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
        "[[local.models]]\nid = \"granite-4.2-3b\"\npath = \"/models/granite.gguf\"\n\n[[local.models]]\nid = \"bonsai-2.5-27b\"\npath = {}\n",
        toml_str(&bonsai)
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
async fn a_removed_models_projector_goes_with_it_only_from_the_models_folder() {
    let home = Home::new("models-delete-mmproj");
    let models = home.paths.models_dir();
    std::fs::create_dir_all(&models).unwrap();
    let (gemma, proj) = (models.join("gemma.gguf"), models.join("mmproj-gemma.gguf"));
    std::fs::write(&gemma, "gguf").unwrap();
    std::fs::write(&proj, "gguf").unwrap();
    let qwen = home.write("mine/qwen.gguf", "gguf");
    let own = home.write("mine/mmproj-qwen.gguf", "gguf");
    let config = format!(
        "[[local.models]]\nid = \"gemma\"\npath = {}\nmmproj = {}\n\n[[local.models]]\nid = \"qwen\"\npath = {}\nmmproj = {}\n",
        toml_str(&gemma),
        toml_str(&proj),
        toml_str(&qwen),
        toml_str(&own)
    );
    let mut c = start(&home, &config);
    c.hello().await;
    c.ok("models.delete", json!({"id": "gemma", "delete_file": true}))
        .await;
    assert!(!gemma.exists() && !proj.exists());
    c.ok("models.delete", json!({"id": "qwen", "delete_file": true}))
        .await;
    assert!(!qwen.exists());
    assert!(
        own.exists(),
        "a projector outside the models folder is kept"
    );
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

/// The `app.event` `config_problem` the host sent, taken from the queue.
fn config_problems(c: &mut Client) -> Vec<serde_json::Value> {
    c.take("app.event")
        .into_iter()
        .filter(|g| g.msg["params"]["type"] == "config_problem")
        .map(|g| g.msg["params"]["data"].clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_reload_says_whether_config_toml_reads_now() {
    let home = Home::new("config-reload");
    let mut c = start(&home, "[ui]\ntheme = low-dark\n");
    assert!(c.hello().await.get("config_problem").is_some());
    c.drain(std::time::Duration::from_millis(50)).await;
    config_problems(&mut c);
    // Still broken: the answer and the event say why.
    let r = c.ok("config.reload", json!({})).await;
    assert_eq!(r["config_problem"]["line"], 2, "{r}");
    let said = config_problems(&mut c);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0]["problem"], r["config_problem"]);
    // Fixed: the host uses it, and the banner goes.
    std::fs::write(
        home.paths.config_file(),
        "default_model = \"local/granite-4.2-3b\"\n[ui]\ntheme = \"low-light\"\n",
    )
    .unwrap();
    let r = c.ok("config.reload", json!({})).await;
    assert_eq!(r, json!({}));
    assert_eq!(config_problems(&mut c), [json!({})]);
    let settings = c.ok("settings.get", json!({})).await;
    assert_eq!(settings["config"]["ui"]["theme"], "low-light");
    // Reading it again changes nothing, and says nothing.
    assert_eq!(c.ok("config.reload", json!({})).await, json!({}));
    assert!(config_problems(&mut c).is_empty());
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_local_model_s_context_and_cache_are_set_for_the_memory_remedies() {
    let home = Home::new("local-model-settings");
    let config = "# Models\n[[local.models]]\nid = \"granite-4.2-3b\"  # the small one\npath = \"/models/granite.gguf\"\n";
    let mut c = start(&home, config);
    c.hello().await;
    let set = |key: &str, value: serde_json::Value| json!({"key": key, "value": value, "model": "granite-4.2-3b"});
    c.ok("settings.set", set("local.models.ctx", json!(32768)))
        .await;
    c.ok("settings.set", set("local.models.kv", json!("q8_0")))
        .await;
    let text = std::fs::read_to_string(home.paths.config_file()).unwrap();
    assert!(text.starts_with("# Models\n"), "{text}");
    assert!(text.contains("id = \"granite-4.2-3b\"  # the small one\n"));
    assert!(text.contains("ctx = 32768\nkv = \"q8_0\"\n"), "{text}");
    let settings = c.ok("settings.get", json!({})).await;
    let model = &settings["config"]["local"]["models"][0];
    assert_eq!(
        (&model["ctx"], &model["kv"]),
        (&json!(32768), &json!("q8_0"))
    );
    // Back to the default.
    c.ok(
        "settings.unset",
        json!({"key": "local.models.ctx", "model": "granite-4.2-3b"}),
    )
    .await;
    let text = std::fs::read_to_string(home.paths.config_file()).unwrap();
    assert!(!text.contains("ctx ="), "{text}");
    // Refused, each with what is wrong.
    for (params, words) in [
        (
            json!({"key": "local.models.ctx", "value": 32768}),
            "name the local model",
        ),
        (
            json!({"key": "local.models.ctx", "value": 32768, "model": "ghost"}),
            "there is no local model ghost",
        ),
        (
            json!({"key": "local.models.kv", "value": "q9", "model": "granite-4.2-3b"}),
            "is a cache type",
        ),
        (
            json!({"key": "default_model", "value": "x", "model": "granite-4.2-3b"}),
            "`model` goes only with",
        ),
    ] {
        let (kind, message) = c.fails("settings.set", params).await;
        assert_eq!(kind, "bad_params");
        assert!(message.contains(words), "{message}");
    }
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_moved_project_is_located_with_its_sessions_and_its_open_one_goes_on() {
    let home = Home::new("relocate");
    let mut c = start(&home, "default_model = \"local/granite-4.2-3b\"\n");
    c.hello().await;
    let folder = home.folder("code/api-server");
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let opened = c
        .ok(
            "session.open",
            json!({"new": {"project": p["id"], "model": null}}),
        )
        .await;
    let id = opened["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&id, 10).await;
    c.ok("session.send", json!({"id": id, "text": "hi"})).await;
    c.follow(&mut m, |m| !m.state.status.busy && m.state.cells.len() == 2)
        .await;

    let moved = home.root.join("work").join("api-server");
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&folder, &moved).unwrap();
    c.drain(std::time::Duration::from_millis(50)).await;
    c.take("app.event");
    let now = c
        .ok(
            "projects.update",
            json!({"id": p["id"], "path": moved.to_str().unwrap()}),
        )
        .await;
    assert_eq!(now["id"], p["id"]);
    assert_eq!(now["path"], moved.to_str().unwrap());
    assert!(now.get("missing").is_none(), "{now}");
    let types: Vec<serde_json::Value> = c
        .take("app.event")
        .into_iter()
        .map(|g| g.msg["params"]["type"].clone())
        .collect();
    assert!(types.contains(&json!("projects_changed")), "{types:?}");
    assert!(types.contains(&json!("sessions_changed")), "{types:?}");
    let list = c.ok("sessions.list", json!({"project": p["id"]})).await;
    assert_eq!(list["sessions"][0]["id"], id.as_str(), "{list}");
    // The open session goes on, in the new folder.
    c.ok("session.send", json!({"id": id, "text": "again"}))
        .await;
    c.follow(&mut m, |m| !m.state.status.busy && m.state.cells.len() == 4)
        .await;
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&moved))
        .join(format!("{id}.jsonl"));
    assert!(std::fs::read_to_string(&log).unwrap().contains("again"));
    // A folder that is not there is refused.
    let (kind, message) = c
        .fails(
            "projects.update",
            json!({"id": p["id"], "path": home.root.join("nowhere").to_str().unwrap()}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    assert!(message.starts_with("projects.update: "), "{message}");
    c.shutdown().await;
}
