//! Package R4 end to end: the real server on a `tokio::io::duplex`, `MockProvider` as the
//! model. Changed files follow the agent's edits, `session.diff` numbers its lines, a
//! revert puts a file back, the rewind preview lists what a rewind would restore, and the
//! sidebar's renames, archives and project flags show in the lists, with their errors.

mod common;

use common::{Client, Home, Mirror, PATIENCE};
use low_bridge::BridgeConfig;
use low_bridge::wire::{CellKind, ChangedFile, DiffKind, DiffLine, SessionUpdate};
use low_core::host::HostConfig;
use low_core::wiring::{ModelRequest, Target};
use low_providers::mock::{MockProvider, MockReply};
use low_types::ProviderKind;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// A host whose sessions all take their answers from `replies`, in order.
fn start(home: &Home, replies: Vec<MockReply>) -> Client {
    let provider = Arc::new(MockProvider::new(replies));
    let mut host = HostConfig::new(home.paths.clone());
    // Diffs carry syntax classes only outside low-memory mode: off here, whatever memory
    // this computer has (a CI runner has 7 GB).
    host.low_memory = false;
    host.targets = Some(Arc::new(move |_: &ModelRequest| {
        Ok(Target {
            provider: provider.clone(),
            model: "demo".into(),
            kind: ProviderKind::Mock,
            label: "mock/demo".into(),
            thinking: None,
            sampling: Default::default(),
            window: 32_768,
            read_tps: None,
            server: None,
            owned_server: None,
            pricing: None,
        })
    }));
    Client::start_cfg(BridgeConfig { host, mock: None }, 1 << 20)
}

fn tool(id: &str, name: &str, input: Value) -> MockReply {
    MockReply::tool(id, name, input)
}

fn file(path: &str, created: bool, added: u32, removed: u32, edits: u32) -> ChangedFile {
    ChangedFile {
        path: path.into(),
        created,
        added,
        removed,
        edits,
        // Every change these tests make is one hunk.
        hunks: Some(1),
        deleted: false,
        binary: false,
        commands: 0,
        unkept: None,
    }
}

fn line(k: DiffKind, t: &str, o: Option<u32>, n: Option<u32>) -> DiffLine {
    DiffLine {
        c: None,
        k,
        t: t.into(),
        o,
        n,
    }
}

/// Edits go ahead without asking (the approval flow has tests of its own).
async fn accept_edits(c: &mut Client, id: &str) {
    let op = json!({"type": "set_mode", "data": {"mode": "accept-edits"}});
    c.ok("session.op", json!({"id": id, "op": op})).await;
}

async fn send(c: &mut Client, id: &str, text: &str) {
    let r = c.ok("session.send", json!({"id": id, "text": text})).await;
    assert_eq!(r["action"], "sent");
}

async fn op(c: &mut Client, id: &str, op: Value) {
    c.ok("session.op", json!({"id": id, "op": op})).await;
}

/// The next update of `m`'s session, applied to `m`; returned as it came.
async fn next_update(c: &mut Client, m: &mut Mirror) -> Value {
    let id = m.state.id.0.clone();
    let got = c
        .wait_for(PATIENCE, |g| {
            g.method() == Some("session.update") && g.msg["params"]["id"] == id.as_str()
        })
        .await
        .unwrap_or_else(|| panic!("no update for {id}"));
    let params = got.msg["params"].clone();
    m.apply(&serde_json::from_value::<SessionUpdate>(params.clone()).unwrap());
    params
}

/// The `rewind_preview` of the next update that has one.
async fn next_preview(c: &mut Client, m: &mut Mirror) -> Value {
    loop {
        let u = next_update(c, m).await;
        if let Some(p) = u.get("rewind_preview") {
            return p.clone();
        }
    }
}

fn idle_with(m: &Mirror, files: usize) -> bool {
    !m.state.status.busy && m.state.changes.len() == files
}

fn read(dir: &Path, rel: &str) -> String {
    std::fs::read_to_string(dir.join(rel)).unwrap()
}

