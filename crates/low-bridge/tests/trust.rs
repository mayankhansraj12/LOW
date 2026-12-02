//! `tests/fixtures/bridge/trust.jsonl` replayed against the real host: a folder with its own
//! `.low/settings.toml` that nobody has decided about is `trust_pending`; "Don't trust"
//! and trusting it later go to `trust.toml` through `projects.update`, and a host started
//! afterwards reads them back.
//!
//! The fixture's requests are sent in order with its folder turned into one under a
//! temporary home, and the host's replies and notifications are compared with the
//! fixture's after turning back the project id (a hash of the real path) and the path (as
//! the recording on a Mac writes it, [`Recorded`]), and leaving out `last_opened` (the time
//! the test runs).

mod common;

use common::{Client, Home, Recorded};
use low_bridge::MockScript;
use serde_json::Value;
use std::time::Duration;

const DEMO: &str = "/Users/demo";
const FIXTURE_ID: &str = "9d41c7e2a0b3";

fn fixture() -> Vec<Value> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge/trust.jsonl");
    std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// `v` with every string `from` in it replaced by `to`, and `last_opened` left out.
fn turned(v: &Value, swaps: &[(&str, &str)]) -> Value {
    match v {
        Value::String(s) => {
            let mut s = s.clone();
            for (from, to) in swaps {
                s = s.replace(from, to);
            }
            Value::String(s)
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| turned(x, swaps)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| k.as_str() != "last_opened")
                .map(|(k, x)| (k.clone(), turned(x, swaps)))
                .collect(),
        ),
        x => x.clone(),
    }
}

#[tokio::test]
async fn trust_jsonl_replays_against_the_host() {
    let home = Home::like_a_mac("trust-fixture");
    let root = home.root.to_string_lossy().into_owned();
    let recorded = Recorded::new(&home.root, DEMO);
    let website = home.folder("code/website");
    home.write(
        "code/website/.low/settings.toml",
        "[permissions]\nallow = [\"bash(npm test*)\"]\n",
    );
    let mut c = Client::start(&home, MockScript::default());
    let lines = fixture();
    let mut host_id = String::new();
    let mut problems = Vec::new();
    for line in &lines {
        let msg = &line["msg"];
        match (line["dir"].as_str().unwrap(), msg["id"].as_u64()) {
            ("c2h", Some(id)) => {
                let to_host = [(DEMO, root.as_str()), (FIXTURE_ID, host_id.as_str())];
                let params = turned(&msg["params"], &to_host);
                c.send_as(id, msg["method"].as_str().unwrap(), params).await;
            }
            ("h2c", Some(id)) => {
                let got = match c.reply(id).await {
                    Ok(r) => serde_json::json!({"id": id, "result": r}),
                    Err(e) => serde_json::json!({"id": id, "error": e}),
                };
                if host_id.is_empty() {
                    host_id = got["result"]["id"].as_str().unwrap_or_default().into();
                }
                let back = [(host_id.as_str(), FIXTURE_ID)];
                let (want, got) = (turned(msg, &[]), turned(&recorded.value(&got), &back));
                if want != got {
                    problems.push(format!("reply {id}:\n  fixture {want}\n  host    {got}"));
                }
            }
            _ => {}
        }
    }
    let events = |v: &[Value]| -> Vec<Value> {
        v.iter()
            .filter(|m| m["method"] == "app.event")
            .map(|m| m["params"].clone())
            .collect()
    };
    let want = events(
        &lines
            .iter()
            .filter(|l| l["dir"] == "h2c")
            .map(|l| l["msg"].clone())
            .collect::<Vec<_>>(),
    );
    c.drain(Duration::from_millis(300)).await;
    let got = events(&c.log.iter().map(|g| g.msg.clone()).collect::<Vec<_>>());
    if want != got {
        problems.push(format!("app.event: fixture {want:?}\n  host {got:?}"));
    }
    assert!(problems.is_empty(), "trust.jsonl:\n{}", problems.join("\n"));
    c.shutdown().await;

    // Recorded in trust.toml, so a host started later agrees, and the folder's own rules
    // now apply.
    assert!(low_core::trust::is_trusted(&home.paths, &website));
    let mut again = Client::start(&home, MockScript::default());
    let list = again.ok("projects.list", serde_json::json!({})).await;
    let p = &list["projects"][0];
    assert_eq!(p["trusted"], true);
    assert!(p.get("trust_pending").is_none(), "answered: {p}");
    again.shutdown().await;
}

#[tokio::test]
async fn an_undecided_folders_rules_are_not_used_until_it_is_trusted() {
    let home = Home::like_a_mac("trust-rules");
    let website = home.folder("code/website");
    home.write(
        "code/website/.low/settings.toml",
        "[permissions]\ndeny = [\"bash(npm publish*)\"]\n",
    );
    let cfg = low_core::config::Config::default();
    let rules = |trusted: Option<bool>| {
        let (c, t) =
            low_core::wiring::session_config(&cfg, &home.paths, &website, trusted).unwrap();
        (c.permissions.deny, t)
    };
    assert_eq!(rules(None), (vec![], false), "undecided");
    let mut c = Client::start(&home, MockScript::default());
    let p = c
        .ok(
            "projects.add",
            serde_json::json!({"path": website.to_str().unwrap()}),
        )
        .await;
    assert_eq!(p["trust_pending"], true);
    c.ok(
        "projects.update",
        serde_json::json!({"id": p["id"], "trusted": true}),
    )
    .await;
    assert_eq!(rules(None), (vec!["bash(npm publish*)".to_string()], true));
    c.shutdown().await;
}
