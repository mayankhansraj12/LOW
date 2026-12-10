//! `usage.*` through the real host (docs/bridge-protocol.md 7.7, plan section 6).
//!
//! - `usage.jsonl` replayed: a ledger is seeded with the classes, kinds and dates the
//!   fixture shows (a priced, a plan, a local and an unpriced model over a week; a session
//!   with a sub-agent, a compaction, a retry, a partial and an approximate record), the
//!   fixture's requests are sent as recorded, and the replies are compared after
//!   normalising what a recording cannot fix: every number (the fixture's figures are made
//!   up), dates and day labels (the seed is relative to today), cursors, the temporary
//!   home for `/Users/demo`, the words of an `offline` failure, and the counts in a job's
//!   notes. Keys must match exactly, so a count left out when 0 is checked. The last line (a status with `billing` and `price`)
//!   needs a metered provider: the mock is local, so it is left to `wire_fixtures.rs`.
//! - A scripted mock session, then its usage through `usage.summary` and `usage.records`.
//! - "Check for latest prices" against a fake prices page on 127.0.0.1: one request per
//!   call, none without one.
//!
//! No network.

mod common;

use common::{Client, Home, PATIENCE, Recorded};
use low_bridge::mock::MockReply;
use low_bridge::{BridgeConfig, MockScript};
use low_core::host::HostConfig;
use low_core::usage::{LedgerSink, UsageSink};
use low_types::UsageRecord;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const DEMO: &str = "/Users/demo";

/// Put `root` where a string in `v` names the fixture's demo home.
fn swap_home(v: &mut Value, root: &str) {
    match v {
        Value::String(s) if s.contains(DEMO) => *s = s.replace(DEMO, root),
        Value::Array(a) => a.iter_mut().for_each(|x| swap_home(x, root)),
        Value::Object(o) => o.values_mut().for_each(|x| swap_home(x, root)),
        _ => {}
    }
}

struct Line {
    dir: String,
    msg: Value,
}

fn fixture() -> Vec<Line> {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bridge/usage.jsonl");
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

fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && s.bytes()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

/// `Mon 23 Nov`.
fn is_day_label(s: &str) -> bool {
    let p: Vec<&str> = s.split(' ').collect();
    p.len() == 3
        && p[0].len() == 3
        && p[2].len() == 3
        && !p[1].is_empty()
        && p[1].bytes().all(|b| b.is_ascii_digit())
}

/// Digits as `N`.
fn digits(s: &str) -> String {
    let mut out = String::new();
    let mut in_number = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !in_number {
                out.push('N');
            }
            in_number = true;
        } else {
            in_number = false;
            out.push(c);
        }
    }
    out
}

/// `cannot write X: <the system's words> (os error N)`, with the system's words and number
/// left out: macOS says "No such file or directory (os error 2)" where Windows says "The
/// system cannot find the path specified. (os error 3)".
fn os_error(s: &str) -> Option<String> {
    let at = s.find(" (os error ")?;
    let colon = s[..at].rfind(": ")?;
    Some(format!("{}: (the system's error)", &s[..colon]))
}

/// What a recording cannot fix, made the same on both sides.
fn norm(v: &Value, root: &Recorded) -> Value {
    match v {
        Value::Number(_) => json!(0),
        Value::String(s) => {
            let s = root.text(s);
            Value::String(if is_date(&s) {
                "DATE".into()
            } else if is_day_label(&s) {
                "DAY".into()
            } else if s.starts_with('c')
                && s.contains('-')
                && s[1..].bytes().all(|b| b.is_ascii_digit() || b == b'-')
            {
                "CURSOR".into()
            } else if s.ends_with(" sessions") || s.starts_with("Read ") {
                digits(&s)
            } else if s.len() == 12
                && s.bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                // A project's id, which the host makes up.
                "PROJECT".into()
            } else if s.starts_with("could not reach the prices page:") {
                "could not reach the prices page".into()
            } else if let Some(said) = os_error(&s) {
                // The system's own words for an error differ by OS.
                said
            } else {
                s
            })
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| norm(x, root)).collect()),
        Value::Object(o) => {
            Value::Object(o.iter().map(|(k, x)| (k.clone(), norm(x, root))).collect())
        }
        other => other.clone(),
    }
}

