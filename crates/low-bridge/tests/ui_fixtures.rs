//! The golden test of the mockup screens in bridge form: `tests/fixtures/ui/screens/*.jsonl`
//! equal what the `ui_fixtures` example writes from `low_view::fixtures` (the same check as
//! `cargo run -p low-bridge --features fixtures --example ui_fixtures -- --check`), and
//! every line reads as the protocol's types.
//!
//! Needs the `fixtures` feature: `cargo test -p low-bridge --features fixtures --test
//! ui_fixtures`. Without it the file is empty.
#![cfg(feature = "fixtures")]

#[path = "../examples/ui_fixtures.rs"]
mod ui_fixtures;

use low_bridge::wire::{ProjectList, SessionList, SessionState};
use serde_json::Value;

#[test]
fn the_screens_are_what_the_generator_writes() {
    let differ = ui_fixtures::differences(&ui_fixtures::screens_dir());
    assert!(
        differ.is_empty(),
        "not what low_view::fixtures gives; run `cargo run -p low-bridge --features fixtures \
         --example ui_fixtures` and commit the result:\n  {}",
        differ.join("\n  ")
    );
}

/// The answers the Mac app decodes into the protocol's types read as those types.
#[test]
fn the_screens_answers_read_as_the_protocol_types() {
    for entry in std::fs::read_dir(ui_fixtures::screens_dir()).unwrap() {
        let path = entry.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let method = |id: &Value| {
            lines
                .iter()
                .find(|l| l["dir"] == "c2h" && &l["msg"]["id"] == id)
                .and_then(|l| l["msg"]["method"].as_str())
                .unwrap_or("")
                .to_string()
        };
        for l in lines.iter().filter(|l| l["dir"] == "h2c") {
            let Some(result) = l["msg"].get("result") else {
                let e: Result<low_types::AppEvent, _> =
                    serde_json::from_value(l["msg"]["params"].clone());
                assert!(e.is_ok(), "{}: {l}", path.display());
                continue;
            };
            let r = result.clone();
            let ok = match method(&l["msg"]["id"]).as_str() {
                "projects.list" => serde_json::from_value::<ProjectList>(r).is_ok(),
                "sessions.list" => serde_json::from_value::<SessionList>(r).is_ok(),
                "session.attach" => serde_json::from_value::<SessionState>(r).is_ok(),
                "models.overview" => {
                    serde_json::from_value::<low_types::overview::ModelsOverview>(r).is_ok()
                }
                "models.list" => {
                    serde_json::from_value::<Vec<low_types::ModelRow>>(r["models"].clone()).is_ok()
                }
                _ => true,
            };
            assert!(ok, "{}: {l}", path.display());
        }
    }
}
