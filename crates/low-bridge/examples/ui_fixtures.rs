//! Write the six mockup screens of `low_view::fixtures` in bridge form, for the macOS app
//! to replay: `tests/fixtures/ui/screens/<screen>.jsonl`, lines as in
//! `tests/fixtures/bridge/` (`{"dir":"c2h"|"h2c","msg":{...}}`).
//!
//!     cargo run -p low-bridge --features fixtures --example ui_fixtures
//!     cargo run -p low-bridge --features fixtures --example ui_fixtures -- --check
//!
//! `--check` writes nothing and fails when a file differs from what it would write, so a
//! test can keep the files equal to the generator. `--out DIR` writes elsewhere.
//!
//! Each screen starts with `hello` (the answer of `tests/fixtures/bridge/hello.jsonl`, or
//! one without config for onboarding), then the projects and their saved sessions. What
//! else a screen holds follows as the fixtures grow (seam S4: plan 2.8, FIX).

use low_bridge::wire::{ProjectList, SessionList, SessionRow};
use low_types::SessionStatus;
use low_view::fixtures::{self, Screen};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The `hello` answer the bridge fixtures record.
fn hello(has_config: bool) -> Value {
    let text = std::fs::read_to_string(root().join("tests/fixtures/bridge/hello.jsonl"))
        .expect("tests/fixtures/bridge/hello.jsonl");
    let mut result = text
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|l| l["dir"] == "h2c" && l["msg"]["id"] == 1)
        .map(|l| l["msg"]["result"].clone())
        .expect("hello's answer");
    result["has_config"] = json!(has_config);
    if !has_config && let Some(o) = result.as_object_mut() {
        o.remove("default_model");
    }
    result
}

/// What `screen` holds, in bridge form.
fn lines(screen: Screen) -> Vec<Value> {
    let state = fixtures::screen(screen);
    let m = &state.model;
    let mut out = Vec::new();
    let mut id = 0u64;
    let mut ask = |out: &mut Vec<Value>, method: &str, params: Value, result: Value| {
        id += 1;
        out.push(json!({"dir": "c2h", "msg": {"id": id, "method": method, "params": params}}));
        out.push(json!({"dir": "h2c", "msg": {"id": id, "result": result}}));
    };
    let has_config = m.has_model;
    let hello_params = json!({"protocol": 1, "client": {"name": "LOW.app", "version": "0.1.0"}});
    ask(&mut out, "hello", hello_params, hello(has_config));
    let projects = ProjectList {
        projects: m.projects.clone(),
    };
    ask(
        &mut out,
        "projects.list",
        json!({}),
        serde_json::to_value(&projects).unwrap(),
    );
    for p in &m.projects {
        let list = SessionList {
            sessions: m
                .sessions
                .get(&p.id)
                .into_iter()
                .flatten()
                .map(|meta| SessionRow {
                    meta: meta.clone(),
                    status: m
                        .statuses
                        .get(&meta.id)
                        .copied()
                        .unwrap_or(SessionStatus::Idle),
                    detail: m.details.get(&meta.id).cloned(),
                })
                .collect(),
        };
        ask(
            &mut out,
            "sessions.list",
            json!({"project": p.id}),
            serde_json::to_value(&list).unwrap(),
        );
    }
    if let Some(first) = out.first_mut() {
        first["note"] = json!(format!(
            "The {} mockup screen, from low_view::fixtures (written by the ui_fixtures example).",
            screen.name()
        ));
    }
    out
}

fn text(screen: Screen) -> String {
    let mut s = String::new();
    for l in lines(screen) {
        // `dir`, then `note`, then `msg`, as the bridge fixtures write them.
        let note = l
            .get("note")
            .map(|n| format!(",\"note\":{n}"))
            .unwrap_or_default();
        s.push_str(&format!(
            "{{\"dir\":{}{note},\"msg\":{}}}\n",
            l["dir"], l["msg"]
        ));
    }
    s
}

fn main() -> ExitCode {
    let mut check = false;
    let mut out = root().join("tests/fixtures/ui/screens");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--check" => check = true,
            "--out" => match args.next() {
                Some(d) => out = PathBuf::from(d),
                None => {
                    eprintln!("ui_fixtures: --out needs a folder");
                    return ExitCode::from(2);
                }
            },
            other => {
                eprintln!("ui_fixtures: unknown argument {other} (--check, --out DIR)");
                return ExitCode::from(2);
            }
        }
    }
    let mut differ = Vec::new();
    for screen in Screen::ALL {
        let file = out.join(format!("{}.jsonl", screen.name()));
        let want = text(screen);
        if check {
            if std::fs::read_to_string(&file).ok().as_deref() != Some(want.as_str()) {
                differ.push(file.display().to_string());
            }
            continue;
        }
        if let Err(e) = std::fs::create_dir_all(&out).and_then(|()| std::fs::write(&file, want)) {
            eprintln!("ui_fixtures: {}: {e}", file.display());
            return ExitCode::FAILURE;
        }
    }
    if !differ.is_empty() {
        eprintln!(
            "ui_fixtures: not what low_view::fixtures gives (run without --check to write):\n  {}",
            differ.join("\n  ")
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
