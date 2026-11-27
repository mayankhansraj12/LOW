//! Every line of every fixture in `tests/fixtures/bridge/` decodes into the wire types and
//! encodes back to the same JSON value, so the fixtures, the Rust types and the protocol
//! document agree. `apps/macos/Tests/LowProtocolTests` checks the same files against the
//! Swift types.
//!
//! A fixture line is `{"dir":"c2h"|"h2c","msg":{...}}`, optionally with `"note"` (for
//! people) and `"invalid":true` (a request that must be rejected, e.g. an unknown method).

use low_bridge::wire::{self, Envelope, Notification, Request, RpcError};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// The fixtures `docs/bridge-protocol.md` lists as required.
const REQUIRED: &[&str] = &[
    "hello",
    "chat_basic",
    "chat_tools_approval",
    "paging",
    "jobs_pull",
    "term_basic",
    "errors",
];

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bridge")
}

fn fixtures() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = std::fs::read_dir(fixtures_dir())
        .expect("tests/fixtures/bridge exists")
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
        .map(|p| {
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect();
    files.sort();
    files
}

/// Paths where two JSON values differ, for readable failures.
fn differences(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(v), Some(w)) => differences(v, w, &p, out),
                    (Some(v), None) => out.push(format!("{p}: lost on re-encoding (was {v})")),
                    (None, Some(w)) => out.push(format!("{p}: added on re-encoding ({w})")),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                differences(v, w, &format!("{path}[{i}]"), out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} became {b}")),
        _ => {}
    }
}

fn same(file: &str, no: usize, original: &Value, rebuilt: &Value) -> Result<(), String> {
    let mut out = Vec::new();
    differences(original, rebuilt, "msg", &mut out);
    if out.is_empty() {
        Ok(())
    } else {
        Err(format!("{file}.jsonl:{no}: {}", out.join("; ")))
    }
}

#[derive(Default)]
struct Seen {
    methods: BTreeSet<String>,
    notifications: BTreeSet<String>,
}

fn check_file(name: &str, text: &str, seen: &mut Seen) -> Vec<String> {
    let mut problems = Vec::new();
    // Requests waiting for their reply, by id.
    let mut open: BTreeMap<u64, String> = BTreeMap::new();
    let mut lines = 0;
    for (i, raw) in text.lines().enumerate() {
        let no = i + 1;
        if raw.trim().is_empty() {
            continue;
        }
        lines += 1;
        let r = check_line(name, no, raw, &mut open, seen);
        if let Err(e) = r {
            problems.push(e);
        }
    }
    if lines == 0 {
        problems.push(format!("{name}.jsonl is empty"));
    }
    for (id, method) in open {
        problems.push(format!(
            "{name}.jsonl: request {id} ({method}) has no reply"
        ));
    }
    problems
}

