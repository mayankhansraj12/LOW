//! The general harness through the bridge (plan-finish F5-10): the real server, a
//! scripted model, and a client that applies updates as the protocol says.
//!
//! - the profile and skill lists, and a scratch project for a session without one;
//! - send, cite `#1.2` (handles on the cells, a handle and a `path:line` in prose as
//!   references), `#` completion, and a fork that carries the conversation on;
//! - steering a running turn and the model's `recall` of a handle;
//! - an image sent to a model that reads images, and refused by one that reads none;
//! - an attached file staged, planned, sent, cited, recalled, forked and compacted away
//!   (its manifest stays), and a PDF's page drawn by the renderer.
//!
//! A temporary `LOW_HOME`, the mock model, no network.

mod common;

use common::{Client, Home, Mirror};
use low_bridge::MockScript;
use low_bridge::wire::{Cell, CellKind};
use serde_json::{Value, json};
use std::path::Path;

/// When this test binary is started as a reader child, it is one (see `as_reader_child`).
#[test]
fn worker_child() {
    if low_core::attach::worker::child().is_some() {
        std::process::exit(0);
    }
}

/// The store's reader children are this test binary, answering in `worker_child`.
fn as_reader_child() {
    let mut p = low_core::attach::worker::Program::current().unwrap();
    p.args = [
        "worker_child",
        "--exact",
        "-q",
        "--nocapture",
        "--test-threads=1",
    ]
    .map(String::from)
    .to_vec();
    low_core::attach::worker::set_child_program(p);
}

/// A cell's text: its own, then its blocks' spans run together.
fn text_of(cell: &Cell) -> String {
    let spans: String = cell
        .blocks
        .iter()
        .flat_map(|b| b.spans.iter())
        .map(|s| s.t.as_str())
        .collect();
    format!("{}{spans}", cell.text)
}

