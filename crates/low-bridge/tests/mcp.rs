//! `tests/fixtures/bridge/mcp.jsonl` replayed against the real host, with real servers:
//! config.toml names `tracker` (Streamable HTTP; its tool list is in the cache, so
//! listing it reaches nothing), and a trusted project adds `files` (a `/bin/sh` script that
//! speaks legacy MCP over stdio), `db` (turned off in its `.low/settings.local.toml`) and a
//! `tracker` of its own (hidden by the user's).
//!
//! The fixture's requests are sent in order. The host's replies are compared with the
//! fixture's after turning back the temporary paths, the project id and the script's
//! command line, and leaving out `listed` (the local time the cache was written). Every
//! `app.event` type the fixture shows must come from the host too. No network.
#![cfg(unix)]

mod common;

use common::{Client, Home};
use low_bridge::{BridgeConfig, MockScript};
use low_core::config::McpServer;
use low_core::host::HostConfig;
use low_core::mcp::config::{Def, SavedKey};
use low_core::mcp::list::{self, Cache};
use low_core::secrets::{KeyStore, MemoryKeyStore};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const DEMO: &str = "/Users/demo";
const FIXTURE_ID: &str = "9d41c7e2a0b3";
const NPX: &str = "npx -y @modelcontextprotocol/server-filesystem .";

/// A legacy server over stdio, as the filesystem server of the fixture answers.
const SCRIPT: &str = r#"#!/bin/sh
echo "secure-filesystem-server running on stdio" >&2
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/^{"id":\([0-9]*\),.*/\1/p')
  case "$line" in
    *'"method":"server/discover"'*)
      printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"Method not found"}}\n' "$id" ;;
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"secure-filesystem-server","version":"0.6.2"}}}\n' "$id" ;;
    *'"method":"tools/list"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"read_file","description":"Read a file.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]},"annotations":{"readOnlyHint":true}},{"name":"list_directory","description":"List a folder.","inputSchema":{"type":"object","properties":{"path":{"type":"string"}},"required":["path"]},"annotations":{"readOnlyHint":true}}]}}\n' "$id" ;;
  esac
done
"#;

fn fixture() -> Vec<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge/mcp.jsonl");
    std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// `v` with every string `from` in it replaced by `to`, and `listed` left out.