fn check_line(
    file: &str,
    no: usize,
    raw: &str,
    open: &mut BTreeMap<u64, String>,
    seen: &mut Seen,
) -> Result<(), String> {
    let at = |m: String| format!("{file}.jsonl:{no}: {m}");
    let line: Value = serde_json::from_str(raw).map_err(|e| at(format!("not JSON: {e}")))?;
    let obj = line.as_object().ok_or_else(|| at("not an object".into()))?;
    for k in obj.keys() {
        if !["dir", "msg", "note", "invalid"].contains(&k.as_str()) {
            return Err(at(format!("unknown wrapper key `{k}`")));
        }
    }
    let dir = obj.get("dir").and_then(Value::as_str).unwrap_or("");
    let invalid = obj.get("invalid").and_then(Value::as_bool).unwrap_or(false);
    let msg = obj
        .get("msg")
        .cloned()
        .ok_or_else(|| at("no `msg`".into()))?;
    let env: Envelope =
        serde_json::from_value(msg.clone()).map_err(|e| at(format!("not an envelope: {e}")))?;
    same(file, no, &msg, &wire::to_exact_value(&env))?;

    match (dir, env.id, env.method.as_deref()) {
        ("c2h", Some(id), Some(method)) => {
            if env.result.is_some() || env.error.is_some() {
                return Err(at("a request carries a result or an error".into()));
            }
            if open.insert(id, method.to_string()).is_some() {
                return Err(at(format!("id {id} is already waiting for a reply")));
            }
            let parsed = Request::parse(method, env.params.clone());
            if invalid {
                return match parsed {
                    Ok(_) => Err(at("marked invalid but the request parses".into())),
                    Err(_) => Ok(()),
                };
            }
            if env.params.is_none() {
                return Err(at("requests always carry `params` (`{}` when empty)".into()));
            }
            let req = parsed.map_err(|e| at(format!("{}: {}", method, e.message)))?;
            seen.methods.insert(method.to_string());
            let rebuilt = Envelope::request(id, req.method(), req.params());
            same(file, no, &msg, &wire::to_exact_value(&rebuilt))
        }
        ("c2h", _, _) => Err(at("a client line must be a request with an id".into())),
        ("h2c", None, Some(method)) => {
            if env.params.is_none() {
                return Err(at("notifications always carry `params`".into()));
            }
            let n: Notification = serde_json::from_value(msg.clone())
                .map_err(|e| at(format!("{method} notification: {e}")))?;
            seen.notifications.insert(method.to_string());
            same(file, no, &msg, &wire::to_exact_value(&n))
        }
        ("h2c", Some(id), None) => {
            let method = open
                .remove(&id)
                .ok_or_else(|| at(format!("reply {id} answers no open request")))?;
            match (env.result, env.error) {
                (Some(result), None) => {
                    let typed = wire::retype_result(&method, result).map_err(at)?;
                    same(
                        file,
                        no,
                        &msg,
                        &wire::to_exact_value(&Envelope::ok(id, typed)),
                    )
                }
                (None, Some(e)) => {
                    let e: RpcError = e;
                    if e.code != e.kind.code() {
                        return Err(at(format!("{:?} goes with code {}", e.kind, e.kind.code())));
                    }
                    same(file, no, &msg, &wire::to_exact_value(&Envelope::err(id, e)))
                }
                _ => Err(at("a reply has exactly one of `result` and `error`".into())),
            }
        }
        _ => Err(at(format!(
            "`dir` must be c2h or h2c and match the message (got `{dir}`)"
        ))),
    }
}

#[test]
fn every_fixture_line_round_trips() {
    let files = fixtures();
    let mut seen = Seen::default();
    let mut problems = Vec::new();
    for (name, text) in &files {
        problems.extend(check_file(name, text, &mut seen));
    }
    let names: BTreeSet<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    for r in REQUIRED {
        if !names.contains(r) {
            problems.push(format!("missing fixture {r}.jsonl"));
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

#[test]
fn fixtures_use_every_method_and_notification() {
    let mut seen = Seen::default();
    for (name, text) in fixtures() {
        check_file(&name, &text, &mut seen);
    }
    let missing: Vec<&str> = wire::METHODS
        .iter()
        .copied()
        .filter(|m| !seen.methods.contains(*m))
        .collect();
    assert!(missing.is_empty(), "no fixture calls {missing:?}");
    let missing: Vec<&str> = wire::NOTIFICATIONS
        .iter()
        .copied()
        .filter(|m| !seen.notifications.contains(*m))
        .collect();
    assert!(missing.is_empty(), "no fixture sends {missing:?}");
}

#[test]
fn invalid_requests_are_rejected_with_the_right_kind() {
    let e = Request::parse("session.frobnicate", Some(serde_json::json!({}))).unwrap_err();
    assert_eq!(e.kind, wire::ErrorKind::UnknownMethod);
    let e = Request::parse("session.attach", Some(serde_json::json!({"window": 200}))).unwrap_err();
    assert_eq!(e.kind, wire::ErrorKind::BadParams);
}
