//! Attached files through the bridge (plan-attachments 8): `tests/fixtures/bridge/attach.jsonl`
//! played against the real host, in its order.
//!
//! A test binary is not `low`, so the reader child cannot run here: the files are text
//! (read in the host itself) and a video (refused from its first bytes), and the fixture's
//! PDF and pasted image are a Markdown file and a pasted CSV. Each reply decodes into the
//! wire types and has the fixture's fields; the values are checked against what the host
//! did with these files. A temporary `LOW_HOME`, the mock model, no network.

mod common;

use common::{Client, Home, Mirror, PATIENCE};
use low_bridge::MockScript;
use low_bridge::wire::{
    AttachPlanned, AttachSwept, AttachTextPart, AttachUsage, PathResult, RefList, Staged,
};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The fixture's first result for `method` (the reply to its first request of it).
fn fixture_result(method: &str) -> Value {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bridge/attach.jsonl");
    let lines: Vec<Value> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let id = lines
        .iter()
        .find(|l| l["dir"] == "c2h" && l["msg"]["method"] == method)
        .map(|l| l["msg"]["id"].clone())
        .unwrap_or_else(|| panic!("attach.jsonl has no {method}"));
    lines
        .iter()
        .find(|l| l["dir"] == "h2c" && l["msg"]["id"] == id && l["msg"].get("result").is_some())
        .map(|l| l["msg"]["result"].clone())
        .unwrap_or_else(|| panic!("attach.jsonl has no result for {method}"))
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

/// `host` has every field `fixture` has, but those named in `optional`, and no others
/// but those.
fn same_fields(what: &str, fixture: &Value, host: &Value, optional: &[&str]) {
    let opt: BTreeSet<String> = optional.iter().map(|s| s.to_string()).collect();
    let f: BTreeSet<String> = keys(fixture).difference(&opt).cloned().collect();
    let h: BTreeSet<String> = keys(host).difference(&opt).cloned().collect();
    assert_eq!(f, h, "{what}: the fixture has {fixture}, the host {host}");
}

fn mock() -> MockScript {
    MockScript::parse(
        r#"{"model": "mock/eyes", "vision": true, "pdf": true}
{"echo": true, "repeat": true}"#,
    )
    .unwrap()
}

/// Every cell settled, `cells` of them, and the turn over.
fn done(m: &Mirror, cells: usize) -> bool {
    !m.state.status.busy
        && m.state.cells.len() == cells
        && m.state.cells.iter().all(|c| !c.streaming)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn attach_jsonl_replays_against_the_host() {
    let home = Home::new("attach-replay");
    let folder = home.folder("parsekit");
    let notes = home.write(
        "Desktop/notes.md",
        "# Findings\n\nThe retry step cut failed uploads by a third.\nThe parser recovers.\n",
    );
    let paste = home.write(
        "Library/Caches/low/paste/paste-20261130-101512.csv",
        "month,uploads\nOct,120\nNov,80\n",
    );
    // An MP4's first box.
    let clip = home.root.join("Movies/clip.mp4");
    std::fs::create_dir_all(clip.parent().unwrap()).unwrap();
    let mut mp4 = vec![0, 0, 0, 0x18];
    mp4.extend_from_slice(b"ftypmp42\0\0\0\0mp42isom");
    mp4.resize(256, 0);
    std::fs::write(&clip, mp4).unwrap();

    let mut c = Client::start(&home, mock());
    c.hello().await;

    // A stage of three, one refused: all three are answered, in the order asked.
    let staged = c
        .ok(
            "attach.stage",
            json!({"files": [
                {"token": 1, "path": notes},
                {"token": 2, "path": paste, "name": "Pasted table", "temp": true},
                {"token": 3, "path": clip},
            ]}),
        )
        .await;
    let typed: Staged = serde_json::from_value(staged.clone()).unwrap();
    let fx = fixture_result("attach.stage");
    same_fields("attach.stage", &fx, &staged, &[]);
    same_fields(
        "a staged file",
        &fx["files"][0]["file"],
        &staged["files"][0]["file"],
        &["thumb"],
    );
    assert_eq!(
        typed.files.iter().map(|f| f.token).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let md = typed.files[0].file.clone().expect("notes.md is staged");
    let csv = typed.files[1].file.clone().expect("the paste is staged");
    assert_eq!(
        typed.files[2].refused.as_deref(),
        Some("clip.mp4 is a video. LOW does not read audio or video.")
    );
    assert_eq!(
        (md.name.as_str(), md.kind),
        ("notes.md", low_types::FileKind::Text)
    );
    assert_eq!(md.facts.lines, Some(4));
    assert_eq!(csv.name, "Pasted table");
    assert!(
        !paste.exists(),
        "the app's own copy is moved into the store"
    );
    assert!(
        notes.exists() && clip.exists(),
        "the user's files are untouched"
    );
    // Text is read within 300 ms: no progress for it.
    assert!(c.take("attach.progress").is_empty());

    // Before a session is open, by its model.
    let sends = json!([
        {"blob": md.blob, "form": "auto"},
        {"blob": csv.blob, "form": "auto"},
    ]);
    let early = c
        .ok("attach.plan", json!({"model": "mock/eyes", "files": sends}))
        .await;
    let early: AttachPlanned = serde_json::from_value(early).unwrap();
    assert_eq!(early.plans.len(), 2);
    assert_eq!(early.total.files, 2);
    assert!(early.total.fits, "{:?}", early.total);

    // The session's own plan.
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let s = c
        .ok(
            "session.open",
            json!({"new": {"project": p["id"], "model": "mock/eyes"}}),
        )
        .await;
    let id = s["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&id, 200).await;
    assert_eq!(m.state.status.vision, Some(true));
    assert!(
        m.state.status.inputs.is_some(),
        "the status says what the model takes"
    );
    let planned = c.ok("attach.plan", json!({"id": id, "files": sends})).await;
    let fx = fixture_result("attach.plan");
    same_fields("attach.plan", &fx, &planned, &[]);
    same_fields(
        "a plan",
        &fx["plans"][0],
        &planned["plans"][0],
        &["note", "short", "secs", "width", "height", "part"],
    );
    same_fields(
        "the total",
        &fx["total"],
        &planned["total"],
        &["cost_usd", "secs"],
    );
    let planned: AttachPlanned = serde_json::from_value(planned).unwrap();
    assert!(
        planned
            .plans
            .iter()
            .all(|p| p.sent == low_types::SentAs::Text && p.tokens > 0)
    );
    assert!(
        planned.total.line.starts_with("2 files · "),
        "{}",
        planned.total.line
    );
    let (kind, _) = c.fails("attach.plan", json!({"files": sends})).await;
    assert_eq!(kind, "bad_params", "a plan names a session or a model");

    // The message with its files: cards above the bubble, the files in the meter.
    c.ok(
        "session.send",
        json!({"id": id, "text": "Summarise the findings.", "files": sends}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 2)).await;
    let user = &m.state.cells[0];
    assert_eq!(user.handle.as_deref(), Some("#1"));
    let cards: Vec<(String, String)> = user
        .files
        .iter()
        .map(|f| (f.handle.to_string(), f.name.clone()))
        .collect();
    assert_eq!(
        cards,
        [
            ("#1.f1".to_string(), "notes.md".to_string()),
            ("#1.f2".to_string(), "Pasted table".to_string())
        ]
    );
    assert!(
        user.files
            .iter()
            .all(|f| f.state.is_none() && !f.facts.is_empty())
    );
    assert!(
        m.state.status.meter.by.files > 0,
        "{:?}",
        m.state.status.meter
    );
    // The model read the file behind the label LOW wrote (the mock answers with it).
    assert!(m.plain(1).starts_with("[#1.f1] notes.md"), "{}", m.plain(1));

    // A reference's popover: lines of the text the model was given.
    let text = c
        .ok("attach.text", json!({"blob": md.blob, "lines": [3, 4]}))
        .await;
    same_fields("attach.text", &fixture_result("attach.text"), &text, &[]);
    let text: AttachTextPart = serde_json::from_value(text).unwrap();
    assert_eq!(
        (text.text.as_str(), text.from, text.to, text.of),
        (
            "The retry step cut failed uploads by a third.\nThe parser recovers.",
            3,
            4,
            4
        )
    );

    // Quick Look's link, under the file's own name.
    let link = c
        .ok(
            "attach.preview",
            json!({"blob": csv.blob, "name": "Pasted table.csv"}),
        )
        .await;
    same_fields(
        "attach.preview",
        &fixture_result("attach.preview"),
        &link,
        &[],
    );
    let link: PathResult = serde_json::from_value(link).unwrap();
    assert!(link.path.ends_with("Pasted table.csv"));
    assert_eq!(
        std::fs::read_to_string(&link.path).unwrap(),
        "month,uploads\nOct,120\nNov,80\n"
    );

    // A page is drawn only with the renderer, and only of a PDF.
    let page = c
        .call(
            "attach.page",
            json!({"blob": md.blob, "page": 1, "edge": 1568}),
        )
        .await
        .unwrap_err();
    let want = if low_core::attach::RENDERER {
        "bad_params"
    } else {
        "unsupported"
    };
    assert_eq!(page["kind"], want);

    // `#1.f` completes the turn's files.
    let refs = c
        .ok(
            "complete.refs",
            json!({"id": id, "query": "1.f", "limit": 20}),
        )
        .await;
    assert_eq!(refs, {
        let mut fx = fixture_result("complete.refs");
        fx["refs"][0]["title"] = json!("notes.md");
        fx["refs"][1]["title"] = json!("Pasted table");
        fx
    });
    let _: RefList = serde_json::from_value(refs).unwrap();

    // The store's size: both files are in the session's log.
    let usage = c.ok("attach.usage", json!({})).await;
    same_fields("attach.usage", &fixture_result("attach.usage"), &usage, &[]);
    let usage: AttachUsage = serde_json::from_value(usage).unwrap();
    assert_eq!((usage.files, usage.unused_files), (2, 0), "{usage:?}");

    // "Remove from LOW…": the card says so.
    let removed = c.ok("attach.remove", json!({"blob": csv.blob})).await;
    assert_eq!(removed, json!({}));
    c.follow(&mut m, |m| {
        m.state.cells[0].files[1].state == Some(low_types::FileState::Removed)
    })
    .await;
    let card = &m.state.cells[0].files[1];
    assert!(card.thumb.is_none());
    assert_eq!(m.state.cells[0].files[0].state, None);

    // "Attach again": gone for the removed one, its facts for the other.
    let (kind, words) = c.fails("attach.again", json!({"blob": csv.blob})).await;
    assert_eq!(
        (kind.as_str(), words.as_str()),
        ("bad_params", "The file is no longer on this computer.")
    );
    let again = c.ok("attach.again", json!({"blob": md.blob})).await;
    let again: low_types::StagedFile = serde_json::from_value(again).unwrap();
    assert_eq!(again, md);

    // "Clean up…": nothing unused is old enough to go.
    let swept = c.ok("attach.sweep", json!({})).await;
    same_fields("attach.sweep", &fixture_result("attach.sweep"), &swept, &[]);
    let swept: AttachSwept = serde_json::from_value(swept).unwrap();
    assert_eq!(swept.removed, 0);

    // A session opened afresh shows the removed card as removed.
    let replayed = c.attach(&id, 200).await;
    assert_eq!(
        replayed.state.cells[0].files[1].state,
        Some(low_types::FileState::Removed)
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_paste_is_removed_and_a_missing_path_is_named() {
    let home = Home::new("attach-refused");
    let paste = home.write("paste/paste-1.bin", "");
    std::fs::write(&paste, [0u8, 159, 146, 150, 0, 1, 2, 3]).unwrap();
    let mut c = Client::start(&home, mock());
    c.hello().await;
    let staged = c
        .ok(
            "attach.stage",
            json!({"files": [
                {"token": 7, "path": paste, "name": "Pasted file", "temp": true},
                {"token": 8, "path": home.root.join("nowhere.txt")},
                {"token": 9, "path": home.folder("a-folder")},
            ]}),
        )
        .await;
    let staged: Staged = serde_json::from_value(staged).unwrap();
    let words: Vec<&str> = staged
        .files
        .iter()
        .map(|f| f.refused.as_deref().unwrap())
        .collect();
    assert_eq!(
        words,
        [
            "Pasted file is not a kind of file LOW can read.",
            "nowhere.txt was not found.",
            "LOW attaches files. Mention a folder with @ instead.",
        ]
    );
    assert!(
        !paste.exists(),
        "the app's own copy goes when it is refused too"
    );
    let _ = PATIENCE;
    c.shutdown().await;
}
