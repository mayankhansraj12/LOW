//! Sign in with ChatGPT through the real host: `auth_chatgpt.jsonl`'s conversation, sent
//! as recorded, against `low_core::auth::fake` on 127.0.0.1 standing in for OpenAI, with
//! the fake's "browser" opening each page the host reports. The host's replies and job
//! events must be the fixture's, after normalising what a recording cannot fix: job ids
//! (learned from the replies), times, and the port and start token of `open_url` (which
//! must be a page on this computer). Events of a job between those the fixture records
//! may only say it is `running`. No line the host writes holds a token, a code or the
//! authorize URL.

mod common;

use common::{Client, Home, PATIENCE};
use low_bridge::BridgeConfig;
use low_core::auth::fake::{AuthorizeScript, FakeOpenAi};
use low_core::host::HostConfig;
use low_core::secrets::MemoryKeyStore;
use low_core::setup::Endpoints;
use serde_json::Value;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

struct Line {
    dir: String,
    msg: Value,
}

fn fixture(name: &str) -> Vec<Line> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge")
        .join(format!("{name}.jsonl"));
    std::fs::read_to_string(path)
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

/// A page on this computer that forwards to the sign-in:
/// `http://127.0.0.1:<port>/auth/start?a=<token>`.
fn is_start_page(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let Some((port, token)) = rest.split_once("/auth/start?a=") else {
        return false;
    };
    port.parse::<u16>().is_ok_and(|p| p > 0)
        && !token.is_empty()
        && token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// The job (in a reply or an event) with its times dropped, its id in the fixture's
/// numbering, and its page checked and replaced.
fn normalise(v: &mut Value, ids: &HashMap<u64, u64>) {
    match v {
        Value::Object(m) => {
            m.remove("started");
            m.remove("updated");
            if let Some(Value::String(url)) = m.get("open_url") {
                assert!(
                    is_start_page(url),
                    "open_url is not a page on this computer: {url}"
                );
                m.insert("open_url".into(), Value::String("<page>".into()));
            }
            if m.contains_key("spec")
                && let Some(id) = m.get("id").and_then(Value::as_u64)
                && let Some(ours) = ids.get(&id)
            {
                m.insert("id".into(), (*ours).into());
            }
            for (_, x) in m.iter_mut() {
                normalise(x, ids);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| normalise(x, ids)),
        _ => {}
    }
}

/// In a `keys.status` reply, the rows of keyed providers by name only: whether a key is
/// set in this machine's environment is not the test's business.
fn keys_only_accounts(v: &mut Value) {
    if let Some(keys) = v.get_mut("keys").and_then(Value::as_array_mut) {
        for k in keys.iter_mut().filter(|k| k.get("account").is_none()) {
            *k = serde_json::json!({"provider": k["provider"]});
        }
    }
}

fn host(home: &Home, fake: &FakeOpenAi, store: Arc<MemoryKeyStore>) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.endpoints = Endpoints::all_at(&fake.url);
    cfg.key_store = Some(store);
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: None,
        },
        1 << 20,
    )
}

fn job_event(g: &common::Got, id: u64) -> bool {
    g.method() == Some("job.event") && g.msg["params"]["id"] == id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_fixture_through_the_real_host() {
    let home = Home::new("auth");
    let fake = FakeOpenAi::start().await;
    let mut c = host(&home, &fake, Arc::new(MemoryKeyStore::default()));
    c.hello().await;
    let lines = fixture("auth_chatgpt");
    // Fixture job id -> host job id, and back.
    let mut theirs: HashMap<u64, u64> = HashMap::new();
    let mut ours: HashMap<u64, u64> = HashMap::new();
    let mut problems = Vec::new();
    let mut pending: Option<u64> = None;
    for (i, line) in lines.iter().enumerate() {
        let no = i + 1;
        if line.dir == "c2h" {
            let method = line.msg["method"].as_str().unwrap();
            let mut params = line.msg["params"].clone();
            if method == "jobs.cancel" {
                let id = params["job"].as_u64().unwrap();
                params["job"] = theirs[&id].into();
            }
            // The user declines the consent page.
            let consent = params["spec"]["consent"] == true;
            fake.set_authorize(if consent {
                AuthorizeScript::Deny
            } else {
                AuthorizeScript::Approve
            });
            pending = Some(c.send(method, params).await);
            continue;
        }
        if line.msg.get("method").is_none() {
            // A reply.
            let id = pending.take().expect("a reply follows a request");
            let mut got = match c.reply(id).await {
                Ok(r) => r,
                Err(e) => {
                    problems.push(format!("line {no}: an error: {e}"));
                    continue;
                }
            };
            if let (Some(f), Some(h)) = (
                line.msg["result"]["job"]["id"].as_u64(),
                got["job"]["id"].as_u64(),
            ) {
                theirs.insert(f, h);
                ours.insert(h, f);
            }
            normalise(&mut got, &ours);
            let mut want = line.msg["result"].clone();
            normalise(&mut want, &HashMap::new());
            keys_only_accounts(&mut got);
            keys_only_accounts(&mut want);
            if got != want {
                problems.push(format!("line {no}: reply\n  want {want}\n  got  {got}"));
            }
            continue;
        }
        // A job event: the next of that job in the state the fixture records.
        let mut want = line.msg["params"].clone();
        let fid = want["id"].as_u64().unwrap();
        let hid = theirs[&fid];
        let state = want["state"].clone();
        let page = want.get("open_url").is_some();
        let got = loop {
            let g = c
                .wait_for(PATIENCE, |g| job_event(g, hid))
                .await
                .unwrap_or_else(|| panic!("line {no}: job {hid} stopped reporting"));
            let p = &g.msg["params"];
            if p["state"] == state && (!page || p.get("open_url").is_some()) {
                break p.clone();
            }
            if p["state"] != "running" {
                problems.push(format!("line {no}: job {hid} ended early: {p}"));
                break p.clone();
            }
        };
        // The user goes through the page, unless the fixture cancels while it is open.
        if page {
            let cancels = lines.get(i + 1).is_some_and(|l| l.dir == "c2h");
            if !cancels {
                let url = got["open_url"].as_str().unwrap().to_string();
                let fake = fake.clone();
                tokio::spawn(async move {
                    let _ = fake.browse(&url).await;
                });
            }
        }
        let mut got = got;
        normalise(&mut got, &ours);
        normalise(&mut want, &HashMap::new());
        if got != want {
            problems.push(format!("line {no}: job.event\n  want {want}\n  got  {got}"));
        }
    }
    // Nothing secret ever reached the client.
    for g in &c.log {
        let text = g.msg.to_string();
        for needle in [
            "eyJ",
            "access_token",
            "refresh_token",
            "id_token",
            "code_verifier",
            "/authorize",
        ] {
            if text.contains(needle) {
                problems.push(format!("the host wrote `{needle}`: {text}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    c.shutdown().await;
}