fn turned(v: &Value, swaps: &[(&str, &str)]) -> Value {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            for (from, to) in swaps {
                if !from.is_empty() {
                    s = s.replace(from, to);
                }
            }
            Value::String(s)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| turned(x, swaps)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| k.as_str() != "listed")
                .map(|(k, x)| (k.clone(), turned(x, swaps)))
                .collect(),
        ),
        x => x.clone(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mcp_jsonl_replays_against_the_host() {
    let home = Home::like_a_mac("mcp-fixture");
    let root = home.root.to_string_lossy().into_owned();
    let script = home.write("files.sh", SCRIPT);
    let command = format!("/bin/sh {}", script.display());
    home.write(
        ".config/low/config.toml",
        "[mcp.servers.tracker]\nurl = \"https://mcp.example.com/mcp\"\n",
    );
    let website = home.folder("code/website");
    home.write(
        "code/website/.low/settings.toml",
        &format!(
            "[mcp.servers.files]\ncommand = \"/bin/sh\"\nargs = [\"{}\"]\n\n\
             [mcp.servers.db]\ncommand = \"db-mcp\"\nargs = [\"--ro\"]\n\n\
             [mcp.servers.tracker]\nurl = \"https://tracker.example.org/mcp\"\n",
            script.display()
        ),
    );
    home.write(
        "code/website/.low/settings.local.toml",
        "[mcp.servers.db]\nenabled = false\n",
    );
    low_core::trust::Trust::load(&home.paths)
        .set(&website, true)
        .unwrap();

    // The tracker's tools were listed before: a cache, and a key in the keychain.
    let tracker = McpServer {
        url: Some("https://mcp.example.com/mcp".into()),
        ..Default::default()
    };
    let def = Def::new("tracker", &tracker, &website);
    list::write_cache(
        &list::cache_file(&home.paths.cache, "tracker", &def.hash()),
        &Cache {
            v: 1,
            server: "tracker".into(),
            fetched: "2026-11-28T16:10:00Z".into(),
            era: low_core::mcp::era::Era::Modern,
            protocol: "2026-07-28".into(),
            server_info: Some(low_types::McpPeer {
                name: "tracker-mcp".into(),
                version: "1.4.0".into(),
            }),
            list_changed: true,
            ttl_ms: Some(300_000),
            tools: vec![
                json!({"name":"create_issue","title":"Create issue","description":"Open an issue in the tracker.",
                    "inputSchema":{"type":"object","properties":{"title":{"type":"string"}},"required":["title"]},
                    "annotations":{"destructiveHint":true}}),
                json!({"name":"export_all","description":"Export every issue as CSV.",
                    "inputSchema":{"type":"string"}}),
            ],
        },
    )
    .unwrap();
    let store = Arc::new(MemoryKeyStore::new());
    store
        .set(
            "mcp.tracker",
            &serde_json::to_string(&SavedKey {
                key: "tk-old".into(),
                bound: def.key_binding(),
            })
            .unwrap(),
        )
        .unwrap();
    let mut host = HostConfig::new(home.paths.clone());
    host.key_store = Some(store.clone());
    let mut c = Client::start_cfg(
        BridgeConfig {
            host,
            mock: Some(MockScript::default()),
        },
        1 << 20,
    );
    let project = c
        .ok(
            "projects.add",
            json!({"path": website.display().to_string()}),
        )
        .await;
    let host_id = project["id"].as_str().unwrap().to_string();

    let lines = fixture();
    let mut problems = Vec::new();
    let to_host = [(DEMO, root.as_str()), (FIXTURE_ID, host_id.as_str())];
    let back = [
        (command.as_str(), NPX),
        (root.as_str(), DEMO),
        (host_id.as_str(), FIXTURE_ID),
    ];
    for line in &lines {
        let msg = &line["msg"];
        match (line["dir"].as_str().unwrap(), msg["id"].as_u64()) {
            ("c2h", Some(id)) => {
                let params = turned(&msg["params"], &to_host);
                c.send_as(id, msg["method"].as_str().unwrap(), params).await;
            }
            ("h2c", Some(id)) => {
                let got = match c.reply(id).await {
                    Ok(r) => json!({"id": id, "result": r}),
                    Err(e) => json!({"id": id, "error": e}),
                };
                let (want, got) = (turned(msg, &[]), turned(&got, &back));
                if want != got {
                    problems.push(format!("reply {id}:\n  fixture {want}\n  host    {got}"));
                }
            }
            _ => {}
        }
    }
    c.drain(Duration::from_millis(300)).await;
    let got: Vec<Value> = c
        .log
        .iter()
        .filter(|g| g.msg["method"] == "app.event")
        .map(|g| g.msg["params"]["type"].clone())
        .collect();
    for line in lines.iter().filter(|l| l["msg"]["method"] == "app.event") {
        let want = &line["msg"]["params"]["type"];
        if !got.contains(want) {
            problems.push(format!(
                "app.event {want} never came; the host sent {got:?}"
            ));
        }
    }
    assert!(problems.is_empty(), "mcp.jsonl:\n{}", problems.join("\n"));

    // The toggles: the user's server in config.toml, the project's in its local file, and
    // the key removed from the keychain.
    let config = std::fs::read_to_string(home.paths.config_file()).unwrap();
    assert!(config.contains("[mcp.servers.tracker]") && config.contains("enabled = false"));
    assert!(!config.contains("files"), "{config}");
    let local = std::fs::read_to_string(website.join(".low/settings.local.toml")).unwrap();
    assert!(
        local.contains("[mcp.servers.files]\nenabled = false"),
        "{local}"
    );
    assert!(store.saved("mcp.tracker").is_none());
    c.shutdown().await;
}