/// A PDF of `pages`, one line of text each, with a correct cross-reference table.
fn pdf(pages: &[&str]) -> Vec<u8> {
    let n = pages.len();
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        format!(
            "<< /Type /Pages /Kids [{}] /Count {n} >>",
            (0..n)
                .map(|i| format!("{} 0 R", 4 + 2 * i))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let stream = format!("BT /F1 24 Tf 72 700 Td ({text}) Tj ET");
        objs.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {} 0 R >>",
            5 + 2 * i
        ));
        objs.push(format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn done(m: &Mirror, cells: usize) -> bool {
    !m.state.status.busy
        && m.state.cells.len() == cells
        && m.state.cells.iter().all(|c| !c.streaming)
}

fn script(lines: &str) -> MockScript {
    MockScript::parse(lines).unwrap()
}

/// The handles of the mirror's cells, `-` for a cell without one.
fn handles(m: &Mirror) -> Vec<String> {
    m.state
        .cells
        .iter()
        .map(|c| c.handle.clone().unwrap_or_else(|| "-".into()))
        .collect()
}

/// The references in an answer cell's blocks: (text, href).
fn refs_of(cell: &Cell) -> Vec<(String, String)> {
    cell.blocks
        .iter()
        .flat_map(|b| b.spans.iter())
        .filter(|s| s.s & low_bridge::wire::style::REF != 0)
        .map(|s| (s.t.clone(), s.href.clone().unwrap_or_default()))
        .collect()
}

/// The item id of the last answer in session `id`'s saved log.
fn last_answer(home: &Home, folder: &Path, id: &str) -> u64 {
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(folder))
        .join(format!("{id}.jsonl"));
    let s = low_core::session::load(&log).unwrap();
    s.items
        .iter()
        .rfind(|i| i.origin == low_types::Origin::Assistant)
        .unwrap()
        .id
        .0
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profiles_and_skills_are_listed_and_a_scratch_project_is_made() {
    let home = Home::new("harness-lists");
    home.write(
        "home/config/profiles/writer.toml",
        "name = \"Writer\"\nabout = \"Drafts and edits prose in Markdown\"\ndefault_mode = \"ask\"\n",
    );
    home.write(
        "home/config/skills/release-notes/SKILL.md",
        "---\nname: release-notes\ndescription: Write release notes from the commits\n---\nThe body.\n",
    );
    let folder = home.folder("parsekit");
    home.write(
        "parsekit/.low/skills/parser-style/SKILL.md",
        "---\nname: parser-style\ndescription: How parsekit names combinators\n---\nBody.\n",
    );
    let mut c = Client::start(&home, MockScript::default());
    c.hello().await;

    let list = c.ok("profiles.list", json!({})).await;
    let ids: Vec<&str> = list["profiles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["low", "writer"], "the one built-in, then the user's");
    assert_eq!(list["default"], "low");
    let low = &list["profiles"][0];
    assert_eq!(low["builtin"], true);
    assert!(low.get("default_mode").is_none() && low.get("tools").is_none());
    let writer = &list["profiles"][1];
    assert_eq!(writer["builtin"], false);
    assert_eq!(writer["default_mode"], "ask");

    // Without a project, and for an untrusted one: the user's skills only.
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let project = p["id"].as_str().unwrap().to_string();
    let names = |v: &Value| -> Vec<String> {
        v["skills"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap().to_string())
            .collect()
    };
    let user = c.ok("skills.list", json!({})).await;
    assert_eq!(names(&user), ["release-notes"]);
    assert_eq!(user["skills"][0]["source"], "user");
    let untrusted = c.ok("skills.list", json!({"project": project})).await;
    assert_eq!(names(&untrusted), ["release-notes"]);
    c.ok("projects.update", json!({"id": project, "trusted": true}))
        .await;
    let trusted = c.ok("skills.list", json!({"project": project})).await;
    assert_eq!(names(&trusted), ["parser-style", "release-notes"]);
    assert_eq!(trusted["skills"][0]["source"], "project");
    let (kind, _) = c.fails("skills.list", json!({"project": "nope"})).await;
    assert_eq!(kind, "unknown_project");

    // A scratch folder: new each time, trusted, flagged, named for its minute.
    let a = c.ok("projects.scratch", json!({})).await;
    let b = c.ok("projects.scratch", json!({})).await;
    for s in [&a, &b] {
        assert_eq!(s["scratch"], true, "{s}");
        assert_eq!(s["trusted"], true, "{s}");
        let path = Path::new(s["path"].as_str().unwrap());
        assert!(path.is_dir(), "{s}");
        assert!(
            path.starts_with(low_types::fs::canonicalize(home.paths.data.join("scratch")).unwrap()),
            "{s}"
        );
        assert!(s["name"].as_str().unwrap().starts_with("Scratch "), "{s}");
    }
    assert_ne!(a["path"], b["path"]);
    assert_ne!(a["id"], b["id"]);
    let projects = c.ok("projects.list", json!({})).await;
    assert!(
        projects["projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["id"] == a["id"] && p["scratch"] == true),
        "{projects}"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_cite_complete_and_fork() {
    let home = Home::new("harness-fork");
    let folder = home.folder("sales");
    std::fs::write(folder.join("data.csv"), "region,2024,2025\nnorth,12,19\n").unwrap();
    std::fs::write(folder.join("notes.md"), "north is up\n").unwrap();
    let mut c = Client::start(
        &home,
        script(
            r#"{"tools": [{"name": "read", "input": {"path": "data.csv"}}, {"name": "read", "input": {"path": "notes.md"}}]}
{"text": "In 2025 the north grew to 19 (#1.2), see data.csv:2."}
{"echo": true}"#,
        ),
    );
    c.hello().await;
    let (project, id) = c.new_session(&folder).await;
    let mut m = c.attach(&id, 200).await;

    // Send: turn 1 reads two files and answers, citing the second read.
    c.ok(
        "session.send",
        json!({"id": id, "text": "What does the data say about 2025?"}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 4)).await;
    assert_eq!(
        m.kinds(),
        [
            CellKind::User,
            CellKind::Tool,
            CellKind::Tool,
            CellKind::Assistant
        ]
    );
    assert_eq!(handles(&m), ["#1", "#1.1", "#1.2", "#1"]);
    assert_eq!(
        refs_of(&m.state.cells[3]),
        [
            ("#1.2".to_string(), "low:#1.2".to_string()),
            ("data.csv:2".to_string(), "low:file:data.csv:2".to_string()),
        ]
    );
    assert_eq!(
        m.plain(3),
        "In 2025 the north grew to 19 (#1.2), see data.csv:2."
    );

    // `#1` in the composer: the turn and its calls, with the cells to scroll to.
    let refs = c
        .ok(
            "complete.refs",
            json!({"id": id, "query": "1", "limit": 20}),
        )
        .await;
    let got: Vec<(String, String, u64)> = refs["refs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["handle"].as_str().unwrap().to_string(),
                r["kind"].as_str().unwrap().to_string(),
                r["cell"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("#1".to_string(), "turn".to_string(), 0),
            ("#1.1".to_string(), "call".to_string(), 1),
            ("#1.2".to_string(), "call".to_string(), 2),
        ]
    );
    assert_eq!(
        refs["refs"][0]["title"],
        "What does the data say about 2025?"
    );
    assert_eq!(
        refs["refs"][2]["title"].as_str(),
        Some(m.state.cells[2].title.as_str())
    );
    let words = c
        .ok(
            "complete.refs",
            json!({"id": id, "query": "notes", "limit": 20}),
        )
        .await;
    assert_eq!(words["refs"].as_array().unwrap().len(), 1, "{words}");
    assert_eq!(words["refs"][0]["handle"], "#1.2");
    let (kind, _) = c
        .fails(
            "complete.refs",
            json!({"id": "no-such-session", "query": "1", "limit": 5}),
        )
        .await;
    assert_eq!(kind, "unknown_session");

    // Fork after the answer: the same conversation, model and title, a new session.
    let at = last_answer(&home, &folder, &id);
    let row = c
        .ok(
            "sessions.fork",
            json!({"project": project, "id": id, "at": at}),
        )
        .await;
    let fork = row["id"].as_str().unwrap().to_string();
    assert_ne!(fork, id);
    assert_eq!(row["forked_from"], id.as_str());
    assert_eq!(row["status"], "idle");
    assert_eq!(row["turns"], 1);
    assert_eq!(row["cost_usd"], 0.0);
    assert_eq!(row["title"], "What does the data say about 2025?");
    let listed = c.ok("sessions.list", json!({"project": project})).await;
    assert!(
        listed["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["id"] == fork.as_str() && s["forked_from"] == id.as_str()),
        "{listed}"
    );
    for (params, want) in [
        (
            json!({"project": project, "id": id, "at": 999}),
            "bad_params",
        ),
        (
            json!({"project": project, "id": "20991231-0000-nope00"}),
            "unknown_session",
        ),
        (json!({"project": "nope", "id": id}), "unknown_project"),
    ] {
        let (kind, message) = c.fails("sessions.fork", params).await;
        assert_eq!(kind, want, "{message}");
    }

    // The fork opens with the parent's cells and goes on from there.
    let opened = c
        .ok(
            "session.open",
            json!({"resume": {"project": project, "id": fork}}),
        )
        .await;
    assert_eq!(opened["id"], fork.as_str());
    let mut f = c.attach(&fork, 200).await;
    assert_eq!(f.kinds(), m.kinds());
    assert_eq!(handles(&f), handles(&m));
    assert_eq!(refs_of(&f.state.cells[3]), refs_of(&m.state.cells[3]));
    c.ok(
        "session.send",
        json!({"id": fork, "text": "And the south?"}),
    )
    .await;
    c.follow(&mut f, |m| done(m, 6)).await;
    assert_eq!(&handles(&f)[4..], ["#2", "#2"]);
    assert_eq!(f.plain(5), "And the south?");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_steer_joins_the_running_step() {
    let home = Home::new("harness-steer");
    let folder = home.folder("sales");
    std::fs::write(folder.join("data.csv"), "region,2024,2025\nnorth,12,19\n").unwrap();
    // The first reply waits before its call, so the steer arrives while the step runs;
    // the second echoes what the model read last: the steered text, in the same request
    // as the call's result. A third request would fail: there is no third reply.
    let mut c = Client::start(
        &home,
        script(
            r#"{"tools": [{"name": "read", "input": {"path": "data.csv"}}], "wait_ms": 400}
{"echo": true}"#,
        ),
    );
    c.hello().await;
    let (_, id) = c.new_session(&folder).await;
    let mut m = c.attach(&id, 200).await;
    c.ok(
        "session.send",
        json!({"id": id, "text": "What about 2025?"}),
    )
    .await;
    c.ok(
        "session.op",
        json!({"id": id, "op": {"type": "steer", "data": {"text": "Only the 2025 column, please"}}}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 4)).await;
    assert_eq!(
        m.kinds(),
        [
            CellKind::User,
            CellKind::Tool,
            CellKind::User,
            CellKind::Assistant
        ]
    );
    assert_eq!(m.state.cells[2].text, "Only the 2025 column, please");
    assert_eq!(
        m.state.cells[2].handle, None,
        "a steered message has no handle"
    );
    assert_eq!(m.plain(3), "Only the 2025 column, please");
    assert!(m.state.queued.is_empty());
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_model_recalls_a_result_by_its_handle() {
    let home = Home::new("harness-recall");
    let folder = home.folder("sales");
    std::fs::write(folder.join("data.csv"), "region,2024,2025\nnorth,12,19\n").unwrap();
    let mut c = Client::start(
        &home,
        script(
            r##"{"tools": [{"name": "read", "input": {"path": "data.csv"}}]}
{"text": "Read it (#1.1)."}
{"tools": [{"name": "recall", "input": {"ref": "#1.1"}}]}
{"text": "Recalled."}"##,
        ),
    );
    c.hello().await;
    let (_, id) = c.new_session(&folder).await;
    let mut m = c.attach(&id, 200).await;
    c.ok("session.send", json!({"id": id, "text": "Read the data"}))
        .await;
    c.follow(&mut m, |m| done(m, 3)).await;
    c.ok(
        "session.send",
        json!({"id": id, "text": "What did #1.1 say?"}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 6)).await;
    assert_eq!(handles(&m)[3..], ["#2", "#2.1", "#2"]);
    let recalled = c
        .ok("session.cell_text", json!({"id": id, "index": 4}))
        .await;
    assert!(
        recalled["text"].as_str().unwrap().contains("north,12,19"),
        "{recalled}"
    );
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_goes_to_a_model_that_reads_images() {
    let home = Home::new("harness-image");
    let folder = home.folder("charts");
    // A PNG's signature and a little more: the host checks the signature and the size.
    let png = folder.join("chart.png");
    let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
    bytes.extend_from_slice(&[0u8; 64]);
    std::fs::write(&png, bytes).unwrap();
    let mut c = Client::start(
        &home,
        script(
            r#"{"model": "mock/eyes", "vision": true}
{"model": "mock/plain", "vision": false}
{"echo": true, "repeat": true}"#,
        ),
    );
    c.hello().await;
    let p = c
        .ok("projects.add", json!({"path": folder.to_str().unwrap()}))
        .await;
    let project = p["id"].as_str().unwrap().to_string();
    let open = |model: &str| json!({"new": {"project": project, "model": model}});
    let eyes = c.ok("session.open", open("mock/eyes")).await;
    let eyes = eyes["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&eyes, 200).await;
    assert_eq!(m.state.status.vision, Some(true));
    c.ok(
        "session.send",
        json!({"id": eyes, "text": "What does this chart say?", "images": [{"path": png}]}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 2)).await;
    assert_eq!(m.state.cells[0].images, 1);
    assert_eq!(m.plain(1), "What does this chart say?");

    // A model that reads no images refuses them, with a notice.
    let plain = c.ok("session.open", open("mock/plain")).await;
    let plain = plain["id"].as_str().unwrap().to_string();
    let mut m = c.attach(&plain, 200).await;
    assert_eq!(m.state.status.vision, Some(false));
    c.ok(
        "session.send",
        json!({"id": plain, "text": "And this one?", "images": [{"path": png}]}),
    )
    .await;
    c.follow(&mut m, |m| {
        !m.state.status.busy && m.state.cells.iter().any(|c| c.kind == CellKind::Notice)
    })
    .await;
    c.shutdown().await;
}

/// Attached files end to end (plan-attachments 10): stage, plan, send to the mock, an
/// answer that cites the file, the model's `recall` of some of its lines, and a fork that
/// carries the file with the conversation. Text only: the reader child is `low` itself,
/// which a test binary is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_is_staged_sent_cited_recalled_and_forked() {
    let home = Home::new("harness-files");
    let folder = home.folder("sales");
    let notes = home.write(
        "Desktop/notes.md",
        "# Q3\nnorth grew to 19\nsouth fell to 7\nwest held\n",
    );
    let mut c = Client::start(
        &home,
        script(
            r###"{"text": "The south fell (#1.f1:3-3)."}
{"tools": [{"name": "recall", "input": {"ref": "#1.f1:2-3"}}]}
{"text": "Recalled."}
{"text": "## Goal\nAnswer questions about the Q3 notes: north grew, south fell, west held."}
{"tools": [{"name": "recall", "input": {"ref": "#1.f1:4-4"}}]}
{"text": "West held."}"###,
        ),
    );
    c.hello().await;
    let (project, id) = c.new_session(&folder).await;
    let mut m = c.attach(&id, 200).await;
    let staged = c
        .ok(
            "attach.stage",
            json!({"files": [{"token": 1, "path": notes}]}),
        )
        .await;
    let blob = staged["files"][0]["file"]["blob"]
        .as_str()
        .unwrap()
        .to_string();
    let files = json!([{"blob": blob, "form": "auto"}]);
    let plan = c.ok("attach.plan", json!({"id": id, "files": files})).await;
    assert_eq!(plan["plans"][0]["sent"], "text", "{plan}");

    c.ok(
        "session.send",
        json!({"id": id, "text": "What happened in Q3?", "files": files}),
    )
    .await;
    c.follow(&mut m, |m| done(m, 2)).await;
    assert_eq!(m.state.cells[0].files[0].handle.to_string(), "#1.f1");
    assert_eq!(
        refs_of(&m.state.cells[1]),
        [("#1.f1:3-3".to_string(), "low:#1.f1:3-3".to_string())]
    );

    // The model reads lines of it again by their handle.
    c.ok("session.send", json!({"id": id, "text": "Which lines?"}))
        .await;
    c.follow(&mut m, |m| done(m, 5)).await;
    let recalled = c
        .ok("session.cell_text", json!({"id": id, "index": 3}))
        .await;
    let text = recalled["text"].as_str().unwrap();
    assert!(
        text.contains("north grew to 19\nsouth fell to 7") && !text.contains("west"),
        "{recalled}"
    );

    // A fork keeps the file: the same card, and the same stored bytes.
    let at = last_answer(&home, &folder, &id);
    let row = c
        .ok(
            "sessions.fork",
            json!({"project": project, "id": id, "at": at}),
        )
        .await;
    let fork = row["id"].as_str().unwrap().to_string();
    c.ok(
        "session.open",
        json!({"resume": {"project": project, "id": fork}}),
    )
    .await;
    let f = c.attach(&fork, 200).await;
    assert_eq!(f.state.cells[0].files, m.state.cells[0].files);
    let usage = c.ok("attach.usage", json!({})).await;
    assert_eq!(
        (usage["files"].as_u64(), usage["unused_files"].as_u64()),
        (Some(1), Some(0))
    );

    // A compaction: the file is no longer sent, and LOW's manifest of it stays.
    c.ok("session.send", json!({"id": id, "text": "/compact"}))
        .await;
    c.follow(&mut m, |m| {
        !m.state.status.busy
            && !m.state.status.compacting
            && m.state
                .cells
                .iter()
                .any(|c| c.kind == CellKind::Notice && text_of(c).contains("no longer sent"))
    })
    .await;
    let notice = m
        .state
        .cells
        .iter()
        .find(|c| c.kind == CellKind::Notice && text_of(c).contains("no longer sent"))
        .map(text_of)
        .unwrap();
    assert!(
        notice.ends_with("1 file is no longer sent; LOW reads it again when it needs to."),
        "{notice}"
    );
    let log = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&folder))
        .join(format!("{id}.jsonl"));
    let saved = low_core::session::load(&log).unwrap();
    let epoch = &saved.items[saved.epoch_first..];
    let opening = epoch.first().unwrap().message.text();
    assert!(
        opening.contains(
            "Files attached earlier are not sent again. Read one with recall:\n[#1.f1] notes.md"
        ),
        "{opening}"
    );
    assert!(
        !epoch
            .iter()
            .flat_map(|i| &i.message.content)
            .any(|b| matches!(b, low_types::ContentBlock::File(_))),
        "no file in the new epoch"
    );
    // The model still reads it, by the handle the manifest gives.
    let before = m.state.cells.len();
    c.ok("session.send", json!({"id": id, "text": "And the west?"}))
        .await;
    c.follow(&mut m, |m| done(m, before + 3)).await;
    let recalled = c
        .ok(
            "session.cell_text",
            json!({"id": id, "index": before as u32 + 1}),
        )
        .await;
    let text = recalled["text"].as_str().unwrap();
    assert!(
        text.contains("west held") && !text.contains("north"),
        "{recalled}"
    );
    c.shutdown().await;
}

/// `attach.page` draws a PDF's page with the renderer, in a reader child (this test
/// binary); a build without the renderer says the method is unsupported.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pdf_page_is_drawn_by_the_renderer() {
    as_reader_child();
    let home = Home::new("harness-page");
    let path = home.root.join("report.pdf");
    std::fs::write(&path, pdf(&["First page", "Second page"])).unwrap();
    let mut c = Client::start(&home, script(r#"{"text": "unused"}"#));
    c.hello().await;
    let staged = c
        .ok(
            "attach.stage",
            json!({"files": [{"token": 1, "path": path}]}),
        )
        .await;
    let file = &staged["files"][0]["file"];
    assert_eq!(file["facts"]["pages"], 2, "{staged}");
    let blob = file["blob"].as_str().unwrap().to_string();
    let page = c
        .call("attach.page", json!({"blob": blob, "page": 2, "edge": 512}))
        .await;
    if low_core::attach::RENDERER {
        let page = page.unwrap_or_else(|e| panic!("attach.page failed: {e}"));
        let drawn = std::fs::read(page["path"].as_str().unwrap()).unwrap();
        assert!(
            drawn.starts_with(&[0xff, 0xd8]) || drawn.starts_with(b"\x89PNG"),
            "an image"
        );
        let wrong = c
            .call("attach.page", json!({"blob": blob, "page": 3, "edge": 512}))
            .await;
        assert!(wrong.is_err(), "{wrong:?}");
    } else {
        let e = page.unwrap_err();
        assert!(e.to_string().contains("attach.page"), "{e}");
    }
    c.shutdown().await;
}