/// The `app.event`s of these types queued so far, as `type` and `data`.
/// (For the unix-only sidebar test below.)
#[cfg(unix)]
fn events(c: &mut Client, types: &[&str]) -> Vec<Value> {
    c.take("app.event")
        .into_iter()
        .map(|g| g.msg["params"].clone())
        .filter(|p| types.contains(&p["type"].as_str().unwrap_or("")))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agents_edits_show_in_changes_as_they_happen() {
    let home = Home::new("changes-follow");
    let dir = home.folder("proj");
    std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let mut c = start(
        &home,
        vec![
            tool("c1", "read", json!({"path": "a.txt"})),
            tool(
                "c2",
                "edit",
                json!({"path": "a.txt", "old": "two", "new": "TWO"}),
            ),
            tool(
                "c3",
                "write",
                json!({"path": "docs/new.md", "content": "# New\n\nHello.\n"}),
            ),
            MockReply::text("Done."),
            tool(
                "c4",
                "edit",
                json!({"path": "a.txt", "old": "three", "new": "three\nfour"}),
            ),
            MockReply::text("Done again."),
        ],
    );
    c.hello().await;
    let (project, id) = c.new_session(&dir).await;
    let mut m = c.attach(&id, 200).await;
    assert!(m.state.changes.is_empty());
    accept_edits(&mut c, &id).await;

    send(&mut c, &id, "Fix a.txt and add a page.").await;
    c.follow(&mut m, |m| idle_with(m, 2)).await;
    assert_eq!(
        m.state.changes,
        [
            file("a.txt", false, 1, 1, 1),
            file("docs/new.md", true, 3, 0, 1)
        ]
    );
    assert_eq!(read(&dir, "a.txt"), "one\nTWO\nthree\n");

    // Another edit of the same file replaces its row: counts from before the session,
    // one more edit, the same place in the list.
    send(&mut c, &id, "One more line.").await;
    c.follow(&mut m, |m| {
        !m.state.status.busy && m.state.changes.first().is_some_and(|f| f.edits == 2)
    })
    .await;
    assert_eq!(
        m.state.changes,
        [
            file("a.txt", false, 2, 1, 2),
            file("docs/new.md", true, 3, 0, 1)
        ]
    );

    // Attaching again starts from the engine's own list, which says the same.
    let again = c.attach(&id, 200).await;
    assert_eq!(again.state.changes, m.state.changes);

    // The sidebar row says what the last turn did.
    let list = c.ok("sessions.list", json!({"project": project})).await;
    let row = &list["sessions"][0];
    assert_eq!(row["status"], "finished", "{row}");
    assert_eq!(row["detail"], "1 file changed", "{row}");
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn session_diff_numbers_lines_and_shows_created_binary_and_deleted_files() {
    let home = Home::new("changes-diff");
    let dir = home.folder("proj");
    let twelve: String = (1..=12).map(|i| format!("l{i}\n")).collect();
    std::fs::write(dir.join("x.txt"), &twelve).unwrap();
    std::fs::write(dir.join("README.md"), "untouched\n").unwrap();
    let mut c = start(
        &home,
        vec![
            tool("c1", "read", json!({"path": "x.txt"})),
            tool(
                "c2",
                "edit",
                json!({"path": "x.txt", "old": "\nl2\n", "new": "\nL2\n"}),
            ),
            tool(
                "c3",
                "edit",
                json!({"path": "x.txt", "old": "\nl11\n", "new": "\nL11\n"}),
            ),
            tool("c4", "write", json!({"path": "n.txt", "content": "hi\n"})),
            tool(
                "c5",
                "write",
                json!({"path": "bin.dat", "content": "PNG\u{0}\u{1}"}),
            ),
            MockReply::text("Done."),
        ],
    );
    c.hello().await;
    let (_, id) = c.new_session(&dir).await;
    let mut m = c.attach(&id, 200).await;
    accept_edits(&mut c, &id).await;
    send(&mut c, &id, "Change some files.").await;
    c.follow(&mut m, |m| idle_with(m, 3)).await;
    c.ok("session.detach", json!({"id": id})).await;

    // Two hunks of three lines of context, numbered from their headers.
    let d = c
        .ok("session.diff", json!({"id": id, "path": "x.txt"}))
        .await;
    assert_eq!(d["path"], "x.txt");
    let lines: Vec<DiffLine> = serde_json::from_value(d["lines"].clone()).unwrap();
    use DiffKind::{Add, Ctx, Del, Hunk, Meta};
    let ctx = |t: &str, i: u32| line(Ctx, t, Some(i), Some(i));
    assert_eq!(
        lines,
        [
            line(Meta, "--- a/x.txt", None, None),
            line(Meta, "+++ b/x.txt", None, None),
            line(Hunk, "@@ -1,5 +1,5 @@", None, None),
            ctx("l1", 1),
            line(Del, "l2", Some(2), None),
            line(Add, "L2", None, Some(2)),
            ctx("l3", 3),
            ctx("l4", 4),
            ctx("l5", 5),
            line(Hunk, "@@ -8,5 +8,5 @@", None, None),
            ctx("l8", 8),
            ctx("l9", 9),
            ctx("l10", 10),
            line(Del, "l11", Some(11), None),
            line(Add, "L11", None, Some(11)),
            ctx("l12", 12),
        ]
    );

    // A file the session created has no old side; any spelling of its path will do, and
    // the answer names it as `changes` does.
    let d = c
        .ok("session.diff", json!({"id": id, "path": "./n.txt"}))
        .await;
    assert_eq!(d["path"], "n.txt");
    let lines: Vec<DiffLine> = serde_json::from_value(d["lines"].clone()).unwrap();
    assert_eq!(
        lines,
        [
            line(Meta, "--- /dev/null", None, None),
            line(Meta, "+++ b/n.txt", None, None),
            line(Hunk, "@@ -0,0 +1 @@", None, None),
            line(Add, "hi", None, Some(1)),
        ]
    );
    let absolute = dir.join("n.txt");
    let d = c
        .ok(
            "session.diff",
            json!({"id": id, "path": absolute.to_str().unwrap()}),
        )
        .await;
    assert_eq!(d["path"], "n.txt");

    // A binary file is one note.
    let d = c
        .ok("session.diff", json!({"id": id, "path": "bin.dat"}))
        .await;
    assert_eq!(
        d["lines"],
        json!([{"k": "meta", "t": "Binary files /dev/null and b/bin.dat differ"}])
    );

    // Deleted since: no new side. A created file deleted again has nothing left to show.
    std::fs::remove_file(dir.join("x.txt")).unwrap();
    std::fs::remove_file(dir.join("n.txt")).unwrap();
    let d = c
        .ok("session.diff", json!({"id": id, "path": "x.txt"}))
        .await;
    let lines: Vec<DiffLine> = serde_json::from_value(d["lines"].clone()).unwrap();
    assert_eq!(lines[1], line(Meta, "+++ /dev/null", None, None));
    assert_eq!(lines[2], line(Hunk, "@@ -1,12 +0,0 @@", None, None));
    assert_eq!(lines.len(), 3 + 12);
    for (i, l) in lines[3..].iter().enumerate() {
        let n = i as u32 + 1;
        assert_eq!(*l, line(Del, &format!("l{n}"), Some(n), None));
    }
    let d = c
        .ok("session.diff", json!({"id": id, "path": "n.txt"}))
        .await;
    assert_eq!(d["lines"], json!([]));

    // A file the session did not change, and a session that is not open.
    let mut m = c.attach(&id, 200).await;
    let (kind, message) = c
        .fails("session.diff", json!({"id": id, "path": "README.md"}))
        .await;
    assert_eq!(kind, "bad_params");
    assert!(message.contains("did not change README.md"), "{message}");
    let (kind, _) = c
        .fails(
            "session.diff",
            json!({"id": "20250101-0000-zzzzzz", "path": "x.txt"}),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    // Refused before the engine was asked: nothing was added to the transcript.
    let cells = m.state.total_cells;
    for g in c.drain(Duration::from_millis(300)).await {
        if g.method() == Some("session.update") {
            m.apply(&serde_json::from_value(g.msg["params"].clone()).unwrap());
        }
    }
    assert_eq!(m.state.total_cells, cells);
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reverting_a_file_restores_it_and_drops_its_row() {
    let home = Home::new("changes-revert");
    let dir = home.folder("proj");
    std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let mut c = start(
        &home,
        vec![
            tool("c1", "read", json!({"path": "a.txt"})),
            tool(
                "c2",
                "edit",
                json!({"path": "a.txt", "old": "two", "new": "TWO"}),
            ),
            tool(
                "c3",
                "write",
                json!({"path": "made.txt", "content": "made\n"}),
            ),
            MockReply::text("Done."),
        ],
    );
    c.hello().await;
    let (_, id) = c.new_session(&dir).await;
    let mut m = c.attach(&id, 200).await;
    accept_edits(&mut c, &id).await;
    send(&mut c, &id, "Edit a.txt and make a file.").await;
    c.follow(&mut m, |m| idle_with(m, 2)).await;

    // The row goes, the file is as it was, and the transcript says so.
    let revert = |path: &str| json!({"type": "revert_file", "data": {"path": path}});
    op(&mut c, &id, revert("a.txt")).await;
    c.follow(&mut m, |m| idle_with(m, 1)).await;
    assert_eq!(m.state.changes, [file("made.txt", true, 1, 0, 1)]);
    assert_eq!(read(&dir, "a.txt"), "one\ntwo\nthree\n");
    c.follow(&mut m, |m| {
        m.state.cells.iter().any(|c| {
            c.kind == CellKind::Notice
                && c.text == "reverted a.txt to its state before this session"
        })
    })
    .await;
    let (kind, _) = c
        .fails("session.diff", json!({"id": id, "path": "a.txt"}))
        .await;
    assert_eq!(kind, "bad_params");

    // A file the session created is deleted.
    op(&mut c, &id, revert("made.txt")).await;
    c.follow(&mut m, |m| idle_with(m, 0)).await;
    assert!(!dir.join("made.txt").exists());

    // Nothing left to revert: the engine says so in the transcript.
    op(&mut c, &id, revert("a.txt")).await;
    c.follow(&mut m, |m| {
        m.last().is_some_and(|c| {
            c.kind == CellKind::Notice
                && c.text == "a.txt has no changes from this session to revert"
        })
    })
    .await;
    let again = c.attach(&id, 200).await;
    assert!(again.state.changes.is_empty());
    c.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_rewind_preview_lists_the_files_a_rewind_would_put_back() {
    let home = Home::new("changes-preview");
    let dir = home.folder("proj");
    std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
    let mut c = start(
        &home,
        vec![
            tool("c1", "read", json!({"path": "a.txt"})),
            tool(
                "c2",
                "edit",
                json!({"path": "a.txt", "old": "two", "new": "TWO"}),
            ),
            MockReply::text("First."),
            tool("c3", "write", json!({"path": "b.txt", "content": "bee\n"})),
            tool(
                "c4",
                "edit",
                json!({"path": "a.txt", "old": "three", "new": "THREE"}),
            ),
            MockReply::text("Second."),
        ],
    );
    c.hello().await;
    let (_, id) = c.new_session(&dir).await;
    let mut m = c.attach(&id, 200).await;
    accept_edits(&mut c, &id).await;
    send(&mut c, &id, "First change.").await;
    c.follow(&mut m, |m| idle_with(m, 1)).await;
    send(&mut c, &id, "Second change.").await;
    c.follow(&mut m, |m| idle_with(m, 2)).await;
    let items: Vec<u64> = m
        .state
        .cells
        .iter()
        .filter(|c| c.kind == CellKind::User)
        .map(|c| c.item.expect("user cells carry their item").0)
        .collect();
    let [first, second] = items[..] else {
        panic!("two user cells: {items:?}")
    };
    let preview = |to: u64| json!({"type": "rewind_preview", "data": {"to": to}});
    let rows =
        |p: &Value| -> Vec<ChangedFile> { serde_json::from_value(p["files"].clone()).unwrap() };

    // Back to the second message: the second turn's files, from their content then.
    op(&mut c, &id, preview(second)).await;
    let p = next_preview(&mut c, &mut m).await;
    assert_eq!(p["to"], second);
    assert_eq!(
        rows(&p),
        [file("b.txt", true, 1, 0, 1), file("a.txt", false, 1, 1, 1)]
    );

    // Back to the first: everything, a.txt from before the session.
    op(&mut c, &id, preview(first)).await;
    let p = next_preview(&mut c, &mut m).await;
    assert_eq!(p["to"], first);
    assert_eq!(
        rows(&p),
        [file("a.txt", false, 2, 2, 2), file("b.txt", true, 1, 0, 1)]
    );

    // Not a message to rewind to: nothing would change. The same question twice gets
    // two answers.
    for _ in 0..2 {
        op(&mut c, &id, preview(9_999)).await;
        let p = next_preview(&mut c, &mut m).await;
        assert_eq!(p, json!({"to": 9_999, "files": []}));
    }
    // Asking changed nothing.
    assert_eq!(read(&dir, "a.txt"), "one\nTWO\nTHREE\n");
    assert!(dir.join("b.txt").exists());

    // The rewind does what the preview said, and the Changes list follows.
    op(
        &mut c,
        &id,
        json!({"type": "rewind", "data": {"to": second, "conversation": false, "files": true}}),
    )
    .await;
    c.follow(&mut m, |m| idle_with(m, 1)).await;
    assert_eq!(m.state.changes, [file("a.txt", false, 1, 1, 1)]);
    assert_eq!(read(&dir, "a.txt"), "one\nTWO\nthree\n");
    assert!(!dir.join("b.txt").exists());
    c.shutdown().await;
}

/// A new session in `folder` that answered `text`, detached: (project, session).
/// (For the unix-only sidebar test below.)
#[cfg(unix)]
async fn answered(c: &mut Client, folder: &Path, text: &str) -> (String, String) {
    let (project, id) = c.new_session(folder).await;
    let mut m = c.attach(&id, 200).await;
    send(c, &id, text).await;
    c.follow(&mut m, |m| !m.state.status.busy && m.state.cells.len() == 2)
        .await;
    c.ok("session.detach", json!({"id": id})).await;
    (project, id)
}

/// The saved sessions of a project as (id, title, status).
/// (For the unix-only sidebar test below.)
#[cfg(unix)]
async fn rows(c: &mut Client, project: &str, archived: bool) -> Vec<(String, String, String)> {
    let mut q = json!({"project": project});
    if archived {
        q["archived"] = json!(true);
    }
    let list = c.ok("sessions.list", q).await;
    let mut out: Vec<(String, String, String)> = list["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let s = |k: &str| r[k].as_str().unwrap().to_string();
            (s("id"), s("title"), s("status"))
        })
        .collect();
    out.sort();
    out
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn renames_archives_and_project_flags_show_in_the_lists() {
    let home = Home::new("changes-sidebar");
    let folder = home.folder("parsekit");
    let mut c = start(
        &home,
        vec![MockReply::text("One."), MockReply::text("Two.")],
    );
    c.hello().await;
    let (project, closed) = answered(&mut c, &folder, "First session").await;
    c.ok("session.close", json!({"id": closed})).await;
    let (_, open) = answered(&mut c, &folder, "Second session").await;
    let notes = c
        .ok(
            "projects.add",
            json!({"path": home.folder("notes").to_str().unwrap()}),
        )
        .await;
    let notes = notes["id"].as_str().unwrap().to_string();
    // Status dots of the turns above, held back up to 250 ms, arrive first.
    c.drain(Duration::from_millis(400)).await;
    c.queue.clear();
    let sidebar = ["titled", "sessions_changed", "projects_changed"];

    // A closed session and an open one; the title is kept on one line.
    c.ok(
        "sessions.rename",
        json!({"project": project, "id": closed, "title": "Parser fixes"}),
    )
    .await;
    assert_eq!(
        events(&mut c, &sidebar),
        [
            json!({"type": "titled", "data": {"id": closed, "title": "Parser fixes"}}),
            json!({"type": "sessions_changed", "data": {"project": project}}),
        ]
    );
    c.ok(
        "sessions.rename",
        json!({"project": project, "id": open, "title": "  Open\n session "}),
    )
    .await;
    assert_eq!(events(&mut c, &sidebar).len(), 2);
    let mut want = vec![
        (
            closed.clone(),
            "Parser fixes".to_string(),
            "idle".to_string(),
        ),
        (
            open.clone(),
            "Open session".to_string(),
            "finished".to_string(),
        ),
    ];
    want.sort();
    assert_eq!(rows(&mut c, &project, false).await, want);

    // What a rename refuses.
    let rename = |project: &str, id: &str, title: &str| json!({"project": project, "id": id, "title": title});
    let (kind, message) = c
        .fails("sessions.rename", rename(&project, &closed, " \n "))
        .await;
    assert_eq!(kind, "bad_params");
    assert_eq!(message, "sessions.rename: a session title cannot be empty");
    let (kind, _) = c
        .fails("sessions.rename", rename("000000000000", &closed, "x"))
        .await;
    assert_eq!(kind, "unknown_project");
    let (kind, message) = c
        .fails(
            "sessions.rename",
            rename(&project, "20250101-0000-zzzzzz", "x"),
        )
        .await;
    assert_eq!(kind, "unknown_session");
    assert_eq!(
        message,
        "no saved session 20250101-0000-zzzzzz in this project"
    );
    // Open in a terminal (a live process: pid 1).
    let lock = home
        .paths
        .sessions_dir()
        .join(low_core::engine::project_key(&folder))
        .join(format!("{closed}.lock"));
    std::fs::write(&lock, r#"{"pid":1,"owner":"terminal"}"#).unwrap();
    let (kind, message) = c
        .fails("sessions.rename", rename(&project, &closed, "x"))
        .await;
    assert_eq!(kind, "locked");
    assert!(message.contains("terminal, pid 1"), "{message}");
    std::fs::remove_file(&lock).unwrap();
    assert!(
        events(&mut c, &sidebar).is_empty(),
        "a refusal sends nothing"
    );

    // Archived sessions leave the list for the archived one, and come back.
    let archive =
        |id: &str, archived: bool| json!({"project": project, "id": id, "archived": archived});
    c.ok("sessions.archive", archive(&closed, true)).await;
    assert_eq!(
        events(&mut c, &sidebar),
        [json!({"type": "sessions_changed", "data": {"project": project}})]
    );
    let listed = rows(&mut c, &project, false).await;
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].0, open);
    let archived = rows(&mut c, &project, true).await;
    assert_eq!(archived.len(), 1);
    assert_eq!(archived[0].0, closed);
    // Archiving it again changes nothing, so nothing is sent.
    c.ok("sessions.archive", archive(&closed, true)).await;
    assert!(events(&mut c, &sidebar).is_empty());
    c.ok("sessions.archive", archive(&closed, false)).await;
    assert_eq!(events(&mut c, &sidebar).len(), 1);
    assert_eq!(rows(&mut c, &project, false).await.len(), 2);
    assert!(rows(&mut c, &project, true).await.is_empty());
    let (kind, _) = c
        .fails("sessions.archive", archive("20250101-0000-zzzzzz", true))
        .await;
    assert_eq!(kind, "unknown_session");
    let (kind, _) = c
        .fails(
            "sessions.archive",
            json!({"project": "000000000000", "id": closed, "archived": true}),
        )
        .await;
    assert_eq!(kind, "unknown_project");

    // Project flags: what is left out stays, pinned projects come first, an empty name
    // goes back to the folder's.
    let p = c
        .ok(
            "projects.update",
            json!({"id": notes, "name": "Reading notes", "pinned": true}),
        )
        .await;
    assert_eq!(
        (&p["id"], &p["name"], &p["pinned"], &p["trusted"]),
        (
            &json!(notes),
            &json!("Reading notes"),
            &json!(true),
            &json!(false)
        )
    );
    assert_eq!(
        events(&mut c, &sidebar),
        [json!({"type": "projects_changed"})]
    );
    let names = |list: &Value| -> Vec<String> {
        list["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect()
    };
    let list = c.ok("projects.list", json!({})).await;
    assert_eq!(names(&list), ["Reading notes", "parsekit"]);
    let same = c.ok("projects.update", json!({"id": notes})).await;
    assert_eq!(same, p);
    assert!(events(&mut c, &sidebar).is_empty(), "nothing changed");
    let p = c
        .ok("projects.update", json!({"id": notes, "name": ""}))
        .await;
    assert_eq!(p["name"], "notes");
    let p = c
        .ok("projects.update", json!({"id": project, "trusted": true}))
        .await;
    assert_eq!(p["trusted"], true);
    assert_eq!(events(&mut c, &sidebar).len(), 2);
    let list = c.ok("projects.list", json!({})).await;
    assert_eq!(list["projects"][1]["trusted"], true);
    let (kind, _) = c
        .fails(
            "projects.update",
            json!({"id": "000000000000", "pinned": true}),
        )
        .await;
    assert_eq!(kind, "unknown_project");
    c.shutdown().await;
}

/// The lexer of `review.jsonl`, 61 lines, before the session.
fn lexer_before() -> String {
    let mut lines: Vec<String> = (1..=61).map(|i| format!("// line {i}")).collect();
    for (at, text) in [
        (40, "    /// Look at the next token."),
        (41, "    pub fn peek(&mut self) -> Option<&Token> {"),
        (42, "        if self.buf.is_empty() {"),
        (43, "            let tok = self.next()?;"),
        (44, "            self.buf.push_back(tok);"),
        (45, "        }"),
        (46, "        self.buf.front()"),
        (47, "    }"),
        (58, "    fn next_token(&mut self) -> Option<Token> {"),
        (59, "        self.skip_whitespace();"),
        (60, "        self.scan()"),
        (61, "    }"),
    ] {
        lines[at - 1] = text.into();
    }
    lines.join("\n") + "\n"
}

/// The agent's change of the fixture: line 43, and three lines after 59.
fn lexer_after() -> String {
    lexer_before().replace("self.next()?", "self.scan()?").replace(
        "        self.skip_whitespace();\n",
        "        self.skip_whitespace();\n        if self.at_comment() {\n            return self.comment();\n        }\n",
    )
}

/// `review.jsonl` against the host: the agent's edits and plan, then the Review tab's
/// diffs and hunk reverts (one that applies, one against a diff the file moved on from)
/// and the Plan tab's edit. Revs are the host's own, the session id and the cells' places
/// are normalised, and the diffs' lines are compared exactly.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_review_fixture_replays_against_the_host() {
    let home = Home::new("changes-review");
    let dir = home.folder("proj");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/lexer.rs"), lexer_before()).unwrap();
    let peek: String = (1..=24).map(|i| format!("// test {i}\n")).collect();
    let mut c = start(
        &home,
        vec![
            tool("c1", "read", json!({"path": "src/lexer.rs"})),
            tool(
                "c2",
                "write",
                json!({"path": "src/lexer.rs", "content": lexer_after()}),
            ),
            tool(
                "c3",
                "write",
                json!({"path": "tests/lexer_peek.rs", "content": peek}),
            ),
            tool(
                "c4",
                "todo",
                json!({"todos": [
                    {"text": "Reproduce the failure", "status": "done"},
                    {"text": "Make peek() scan without advancing", "status": "in_progress"},
                    {"text": "Run the parser tests"},
                ]}),
            ),
            MockReply::text("Done."),
        ],
    );
    c.hello().await;
    let (_, id) = c.new_session(&dir).await;
    let mut m = c.attach(&id, 200).await;
    accept_edits(&mut c, &id).await;
    send(&mut c, &id, "Fix peek.").await;
    c.follow(&mut m, |m| idle_with(m, 2) && m.state.todos.len() == 3)
        .await;

    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/bridge/review.jsonl");
    let lines: Vec<Value> = std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        // From update 5 on (a command's changes, the rewind preview's notes) the fixture is
        // written by hand: this engine's commands make no checkpoints yet.
        .take_while(|l| l["msg"]["params"]["seq"].as_u64().is_none_or(|s| s <= 4))
        .collect();
    let fixture_id = "20261129-1012-n4r8kt";
    // The fixture's revs → the host's, in the order the diffs came.
    let mut revs: Vec<(String, String)> = Vec::new();
    let mut diffs: Vec<String> = Vec::new();
    let mut compared = 0;
    let mut fail = |what: String, want: &Value, got: &Value| {
        compared += 1;
        if want != got {
            diffs.push(format!("{what}: the fixture has {want}, the host {got}"));
        }
    };
    let notice_of = |u: &Value| -> Option<Value> {
        u["cells"].as_array()?.iter().find_map(|op| {
            let cell = &op["cell"];
            (cell["kind"] == "notice").then(|| {
                let mut cell = cell.clone();
                let o = cell.as_object_mut().unwrap();
                o.remove("index");
                o.remove("version");
                cell
            })
        })
    };
    for (i, line) in lines.iter().enumerate() {
        let msg = &line["msg"];
        match line["dir"].as_str().unwrap() {
            "c2h" => {
                let rid = msg["id"].as_u64().unwrap();
                let method = msg["method"].as_str().unwrap();
                let text = msg["params"].to_string().replace(fixture_id, &id);
                let text = revs
                    .iter()
                    .fold(text, |t, (f, h)| t.replace(f.as_str(), h.as_str()));
                c.send_as(rid, method, serde_json::from_str(&text).unwrap())
                    .await;
                let got = c.reply(rid).await.expect("the request succeeds");
                let want = lines[i + 1..]
                    .iter()
                    .find(|l| l["msg"]["id"] == rid)
                    .map(|l| l["msg"]["result"].clone())
                    .unwrap();
                if method == "session.diff" {
                    let (f, h) = (
                        want["rev"].as_str().unwrap().to_string(),
                        got["rev"].as_str().unwrap().to_string(),
                    );
                    assert_eq!(h.len(), 16, "{got}");
                    assert!(
                        !revs.iter().any(|(_, x)| *x == h) || revs.iter().any(|(x, _)| *x == f)
                    );
                    if !revs.iter().any(|(x, _)| *x == f) {
                        revs.push((f, h));
                    }
                    fail(format!("{rid} path"), &want["path"], &got["path"]);
                    // Syntax classes (`c`) are compared where the fixture writes them; the
                    // answers recorded before the host sent them leave them out.
                    let classed = want["lines"]
                        .as_array()
                        .is_some_and(|ls| ls.iter().any(|l| l.get("c").is_some()));
                    let mut got_lines = got["lines"].clone();
                    if !classed && let Some(ls) = got_lines.as_array_mut() {
                        for l in ls {
                            if let Some(o) = l.as_object_mut() {
                                o.remove("c");
                            }
                        }
                    }
                    fail(format!("{rid} lines"), &want["lines"], &got_lines);
                } else {
                    fail(format!("{rid} result"), &want, &got);
                }
            }
            _ if msg["method"] == "session.update" => {
                let want = &msg["params"];
                // Follow the session until it says what this update says.
                let notice = notice_of(want);
                let todos = want.get("todos").cloned();
                let changes = want.get("changes").cloned();
                let mut seen: Option<Value> = None;
                let deadline = std::time::Instant::now() + PATIENCE;
                loop {
                    let todos_now = serde_json::to_value(&m.state.todos).unwrap();
                    let changes_now = serde_json::to_value(&m.state.changes).unwrap();
                    let done = (notice.is_none() || seen.is_some())
                        && todos.as_ref().is_none_or(|t| *t == todos_now)
                        && changes.as_ref().is_none_or(|ch| *ch == changes_now);
                    if done || std::time::Instant::now() > deadline {
                        if let Some(n) = &notice {
                            fail(
                                format!("update {} notice", want["seq"]),
                                n,
                                seen.as_ref().unwrap_or(&Value::Null),
                            );
                        }
                        if let Some(t) = &todos {
                            fail(format!("update {} todos", want["seq"]), t, &todos_now);
                        }
                        if let Some(ch) = &changes {
                            fail(format!("update {} changes", want["seq"]), ch, &changes_now);
                        }
                        break;
                    }
                    let Some(got) = c
                        .wait_for(Duration::from_millis(500), |g| {
                            g.method() == Some("session.update")
                                && g.msg["params"]["id"] == id.as_str()
                        })
                        .await
                    else {
                        continue;
                    };
                    let params = got.msg["params"].clone();
                    m.apply(&serde_json::from_value::<SessionUpdate>(params.clone()).unwrap());
                    if seen.is_none() {
                        seen = notice_of(&params);
                    }
                }
            }
            _ => {}
        }
    }
    // Six replies (a diff's path and lines are two), two notices with their lists, two
    // plans.
    assert_eq!(compared, 15);
    assert_eq!(
        diffs,
        Vec::<String>::new(),
        "the host and review.jsonl differ"
    );
    // The file is as the fixture's last diff says: the second hunk reverted.
    assert_eq!(
        read(&dir, "src/lexer.rs"),
        lexer_before().replace("self.next()?", "self.scan()?")
    );
    c.shutdown().await;
}