/// The differences between the fixture's value and the host's, by path.
fn diff(path: &str, f: &Value, h: &Value, out: &mut Vec<String>) {
    let at = |k: &str| {
        if path.is_empty() {
            k.to_string()
        } else {
            format!("{path}.{k}")
        }
    };
    match (f, h) {
        (Value::Object(a), Value::Object(b)) => {
            // A job's `rate` is there only when the host could measure one, which depends
            // on how fast the runner is (on Windows, once): like every number, not compared.
            let timed = |k: &str| k == "rate";
            for (k, x) in a {
                match b.get(k) {
                    Some(y) => diff(&at(k), x, y, out),
                    None if timed(k) => {}
                    None => out.push(format!("{}: only in the fixture", at(k))),
                }
            }
            for k in b.keys().filter(|k| !a.contains_key(*k) && !timed(k)) {
                out.push(format!("{}: only from the host", at(k)));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            if a.len() != b.len() {
                out.push(format!(
                    "{path}: {} items in the fixture, {} from the host",
                    a.len(),
                    b.len()
                ));
            }
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                diff(&format!("{path}[{i}]"), x, y, out);
            }
        }
        _ if f != h => out.push(format!("{path}: the fixture has {f}, the host {h}")),
        _ => {}
    }
}

/// The figures plan-frontier 5.3 added to summaries and pages. `usage.jsonl` was recorded
/// before them and `usage_cache.jsonl` checks them, so where the fixture leaves one out the
/// host's is dropped before the two are compared.
const LATER: [&str; 7] = [
    "cache_expect",
    "saved_usd",
    "ttft_ms",
    "out_tps",
    "cache_misses",
    "series_groups",
    "groups",
];

/// `h` without the [`LATER`] keys that `f`, the fixture's value at the same place, lacks.
fn drop_later(f: &Value, h: &mut Value) {
    match (f, h) {
        (Value::Object(a), Value::Object(b)) => {
            b.retain(|k, _| a.contains_key(k) || !LATER.contains(&k.as_str()));
            for (k, x) in a {
                if let Some(y) = b.get_mut(k) {
                    drop_later(x, y);
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for (x, y) in a.iter().zip(b.iter_mut()) {
                drop_later(x, y);
            }
        }
        _ => {}
    }
}

/// A day `n` days before today, local.
fn ago(n: i64) -> String {
    low_core::usage::day_of(low_core::usage::now_ms() - n * 86_400_000)
}

/// A time `n` days ago, an hour before now: the seed's records keep their order.
fn at_of(n: i64) -> i64 {
    low_core::usage::now_ms() - n * 86_400_000 - 3_600_000
}

/// Whether a page's `next` is `c<at_ms>-<YYYYMM>-<offset>` of its last record.
fn names_last(page: &Value) -> bool {
    let last = page["records"].as_array().and_then(|r| r.last()).unwrap();
    let month = last["day"].as_str().unwrap()[..7].replace('-', "");
    let head = format!("c{}-{month}-", last["at_ms"]);
    page["next"].as_str().is_some_and(|n| {
        n.strip_prefix(&head)
            .is_some_and(|o| !o.is_empty() && o.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn record(v: Value) -> UsageRecord {
    serde_json::from_value(v).unwrap()
}

/// A log's first line, its tag first as LOW writes it (`json!` would sort the keys).
fn session_line(id: &str, cwd: &str) -> String {
    // The values as JSON strings: a Windows folder's backslashes are escapes.
    format!(
        r#"{{"t":"session","v":1,"id":{},"cwd":{},"created":"2026-10-01 09:00","model":"anthropic/claude-opus-5-5","low":"0.1.0"}}"#,
        json!(id),
        json!(cwd)
    )
}

/// The week the summaries show, the session the drill-down shows (today, as in the
/// fixture, so the week holds its approximate, partial and unpriced requests), its log with
/// its title, the project, and `import.json`.
fn seed(home: &Home, root: &str) -> String {
    let dir = home.paths.usage_dir();
    let sink = LedgerSink::new(dir.clone());
    let project = Path::new(root)
        .join("code")
        .join("parsekit")
        .display()
        .to_string();
    std::fs::create_dir_all(&project).unwrap();
    for n in (0..7).rev() {
        let day = ago(n);
        let mut i = 0;
        let mut next = || {
            i += 1;
            at_of(n) + i * 1000
        };
        // The week's one turn (the fixture's `turns` of its first day): only the first
        // day's records carry its number. Turns are counted per session within a month, so
        // a number repeated on every day would count again after a month began in the week.
        let common = |at: i64| {
            let mut r = json!({"at_ms": at, "day": day, "project": project, "kind": "turn",
                   "wall_ms": 9000, "session": "20261120-0900-weekly"});
            if n == 6 {
                r["turn"] = json!(1);
            }
            r
        };
        let with = |mut a: Value, b: Value| {
            for (k, v) in b.as_object().unwrap() {
                a[k] = v.clone();
            }
            a
        };
        for _ in 0..3 {
            let retries = if matches!(n, 5 | 4 | 1) { 1 } else { 0 };
            sink.record(&record(with(common(next()), json!({
                "provider": "anthropic", "model": "claude-opus-5-5", "billing": "metered",
                "usage": {"input": 1200, "cache_read": 48000, "cache_write": 900, "output": 412, "reasoning": 100},
                "cost_usd": 0.0271, "price": "shipped:2026-11-29:434e229b", "retries": retries}))));
        }
        for _ in 0..3 {
            sink.record(&record(with(common(next()), json!({
                "provider": "chatgpt", "model": "gpt-6.2-sol", "billing": "plan",
                "usage": {"input": 600, "cache_read": 9000, "cache_write": 0, "output": 640, "reasoning": 180},
                "api_equiv_usd": 0.0085}))));
        }
        for _ in 0..2 {
            sink.record(&record(with(
                common(next()),
                json!({
                "provider": "local", "model": "bonsai-2.5-27b", "billing": "local",
                "usage": {"input": 40000, "cache_read": 0, "cache_write": 0, "output": 1900}}),
            )));
        }
        if n != 2 {
            sink.record(&record(with(
                common(next()),
                json!({
                "provider": "openai", "model": "gpt-x", "billing": "metered",
                "usage": {"input": 10000, "cache_read": 0, "cache_write": 0, "output": 330}}),
            )));
        }
    }
    // The session of the drill-down: the fixture's records, oldest first, today.
    let lines = fixture();
    let page = |id: u64| {
        lines
            .iter()
            .find(|l| l.dir == "h2c" && l.msg["id"] == id)
            .unwrap()
            .msg["result"]["records"]
            .as_array()
            .unwrap()
            .clone()
    };
    let mut recs: Vec<Value> = page(3).into_iter().chain(page(4)).collect();
    recs.reverse();
    let start = at_of(0);
    let first = recs[0]["at_ms"].as_i64().unwrap();
    for mut r in recs {
        let at = start + (r["at_ms"].as_i64().unwrap() - first);
        r["at_ms"] = json!(at);
        // Today's, as the week's records of today are, whatever the clock says.
        r["day"] = json!(ago(0));
        r["project"] = json!(project);
        sink.record(&record(r));
    }
    // Its log, with a command the user ran (lists leave out a session with nothing said
    // in it) and its title, in the project LOW lists.
    let key = low_core::engine::project_key(std::path::Path::new(&project));
    let sessions = home.paths.sessions_dir().join(&key);
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join("20261129-0915-k3f9aq.jsonl"),
        format!(
            "{}\n{}\n{}\n",
            session_line("20261129-0915-k3f9aq", &project),
            json!({"t":"shell","command":"cargo test"}),
            json!({"t":"title","title":"Why does the parser reject 007?"})
        ),
    )
    .unwrap();
    // Two older sessions for the import job to read.
    for (id, requests) in [("20261001-0900-oldaaa", 2), ("20261002-0900-oldbbb", 1)] {
        std::fs::write(
            sessions.join(format!("{id}.jsonl")),
            format!(
                "{}\n{{\"t\":\"turn\",\"stats\":{{\"usage\":{{\"input\":100,\"cache_read\":0,\"cache_write\":0,\"output\":10}},\"read_ms\":0.0,\"gen_ms\":0.0,\"wall_ms\":100,\"tool_ms\":0,\"requests\":{requests},\"cost_usd\":0.001}}}}\n",
                session_line(id, &project),
            ),
        )
        .unwrap();
    }
    std::fs::write(dir.join("import.json"), "{}").unwrap();
    std::fs::create_dir_all(home.paths.config.clone()).unwrap();
    std::fs::write(
        home.paths.config_file(),
        "[[prices]]\nprovider = \"work\"\nmodel = \"gpt-x\"\ninput = 1.5\noutput = 6.0\nas_of = \"2026-11-20\"\n\n\
         [[prices]]\nprovider = \"openai\"\nmodel = \"gpt-y\"\ninput = -1.0\noutput = 1.0\n",
    )
    .unwrap();
    std::fs::create_dir_all(format!("{root}/Desktop")).unwrap();
    project
}

/// A prices page on 127.0.0.1: each request gets the next of `answers` (status, body);
/// the requests' heads are kept.
struct Prices {
    url: String,
    seen: Arc<Mutex<Vec<String>>>,
}

fn prices_page(answers: Vec<(u16, String)>) -> Prices {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/prices.toml", l.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let n = AtomicUsize::new(0);
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { return };
            let mut head = Vec::new();
            let mut b = [0u8; 1];
            while !head.ends_with(b"\r\n\r\n") && s.read(&mut b).unwrap_or(0) == 1 {
                head.push(b[0]);
            }
            log.lock()
                .unwrap()
                .push(String::from_utf8_lossy(&head).into_owned());
            let i = n.fetch_add(1, Ordering::SeqCst);
            let (status, body) = answers.get(i).cloned().unwrap_or((500, String::new()));
            let _ = write!(
                s,
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    Prices { url, seen }
}

/// LOW's table, newer: three prices changed and two rows added (the fixture's "3 prices
/// changed, 2 added").
fn newer_table() -> String {
    let mut t = low_core::pricing::SHIPPED
        .replace("version = \"2026-11-29\"", "version = \"2026-12-15\"")
        .replacen("input = 4.0", "input = 4.5", 1)
        .replacen("input = 2.0", "input = 2.5", 1)
        .replacen("input = 0.10", "input = 0.15", 1);
    for m in ["claude-next-1", "gpt-next-1"] {
        t.push_str(&format!(
            "\n[[prices]]\nprovider = \"anthropic\"\nmodel = \"{m}\"\ninput = 1.0\noutput = 2.0\nas_of = \"2026-12-15\"\nsource = \"https://example.com/prices\"\n"
        ));
    }
    t
}

/// LOW's table, newer, with `as_of` taken from its fifth row (openai/gpt-6.2-sol).
fn undated_table() -> String {
    let t =
        low_core::pricing::SHIPPED.replace("version = \"2026-11-29\"", "version = \"2026-12-15\"");
    let at = t.find("model = \"gpt-6.2-sol\"").unwrap();
    let (head, tail) = t.split_at(at);
    format!("{head}{}", tail.replacen("as_of = \"2026-11-29\"\n", "", 1))
}

fn host(home: &Home, prices_url: Option<String>) -> Client {
    let mut cfg = HostConfig::new(home.paths.clone());
    cfg.prices_url = prices_url;
    Client::start_cfg(
        BridgeConfig {
            host: cfg,
            mock: Some(MockScript::replies([MockReply::text("ok")])),
        },
        1 << 20,
    )
}

fn is_job(g: &common::Got) -> bool {
    g.method() == Some("job.event")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usage_fixture_replays_against_the_host() {
    let home = Home::new("usage-replay");
    let root = home.root.display().to_string();
    let parsekit = seed(&home, &root);
    let recorded = Recorded::new(&home.root, DEMO);
    let page = prices_page(vec![
        (200, newer_table()),
        (503, String::new()),
        (200, undated_table()),
    ]);
    let mut a = host(&home, None);
    a.hello().await;
    let project = a.ok("projects.add", json!({"path": parsekit})).await;
    let other = Home::new("usage-replay-b");
    let mut b = host(&other, Some(page.url.clone()));
    b.hello().await;

    let lines = fixture();
    let mut diffs: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut live: Option<String> = None;
    let mut i = 0;
    while i < lines.len() {
        let line = &lines[i];
        i += 1;
        if line.dir != "c2h" {
            continue;
        }
        let id = line.msg["id"].as_u64().unwrap();
        let method = line.msg["method"].as_str().unwrap();
        // The fixture's demo home becomes this test's home in each string value (not in
        // the JSON text: a Windows path's backslashes would be escapes there).
        let mut params = line.msg["params"].clone();
        swap_home(&mut params, &root);
        if id == 4 {
            params["before"] = json!(cursor.clone().expect("page 1 has a cursor"));
        }
        if method == "session.send" {
            if live.is_none() {
                let s = a
                    .ok(
                        "session.open",
                        json!({"new": {"project": project["id"], "model": null}}),
                    )
                    .await;
                live = Some(s["id"].as_str().unwrap().to_string());
            }
            params["id"] = json!(live.clone().unwrap());
        }
        let c = if matches!(id, 9..=11) { &mut b } else { &mut a };
        c.send_as(id, method, params).await;
        let got = match c.reply(id).await {
            Ok(r) => json!({"result": r}),
            Err(e) => json!({"error": e}),
        };
        let want = lines
            .iter()
            .find(|l| l.dir == "h2c" && l.msg["id"] == id)
            .unwrap()
            .msg
            .clone();
        let want = json!({"result": want.get("result"), "error": want.get("error")});
        let got = json!({"result": got.get("result"), "error": got.get("error")});
        let mut got = got;
        if id == 12 && got["result"]["job"]["state"] == "running" {
            // The job may start before its reply is written.
            got["result"]["job"]["state"] = json!("queued");
        }
        if id == 3 {
            cursor = got["result"]["next"].as_str().map(str::to_string);
            // Both cursors name the page's last record as the host does.
            assert!(names_last(&want["result"]), "{}", want["result"]["next"]);
            assert!(names_last(&got["result"]), "{}", got["result"]["next"]);
        }
        let mut d = Vec::new();
        let mut later = got.clone();
        drop_later(&want, &mut later);
        diff(
            "",
            &norm(&want, &recorded),
            &norm(&later, &recorded),
            &mut d,
        );
        diffs.extend(d.into_iter().map(|x| {
            let x = x
                .strip_prefix("result.")
                .or(x.strip_prefix("error."))
                .unwrap_or(&x)
                .to_string();
            format!("{id} {x}")
        }));
        if id == 12 {
            // The job's events: the first and the last as recorded, running between.
            let job = got["result"]["job"]["id"].as_u64().unwrap();
            let want: Vec<&Value> = lines[i..]
                .iter()
                .skip_while(|l| l.msg["method"] != "job.event")
                .take_while(|l| l.dir == "h2c" && l.msg["method"] == "job.event")
                .map(|l| &l.msg)
                .collect();
            let mut events = Vec::new();
            loop {
                let g = c
                    .wait_for(PATIENCE, |g| is_job(g) && g.msg["params"]["id"] == job)
                    .await
                    .expect("the import job reports");
                let state = g.msg["params"]["state"].as_str().unwrap().to_string();
                events.push(g.msg.clone());
                if state != "running" && state != "queued" {
                    break;
                }
            }
            for (which, w, h) in [
                ("first", want[0], &events[0]),
                ("last", *want.last().unwrap(), events.last().unwrap()),
            ] {
                let mut d = Vec::new();
                diff("", &norm(w, &recorded), &norm(h, &recorded), &mut d);
                diffs.extend(d.into_iter().map(|x| format!("{which} job.event {x}")));
            }
            for e in &events[1..events.len() - 1] {
                assert_eq!(e["params"]["state"], "running", "{e}");
            }
            let result = &events.last().unwrap()["params"]["result"];
            assert_eq!(
                (
                    result["logs"].as_u64(),
                    result["records"].as_u64(),
                    result["approx"].as_u64()
                ),
                (Some(3), Some(2), Some(2)),
                "{result}"
            );
        }
        // Figures the normalising hides, checked here.
        match id {
            1 => {
                let r = &got["result"];
                assert_eq!(r["rows"].as_array().unwrap().len(), 4);
                assert_eq!(r["series"].as_array().unwrap().len(), 7);
                // The week's, then the session's nine.
                assert_eq!(r["total"]["requests"], 7 * 8 + 6 + 9);
                assert_eq!(r["total"]["unpriced"], 6 + 1);
                assert_eq!(r["total"]["approx"], 3);
                assert_eq!(r["total"]["partial"], 1);
            }
            3 => {
                let r = &got["result"];
                let seqs: Vec<u64> = r["records"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x["seq"].as_u64().unwrap())
                    .collect();
                assert_eq!(seqs, [9, 3, 8, 7, 6]);
                assert_eq!(r["session"]["label"], "Why does the parser reject 007?");
                assert_eq!(r["session"]["project_id"], project["id"]);
                assert_eq!(r["session"]["has_log"], true);
                assert_eq!(r["session"]["requests"], 9);
            }
            5 => assert_eq!(got["result"]["rows"], 4),
            7 => assert_eq!(got["result"]["can_update"], false),
            9 => assert_eq!(
                got["result"],
                json!({"as_of": "2026-12-15", "changed": 3, "added": 2, "removed": 0})
            ),
            _ => {}
        }
    }
    // Only "Check for latest prices" asked the prices page, once each, saying only `low`.
    let seen = page.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3);
    for s in &seen {
        assert!(
            s.to_ascii_lowercase().contains("user-agent: low\r\n"),
            "{s}"
        );
        assert!(!s.to_ascii_lowercase().contains("cookie"), "{s}");
    }
    assert_eq!(
        diffs,
        Vec::<String>::new(),
        "the host and usage.jsonl differ"
    );
    a.shutdown().await;
    b.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mock_session_s_requests_are_its_usage() {
    let home = Home::new("usage-mock");
    let mut c = Client::start(
        &home,
        MockScript::replies([MockReply::text("one"), MockReply::text("two")]),
    );
    c.hello().await;
    let (_, id) = c.new_session(&home.folder("work")).await;
    let mut m = c.attach(&id, 200).await;
    for (n, text) in ["first", "second"].iter().enumerate() {
        c.ok("session.send", json!({"id": id, "text": text})).await;
        c.follow(&mut m, |m| {
            !m.state.status.busy
                && m.state.cells.len() == 2 * (n + 1)
                && m.state.cells.iter().all(|c| !c.streaming)
        })
        .await;
    }
    let stats = m.state.status.stats.clone();
    let summary = c
        .ok("usage.summary", json!({"range": "day", "group": "session"}))
        .await;
    let row = summary["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == id.as_str())
        .unwrap_or_else(|| panic!("no row for {id}: {summary}"))
        .clone();
    assert_eq!(row["requests"].as_u64(), Some(u64::from(stats.requests)));
    assert_eq!(row["usage"]["output"].as_u64(), Some(stats.usage.output));
    assert_eq!(row["has_log"], true);
    assert_eq!(summary["billing"][0]["billing"], "local");
    let page = c
        .ok("usage.records", json!({"session": id, "limit": 1}))
        .await;
    assert_eq!(page["records"].as_array().unwrap().len(), 1);
    assert_eq!(page["more"], stats.requests > 1);
    assert_eq!(page["records"][0]["kind"], "turn");
    let next = c
        .ok(
            "usage.records",
            json!({"session": id, "limit": 10, "before": page["next"]}),
        )
        .await;
    assert_eq!(
        next["records"].as_array().unwrap().len() as u32,
        stats.requests - 1
    );
    // A bad cursor is the client's mistake.
    let (kind, _) = c
        .fails("usage.records", json!({"before": "nonsense", "limit": 1}))
        .await;
    assert_eq!(kind, "bad_params");
    let (kind, _) = c
        .fails("usage.summary", json!({"from": "2026-02-30"}))
        .await;
    assert_eq!(kind, "bad_params");
    // Export to a temporary path.
    let path = home.root.join("usage.csv");
    let x = c
        .ok(
            "usage.export",
            json!({"query": {"range": "day", "group": "model"}, "what": "records", "format": "csv", "path": path}),
        )
        .await;
    assert_eq!(x["rows"].as_u64(), Some(u64::from(stats.requests)));
    let text = std::fs::read_to_string(&path).unwrap();
    assert_eq!(x["bytes"].as_u64(), Some(text.len() as u64));
    assert_eq!(text.lines().count() as u32, 1 + stats.requests);
    // A bad query leaves the file it would have replaced as it was, and nothing beside it.
    let (kind, _) = c
        .fails(
            "usage.export",
            json!({"query": {"from": "2026-02-30", "group": "model"}, "what": "rows", "format": "csv", "path": path}),
        )
        .await;
    assert_eq!(kind, "bad_params");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    assert!(!home.root.join("usage.csv.part").exists());
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prices_are_asked_for_only_when_the_user_does() {
    let home = Home::new("usage-prices");
    let page = prices_page(vec![(200, newer_table())]);
    let mut c = host(&home, Some(page.url.clone()));
    c.hello().await;
    let list = c.ok("usage.prices", json!({})).await;
    assert_eq!(list["can_update"], true);
    c.ok("usage.summary", json!({})).await;
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(
        page.seen.lock().unwrap().is_empty(),
        "nothing is fetched on its own"
    );
    let got = c.ok("usage.update_prices", json!({})).await;
    assert_eq!(got["changed"], 3);
    assert_eq!(page.seen.lock().unwrap().len(), 1);
    let list = c.ok("usage.prices", json!({})).await;
    assert_eq!(
        list["updated"].as_str(),
        Some(low_core::usage::today().as_str())
    );
    assert!(
        list["prices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["origin"] == "fetched" && r["model"] == "claude-next-1")
    );
    c.shutdown().await;
}

fn fixture_named(name: &str) -> Vec<Line> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/bridge")
        .join(name);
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

/// [`norm`], and an hour's key (`2026-11-29T09`) keeps only its hour.
fn norm_hours(v: &Value, root: &Recorded) -> Value {
    match v {
        Value::String(s) if s.len() == 13 && s.as_bytes()[10] == b'T' && is_date(&s[..10]) => {
            Value::String(format!("DATE{}", &s[10..]))
        }
        Value::Array(a) => Value::Array(a.iter().map(|x| norm_hours(x, root)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), norm_hours(x, root)))
                .collect(),
        ),
        other => norm(other, root),
    }
}

/// Unix ms of `hour`:10 today, local (from the local midnight: every offset is a
/// multiple of 15 minutes).
fn today_at(hour: i64) -> i64 {
    let today = low_core::usage::today();
    let step = 15 * 60_000;
    let mut midnight = low_core::usage::now_ms() / step * step;
    while low_core::usage::day_of(midnight - 1) == today {
        midnight -= step;
    }
    midnight + hour * 3_600_000 + 10 * 60_000
}

/// The week of `usage_cache.jsonl`'s first answer: a priced model that reads from the
/// cache and missed it twice (expired, effort), a plan model that missed it once (model),
/// a local and an unpriced model (one request a day), each with a first token. One turn
/// a day: turns are counted per session within a month, so a single turn spanning the
/// week would count again on the first day of a new month and the answer's shape would
/// depend on the date.
fn seed_cache_week(home: &Home) {
    let sink = LedgerSink::new(home.paths.usage_dir());
    let project = home.folder("code/parsekit").display().to_string();
    let mut seq = 0;
    for n in (0..7).rev() {
        let day = ago(n);
        let mut put = |v: Value| {
            seq += 1;
            let mut r = json!({"at_ms": at_of(n) + seq * 1000, "day": day, "project": project,
                "kind": "turn", "wall_ms": 9000, "ttft_ms": 1200,
                "session": "20261123-0900-weekly", "seq": seq, "turn": 7 - n});
            for (k, x) in v.as_object().unwrap() {
                r[k] = x.clone();
            }
            sink.record(&record(r));
        };
        for i in 0..2 {
            let miss = match (n, i) {
                (5, 1) => json!({"cache_read": 0, "cache_miss": "expired"}),
                (3, 1) => json!({"cache_read": 0, "input": 30000, "cache_miss": "effort"}),
                _ => json!({}),
            };
            let mut usage = json!({"input": 1200, "cache_read": 48000, "cache_write": 900,
                "output": 412, "reasoning": 100});
            for (k, x) in miss.as_object().unwrap() {
                if k != "cache_miss" {
                    usage[k] = x.clone();
                }
            }
            let mut r = json!({"provider": "anthropic", "model": "claude-opus-5-5",
                "billing": "metered", "usage": usage, "cost_usd": 0.0271,
                "price": "shipped:2026-11-29:434e229b", "cache_expect": 50000,
                "retries": u32::from(n == 4)});
            if let Some(m) = miss.get("cache_miss") {
                r["cache_miss"] = m.clone();
            }
            put(r);
        }
        for i in 0..3 {
            let mut r = json!({"provider": "chatgpt", "model": "gpt-6.2-sol", "billing": "plan",
                "usage": {"input": 600, "cache_read": 9000, "cache_write": 0, "output": 640, "reasoning": 180},
                "api_equiv_usd": 0.0085, "cache_expect": 9500});
            if (n, i) == (1, 0) {
                r["usage"]["cache_read"] = json!(0);
                r["cache_miss"] = json!("model");
            }
            put(r);
        }
        for _ in 0..2 {
            put(
                json!({"provider": "local", "model": "bonsai-2.5-27b", "billing": "local",
                "usage": {"input": 40000, "cache_read": 0, "cache_write": 0, "output": 1900}}),
            );
        }
        put(json!({"provider": "openai", "model": "gpt-x",
            "billing": "metered",
            "usage": {"input": 10000, "cache_read": 0, "cache_write": 0, "output": 330}}));
    }
    std::fs::write(home.paths.usage_dir().join("import.json"), "{}").unwrap();
}

/// Today by the hour of `usage_cache.jsonl`'s second answer: the priced model alone, at
/// 09, 10, 11 and 14, with one expired miss at 11.
fn seed_cache_day(home: &Home) {
    let sink = LedgerSink::new(home.paths.usage_dir());
    let project = home.folder("code/parsekit").display().to_string();
    let day = low_core::usage::today();
    for (seq, (hour, miss)) in [
        (9, false),
        (10, false),
        (11, false),
        (11, true),
        (14, false),
    ]
    .into_iter()
    .enumerate()
    {
        let mut r = json!({"at_ms": today_at(hour), "day": day, "project": project,
            "kind": "turn", "wall_ms": 9000, "ttft_ms": 1300,
            "session": "20261129-0900-hourly", "seq": seq + 1, "turn": 1,
            "provider": "anthropic", "model": "claude-opus-5-5", "billing": "metered",
            "usage": {"input": 1200, "cache_read": 48000, "cache_write": 900, "output": 412},
            "cost_usd": 0.0271, "price": "shipped:2026-11-29:434e229b", "cache_expect": 50000});
        if miss {
            r["usage"]["cache_read"] = json!(0);
            r["cache_miss"] = json!("expired");
        }
        sink.record(&record(r));
    }
    std::fs::write(home.paths.usage_dir().join("import.json"), "{}").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_usage_cache_fixture_replays_against_the_host() {
    let week = Home::new("usage-cache-week");
    seed_cache_week(&week);
    let today = Home::new("usage-cache-day");
    seed_cache_day(&today);
    let mut a = host(&week, None);
    a.hello().await;
    let mut b = host(&today, None);
    b.hello().await;
    let lines = fixture_named("usage_cache.jsonl");
    let mut diffs = Vec::new();
    for line in lines.iter().filter(|l| l.dir == "c2h") {
        let id = line.msg["id"].as_u64().unwrap();
        let method = line.msg["method"].as_str().unwrap();
        let c = if id == 1 { &mut a } else { &mut b };
        let root = Recorded::new(if id == 1 { &week.root } else { &today.root }, DEMO);
        c.send_as(id, method, line.msg["params"].clone()).await;
        let got = match c.reply(id).await {
            Ok(r) => json!({"result": r}),
            Err(e) => json!({"error": e}),
        };
        let want = &lines
            .iter()
            .find(|l| l.dir == "h2c" && l.msg["id"] == id)
            .unwrap()
            .msg;
        let want = json!({"result": want.get("result"), "error": want.get("error")});
        let got = json!({"result": got.get("result"), "error": got.get("error")});
        let mut d = Vec::new();
        diff(
            "",
            &norm_hours(&want, &root),
            &norm_hours(&got, &root),
            &mut d,
        );
        diffs.extend(d.into_iter().map(|x| format!("{id} {x}")));
        // Figures the normalising hides, checked here.
        let r = &got["result"];
        match id {
            1 => {
                let groups: Vec<&str> = r["series_groups"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|g| g["key"].as_str().unwrap())
                    .collect();
                assert_eq!(
                    groups,
                    [
                        "anthropic/claude-opus-5-5",
                        "chatgpt/gpt-6.2-sol",
                        "local/bonsai-2.5-27b",
                        "openai/gpt-x"
                    ]
                );
                for p in r["series"].as_array().unwrap() {
                    let parts: u64 = p["groups"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|g| g["requests"].as_u64().unwrap())
                        .sum();
                    assert_eq!(Some(parts), p["requests"].as_u64(), "{p}");
                }
                let reasons: Vec<&str> = r["cache_misses"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| m["reason"].as_str().unwrap())
                    .collect();
                assert_eq!(reasons, ["expired", "effort", "model"]);
                assert_eq!(r["cache_misses"][0]["tokens"], 50000);
                assert_eq!(r["total"]["ttft_ms"], 1200);
            }
            2 => {
                let busy: Vec<&str> = r["series"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| p["requests"].as_u64() > Some(0))
                    .map(|p| &p["key"].as_str().unwrap()[10..])
                    .collect();
                assert_eq!(busy, ["T09", "T10", "T11", "T14"]);
                assert_eq!(r["series"][11]["requests"], 2);
            }
            _ => {}
        }
    }
    assert_eq!(
        diffs,
        Vec::<String>::new(),
        "the host and usage_cache.jsonl differ"
    );
    a.shutdown().await;
    b.shutdown().await;
}
